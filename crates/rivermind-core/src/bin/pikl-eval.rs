//! `piKL` Pareto sweep, duplicate evaluation, exact LBR, `bet-audit` sanity,
//! cardroom persona differentiation, and session-read adaptation benchmark for
//! **`RiverMind Lifelike`** (`P10.3`, D-35).
//!
//! Usage (run politely with `nice -n 19` and `--threads 3`):
//! ```sh
//! nice -n 19 crates/target/release/pikl-eval \
//!   --prior artifacts/human-data/prior-v1/pi-human-v1.json \
//!   --phh artifacts/human-data/phh-github/data \
//!   --hu artifacts/models/hu-m1-s0-1024m/bundle \
//!   --six artifacts/models/6max-s1-s0-3600m/bundle \
//!   --nine artifacts/models/9max-o1-e50-s0/bundle \
//!   --threads 3 \
//!   --out artifacts/pikl-eval/summary.json
//! ```
//!
//! `--matrix-only` plays the operating-point matrix alone, for a larger sample of the
//! matchups the site publishes: a format with 0 deals is left out, and
//! `--matrix-depths 100` keeps it to the named stacks. Its deals are the full run's
//! first deals and more (same seeds), so a longer run extends a shorter one.
//! ```sh
//! nice -n 19 crates/target/release/pikl-eval --matrix-only --matrix-depths 100 \
//!   --hu <bundle> --six <bundle> --nine <bundle> --threads 3 \
//!   --matrix-hu 20000 --matrix-six 4000 --matrix-nine 2000 --out <report.json>
//! ```
//!
//! `--versus-search` plays `Lifelike` heads-up at 100 bb against the same bundle searching
//! its turn and river in real time with a PBS value network (`--value-net`), which is how
//! RiverMind Hard is served heads-up: the bot `blueprint evaluate --level turn-search`
//! builds, with no time limit. Its deals are the matrix's heads-up 100 bb deals (same
//! seed), so the result pairs with the matrix's cell against the bare blueprint.
//! ```sh
//! nice -n 19 crates/target/release/pikl-eval --versus-search --hu <bundle> \
//!   --value-net <bundle's value-net.json> --search-deals 10000 --threads 3 --out <report.json>
//! ```

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Instant;

use serde::Serialize;

use rivermind_core::bundle::ServingBundle;
use rivermind_core::cards::{Card, DECK_SIZE, cards};
use rivermind_core::duplicate::{Models, candidate_for_with_value_net, deck_for, seed_int};
use rivermind_core::human_prior::{
    Archetype, EvalMetrics, HumanAction, HumanPriorModel, MacroAccumulator, MacroProfile, NUM_ACTIONS, classify_action,
    is_held_out_player, js_divergence, score_predictions,
};
use rivermind_core::iso::{PAIRS, pair_cards};
use rivermind_core::lbr::{SIZES, Showdowns, choose, likelihood};
use rivermind_core::levels::medium;
use rivermind_core::multiway::{EarlyTable, MultiwayPolicy, load_nine};
use rivermind_core::nprandom::Pcg64;
use rivermind_core::phh::{
    CardSource, DepthBucket, PhhDecision, SeatFormat, SeatHandSummary, collect_phh_files, replay_hand, stream_phh_file,
};
use rivermind_core::pikl::{BlueprintBackend, LifelikePolicy, PiklConfig, RECOMMENDED_TAU, SessionTracker};
use rivermind_core::policy::{BlueprintPolicy, PolicyError};
use rivermind_core::pyrandom::PythonRandom;
use rivermind_core::simple::{Bot, CallingStation, Heuristic, Shover, chen_score};
use rivermind_core::state::{Action, ActionKind, HandConfig, Street, apply, start_hand};
use rivermind_core::view::{SeatView, seat_view};

const DEFAULT_EXCLUDED: [&str; 1] = ["Pluribus"];
const TAUS: [f64; 8] = [0.0, 0.15, 0.30, 0.50, 0.75, 1.20, 2.50, f64::INFINITY];

#[derive(Clone, Debug, Serialize)]
struct CiStats {
    deals: usize,
    hands: usize,
    bb_per_100: f64,
    ci_low: f64,
    ci_high: f64,
    se: f64,
}

impl CiStats {
    fn from_deal_bb(deals_bb: &[f64], hands_per_deal: usize) -> Self {
        let n = deals_bb.len();
        if n == 0 {
            return Self { deals: 0, hands: 0, bb_per_100: 0.0, ci_low: 0.0, ci_high: 0.0, se: 0.0 };
        }
        let mean = deals_bb.iter().sum::<f64>() / n as f64;
        let var = if n > 1 { deals_bb.iter().map(|&x| (x - mean).powi(2)).sum::<f64>() / (n - 1) as f64 } else { 0.0 };
        let se = (var / n as f64).sqrt() * 100.0;
        let bb100 = mean * 100.0;
        let half = 1.96 * se;
        Self {
            deals: n,
            hands: n * hands_per_deal,
            bb_per_100: round2(bb100),
            ci_low: round2(bb100 - half),
            ci_high: round2(bb100 + half),
            se: round2(se),
        }
    }
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn round4(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

#[derive(Clone, Debug, Serialize)]
struct ParetoRow {
    tau_label: String,
    tau: Option<f64>,
    phh_nll: f64,
    phh_perplexity: f64,
    phh_top1_pct: f64,
    phh_coarse3_pct: f64,
    phh_preflop_nll: f64,
    phh_action_jsd: f64,
    phh_sizing_jsd: f64,
    hu_lbr: CiStats,
    six_lbr: CiStats,
    hu_vs_easy: CiStats,
    hu_vs_medium: CiStats,
    hu_vs_hard: CiStats,
    hu_vs_calling: CiStats,
    hu_vs_shover: CiStats,
    six_vs_easy: CiStats,
    six_vs_hard: CiStats,
    six_vs_shover: CiStats,
}

#[derive(Clone, Debug, Serialize)]
struct MatrixCell {
    format: String,
    seats: usize,
    stack_bb: i64,
    opponent: String,
    result: CiStats,
}

#[derive(Clone, Debug, Serialize)]
struct ArchetypeEvalRow {
    index: usize,
    id: String,
    label: String,
    hands: u64,
    vpip_pct: f64,
    pfr_pct: f64,
    limp_pct: f64,
    three_bet_pct: f64,
    cbet_pct: f64,
    wtsd_pct: f64,
    af: f64,
    open_shove_pct: f64,
    hu_vs_easy: CiStats,
    hu_vs_calling: CiStats,
    hu_vs_shover: CiStats,
    hu_lbr: CiStats,
}

#[derive(Clone, Debug, Serialize)]
struct BetAuditReport {
    open_shove_pct_hu_100bb: f64,
    open_shove_pct_hu_200bb: f64,
    open_shove_pct_6max_100bb: f64,
    open_shove_pct_6max_200bb: f64,
    open_shove_pct_9max_100bb: f64,
    open_shove_pct_9max_200bb: f64,
    shove_call_probs_100bb: BTreeMap<String, f64>,
    postflop_non_allin_reraise_pct_hu: f64,
    postflop_non_allin_reraise_pct_6max: f64,
    postflop_non_allin_reraise_pct_9max: f64,
    mean_open_bb_0_limpers: f64,
    mean_open_bb_1_limper: f64,
    mean_open_bb_2plus_limpers: f64,
    non_allin_3bet_share_pct: f64,
    mean_3bet_mult_ip: f64,
    mean_3bet_mult_oop: f64,
    aces_full_river_fold_prob: f64,
    cardroom_6max_macro: MacroProfile,
    macro_stat_jsd_vs_phh_6max: f64,
}

#[derive(Clone, Debug, Serialize)]
struct SessionBenchReport {
    shover_40bb_adaptive: CiStats,
    shover_40bb_static: CiStats,
    shover_40bb_hard: CiStats,
    shover_100bb_adaptive: CiStats,
    shover_100bb_static: CiStats,
    shover_100bb_hard: CiStats,
    shover_200bb_adaptive: CiStats,
    shover_200bb_static: CiStats,
    shover_200bb_hard: CiStats,
    shover_100bb_call_rate_h1_2_pct: f64,
    shover_100bb_call_rate_h3_5_pct: f64,
    shover_100bb_call_rate_h6_50_pct: f64,
    trap_switcher_phase1_adaptive: CiStats,
    trap_switcher_phase1_static: CiStats,
    trap_switcher_phase2_adaptive: CiStats,
    trap_switcher_phase2_static: CiStats,
    trap_switcher_overall_adaptive: CiStats,
    trap_switcher_overall_static: CiStats,
    trap_switcher_overall_hard: CiStats,
    opener_3bet_rate_static_pct: f64,
    opener_3bet_rate_adaptive_pct: f64,
    nit_marginal_fold_static_pct: f64,
    nit_marginal_fold_adaptive_pct: f64,
}

#[derive(Serialize)]
struct FullEvalReport {
    recommended_tau: f64,
    threads: usize,
    seed: u64,
    phh_held_out_decisions: usize,
    phh_held_out_players: Vec<String>,
    pareto: Vec<ParetoRow>,
    operating_matrix: Vec<MatrixCell>,
    archetypes: Vec<ArchetypeEvalRow>,
    bet_audit: BetAuditReport,
    session_reads: SessionBenchReport,
}

// ---------------------------------------------------------------------------
// Custom probe bots for session tests (Trap-Switcher, Relentless Opener, Nit)
// ---------------------------------------------------------------------------

/// Adversarial Trap-Switcher probe: shoves 100% of hands for the first
/// `shove_hands` hands of a session, then switches to shoving ONLY `QQ+/AK`
/// (and folding/checking everything else) for the rest of the session.
struct TrapSwitcher {
    hand_idx: usize,
    shove_hands: usize,
}

impl TrapSwitcher {
    fn new(shove_hands: usize) -> Self {
        Self { hand_idx: 0, shove_hands }
    }

    fn set_hand(&mut self, hand_idx: usize) {
        self.hand_idx = hand_idx;
    }
}

impl Bot for TrapSwitcher {
    fn act(&mut self, view: &SeatView, _rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        let legal = view.legal.ok_or_else(|| PolicyError("not to act".into()))?;
        let passive = if legal.can_check { Action::CHECK } else { Action::CALL };
        if self.hand_idx < self.shove_hands {
            return Ok(match legal.raise_kind {
                Some(kind) => Action { kind, amount: Some(legal.max_to) },
                None => passive,
            });
        }
        // Tight trap phase: QQ+/AK (chen >= 12, or pocket QQ+/KK+/AA) jams/calls, everything else folds!
        let hole = view.hole_cards.ok_or_else(|| PolicyError("no hole".into()))?;
        let premium = chen_score(hole) >= 12;
        if premium {
            Ok(match legal.raise_kind {
                Some(kind) => Action { kind, amount: Some(legal.max_to) },
                None => passive,
            })
        } else if legal.can_check {
            Ok(Action::CHECK)
        } else {
            Ok(Action::FOLD)
        }
    }
}

/// Relentless preflop opener probe: raises to 3x BB whenever unopened preflop
/// with 85% of hands, otherwise plays simple check/call/fold.
struct RelentlessOpener;

impl Bot for RelentlessOpener {
    fn act(&mut self, view: &SeatView, _rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        let legal = view.legal.ok_or_else(|| PolicyError("not to act".into()))?;
        let hole = view.hole_cards.ok_or_else(|| PolicyError("no hole".into()))?;
        let passive = if legal.can_check { Action::CHECK } else { Action::CALL };
        if view.street == Street::Preflop {
            let pf_raises = view
                .actions
                .iter()
                .filter(|a| a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
                .count();
            if pf_raises == 0
                && chen_score(hole) >= 3
                && let Some(kind) = legal.raise_kind
            {
                let to = (3 * view.config.big_blind).clamp(legal.min_to, legal.max_to);
                return Ok(Action { kind, amount: Some(to) });
            }
            if chen_score(hole) >= 9 {
                return Ok(passive);
            }
            return Ok(if legal.can_check { Action::CHECK } else { Action::FOLD });
        }
        Ok(if legal.can_check { Action::CHECK } else { Action::FOLD })
    }
}

/// Ultra-tight Nit probe: enters only top ~7% (`chen >= 11`), folds everything else.
struct TightNit;

impl Bot for TightNit {
    fn act(&mut self, view: &SeatView, _rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        let legal = view.legal.ok_or_else(|| PolicyError("not to act".into()))?;
        let hole = view.hole_cards.ok_or_else(|| PolicyError("no hole".into()))?;
        let passive = if legal.can_check { Action::CHECK } else { Action::CALL };
        if chen_score(hole) >= 11 {
            if view.street == Street::Preflop
                && let Some(kind) = legal.raise_kind
            {
                let to = (3 * view.config.big_blind).clamp(legal.min_to, legal.max_to);
                return Ok(Action { kind, amount: Some(to) });
            }
            Ok(passive)
        } else if legal.can_check {
            Ok(Action::CHECK)
        } else {
            Ok(Action::FOLD)
        }
    }
}

// ---------------------------------------------------------------------------
// Core simulation & exact LBR runners
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum OppKind {
    Easy,
    Medium,
    Hard,
    CallingStation,
    Shover,
}

impl OppKind {
    fn name(self) -> &'static str {
        match self {
            Self::Easy => "heuristic",
            Self::Medium => "medium",
            Self::Hard => "hard",
            Self::CallingStation => "calling_station",
            Self::Shover => "shover",
        }
    }
}

/// The nine-seat model `--nine` names: a legacy early table over the six-seat
/// bundle it was trained on (`9max-o1`, whose manifest has `builds_on`), or a
/// native nine-seat bundle (`9max-s2`, no early table). A legacy model plays
/// over `--six` when that is its bundle, or else over the bundle its manifest
/// names, so v2 heads-up and six-seat bundles can be measured beside it.
struct NineModel {
    bundle: ServingBundle,
    early: Option<EarlyTable>,
}

impl NineModel {
    fn open(path: &Path, six: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path.join("manifest.json")).map_err(|e| format!("{}: {e}", path.display()))?;
        let manifest: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        if manifest.get("builds_on").is_some() {
            let (bundle, early) = load_nine(path, Some(six)).or_else(|_| load_nine(path, None))?;
            Ok(Self { bundle, early: Some(early) })
        } else {
            Ok(Self { bundle: ServingBundle::open(path, false).map_err(|e| e.to_string())?, early: None })
        }
    }
}

fn make_opponent<'a>(
    kind: OppKind,
    seats: usize,
    hu: &'a ServingBundle,
    six: &'a ServingBundle,
    nine: Option<&'a NineModel>,
) -> Box<dyn Bot + 'a> {
    let make_hard = || -> Box<dyn Bot + 'a> {
        if seats == 2 {
            Box::new(BlueprintPolicy::new(hu).unwrap())
        } else if seats <= 6 {
            Box::new(MultiwayPolicy::new(six, None).unwrap())
        } else {
            match nine {
                Some(n) => Box::new(MultiwayPolicy::new(&n.bundle, n.early.clone()).unwrap()),
                None => Box::new(MultiwayPolicy::new(six, None).unwrap()),
            }
        }
    };
    match kind {
        OppKind::Easy => Box::new(Heuristic::new()),
        OppKind::Medium => Box::new(medium(make_hard())),
        OppKind::Hard => make_hard(),
        OppKind::CallingStation => Box::new(CallingStation),
        OppKind::Shover => Box::new(Shover),
    }
}

fn make_lifelike<'a>(
    seats: usize,
    hu: &'a ServingBundle,
    six: &'a ServingBundle,
    nine: Option<&'a NineModel>,
    prior: &'a HumanPriorModel,
    cfg: PiklConfig,
) -> LifelikePolicy<'a> {
    if !cfg.tau.is_finite() {
        return LifelikePolicy::new(BlueprintBackend::PriorOnly, prior, cfg);
    }
    if seats == 2 {
        LifelikePolicy::from_bundle(hu, None, prior, cfg).unwrap()
    } else if seats <= 6 {
        LifelikePolicy::from_bundle(six, None, prior, cfg).unwrap()
    } else {
        match nine {
            Some(n) => LifelikePolicy::from_bundle(&n.bundle, n.early.clone(), prior, cfg).unwrap(),
            None => LifelikePolicy::from_bundle(six, None, prior, cfg).unwrap(),
        }
    }
}

/// Play `deals` duplicate seat-rotated deals of `candidate` vs `opp` at `seats`
/// and `stack_bb`, parallelized cleanly across `threads` and summed in deal order.
#[allow(clippy::too_many_arguments)]
fn run_duplicate_match(
    seats: usize,
    stack_bb: i64,
    deals: usize,
    seed: u64,
    threads: usize,
    hu: &ServingBundle,
    six: &ServingBundle,
    nine: Option<&NineModel>,
    prior: &HumanPriorModel,
    cand_cfg: PiklConfig,
    opp_kind: OppKind,
) -> CiStats {
    run_duplicate_match_against(seats, stack_bb, deals, seed, threads, hu, six, nine, prior, cand_cfg, || {
        make_opponent(opp_kind, seats, hu, six, nine)
    })
}

/// [`run_duplicate_match`] against whatever `opponent` makes: one bot a seat a thread, so a
/// bot that keeps a hand's state (a searching one) is never shared.
#[allow(clippy::too_many_arguments)]
fn run_duplicate_match_against<'a, F>(
    seats: usize,
    stack_bb: i64,
    deals: usize,
    seed: u64,
    threads: usize,
    hu: &'a ServingBundle,
    six: &'a ServingBundle,
    nine: Option<&'a NineModel>,
    prior: &'a HumanPriorModel,
    cand_cfg: PiklConfig,
    opponent: F,
) -> CiStats
where
    F: Fn() -> Box<dyn Bot + 'a> + Sync,
{
    let cfg = HandConfig::new(50, 100, 0).unwrap();
    let stack = stack_bb * cfg.big_blind;
    let next = AtomicUsize::new(0);
    let results = std::sync::Mutex::new(vec![0.0f64; deals]);
    let n_threads = threads.clamp(1, deals.max(1));

    thread::scope(|scope| {
        for _ in 0..n_threads {
            scope.spawn(|| {
                let mut cand = make_lifelike(seats, hu, six, nine, prior, cand_cfg.clone());
                let mut opps: Vec<Box<dyn Bot + '_>> = (0..seats).map(|_| opponent()).collect();
                let stacks = vec![Some(stack); seats];

                loop {
                    let deal = next.fetch_add(1, Ordering::Relaxed);
                    if deal >= deals {
                        break;
                    }
                    let deck = deck_for(seed, deal as u64);
                    let mut sum_bb = 0.0;
                    for rot in 0..seats {
                        let cand_seat = rot;
                        let button = if seats == 2 { rot } else { 0 };
                        let mut st = start_hand(cfg, &stacks, button, &deck).unwrap();
                        cand.new_hand();
                        for o in &mut opps {
                            o.new_hand();
                        }
                        let mut rngs: Vec<PythonRandom> = (0..seats)
                            .map(|s| PythonRandom::new(seed_int("seat", &[seed, deal as u64, rot as u64, s as u64])))
                            .collect();

                        while !st.is_over() {
                            let s = st.to_act.unwrap();
                            let view = seat_view(&st, s);
                            let action = if s == cand_seat {
                                cand.act(&view, &mut rngs[s]).unwrap()
                            } else {
                                opps[s].act(&view, &mut rngs[s]).unwrap()
                            };
                            st = apply(&st, action).unwrap();
                        }
                        let final_stack = st.final_stacks()[cand_seat].unwrap();
                        sum_bb += (final_stack - stack) as f64 / cfg.big_blind as f64;
                    }
                    results.lock().unwrap()[deal] = sum_bb / seats as f64;
                }
            });
        }
    });

    let deal_bb = results.into_inner().unwrap();
    CiStats::from_deal_bb(&deal_bb, seats)
}

/// Exact Local Best Response (Lisý & Bowling, 2017) against [`LifelikePolicy`]
/// at 2 seats (HU) or 6 seats (LBR-from-HU), using `lbr::choose`, `lbr::Showdowns`,
/// `lbr::likelihood`, and `LifelikePolicy::probabilities_all_pairs`.
#[allow(clippy::too_many_arguments)]
fn run_pikl_lbr(
    seats: usize,
    stack_bb: i64,
    deals: usize,
    seed: u64,
    threads: usize,
    hu: &ServingBundle,
    six: &ServingBundle,
    prior: &HumanPriorModel,
    cand_cfg: PiklConfig,
) -> CiStats {
    let cfg = HandConfig::new(50, 100, 0).unwrap();
    let stack = stack_bb * cfg.big_blind;
    let pairs = pair_cards();
    let next = AtomicUsize::new(0);
    let results = std::sync::Mutex::new(vec![0.0f64; deals]);
    let n_threads = threads.clamp(1, deals.max(1));

    thread::scope(|scope| {
        for _ in 0..n_threads {
            scope.spawn(|| {
                let mut pols: Vec<LifelikePolicy<'_>> =
                    (0..seats).map(|_| make_lifelike(seats, hu, six, None, prior, cand_cfg.clone())).collect();
                let stacks = vec![Some(stack); seats];

                loop {
                    let deal = next.fetch_add(1, Ordering::Relaxed);
                    if deal >= deals {
                        break;
                    }
                    let deck = deck_for(seed, deal as u64);
                    let rotations = if seats == 2 { 2 } else { seats };
                    let mut sum_bb = 0.0;

                    for rot in 0..rotations {
                        let lbr_seat = rot;
                        let button = 0usize; // Match `lbr.rs`: seat 0 is button, lbr_seat rotates through BTN/BB (and all 6 seats in 6-max).

                        // Baseline: policy plays in lbr_seat too (only needed for seats > 2 for LBR-from-HU variance reduction).
                        let base_profit = if seats > 2 {
                            let mut st0 = start_hand(cfg, &stacks, button, &deck).unwrap();
                            for p in &mut pols {
                                p.new_hand();
                            }
                            let mut rngs0: Vec<PythonRandom> = (0..seats)
                                .map(|s| {
                                    PythonRandom::new(seed_int("lbr-seat", &[seed, deal as u64, rot as u64, s as u64]))
                                })
                                .collect();
                            while !st0.is_over() {
                                let s = st0.to_act.unwrap();
                                let v = seat_view(&st0, s);
                                let a = pols[s].act(&v, &mut rngs0[s]).unwrap();
                                st0 = apply(&st0, a).unwrap();
                            }
                            (st0.final_stacks()[lbr_seat].unwrap() - stack) as f64 / cfg.big_blind as f64
                        } else {
                            0.0
                        };

                        // LBR hand:
                        let mut st = start_hand(cfg, &stacks, button, &deck).unwrap();
                        for p in &mut pols {
                            p.new_hand();
                        }
                        let mut rngs: Vec<PythonRandom> = (0..seats)
                            .map(|s| {
                                PythonRandom::new(seed_int("lbr-seat", &[seed, deal as u64, rot as u64, s as u64]))
                            })
                            .collect();
                        let mut probe_rng = PythonRandom::new(seed_int("lbr-probe", &[seed, deal as u64, rot as u64]));
                        let mut cards_rng = Pcg64::default_rng(&[seed, deal as u64, rot as u64]);

                        let mut range = vec![1.0f64; PAIRS];
                        let mut tracked_opp: Option<usize> = if seats == 2 { Some(1 - lbr_seat) } else { None };
                        let mut last_board_len: usize = 99;
                        let mut showdowns_cache: Option<Showdowns> = None;

                        while !st.is_over() {
                            let s = st.to_act.unwrap();
                            let v = seat_view(&st, s);
                            let live_opps: Vec<usize> =
                                v.seat_order.iter().copied().filter(|&x| x != lbr_seat && !v.folded[x]).collect();

                            // In 6-max, wait until heads-up to switch LBR on (LBR-from-HU).
                            let lbr_active = live_opps.len() == 1;
                            if lbr_active && tracked_opp.is_none() {
                                tracked_opp = Some(live_opps[0]);
                            }

                            if s == lbr_seat && lbr_active {
                                let opp = tracked_opp.unwrap();
                                let hole = v.hole_cards.unwrap();
                                let seen_mask = (1u64 << hole[0])
                                    | (1u64 << hole[1])
                                    | v.board.iter().fold(0u64, |m, &c| m | (1u64 << c));
                                let mut live_pairs = vec![false; PAIRS];
                                let mut weights = vec![0.0; PAIRS];
                                let mut w_sum = 0.0;
                                for (idx, &p) in pairs.iter().enumerate() {
                                    if ((1u64 << p[0]) | (1u64 << p[1])) & seen_mask == 0 && range[idx] > 0.0 {
                                        live_pairs[idx] = true;
                                        weights[idx] = range[idx];
                                        w_sum += range[idx];
                                    }
                                }
                                if w_sum <= 1e-15 {
                                    for (idx, &p) in pairs.iter().enumerate() {
                                        if ((1u64 << p[0]) | (1u64 << p[1])) & seen_mask == 0 {
                                            live_pairs[idx] = true;
                                            weights[idx] = 1.0;
                                        }
                                    }
                                }

                                let reuse = w_sum > 1e-15
                                    && v.board.len() >= 3
                                    && last_board_len == v.board.len()
                                    && showdowns_cache.is_some();
                                let sd = if reuse {
                                    showdowns_cache.take().unwrap()
                                } else {
                                    last_board_len = v.board.len();
                                    Showdowns::new(hole, &v.board, &live_pairs, &mut cards_rng, 400).unwrap()
                                };
                                let wp = sd.equity(&weights);
                                let legal = v.legal.unwrap();
                                let owed = v.current_bet - v.street_bets[lbr_seat];
                                let call = legal.call;
                                let pot = (v.pot - (owed - call)) as f64;

                                // Probe candidate raises (1/2 pot, 1x pot, all-in), matching `lbr.rs`.
                                let mut candidate_actions: Vec<Action> = Vec::new();
                                let mut raises_eval: Vec<(f64, f64, f64)> = Vec::new();
                                if let Some(kind) = legal.raise_kind {
                                    let mut targets = Vec::new();
                                    for &(num, den) in &SIZES {
                                        let n = 2
                                            * (den as i128 * v.current_bet as i128
                                                + num as i128 * (v.pot + owed) as i128)
                                            + den as i128;
                                        let t =
                                            (n.div_euclid(2 * den as i128) as i64).clamp(legal.min_to, legal.max_to);
                                        if !targets.contains(&t) {
                                            targets.push(t);
                                        }
                                    }
                                    if !targets.contains(&legal.max_to) {
                                        targets.push(legal.max_to);
                                    }
                                    targets.sort_unstable();
                                    for to in targets {
                                        let act = Action { kind, amount: Some(to) };
                                        let added = to - v.street_bets[lbr_seat];
                                        let matched = (added - owed).min(v.stacks[opp].unwrap_or(0)).max(0) as f64;
                                        if let Ok(next_st) = apply(&st, act) {
                                            let (mut fp, mut wc) = (0.0, wp);
                                            if !next_st.is_over() && next_st.to_act == Some(opp) {
                                                let opp_v = seat_view(&next_st, opp);
                                                let opp_probs =
                                                    pols[opp].probabilities_all_pairs(&opp_v, &mut probe_rng).ok();
                                                if let Some(fold_lik) = likelihood(opp_probs.as_ref(), Action::FOLD) {
                                                    let mut w_tot = 0.0;
                                                    let mut w_fold = 0.0;
                                                    let mut cont_w = vec![0.0; PAIRS];
                                                    for idx in 0..PAIRS {
                                                        if weights[idx] > 0.0 {
                                                            let f_p = fold_lik[idx];
                                                            w_tot += weights[idx];
                                                            w_fold += weights[idx] * f_p;
                                                            cont_w[idx] = weights[idx] * (1.0 - f_p);
                                                        }
                                                    }
                                                    fp = if w_tot > 0.0 { w_fold / w_tot } else { 0.0 };
                                                    wc = sd.equity(&cont_w);
                                                }
                                            }
                                            candidate_actions.push(act);
                                            raises_eval.push((matched, fp, wc));
                                        }
                                    }
                                }
                                showdowns_cache = Some(sd);

                                let pick =
                                    choose(wp, pot, call as f64, &raises_eval, legal.can_fold && !legal.can_check);
                                let action = if pick < 0 {
                                    Action::FOLD
                                } else if pick == 0 {
                                    if legal.can_check { Action::CHECK } else { Action::CALL }
                                } else {
                                    candidate_actions[(pick - 1) as usize]
                                };
                                st = apply(&st, action).unwrap();
                            } else {
                                // Policy acts; if this is the tracked HU opponent, update range via exact all-pair probabilities!
                                let track_this = lbr_active && tracked_opp == Some(s);
                                let probs_before = if track_this {
                                    let mut rng_copy = rngs[s].clone();
                                    pols[s].probabilities_all_pairs(&v, &mut rng_copy).ok()
                                } else {
                                    None
                                };
                                let action = pols[s].act(&v, &mut rngs[s]).unwrap();
                                if let Some(lik) = likelihood(probs_before.as_ref(), action) {
                                    let updated: Vec<f64> = range.iter().zip(&lik).map(|(w, p)| w * p).collect();
                                    if updated.iter().sum::<f64>() > 0.0 {
                                        range = updated;
                                    }
                                }
                                st = apply(&st, action).unwrap();
                            }
                        }

                        let lbr_profit = (st.final_stacks()[lbr_seat].unwrap() - stack) as f64 / cfg.big_blind as f64;
                        sum_bb += lbr_profit - base_profit;
                    }
                    results.lock().unwrap()[deal] = sum_bb / rotations as f64;
                }
            });
        }
    });

    let deal_bb = results.into_inner().unwrap();
    CiStats::from_deal_bb(&deal_bb, if seats == 2 { 2 } else { seats })
}

// ---------------------------------------------------------------------------
// Held-out PHH human-likeness evaluation (exact analytical class probs!)
// ---------------------------------------------------------------------------

fn load_held_out_phh(phh_path: &Path) -> Result<(Vec<PhhDecision>, Vec<String>), String> {
    let files = collect_phh_files(phh_path)?;
    let mut decisions = Vec::new();
    let mut players = Vec::new();
    for f in &files {
        let _ = stream_phh_file(f, |raw| {
            if let Ok(hand) = replay_hand(&raw, &DEFAULT_EXCLUDED) {
                for d in hand.decisions {
                    if d.card_source == CardSource::Dealt && is_held_out_player(&d.player, 20) {
                        if !players.contains(&d.player) {
                            players.push(d.player.clone());
                        }
                        decisions.push(d);
                    }
                }
            }
        });
    }
    players.sort();
    Ok((decisions, players))
}

fn eval_phh_human_likeness(
    decisions: &[PhhDecision],
    hu: &ServingBundle,
    six: &ServingBundle,
    nine: Option<&NineModel>,
    prior: &HumanPriorModel,
    tau: f64,
    threads: usize,
) -> EvalMetrics {
    let n = decisions.len();
    let chunk_size = (n / threads.max(1)).max(1);
    let rows: Vec<([f64; NUM_ACTIONS], usize, bool)> = thread::scope(|scope| {
        let mut handles = Vec::new();
        for (ti, chunk) in decisions.chunks(chunk_size).enumerate() {
            handles.push(scope.spawn(move || {
                let mut pol_hu = make_lifelike(2, hu, six, None, prior, PiklConfig::with_tau(tau));
                let mut pol_6 = make_lifelike(6, hu, six, None, prior, PiklConfig::with_tau(tau));
                let mut pol_9 = make_lifelike(9, hu, six, nine, prior, PiklConfig::with_tau(tau));
                let mut rng = PythonRandom::new(77_000 + ti as u64);
                let mut local = Vec::with_capacity(chunk.len());
                for d in chunk {
                    let k = d.view.seat_order.len();
                    let probs = if k <= 2 {
                        pol_hu.new_hand();
                        pol_hu.evaluate_class_probs(&d.view, &mut rng).unwrap()
                    } else if k <= 6 {
                        pol_6.new_hand();
                        pol_6.evaluate_class_probs(&d.view, &mut rng).unwrap()
                    } else {
                        pol_9.new_hand();
                        pol_9.evaluate_class_probs(&d.view, &mut rng).unwrap()
                    };
                    let truth = classify_action(&d.view, d.action) as usize;
                    local.push((probs, truth, d.view.street == Street::Preflop));
                }
                local
            }));
        }
        let mut merged = Vec::with_capacity(n);
        for h in handles {
            merged.extend(h.join().unwrap());
        }
        merged
    });
    let label = if tau.is_finite() { format!("pikl_tau_{tau:.2}") } else { "pikl_tau_inf".into() };
    score_predictions(&label, &rows)
}

// ---------------------------------------------------------------------------
// Cardroom 6-max persona table simulation + `bet-audit` sanity
// ---------------------------------------------------------------------------

struct TableAuditStats {
    unopened_opps: u64,
    open_shoves: u64,
    postflop_facing_bet_opps: u64,
    postflop_non_allin_reraises: u64,
    pf_3bet_total: u64,
    pf_3bet_non_allin: u64,
    macro_acc: MacroAccumulator,
    per_seat_acc: Vec<MacroAccumulator>,
}

#[allow(clippy::too_many_arguments)]
fn simulate_table_audit(
    seats: usize,
    stack_bb: i64,
    hands: usize,
    seed: u64,
    hu: &ServingBundle,
    six: &ServingBundle,
    nine: Option<&NineModel>,
    prior: &HumanPriorModel,
    tau: f64,
    assign_distinct_personas: bool,
) -> TableAuditStats {
    let cfg = HandConfig::new(50, 100, 0).unwrap();
    let stack = stack_bb * cfg.big_blind;
    let stacks = vec![Some(stack); seats];

    let mut bots: Vec<LifelikePolicy<'_>> = (0..seats)
        .map(|s| {
            let pcfg = if assign_distinct_personas {
                PiklConfig::with_persona(tau, Archetype::ALL[s % Archetype::ALL.len()])
            } else {
                PiklConfig::with_tau(tau)
            };
            make_lifelike(seats, hu, six, nine, prior, pcfg)
        })
        .collect();

    let mut macro_acc = MacroAccumulator::default();
    let mut per_seat_acc = vec![MacroAccumulator::default(); seats];
    let mut unopened_opps = 0u64;
    let mut open_shoves = 0u64;
    let mut postflop_facing_bet_opps = 0u64;
    let mut postflop_non_allin_reraises = 0u64;
    let mut pf_3bet_total = 0u64;
    let mut pf_3bet_non_allin = 0u64;

    for h in 0..hands {
        let deck = deck_for(seed, h as u64);
        let button = h % seats;
        let mut st = start_hand(cfg, &stacks, button, &deck).unwrap();
        for b in &mut bots {
            b.new_hand();
        }
        let mut rngs: Vec<PythonRandom> =
            (0..seats).map(|s| PythonRandom::new(seed_int("audit", &[seed, h as u64, s as u64]))).collect();

        // Per-hand summary tracking for MacroAccumulator.
        let mut vpip = vec![false; seats];
        let mut pfr = vec![false; seats];
        let mut limped = vec![false; seats];
        let mut open_shoved_seat = vec![false; seats];
        let mut three_bet_opp = vec![false; seats];
        let mut three_bet = vec![false; seats];
        let mut four_bet_opp = vec![false; seats];
        let mut four_bet = vec![false; seats];
        let mut saw_flop = vec![false; seats];
        let mut cbet_opp = vec![false; seats];
        let mut cbet = vec![false; seats];
        let mut xr_opp = vec![false; seats];
        let mut xr = vec![false; seats];
        let mut checked_this_street = vec![false; seats];
        let mut post_agg = vec![0u32; seats];
        let mut post_call = vec![0u32; seats];

        let mut pf_raises = 0usize;
        let mut pf_limpers = 0usize;
        let mut pf_aggressor: Option<usize> = None;
        let mut flop_bets = 0usize;
        let mut prev_street = Street::Preflop;

        while !st.is_over() {
            if st.street != prev_street {
                if st.street == Street::Flop {
                    for (s, saw) in saw_flop.iter_mut().enumerate().take(seats) {
                        if !st.folded[s] {
                            *saw = true;
                        }
                    }
                }
                checked_this_street.fill(false);
                prev_street = st.street;
            }
            let s = st.to_act.unwrap();
            let view = seat_view(&st, s);
            let pot_before = view.pot;
            let my_bet = view.street_bets[s];
            let to_call = view.legal.map_or(0, |l| l.call);
            let stack_before = view.stack();

            let action = bots[s].act(&view, &mut rngs[s]).unwrap();
            let is_agg = matches!(action.kind, ActionKind::Bet | ActionKind::Raise);
            let is_all_in = is_agg && action.amount.is_some_and(|to| (to - my_bet) >= stack_before);

            let decision_rec = PhhDecision {
                player: format!("S{s}"),
                seat: s,
                format: SeatFormat::from_seats(seats).unwrap_or(SeatFormat::SixMax),
                depth_bucket: DepthBucket::from_bb(stack_bb as f64),
                view: view.clone(),
                action,
                card_source: CardSource::Dealt,
                pot_before,
                to_call,
                effective_stack_bb: stack_bb as f64,
                preflop_raises_before: pf_raises as u8,
                preflop_limpers: pf_limpers as u8,
                is_preflop_aggressor: pf_aggressor == Some(s),
                checked_earlier_this_street: checked_this_street[s],
                all_in: is_all_in,
            };
            macro_acc.record_decision(&decision_rec);
            per_seat_acc[s].record_decision(&decision_rec);

            if view.street == Street::Preflop {
                if pf_raises == 0 {
                    unopened_opps += 1;
                    if is_agg && is_all_in {
                        open_shoves += 1;
                        open_shoved_seat[s] = true;
                    }
                    if action.kind == ActionKind::Call {
                        limped[s] = true;
                        pf_limpers += 1;
                    }
                } else if pf_raises == 1 {
                    three_bet_opp[s] = true;
                    if is_agg {
                        three_bet[s] = true;
                        pf_3bet_total += 1;
                        if !is_all_in {
                            pf_3bet_non_allin += 1;
                        }
                    }
                } else if pf_raises == 2 {
                    four_bet_opp[s] = true;
                    if is_agg {
                        four_bet[s] = true;
                    }
                }
                if matches!(action.kind, ActionKind::Call | ActionKind::Bet | ActionKind::Raise) {
                    vpip[s] = true;
                }
                if is_agg {
                    pfr[s] = true;
                    pf_raises += 1;
                    pf_aggressor = Some(s);
                }
            } else {
                if view.street == Street::Flop && flop_bets == 0 && pf_aggressor == Some(s) && to_call == 0 {
                    cbet_opp[s] = true;
                    if is_agg {
                        cbet[s] = true;
                    }
                }
                if to_call > 0 && view.legal.is_some_and(|l| l.raise_kind.is_some()) {
                    postflop_facing_bet_opps += 1;
                    if is_agg && !is_all_in {
                        postflop_non_allin_reraises += 1;
                    }
                    if checked_this_street[s] {
                        xr_opp[s] = true;
                        if is_agg {
                            xr[s] = true;
                        }
                    }
                }
                if action.kind == ActionKind::Check {
                    checked_this_street[s] = true;
                }
                if is_agg {
                    post_agg[s] += 1;
                    if view.street == Street::Flop {
                        flop_bets += 1;
                    }
                } else if action.kind == ActionKind::Call {
                    post_call[s] += 1;
                }
            }

            st = apply(&st, action).unwrap();
        }

        let res = st.result.as_ref();
        let showdown = res.is_some_and(|r| r.showdown);
        for s in 0..seats {
            let wtsd = showdown && !st.folded[s];
            let won_sd = if wtsd { Some(res.is_some_and(|r| r.winnings[s] > 0)) } else { None };
            let summary = SeatHandSummary {
                player: format!("S{s}"),
                seat: s,
                starting_stack_bb: stack_bb as f64,
                vpip: vpip[s],
                pfr: pfr[s],
                limped: limped[s],
                open_shoved: open_shoved_seat[s],
                three_bet_opp: three_bet_opp[s],
                three_bet: three_bet[s],
                four_bet_opp: four_bet_opp[s],
                four_bet: four_bet[s],
                saw_flop: saw_flop[s],
                cbet_opp: cbet_opp[s],
                cbet: cbet[s],
                check_raise_opp: xr_opp[s],
                check_raise: xr[s],
                went_to_showdown: wtsd,
                won_at_showdown: won_sd,
                postflop_bets_raises: post_agg[s],
                postflop_calls: post_call[s],
            };
            macro_acc.record_seat_summary(&summary);
            per_seat_acc[s].record_seat_summary(&summary);
        }
    }

    TableAuditStats {
        unopened_opps,
        open_shoves,
        postflop_facing_bet_opps,
        postflop_non_allin_reraises,
        pf_3bet_total,
        pf_3bet_non_allin,
        macro_acc,
        per_seat_acc,
    }
}

fn measure_static_shove_calls(hu: &ServingBundle, prior: &HumanPriorModel, tau: f64) -> (BTreeMap<String, f64>, f64) {
    let cfg = HandConfig::new(50, 100, 0).unwrap();
    let sample_hands = [
        ("AA", "Ah Ad"),
        ("KK", "Kh Kd"),
        ("QQ", "Qh Qd"),
        ("JJ", "Jh Jd"),
        ("TT", "Th Td"),
        ("AKs", "As Ks"),
        ("AKo", "As Kd"),
        ("AQs", "As Qs"),
        ("96s", "9s 6s"),
        ("32o", "3h 2c"),
    ];
    let mut pol = LifelikePolicy::from_bundle(hu, None, prior, PiklConfig::with_tau(tau)).unwrap();
    let mut rng = PythonRandom::new(404);
    let mut out = BTreeMap::new();
    for (lbl, spec) in sample_hands {
        let want = cards(spec).unwrap();
        let rest: Vec<Card> = (0..DECK_SIZE as u8).filter(|c| !want.contains(c)).collect();
        let mut deck = vec![want[0], rest[0], want[1], rest[1]];
        deck.extend_from_slice(&rest[2..]);
        let st = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        let st = apply(&st, Action::raise_to(10_000)).unwrap();
        let v = seat_view(&st, 1);
        pol.new_hand();
        let p = pol.evaluate_class_probs(&v, &mut rng).unwrap();
        out.insert(lbl.to_string(), round4(p[HumanAction::CheckCall as usize]));
    }

    // Aces-full river fold check (#43546 sanity).
    let fixed = cards("Ah Ad Qs Js As Kc Kd 2c 7s").unwrap();
    let rest: Vec<Card> = (0..DECK_SIZE as u8).filter(|c| !fixed.contains(c)).collect();
    let mut deck = vec![
        fixed[0], fixed[2], fixed[1], fixed[3], rest[0], fixed[4], fixed[5], fixed[6], rest[1], fixed[7], rest[2],
        fixed[8],
    ];
    deck.extend_from_slice(&rest[3..]);
    let mut st = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
    for act in [
        Action::CALL,
        Action::CHECK,
        Action::CHECK,
        Action::CHECK,
        Action::CHECK,
        Action::CHECK,
        Action::CHECK,
        Action::bet(9_900),
    ] {
        st = apply(&st, act).unwrap();
    }
    let v_nuts = seat_view(&st, 1);
    pol.new_hand();
    let p_nuts = pol.evaluate_class_probs(&v_nuts, &mut rng).unwrap();
    (out, round4(p_nuts[HumanAction::Fold as usize]))
}

// ---------------------------------------------------------------------------
// Multi-hand Session Adaptation & Adversarial Trap-Switcher Benchmarks
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
enum SessionHeroMode {
    LifelikeAdaptive,
    LifelikeStatic,
    HardStatic,
}

#[allow(clippy::too_many_arguments)]
fn run_shover_sessions(
    stack_bb: i64,
    sessions: usize,
    hands_per_session: usize,
    seed: u64,
    hu: &ServingBundle,
    prior: &HumanPriorModel,
    tau: f64,
    mode: SessionHeroMode,
) -> (CiStats, [f64; 3]) {
    let cfg = HandConfig::new(50, 100, 0).unwrap();
    let stack = stack_bb * cfg.big_blind;
    let stacks = [Some(stack), Some(stack)];
    let mut deal_bbs = Vec::with_capacity(sessions * hands_per_session);

    // Call rates facing BTN open-shoves in hands 1..=2, 3..=5, 6..=50.
    let mut bucket_calls = [0u64; 3];
    let mut bucket_opps = [0u64; 3];

    for sess in 0..sessions {
        let mut tracker0 = SessionTracker::for_table(2);
        let mut tracker1 = SessionTracker::for_table(2);
        let mut pcfg = PiklConfig::with_tau(tau);
        pcfg.use_session_reads = matches!(mode, SessionHeroMode::LifelikeAdaptive);
        let mut hero0 = LifelikePolicy::from_bundle(hu, None, prior, pcfg.clone()).unwrap();
        let mut hero1 = LifelikePolicy::from_bundle(hu, None, prior, pcfg).unwrap();
        let mut hard0 = BlueprintPolicy::new(hu).unwrap();
        let mut hard1 = BlueprintPolicy::new(hu).unwrap();
        let mut shover = Shover;

        for h in 0..hands_per_session {
            let deal_id = (sess * hands_per_session + h) as u64;
            let deck = deck_for(seed, deal_id);
            let mut pair_bb = 0.0;

            for rot in 0..2 {
                let hero_seat = rot;
                let button = 1 - rot; // Shover acts first on BTN so hero faces open-shove immediately!
                let mut st = start_hand(cfg, &stacks, button, &deck).unwrap();
                let mut rng0 = PythonRandom::new(seed_int("sess-s0", &[seed, deal_id, rot as u64]));
                let mut rng1 = PythonRandom::new(seed_int("sess-s1", &[seed, deal_id, rot as u64]));
                let tracker = if rot == 0 { &mut tracker0 } else { &mut tracker1 };
                let hero = if rot == 0 { &mut hero0 } else { &mut hero1 };
                let hard = if rot == 0 { &mut hard0 } else { &mut hard1 };
                hero.new_hand();
                hard.new_hand();

                while !st.is_over() {
                    let s = st.to_act.unwrap();
                    let v = seat_view(&st, s);
                    let action = if s == hero_seat {
                        let facing_pf_shove =
                            v.street == Street::Preflop && v.legal.is_some_and(|l| l.call > 0 && l.call >= (stack / 2));
                        let act = match mode {
                            SessionHeroMode::HardStatic => hard.act(&v, &mut rng0).unwrap(),
                            SessionHeroMode::LifelikeStatic => hero.act(&v, &mut rng0).unwrap(),
                            SessionHeroMode::LifelikeAdaptive => {
                                hero.sync_tracker(tracker, Some(&v));
                                hero.act(&v, &mut rng0).unwrap()
                            }
                        };
                        if facing_pf_shove {
                            let b = if h < 2 {
                                0
                            } else if h < 5 {
                                1
                            } else {
                                2
                            };
                            bucket_opps[b] += 1;
                            if act.kind == ActionKind::Call || matches!(act.kind, ActionKind::Raise | ActionKind::Bet) {
                                bucket_calls[b] += 1;
                            }
                        }
                        act
                    } else {
                        shover.act(&v, &mut rng1).unwrap()
                    };
                    st = apply(&st, action).unwrap();
                }

                tracker.observe_finished_hand(&st);
                let profit = (st.final_stacks()[hero_seat].unwrap() - stack) as f64 / cfg.big_blind as f64;
                pair_bb += profit;
            }
            deal_bbs.push(pair_bb / 2.0);
        }
    }

    let rates = [0, 1, 2]
        .map(|i| if bucket_opps[i] > 0 { round2(100.0 * bucket_calls[i] as f64 / bucket_opps[i] as f64) } else { 0.0 });
    (CiStats::from_deal_bb(&deal_bbs, 2), rates)
}

#[allow(clippy::too_many_arguments)]
fn run_trap_switcher_sessions(
    sessions: usize,
    shove_hands: usize,
    total_hands: usize,
    seed: u64,
    hu: &ServingBundle,
    prior: &HumanPriorModel,
    tau: f64,
    mode: SessionHeroMode,
) -> (CiStats, CiStats, CiStats) {
    let cfg = HandConfig::new(50, 100, 0).unwrap();
    let stack = 100 * cfg.big_blind;
    let stacks = [Some(stack), Some(stack)];
    let mut phase1_bbs = Vec::new();
    let mut phase2_bbs = Vec::new();
    let mut all_bbs = Vec::new();

    for sess in 0..sessions {
        let mut tracker0 = SessionTracker::for_table(2);
        let mut tracker1 = SessionTracker::for_table(2);
        let mut pcfg = PiklConfig::with_tau(tau);
        pcfg.use_session_reads = matches!(mode, SessionHeroMode::LifelikeAdaptive);
        let mut hero0 = LifelikePolicy::from_bundle(hu, None, prior, pcfg.clone()).unwrap();
        let mut hero1 = LifelikePolicy::from_bundle(hu, None, prior, pcfg).unwrap();
        let mut hard0 = BlueprintPolicy::new(hu).unwrap();
        let mut hard1 = BlueprintPolicy::new(hu).unwrap();
        let mut opp = TrapSwitcher::new(shove_hands);

        for h in 0..total_hands {
            opp.set_hand(h);
            let deal_id = (sess * total_hands + h) as u64;
            let deck = deck_for(seed, deal_id);
            let mut pair_bb = 0.0;

            for rot in 0..2 {
                let hero_seat = rot;
                let button = 1 - rot;
                let mut st = start_hand(cfg, &stacks, button, &deck).unwrap();
                let mut rng0 = PythonRandom::new(seed_int("trap-s0", &[seed, deal_id, rot as u64]));
                let mut rng1 = PythonRandom::new(seed_int("trap-s1", &[seed, deal_id, rot as u64]));
                let tracker = if rot == 0 { &mut tracker0 } else { &mut tracker1 };
                let hero = if rot == 0 { &mut hero0 } else { &mut hero1 };
                let hard = if rot == 0 { &mut hard0 } else { &mut hard1 };
                hero.new_hand();
                hard.new_hand();

                while !st.is_over() {
                    let s = st.to_act.unwrap();
                    let v = seat_view(&st, s);
                    let action = if s == hero_seat {
                        match mode {
                            SessionHeroMode::HardStatic => hard.act(&v, &mut rng0).unwrap(),
                            SessionHeroMode::LifelikeStatic => hero.act(&v, &mut rng0).unwrap(),
                            SessionHeroMode::LifelikeAdaptive => {
                                hero.sync_tracker(tracker, Some(&v));
                                hero.act(&v, &mut rng0).unwrap()
                            }
                        }
                    } else {
                        opp.act(&v, &mut rng1).unwrap()
                    };
                    st = apply(&st, action).unwrap();
                }

                tracker.observe_finished_hand(&st);
                let profit = (st.final_stacks()[hero_seat].unwrap() - stack) as f64 / cfg.big_blind as f64;
                pair_bb += profit;
            }
            let mean_bb = pair_bb / 2.0;
            if h < shove_hands {
                phase1_bbs.push(mean_bb);
            } else {
                phase2_bbs.push(mean_bb);
            }
            all_bbs.push(mean_bb);
        }
    }

    (CiStats::from_deal_bb(&phase1_bbs, 2), CiStats::from_deal_bb(&phase2_bbs, 2), CiStats::from_deal_bb(&all_bbs, 2))
}

fn measure_opener_and_nit_reads(
    hu: &ServingBundle,
    prior: &HumanPriorModel,
    tau: f64,
    seed: u64,
) -> (f64, f64, f64, f64) {
    let cfg = HandConfig::new(50, 100, 0).unwrap();
    let stack = 100 * cfg.big_blind;
    let stacks = [Some(stack), Some(stack)];

    let run_probe = |adaptive: bool, is_opener: bool| -> f64 {
        let mut pcfg = PiklConfig::with_tau(tau);
        pcfg.use_session_reads = adaptive;
        let mut hero = LifelikePolicy::from_bundle(hu, None, prior, pcfg).unwrap();
        let mut tracker = SessionTracker::for_table(2);
        let mut opener = RelentlessOpener;
        let mut nit = TightNit;
        let mut hits = 0u64;
        let mut opps = 0u64;

        for h in 0..300usize {
            let deck = deck_for(seed + 900, h as u64);
            let mut st = start_hand(cfg, &stacks, 0, &deck).unwrap(); // Seat 0 (opp) acts first on BTN!
            let mut rng_h = PythonRandom::new(seed_int("probe-h", &[seed, h as u64]));
            let mut rng_o = PythonRandom::new(seed_int("probe-o", &[seed, h as u64]));
            hero.new_hand();
            while !st.is_over() {
                let s = st.to_act.unwrap();
                let v = seat_view(&st, s);
                let action = if s == 1 {
                    if adaptive {
                        hero.sync_tracker(&tracker, Some(&v));
                    }
                    let facing_open = v.street == Street::Preflop
                        && v.actions
                            .iter()
                            .filter(|a| {
                                a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise)
                            })
                            .count()
                            == 1;
                    let act = hero.act(&v, &mut rng_h).unwrap();
                    if h >= 30 && facing_open {
                        if is_opener {
                            opps += 1;
                            if matches!(act.kind, ActionKind::Raise | ActionKind::Bet) {
                                hits += 1;
                            }
                        } else if let Some(hole) = v.hole_cards
                            && chen_score(hole) <= 9
                        {
                            opps += 1;
                            if act.kind == ActionKind::Fold {
                                hits += 1;
                            }
                        }
                    }
                    act
                } else if is_opener {
                    opener.act(&v, &mut rng_o).unwrap()
                } else {
                    nit.act(&v, &mut rng_o).unwrap()
                };
                st = apply(&st, action).unwrap();
            }
            tracker.observe_finished_hand(&st);
        }
        if opps > 0 { round2(100.0 * hits as f64 / opps as f64) } else { 0.0 }
    };

    let op_static = run_probe(false, true);
    let op_adapt = run_probe(true, true);
    let nit_static = run_probe(false, false);
    let nit_adapt = run_probe(true, false);
    (op_static, op_adapt, nit_static, nit_adapt)
}

/// The operating-point matrix: `Lifelike` at `op_tau` against each opponent, at each
/// format's deals (0 leaves a format out) and each stack depth. A cell's seed depends on
/// its seats and stack alone, so more deals extend the same match.
#[allow(clippy::too_many_arguments)]
fn run_operating_matrix(
    formats: &[(&str, usize, usize)],
    depths: &[i64],
    seed: u64,
    threads: usize,
    hu: &ServingBundle,
    six: &ServingBundle,
    nine: &NineModel,
    prior: &HumanPriorModel,
    op_tau: f64,
) -> Vec<MatrixCell> {
    let mut operating_matrix = Vec::new();
    let op_cfg = PiklConfig::with_tau(op_tau);
    let opps = [OppKind::Easy, OppKind::Medium, OppKind::Hard, OppKind::CallingStation, OppKind::Shover];
    for &(fmt_name, seats, deals) in formats {
        if deals == 0 {
            continue;
        }
        for &stack_bb in depths {
            for &opp in &opps {
                let res = run_duplicate_match(
                    seats,
                    stack_bb,
                    deals,
                    seed + 1000 + (seats as u64 * 100) + stack_bb as u64,
                    threads,
                    hu,
                    six,
                    Some(nine),
                    prior,
                    op_cfg.clone(),
                    opp,
                );
                eprintln!(
                    "  {:4} {:3}bb vs {:15}: {:+7.2} ({:+.2} to {:+.2}) [{} deals / {} hands]",
                    fmt_name,
                    stack_bb,
                    opp.name(),
                    res.bb_per_100,
                    res.ci_low,
                    res.ci_high,
                    res.deals,
                    res.hands
                );
                operating_matrix.push(MatrixCell {
                    format: fmt_name.into(),
                    seats,
                    stack_bb,
                    opponent: opp.name().into(),
                    result: res,
                });
            }
        }
    }
    operating_matrix
}

// ---------------------------------------------------------------------------
// Main CLI
// ---------------------------------------------------------------------------

fn main() {
    if let Err(e) = run() {
        eprintln!("error: {e}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut prior_path = PathBuf::from("artifacts/human-data/prior-v1/pi-human-v1.json");
    let mut phh_path = PathBuf::from("artifacts/human-data/phh-github/data");
    let mut hu_path = PathBuf::from("artifacts/models/hu-m1-s0-1024m/bundle");
    let mut six_path = PathBuf::from("artifacts/models/6max-s1-s0-3600m/bundle");
    let mut nine_path = PathBuf::from("artifacts/models/9max-o1-e50-s0/bundle");
    let mut out_path: Option<PathBuf> = None;
    let mut threads: usize = 3;
    let mut seed: u64 = 20261203;
    let mut pareto_deals: usize = 800;
    let mut matrix_deals_hu: usize = 1200;
    let mut matrix_deals_six: usize = 500;
    let mut matrix_deals_nine: usize = 300;
    let mut lbr_deals_hu: usize = 600;
    let mut lbr_deals_six: usize = 300;
    let mut op_tau: f64 = RECOMMENDED_TAU;
    let mut diagnose = false;
    let mut lbr_only = false;
    let mut matrix_only = false;
    let mut matrix_depths: Vec<i64> = vec![40, 100, 200];
    let mut versus_search = false;
    let mut value_net_path: Option<PathBuf> = None;
    let mut search_deals: usize = 10_000;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--prior" => {
                i += 1;
                prior_path = PathBuf::from(args.get(i).ok_or("missing --prior")?);
            }
            "--phh" => {
                i += 1;
                phh_path = PathBuf::from(args.get(i).ok_or("missing --phh")?);
            }
            "--hu" => {
                i += 1;
                hu_path = PathBuf::from(args.get(i).ok_or("missing --hu")?);
            }
            "--six" => {
                i += 1;
                six_path = PathBuf::from(args.get(i).ok_or("missing --six")?);
            }
            "--nine" => {
                i += 1;
                nine_path = PathBuf::from(args.get(i).ok_or("missing --nine")?);
            }
            "--out" => {
                i += 1;
                out_path = Some(PathBuf::from(args.get(i).ok_or("missing --out")?));
            }
            "--threads" => {
                i += 1;
                threads = args.get(i).ok_or("missing --threads")?.parse().map_err(|_| "bad --threads")?;
            }
            "--seed" => {
                i += 1;
                seed = args.get(i).ok_or("missing --seed")?.parse().map_err(|_| "bad --seed")?;
            }
            "--pareto-deals" => {
                i += 1;
                pareto_deals =
                    args.get(i).ok_or("missing --pareto-deals")?.parse().map_err(|_| "bad --pareto-deals")?;
            }
            "--lbr-deals-hu" => {
                i += 1;
                lbr_deals_hu =
                    args.get(i).ok_or("missing --lbr-deals-hu")?.parse().map_err(|_| "bad --lbr-deals-hu")?;
            }
            "--lbr-deals-six" => {
                i += 1;
                lbr_deals_six =
                    args.get(i).ok_or("missing --lbr-deals-six")?.parse().map_err(|_| "bad --lbr-deals-six")?;
            }
            "--matrix-hu" => {
                i += 1;
                matrix_deals_hu = args.get(i).ok_or("missing --matrix-hu")?.parse().map_err(|_| "bad --matrix-hu")?;
            }
            "--matrix-six" => {
                i += 1;
                matrix_deals_six =
                    args.get(i).ok_or("missing --matrix-six")?.parse().map_err(|_| "bad --matrix-six")?;
            }
            "--matrix-nine" => {
                i += 1;
                matrix_deals_nine =
                    args.get(i).ok_or("missing --matrix-nine")?.parse().map_err(|_| "bad --matrix-nine")?;
            }
            "--tau" => {
                i += 1;
                op_tau = args.get(i).ok_or("missing --tau")?.parse().map_err(|_| "bad --tau")?;
            }
            "--diagnose" => {
                diagnose = true;
            }
            "--lbr-only" => {
                lbr_only = true;
            }
            "--matrix-only" => {
                matrix_only = true;
            }
            "--versus-search" => {
                versus_search = true;
            }
            "--value-net" => {
                i += 1;
                value_net_path = Some(PathBuf::from(args.get(i).ok_or("missing --value-net")?));
            }
            "--search-deals" => {
                i += 1;
                search_deals =
                    args.get(i).ok_or("missing --search-deals")?.parse().map_err(|_| "bad --search-deals")?;
            }
            "--matrix-depths" => {
                i += 1;
                matrix_depths = args
                    .get(i)
                    .ok_or("missing --matrix-depths")?
                    .split(',')
                    .map(|d| d.trim().parse::<i64>().ok().filter(|bb| *bb > 0))
                    .collect::<Option<Vec<i64>>>()
                    .filter(|depths| !depths.is_empty())
                    .ok_or("bad --matrix-depths")?;
            }
            flag => return Err(format!("unknown flag: {flag}")),
        }
        i += 1;
    }

    let started = Instant::now();
    eprintln!("Loading human prior and bundles (threads={threads}, seed={seed})...");
    let prior = HumanPriorModel::load_json(&prior_path)?;
    let hu = ServingBundle::open(&hu_path, false).map_err(|e| e.to_string())?;
    let six = ServingBundle::open(&six_path, false).map_err(|e| e.to_string())?;
    let nine = NineModel::open(&nine_path, &six_path)?;

    if lbr_only {
        let t0 = Instant::now();
        let cfg = PiklConfig::with_tau(op_tau);
        let hu_lbr = if lbr_deals_hu > 0 {
            Some(run_pikl_lbr(2, 100, lbr_deals_hu, seed + 1, threads, &hu, &six, &prior, cfg.clone()))
        } else {
            None
        };
        let six_lbr = if lbr_deals_six > 0 {
            Some(run_pikl_lbr(6, 100, lbr_deals_six, seed + 2, threads, &hu, &six, &prior, cfg))
        } else {
            None
        };
        #[derive(Serialize)]
        struct LbrOnlyReport {
            tau: f64,
            seed: u64,
            hu_bundle: String,
            six_bundle: String,
            hu_lbr: Option<CiStats>,
            six_lbr: Option<CiStats>,
            seconds: f64,
        }
        let rep = LbrOnlyReport {
            tau: op_tau,
            seed,
            hu_bundle: hu_path.display().to_string(),
            six_bundle: six_path.display().to_string(),
            hu_lbr,
            six_lbr,
            seconds: round2(t0.elapsed().as_secs_f64()),
        };
        let json = serde_json::to_string_pretty(&rep).map_err(|e| format!("serialize: {e}"))?;
        if let Some(out) = out_path {
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("create_dir_all: {e}"))?;
            }
            fs::write(&out, &json).map_err(|e| format!("write {}: {e}", out.display()))?;
        }
        println!("{json}");
        return Ok(());
    }

    if versus_search {
        let net =
            value_net_path.as_deref().ok_or("--versus-search needs --value-net, the bundle's PBS value network")?;
        // The bot the promotion gate measured as RiverMind Hard heads-up (`blueprint evaluate
        // --level turn-search --value-net`), with no time limit.
        let spec = candidate_for_with_value_net(&hu_path, Some("turn-search"), Some(net))?;
        let mut models = Models::default();
        models.load(&spec)?;
        eprintln!("Lifelike (tau={op_tau:.2}, no session reads) vs {} at 100 bb: {search_deals} deals...", spec.text());
        let t0 = Instant::now();
        let seats = 2usize;
        let stack_bb = 100i64;
        let result = run_duplicate_match_against(
            seats,
            stack_bb,
            search_deals,
            // The matrix's heads-up 100 bb seed: the same decks as its cell against the bare blueprint.
            seed + 1000 + (seats as u64 * 100) + stack_bb as u64,
            threads,
            &hu,
            &six,
            Some(&nine),
            &prior,
            PiklConfig::with_tau(op_tau),
            || models.bot(&spec).expect("the searching bot opens"),
        );
        eprintln!(
            "  hu   100bb vs turn-search    : {:+7.2} ({:+.2} to {:+.2}) [{} deals / {} hands]",
            result.bb_per_100, result.ci_low, result.ci_high, result.deals, result.hands
        );
        #[derive(Serialize)]
        struct VersusSearchReport {
            tau: f64,
            seed: u64,
            hu_bundle: String,
            value_net: String,
            opponent: String,
            stack_bb: i64,
            lifelike_vs_search: CiStats,
            seconds: f64,
        }
        let rep = VersusSearchReport {
            tau: op_tau,
            seed,
            hu_bundle: hu_path.display().to_string(),
            value_net: net.display().to_string(),
            opponent: spec.text(),
            stack_bb,
            lifelike_vs_search: result,
            seconds: round2(t0.elapsed().as_secs_f64()),
        };
        let json = serde_json::to_string_pretty(&rep).map_err(|e| format!("serialize: {e}"))?;
        if let Some(out) = out_path {
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("create_dir_all: {e}"))?;
            }
            fs::write(&out, &json).map_err(|e| format!("write {}: {e}", out.display()))?;
        }
        println!("{json}");
        return Ok(());
    }

    if matrix_only {
        let t0 = Instant::now();
        let operating_matrix = run_operating_matrix(
            &[("hu", 2, matrix_deals_hu), ("6max", 6, matrix_deals_six), ("9max", 9, matrix_deals_nine)],
            &matrix_depths,
            seed,
            threads,
            &hu,
            &six,
            &nine,
            &prior,
            op_tau,
        );
        #[derive(Serialize)]
        struct MatrixOnlyReport {
            tau: f64,
            seed: u64,
            hu_bundle: String,
            six_bundle: String,
            nine_bundle: String,
            operating_matrix: Vec<MatrixCell>,
            seconds: f64,
        }
        let rep = MatrixOnlyReport {
            tau: op_tau,
            seed,
            hu_bundle: hu_path.display().to_string(),
            six_bundle: six_path.display().to_string(),
            nine_bundle: nine_path.display().to_string(),
            operating_matrix,
            seconds: round2(t0.elapsed().as_secs_f64()),
        };
        let json = serde_json::to_string_pretty(&rep).map_err(|e| format!("serialize: {e}"))?;
        if let Some(out) = out_path {
            if let Some(parent) = out.parent() {
                fs::create_dir_all(parent).map_err(|e| format!("create_dir_all: {e}"))?;
            }
            fs::write(&out, &json).map_err(|e| format!("write {}: {e}", out.display()))?;
        }
        println!("{json}");
        return Ok(());
    }

    eprintln!("Loading held-out PHH decisions from {}...", phh_path.display());
    let (phh_decisions, phh_players) = load_held_out_phh(&phh_path)?;
    eprintln!(
        "  loaded {} held-out decisions across {} unseen pros: {:?}",
        phh_decisions.len(),
        phh_players.len(),
        phh_players
    );

    if diagnose {
        let (op_st, op_ad, nit_st, nit_ad) = measure_opener_and_nit_reads(&hu, &prior, op_tau, seed + 4020);
        eprintln!(
            "Sampled probe: opener 3B% {:.2}% -> {:.2}% | nit fold% {:.2}% -> {:.2}%",
            op_st, op_ad, nit_st, nit_ad
        );
        // Exact analytical 3-bet probability on RelentlessOpener hands (h >= 30) using identical views.
        let cfg = HandConfig::new(50, 100, 0).unwrap();
        let stack = 100 * cfg.big_blind;
        let stacks = [Some(stack), Some(stack)];
        let mut tracker = SessionTracker::for_table(2);
        let mut opener = RelentlessOpener;
        let mut rng_o = PythonRandom::new(seed + 4020 + 20);
        let mut rng_s = PythonRandom::new(seed + 4020 + 10);
        let mut pcfg_st = PiklConfig::with_tau(op_tau);
        pcfg_st.use_session_reads = false;
        let mut pcfg_ad = PiklConfig::with_tau(op_tau);
        pcfg_ad.use_session_reads = true;
        let mut hero_st = LifelikePolicy::from_bundle(&hu, None, &prior, pcfg_st).unwrap();
        let mut hero_ad = LifelikePolicy::from_bundle(&hu, None, &prior, pcfg_ad).unwrap();
        let mut opps = 0u64;
        let mut agg_flagged = 0u64;
        let mut chen7_opps = 0u64;
        let mut sum_st = 0.0;
        let mut sum_ad = 0.0;
        let mut sum_bp = 0.0;
        let mut sum_st_c7 = 0.0;
        let mut sum_ad_c7 = 0.0;
        let mut last_read = None;
        for h in 0..300usize {
            let deck = deck_for(seed + 4020 + 900, h as u64);
            let mut st = start_hand(cfg, &stacks, 0, &deck).unwrap();
            hero_st.new_hand();
            hero_ad.new_hand();
            while !st.is_over() {
                let s = st.to_act.unwrap();
                let v = seat_view(&st, s);
                let action = if s == 1 {
                    let facing_open = v.street == Street::Preflop
                        && v.actions
                            .iter()
                            .filter(|a| {
                                a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise)
                            })
                            .count()
                            == 1;
                    if h >= 30 && facing_open {
                        let snap = tracker.snapshot(Some(&v));
                        let r0 = snap.read_for(0).unwrap().clone();
                        let is_agg = r0.is_aggressive_opener(rivermind_core::pikl::FormatPriors::for_seats(2));
                        if is_agg {
                            agg_flagged += 1;
                        }
                        last_read = Some(r0);
                        hero_ad.set_session(Some(snap));
                        let mut r1 = rng_s.clone();
                        let mut r2 = rng_s.clone();
                        let d_st = hero_st.decide(&v, &mut r1).unwrap();
                        let d_ad = hero_ad.decide(&v, &mut r2).unwrap();
                        let p3_st: f64 = d_st.class_probs[2..=6].iter().sum();
                        let p3_ad: f64 = d_ad.class_probs[2..=6].iter().sum();
                        let p3_bp: f64 = d_st.blueprint_probs[2..=6].iter().sum();
                        opps += 1;
                        sum_st += p3_st;
                        sum_ad += p3_ad;
                        sum_bp += p3_bp;
                        if let Some(hole) = v.hole_cards
                            && chen_score(hole) >= 7
                        {
                            chen7_opps += 1;
                            sum_st_c7 += p3_st;
                            sum_ad_c7 += p3_ad;
                        }
                    }
                    hero_st.act(&v, &mut rng_s).unwrap()
                } else {
                    opener.act(&v, &mut rng_o).unwrap()
                };
                st = apply(&st, action).unwrap();
            }
            tracker.observe_finished_hand(&st);
        }
        eprintln!(
            "Analytical opener (opps={opps}, agg_flagged={agg_flagged}, chen>=7={chen7_opps}): bp={:.2}% st={:.2}% -> ad={:.2}% (chen>=7: st={:.2}% -> ad={:.2}%)",
            100.0 * sum_bp / opps.max(1) as f64,
            100.0 * sum_st / opps.max(1) as f64,
            100.0 * sum_ad / opps.max(1) as f64,
            100.0 * sum_st_c7 / chen7_opps.max(1) as f64,
            100.0 * sum_ad_c7 / chen7_opps.max(1) as f64,
        );
        if let Some(r) = last_read {
            eprintln!(
                "  last seat0 read: hands={} vpip={:.3} pfr={:.3} (conf={:.3})",
                r.hands_observed, r.vpip, r.pfr, r.pfr_confidence
            );
        }

        // Held-out PHH 7-class true vs predicted distribution at tau=0 and tau=op_tau.
        for tau in [0.0, op_tau] {
            let mut pol_hu = make_lifelike(2, &hu, &six, None, &prior, PiklConfig::with_tau(tau));
            let mut pol_6 = make_lifelike(6, &hu, &six, None, &prior, PiklConfig::with_tau(tau));
            let mut pol_9 = make_lifelike(9, &hu, &six, Some(&nine), &prior, PiklConfig::with_tau(tau));
            let mut rng = PythonRandom::new(77_000);
            let mut pred_hist = [0.0f64; NUM_ACTIONS];
            let mut true_hist = [0.0f64; NUM_ACTIONS];
            let mut rows = Vec::with_capacity(phh_decisions.len());
            for d in &phh_decisions {
                let k = d.view.seat_order.len();
                let probs = if k <= 2 {
                    pol_hu.new_hand();
                    pol_hu.evaluate_class_probs(&d.view, &mut rng).unwrap()
                } else if k <= 6 {
                    pol_6.new_hand();
                    pol_6.evaluate_class_probs(&d.view, &mut rng).unwrap()
                } else {
                    pol_9.new_hand();
                    pol_9.evaluate_class_probs(&d.view, &mut rng).unwrap()
                };
                let truth = classify_action(&d.view, d.action) as usize;
                true_hist[truth] += 1.0;
                for c in 0..NUM_ACTIONS {
                    pred_hist[c] += probs[c];
                }
                rows.push((probs, truth, d.view.street == Street::Preflop));
            }
            let m = score_predictions("diag", &rows);
            let n = phh_decisions.len() as f64;
            eprintln!(
                "PHH tau={:.2}: NLL={:.4} Top1={:.2}% ActJSD={:.5} SizJSD={:.5}",
                tau, m.mean_nll, m.top1_accuracy_pct, m.action_js_divergence, m.sizing_js_divergence
            );
            let names = ["Fold", "ChkCl", "BtSm", "BtMd", "BtLg", "BtOv", "AllIn"];
            let t_sum_s: f64 = true_hist[2..=6].iter().sum();
            let p_sum_s: f64 = pred_hist[2..=6].iter().sum();
            for c in 0..NUM_ACTIONS {
                let extra = if c >= 2 {
                    format!(
                        " | sizing true={:5.2}% pred={:5.2}%",
                        100.0 * true_hist[c] / t_sum_s,
                        100.0 * pred_hist[c] / p_sum_s
                    )
                } else {
                    String::new()
                };
                eprintln!(
                    "  {:5}: true={:5.2}% pred={:5.2}%{}",
                    names[c],
                    100.0 * true_hist[c] / n,
                    100.0 * pred_hist[c] / n,
                    extra
                );
            }
        }
        return Ok(());
    }

    // 1. Pareto sweep across `tau`.
    eprintln!("\n=== [1/5] Sweeping tau Pareto frontier ({} values) ===", TAUS.len());
    let mut pareto = Vec::new();
    for &tau in &TAUS {
        let t0 = Instant::now();
        let tau_label = if tau.is_finite() { format!("{tau:.2}") } else { "inf".into() };
        let phh_m = eval_phh_human_likeness(&phh_decisions, &hu, &six, Some(&nine), &prior, tau, threads);
        let cfg = PiklConfig::with_tau(tau);
        let hu_lbr = run_pikl_lbr(2, 100, lbr_deals_hu, seed + 1, threads, &hu, &six, &prior, cfg.clone());
        let six_lbr = run_pikl_lbr(6, 100, lbr_deals_six, seed + 2, threads, &hu, &six, &prior, cfg.clone());
        let hu_vs_easy = run_duplicate_match(
            2,
            100,
            pareto_deals,
            seed + 10,
            threads,
            &hu,
            &six,
            None,
            &prior,
            cfg.clone(),
            OppKind::Easy,
        );
        let hu_vs_medium = run_duplicate_match(
            2,
            100,
            pareto_deals,
            seed + 11,
            threads,
            &hu,
            &six,
            None,
            &prior,
            cfg.clone(),
            OppKind::Medium,
        );
        let hu_vs_hard = run_duplicate_match(
            2,
            100,
            pareto_deals,
            seed + 12,
            threads,
            &hu,
            &six,
            None,
            &prior,
            cfg.clone(),
            OppKind::Hard,
        );
        let hu_vs_calling = run_duplicate_match(
            2,
            100,
            pareto_deals,
            seed + 13,
            threads,
            &hu,
            &six,
            None,
            &prior,
            cfg.clone(),
            OppKind::CallingStation,
        );
        let hu_vs_shover = run_duplicate_match(
            2,
            100,
            pareto_deals,
            seed + 14,
            threads,
            &hu,
            &six,
            None,
            &prior,
            cfg.clone(),
            OppKind::Shover,
        );
        let six_vs_easy = run_duplicate_match(
            6,
            100,
            pareto_deals / 2,
            seed + 15,
            threads,
            &hu,
            &six,
            None,
            &prior,
            cfg.clone(),
            OppKind::Easy,
        );
        let six_vs_hard = run_duplicate_match(
            6,
            100,
            pareto_deals / 2,
            seed + 16,
            threads,
            &hu,
            &six,
            None,
            &prior,
            cfg.clone(),
            OppKind::Hard,
        );
        let six_vs_shover = run_duplicate_match(
            6,
            100,
            pareto_deals / 2,
            seed + 17,
            threads,
            &hu,
            &six,
            None,
            &prior,
            cfg.clone(),
            OppKind::Shover,
        );

        eprintln!(
            "  tau={:>4}: NLL={:.4} Acc={:.2}% ActJSD={:.5} SizJSD={:.5} | HU-LBR={:+.1} 6M-LBR={:+.1} | vsEasy={:+.1} vsMed={:+.1} vsHard={:+.1} vsShov={:+.1} ({:.1}s)",
            tau_label,
            phh_m.mean_nll,
            phh_m.top1_accuracy_pct,
            phh_m.action_js_divergence,
            phh_m.sizing_js_divergence,
            hu_lbr.bb_per_100,
            six_lbr.bb_per_100,
            hu_vs_easy.bb_per_100,
            hu_vs_medium.bb_per_100,
            hu_vs_hard.bb_per_100,
            hu_vs_shover.bb_per_100,
            t0.elapsed().as_secs_f64()
        );

        pareto.push(ParetoRow {
            tau_label,
            tau: tau.is_finite().then_some(tau),
            phh_nll: round4(phh_m.mean_nll),
            phh_perplexity: round4(phh_m.perplexity),
            phh_top1_pct: round2(phh_m.top1_accuracy_pct),
            phh_coarse3_pct: round2(phh_m.coarse_3class_top1_pct),
            phh_preflop_nll: round4(phh_m.preflop_nll),
            phh_action_jsd: (phh_m.action_js_divergence * 100_000.0).round() / 100_000.0,
            phh_sizing_jsd: (phh_m.sizing_js_divergence * 100_000.0).round() / 100_000.0,
            hu_lbr,
            six_lbr,
            hu_vs_easy,
            hu_vs_medium,
            hu_vs_hard,
            hu_vs_calling,
            hu_vs_shover,
            six_vs_easy,
            six_vs_hard,
            six_vs_shover,
        });
    }

    // 2. Full duplicate match matrix at chosen operating point `op_tau` (2/6/9 seats x 40/100/200 bb).
    eprintln!("\n=== [2/5] Operating-point matrix (tau={op_tau:.2}) across 2/6/9 seats x 40/100/200 bb ===");
    let operating_matrix = run_operating_matrix(
        &[("hu", 2, matrix_deals_hu), ("6max", 6, matrix_deals_six), ("9max", 9, matrix_deals_nine)],
        &[40, 100, 200],
        seed,
        threads,
        &hu,
        &six,
        &nine,
        &prior,
        op_tau,
    );

    // 3. Cardroom 6-max mixed-persona table + per-archetype differentiation & strength.
    eprintln!("\n=== [3/5] Per-archetype differentiation & strength (tau={op_tau:.2}) ===");
    let cardroom_6max = simulate_table_audit(6, 100, 2500, seed + 2000, &hu, &six, None, &prior, op_tau, true);
    let mut archetypes = Vec::new();
    for arch in Archetype::ALL {
        let idx = arch as usize;
        let prof = cardroom_6max.per_seat_acc[idx].finalize();
        let acfg = PiklConfig::with_persona(op_tau, arch);
        let vs_easy = run_duplicate_match(
            2,
            100,
            600,
            seed + 2100 + idx as u64,
            threads,
            &hu,
            &six,
            None,
            &prior,
            acfg.clone(),
            OppKind::Easy,
        );
        let vs_call = run_duplicate_match(
            2,
            100,
            600,
            seed + 2200 + idx as u64,
            threads,
            &hu,
            &six,
            None,
            &prior,
            acfg.clone(),
            OppKind::CallingStation,
        );
        let vs_shov = run_duplicate_match(
            2,
            100,
            600,
            seed + 2300 + idx as u64,
            threads,
            &hu,
            &six,
            None,
            &prior,
            acfg.clone(),
            OppKind::Shover,
        );
        let lbr = run_pikl_lbr(2, 100, 400, seed + 2400 + idx as u64, threads, &hu, &six, &prior, acfg);
        eprintln!(
            "  [{idx}] {:18}: VPIP={:4.1}% PFR={:4.1}% Limp={:4.1}% 3B={:4.1}% CB={:4.1}% WTSD={:4.1}% AF={:.2} | vsEasy={:+.1} vsShov={:+.1} LBR={:+.1}",
            arch.label(),
            prof.vpip_pct,
            prof.pfr_pct,
            prof.limp_pct,
            prof.three_bet_pct,
            prof.cbet_pct,
            prof.wtsd_pct,
            prof.aggression_factor,
            vs_easy.bb_per_100,
            vs_shov.bb_per_100,
            lbr.bb_per_100
        );
        archetypes.push(ArchetypeEvalRow {
            index: idx,
            id: arch.name().into(),
            label: arch.label().into(),
            hands: prof.seat_hands,
            vpip_pct: round2(prof.vpip_pct),
            pfr_pct: round2(prof.pfr_pct),
            limp_pct: round2(prof.limp_pct),
            three_bet_pct: round2(prof.three_bet_pct),
            cbet_pct: round2(prof.cbet_pct),
            wtsd_pct: round2(prof.wtsd_pct),
            af: round2(prof.aggression_factor),
            open_shove_pct: round2(prof.open_shove_pct),
            hu_vs_easy: vs_easy,
            hu_vs_calling: vs_call,
            hu_vs_shover: vs_shov,
            hu_lbr: lbr,
        });
    }

    // 4. `bet-audit` raising, shoving, limper sizing & nuts sanity across 2, 6, 9 seats.
    eprintln!("\n=== [4/5] Bet-audit sanity across 2/6/9 seats & 100/200 bb ===");
    let a_hu100 = simulate_table_audit(2, 100, 1500, seed + 3001, &hu, &six, None, &prior, op_tau, true);
    let a_hu200 = simulate_table_audit(2, 200, 1500, seed + 3002, &hu, &six, None, &prior, op_tau, true);
    let a_6m200 = simulate_table_audit(6, 200, 1500, seed + 3003, &hu, &six, None, &prior, op_tau, true);
    let a_9m100 = simulate_table_audit(9, 100, 1000, seed + 3004, &hu, &six, Some(&nine), &prior, op_tau, true);
    let a_9m200 = simulate_table_audit(9, 200, 1000, seed + 3005, &hu, &six, Some(&nine), &prior, op_tau, true);
    let (shove_call_probs_100bb, aces_full_river_fold_prob) = measure_static_shove_calls(&hu, &prior, op_tau);

    let pct = |n: u64, d: u64| if d > 0 { round2(100.0 * n as f64 / d as f64) } else { 0.0 };
    let cardroom_macro = cardroom_6max.macro_acc.finalize();
    // PHH 6-max reference macro rates (VPIP, PFR, Limp, 3B, CB, WTSD) from `phh-human-prior.md`:
    let phh_6m_vec = [0.273, 0.160, 0.053, 0.061, 0.655, 0.295];
    let sim_6m_vec = [
        cardroom_macro.vpip_pct / 100.0,
        cardroom_macro.pfr_pct / 100.0,
        cardroom_macro.limp_pct / 100.0,
        cardroom_macro.three_bet_pct / 100.0,
        cardroom_macro.cbet_pct / 100.0,
        cardroom_macro.wtsd_pct / 100.0,
    ];
    let macro_stat_jsd_vs_phh_6max = (js_divergence(&sim_6m_vec, &phh_6m_vec) * 100_000.0).round() / 100_000.0;

    let bet_audit = BetAuditReport {
        open_shove_pct_hu_100bb: pct(a_hu100.open_shoves, a_hu100.unopened_opps),
        open_shove_pct_hu_200bb: pct(a_hu200.open_shoves, a_hu200.unopened_opps),
        open_shove_pct_6max_100bb: pct(cardroom_6max.open_shoves, cardroom_6max.unopened_opps),
        open_shove_pct_6max_200bb: pct(a_6m200.open_shoves, a_6m200.unopened_opps),
        open_shove_pct_9max_100bb: pct(a_9m100.open_shoves, a_9m100.unopened_opps),
        open_shove_pct_9max_200bb: pct(a_9m200.open_shoves, a_9m200.unopened_opps),
        shove_call_probs_100bb,
        postflop_non_allin_reraise_pct_hu: pct(a_hu100.postflop_non_allin_reraises, a_hu100.postflop_facing_bet_opps),
        postflop_non_allin_reraise_pct_6max: pct(
            cardroom_6max.postflop_non_allin_reraises,
            cardroom_6max.postflop_facing_bet_opps,
        ),
        postflop_non_allin_reraise_pct_9max: pct(a_9m100.postflop_non_allin_reraises, a_9m100.postflop_facing_bet_opps),
        mean_open_bb_0_limpers: round2(cardroom_macro.mean_open_bb_0_limpers),
        mean_open_bb_1_limper: round2(cardroom_macro.mean_open_bb_1_limper),
        mean_open_bb_2plus_limpers: round2(cardroom_macro.mean_open_bb_2plus_limpers),
        non_allin_3bet_share_pct: pct(cardroom_6max.pf_3bet_non_allin, cardroom_6max.pf_3bet_total),
        mean_3bet_mult_ip: round2(cardroom_macro.mean_3bet_mult_ip),
        mean_3bet_mult_oop: round2(cardroom_macro.mean_3bet_mult_oop),
        aces_full_river_fold_prob,
        cardroom_6max_macro: cardroom_macro,
        macro_stat_jsd_vs_phh_6max,
    };
    eprintln!(
        "  Open-shove%: HU 100/200={:.2}/{:.2}%, 6M 100/200={:.2}/{:.2}%, 9M 100/200={:.2}/{:.2}%",
        bet_audit.open_shove_pct_hu_100bb,
        bet_audit.open_shove_pct_hu_200bb,
        bet_audit.open_shove_pct_6max_100bb,
        bet_audit.open_shove_pct_6max_200bb,
        bet_audit.open_shove_pct_9max_100bb,
        bet_audit.open_shove_pct_9max_200bb
    );
    eprintln!(
        "  Opens (0/1/2+ limpers): {:.2} / {:.2} / {:.2} BB | 3B IP/OOP: {:.2}x / {:.2}x (non-all-in {:.1}%) | Postflop RR: HU {:.1}% 6M {:.1}% 9M {:.1}% | Aces-full river fold: {:.4}",
        bet_audit.mean_open_bb_0_limpers,
        bet_audit.mean_open_bb_1_limper,
        bet_audit.mean_open_bb_2plus_limpers,
        bet_audit.mean_3bet_mult_ip,
        bet_audit.mean_3bet_mult_oop,
        bet_audit.non_allin_3bet_share_pct,
        bet_audit.postflop_non_allin_reraise_pct_hu,
        bet_audit.postflop_non_allin_reraise_pct_6max,
        bet_audit.postflop_non_allin_reraise_pct_9max,
        bet_audit.aces_full_river_fold_prob
    );

    // 5. Session-read adaptation & Trap-Switcher safety benchmark.
    eprintln!("\n=== [5/5] Session-read adaptation & Trap-Switcher safety ===");
    let (shov40_ad, _) =
        run_shover_sessions(40, 30, 50, seed + 4001, &hu, &prior, op_tau, SessionHeroMode::LifelikeAdaptive);
    let (shov40_st, _) =
        run_shover_sessions(40, 30, 50, seed + 4001, &hu, &prior, op_tau, SessionHeroMode::LifelikeStatic);
    let (shov40_hd, _) = run_shover_sessions(40, 30, 50, seed + 4001, &hu, &prior, op_tau, SessionHeroMode::HardStatic);

    let (shov100_ad, rates100) =
        run_shover_sessions(100, 30, 50, seed + 4002, &hu, &prior, op_tau, SessionHeroMode::LifelikeAdaptive);
    let (shov100_st, _) =
        run_shover_sessions(100, 30, 50, seed + 4002, &hu, &prior, op_tau, SessionHeroMode::LifelikeStatic);
    let (shov100_hd, _) =
        run_shover_sessions(100, 30, 50, seed + 4002, &hu, &prior, op_tau, SessionHeroMode::HardStatic);

    let (shov200_ad, _) =
        run_shover_sessions(200, 30, 50, seed + 4003, &hu, &prior, op_tau, SessionHeroMode::LifelikeAdaptive);
    let (shov200_st, _) =
        run_shover_sessions(200, 30, 50, seed + 4003, &hu, &prior, op_tau, SessionHeroMode::LifelikeStatic);
    let (shov200_hd, _) =
        run_shover_sessions(200, 30, 50, seed + 4003, &hu, &prior, op_tau, SessionHeroMode::HardStatic);

    let (ts_p1_ad, ts_p2_ad, ts_all_ad) =
        run_trap_switcher_sessions(30, 15, 50, seed + 4010, &hu, &prior, op_tau, SessionHeroMode::LifelikeAdaptive);
    let (ts_p1_st, ts_p2_st, ts_all_st) =
        run_trap_switcher_sessions(30, 15, 50, seed + 4010, &hu, &prior, op_tau, SessionHeroMode::LifelikeStatic);
    let (_, _, ts_all_hd) =
        run_trap_switcher_sessions(30, 15, 50, seed + 4010, &hu, &prior, op_tau, SessionHeroMode::HardStatic);

    let (op3b_st, op3b_ad, nitf_st, nitf_ad) = measure_opener_and_nit_reads(&hu, &prior, op_tau, seed + 4020);

    eprintln!(
        "  Repeated Shover 100bb: Adaptive {:+.1} | Static {:+.1} | Hard {:+.1} | Call% h1-2={:.1}% -> h3-5={:.1}% -> h6-50={:.1}%",
        shov100_ad.bb_per_100, shov100_st.bb_per_100, shov100_hd.bb_per_100, rates100[0], rates100[1], rates100[2]
    );
    eprintln!(
        "  Trap-Switcher (15 shove / 35 QQ+AK): P1 Ad={:+.1} St={:+.1} | P2 Ad={:+.1} St={:+.1} | Overall Ad={:+.1} St={:+.1} Hard={:+.1}",
        ts_p1_ad.bb_per_100,
        ts_p1_st.bb_per_100,
        ts_p2_ad.bb_per_100,
        ts_p2_st.bb_per_100,
        ts_all_ad.bb_per_100,
        ts_all_st.bb_per_100,
        ts_all_hd.bb_per_100
    );
    eprintln!(
        "  Relentless Opener 3B%: {:.1}% -> {:.1}% | Tight Nit marginal fold%: {:.1}% -> {:.1}%",
        op3b_st, op3b_ad, nitf_st, nitf_ad
    );

    let session_reads = SessionBenchReport {
        shover_40bb_adaptive: shov40_ad,
        shover_40bb_static: shov40_st,
        shover_40bb_hard: shov40_hd,
        shover_100bb_adaptive: shov100_ad,
        shover_100bb_static: shov100_st,
        shover_100bb_hard: shov100_hd,
        shover_200bb_adaptive: shov200_ad,
        shover_200bb_static: shov200_st,
        shover_200bb_hard: shov200_hd,
        shover_100bb_call_rate_h1_2_pct: rates100[0],
        shover_100bb_call_rate_h3_5_pct: rates100[1],
        shover_100bb_call_rate_h6_50_pct: rates100[2],
        trap_switcher_phase1_adaptive: ts_p1_ad,
        trap_switcher_phase1_static: ts_p1_st,
        trap_switcher_phase2_adaptive: ts_p2_ad,
        trap_switcher_phase2_static: ts_p2_st,
        trap_switcher_overall_adaptive: ts_all_ad,
        trap_switcher_overall_static: ts_all_st,
        trap_switcher_overall_hard: ts_all_hd,
        opener_3bet_rate_static_pct: op3b_st,
        opener_3bet_rate_adaptive_pct: op3b_ad,
        nit_marginal_fold_static_pct: nitf_st,
        nit_marginal_fold_adaptive_pct: nitf_ad,
    };

    let report = FullEvalReport {
        recommended_tau: op_tau,
        threads,
        seed,
        phh_held_out_decisions: phh_decisions.len(),
        phh_held_out_players: phh_players,
        pareto,
        operating_matrix,
        archetypes,
        bet_audit,
        session_reads,
    };

    if let Some(out) = out_path {
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create_dir_all: {e}"))?;
        }
        let json = serde_json::to_string_pretty(&report).map_err(|e| format!("serialize: {e}"))?;
        fs::write(&out, json).map_err(|e| format!("write {}: {e}", out.display()))?;
        eprintln!("\nWrote JSON summary to {}", out.display());
    }
    eprintln!("Completed full pikl-eval suite in {:.1}s.", started.elapsed().as_secs_f64());
    Ok(())
}
