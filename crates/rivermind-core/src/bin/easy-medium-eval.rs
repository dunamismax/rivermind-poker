//! Reproducible evaluation & betting audit for rebuilt RiverMind Easy and
//! RiverMind Medium (`P10.2`, D-35):
//!
//! - Verifies the strict skill ladder (`Hard > Medium > Easy`) across 2, 6, and
//!   9 seats (with 95% CIs strictly > 0).
//! - Verifies both Easy and Medium beat `shover` at 40, 100, and 200 bb across
//!   2, 6, and 9 seats (95% CI > 0) and beat `calling_station` and `heuristic_v1`.
//! - Audits preflop open sizes by limpers (`0 / 1 / 2+`), IP vs OOP 3-bet
//!   multiples, non-all-in 4-bets, deep open-shove rate, postflop non-all-in
//!   re-raises, shove-call ranges (`KK` vs `96s`/`32o`), river nuts fold rate,
//!   and macro stats (VPIP/PFR/Limp/3B/C-Bet/AF).
//!
//! Usage:
//!   crates/target/release/easy-medium-eval \
//!     --hu artifacts/models/hu-m1-s0-1024m/bundle \
//!     --six artifacts/models/6max-s1-s0-3600m/bundle \
//!     --nine artifacts/models/9max-o1-e50-s0/bundle \
//!     [--hu2 artifacts/models/hu-m2-s0-1500m/bundle] \
//!     --deals-hu 2000 --deals-six 1000 --deals-nine 1000 \
//!     --threads 3 --seed 20261204 [--bp-weight 0.45] [--out path.json]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use rivermind_core::abstraction::abstraction_named;
use rivermind_core::bundle::ServingBundle;
use rivermind_core::cards::cards;
use rivermind_core::duplicate::{BLOCK, deck_for, seed_int};
use rivermind_core::levels::{CoherentMedium, MEDIUM_BP_WEIGHT};
use rivermind_core::multiway::{EarlyTable, MultiwayPolicy, load_nine, load_table};
use rivermind_core::policy::BlueprintPolicy;
use rivermind_core::pyrandom::PythonRandom;
use rivermind_core::simple::{
    Bot, CallingStation, Heuristic, HeuristicV1, Shover, count_preflop_limpers, is_in_position,
};
use rivermind_core::state::{Action, ActionKind, HandConfig, Street, apply, start_hand};
use rivermind_core::view::seat_view;
use serde_json::{Value, json};

#[derive(Clone, Copy)]
enum PlayerKind {
    Easy,
    EasyV1,
    Medium,
    Hard,
    CallingStation,
    Shover,
}

impl PlayerKind {
    fn label(self) -> &'static str {
        match self {
            Self::Easy => "easy",
            Self::EasyV1 => "heuristic_v1",
            Self::Medium => "medium",
            Self::Hard => "hard",
            Self::CallingStation => "calling_station",
            Self::Shover => "shover",
        }
    }
}

struct FormatModel {
    bundle: ServingBundle,
    early: Option<EarlyTable>,
    seats: usize,
}

impl FormatModel {
    fn open(bundle_path: &Path, early_path: Option<&Path>) -> Result<Self, String> {
        let bundle = ServingBundle::open(bundle_path, false).map_err(|e| e.to_string())?;
        let (early, seats) = match early_path {
            Some(ep) => (Some(load_table(ep)?), 9),
            None => {
                let abs_name = bundle.manifest["abstraction"].as_str().unwrap_or("hu-m1");
                let seats =
                    abstraction_named(abs_name).ok_or_else(|| format!("unknown abstraction {abs_name:?}"))?.seats;
                (None, seats)
            }
        };
        Ok(Self { bundle, early, seats })
    }

    /// The nine-seat model: a native nine-seat bundle (`9max-s2`), or a legacy
    /// early table over `six` when that is its bundle, else over the six-seat
    /// bundle its manifest names (so a v2 `--six` runs beside `9max-o1`).
    fn open_nine(nine: &Path, six: &Path) -> Result<Self, String> {
        let text =
            std::fs::read_to_string(nine.join("manifest.json")).map_err(|e| format!("{}: {e}", nine.display()))?;
        let manifest: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        if manifest.get("builds_on").is_none() {
            return Self::open(nine, None);
        }
        let (bundle, early) = load_nine(nine, Some(six)).or_else(|_| load_nine(nine, None))?;
        Ok(Self { bundle, early: Some(early), seats: 9 })
    }

    fn hard_bot(&self) -> Result<Box<dyn Bot + '_>, String> {
        if self.seats == 2 {
            Ok(Box::new(BlueprintPolicy::new(&self.bundle).map_err(|e| e.0)?))
        } else {
            Ok(Box::new(MultiwayPolicy::new(&self.bundle, self.early.clone()).map_err(|e| e.0)?))
        }
    }

    fn make_bot(&self, kind: PlayerKind, bp_weight: f64) -> Result<Box<dyn Bot + '_>, String> {
        Ok(match kind {
            PlayerKind::Easy => Box::new(Heuristic::new()),
            PlayerKind::EasyV1 => Box::new(HeuristicV1::new()),
            PlayerKind::CallingStation => Box::new(CallingStation),
            PlayerKind::Shover => Box::new(Shover),
            PlayerKind::Hard => self.hard_bot()?,
            PlayerKind::Medium => Box::new(CoherentMedium::new(self.hard_bot()?, bp_weight).map_err(|e| e.0)?),
        })
    }
}

#[derive(Clone, Debug)]
struct MatchResult {
    bb_per_100: f64,
    ci95: [f64; 2],
    hands: u64,
}

#[allow(clippy::too_many_arguments)]
fn run_duplicate(
    model: &FormatModel,
    cand: PlayerKind,
    opp: PlayerKind,
    stack_bb: i64,
    deals: u64,
    seed: u64,
    threads: usize,
    bp_weight: f64,
) -> Result<MatchResult, String> {
    let seats = model.seats;
    let config = HandConfig::new(50, 100, 0).map_err(|e| e.to_string())?;
    let stack = stack_bb * config.big_blind;
    let stacks = vec![Some(stack); seats];
    let n_blocks = deals.div_ceil(BLOCK) as usize;
    let next_block = AtomicUsize::new(0);
    let mut block_vals: Vec<Vec<f64>> = vec![Vec::new(); n_blocks];

    std::thread::scope(|scope| -> Result<(), String> {
        let mut handles = Vec::new();
        for _ in 0..threads.max(1) {
            handles.push(scope.spawn(|| -> Result<Vec<(usize, Vec<f64>)>, String> {
                let mut local = Vec::new();
                loop {
                    let b = next_block.fetch_add(1, Ordering::Relaxed);
                    if b >= n_blocks {
                        break;
                    }
                    let start_deal = b as u64 * BLOCK;
                    let end_deal = (start_deal + BLOCK).min(deals);
                    let mut cand_bot = model.make_bot(cand, bp_weight)?;
                    let mut opp_bots: Vec<Box<dyn Bot + '_>> =
                        (0..seats).map(|_| model.make_bot(opp, bp_weight)).collect::<Result<Vec<_>, _>>()?;
                    let mut vals = Vec::with_capacity((end_deal - start_deal) as usize);
                    for deal in start_deal..end_deal {
                        let deck = deck_for(seed, deal);
                        let mut deal_sum = 0.0;
                        for rot in 0..seats {
                            cand_bot.new_hand();
                            for ob in &mut opp_bots {
                                ob.new_hand();
                            }
                            let mut rngs: Vec<PythonRandom> = (0..seats)
                                .map(|s| PythonRandom::new(seed_int("seat", &[seed, deal, rot as u64, s as u64])))
                                .collect();
                            let mut state = start_hand(config, &stacks, 0, &deck).map_err(|e| e.to_string())?;
                            while !state.is_over() {
                                let seat = state.to_act.ok_or("no seat to act")?;
                                let view = seat_view(&state, seat);
                                let action = if seat == rot {
                                    cand_bot.act(&view, &mut rngs[seat]).map_err(|e| e.0)?
                                } else {
                                    opp_bots[seat].act(&view, &mut rngs[seat]).map_err(|e| e.0)?
                                };
                                state = apply(&state, action).map_err(|e| e.to_string())?;
                            }
                            let final_stack = state.stacks[rot];
                            deal_sum += (final_stack - stack) as f64 / config.big_blind as f64;
                        }
                        vals.push(deal_sum / seats as f64);
                    }
                    local.push((b, vals));
                }
                Ok(local)
            }));
        }
        for h in handles {
            let chunk = h.join().map_err(|_| "worker panicked")??;
            for (b, vals) in chunk {
                block_vals[b] = vals;
            }
        }
        Ok(())
    })?;

    let all: Vec<f64> = block_vals.into_iter().flatten().collect();
    let n = all.len() as f64;
    let mean = all.iter().sum::<f64>() / n;
    let var = if all.len() > 1 { all.iter().map(|&x| (x - mean).powi(2)).sum::<f64>() / (n - 1.0) } else { 0.0 };
    let se = (var / n).sqrt();
    let bb100 = mean * 100.0;
    let half = 1.96 * se * 100.0;
    Ok(MatchResult { bb_per_100: bb100, ci95: [bb100 - half, bb100 + half], hands: deals * seats as u64 })
}

#[derive(Default)]
struct AuditStats {
    seat_hands: u64,
    vpip: u64,
    pfr: u64,
    limp: u64,
    three_bet_opps: u64,
    three_bets: u64,
    four_bet_opps: u64,
    four_bets_total: u64,
    four_bets_non_allin: u64,
    open_shove_opps: u64,
    open_shoves: u64,
    open_sizes_by_limpers: [Vec<f64>; 3],
    three_bet_ip_mults: Vec<f64>,
    three_bet_oop_mults: Vec<f64>,
    three_bet_allin: u64,
    three_bet_non_allin: u64,
    postflop_facing_bet: u64,
    postflop_reraise_non_allin: u64,
    postflop_reraise_allin: u64,
    postflop_bets_raises: u64,
    postflop_calls: u64,
}

fn audit_bot(
    model: &FormatModel,
    kind: PlayerKind,
    stack_bb: i64,
    hands: u64,
    seed: u64,
    bp_weight: f64,
) -> Result<AuditStats, String> {
    let seats = model.seats;
    let config = HandConfig::new(50, 100, 0).map_err(|e| e.to_string())?;
    let bb = config.big_blind as f64;
    let stack = stack_bb * config.big_blind;
    let stacks = vec![Some(stack); seats];
    let mut bots: Vec<Box<dyn Bot + '_>> =
        (0..seats).map(|_| model.make_bot(kind, bp_weight)).collect::<Result<Vec<_>, _>>()?;
    let mut stats = AuditStats::default();

    for deal in 0..hands {
        let deck = deck_for(seed, deal);
        for b in &mut bots {
            b.new_hand();
        }
        let mut rngs: Vec<PythonRandom> =
            (0..seats).map(|s| PythonRandom::new(seed_int("audit", &[seed, deal, s as u64]))).collect();
        let mut state = start_hand(config, &stacks, (deal as usize) % seats, &deck).map_err(|e| e.to_string())?;
        let mut seat_vpip = vec![false; seats];
        let mut seat_pfr = vec![false; seats];
        let mut seat_limp = vec![false; seats];

        while !state.is_over() {
            let seat = state.to_act.ok_or("no seat to act")?;
            let view = seat_view(&state, seat);
            let legal = view.legal.unwrap();
            let pf_raises = view
                .actions
                .iter()
                .filter(|a| a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
                .count();
            let limpers = count_preflop_limpers(&view);
            let in_pos = is_in_position(&view);

            let action = bots[seat].act(&view, &mut rngs[seat]).map_err(|e| e.0)?;

            if view.street == Street::Preflop {
                if pf_raises == 0 {
                    stats.open_shove_opps += 1;
                    if matches!(action.kind, ActionKind::Bet | ActionKind::Raise) {
                        let amt = action.amount.unwrap_or(0);
                        if amt >= legal.max_to {
                            stats.open_shoves += 1;
                        } else {
                            let bucket = (limpers as usize).min(2);
                            stats.open_sizes_by_limpers[bucket].push(amt as f64 / bb);
                        }
                    } else if action.kind == ActionKind::Call {
                        seat_limp[seat] = true;
                    }
                } else if pf_raises == 1 {
                    stats.three_bet_opps += 1;
                    if matches!(action.kind, ActionKind::Bet | ActionKind::Raise) {
                        stats.three_bets += 1;
                        let amt = action.amount.unwrap_or(0);
                        if amt >= legal.max_to {
                            stats.three_bet_allin += 1;
                        } else {
                            stats.three_bet_non_allin += 1;
                            let mult = amt as f64 / view.current_bet.max(1) as f64;
                            if in_pos {
                                stats.three_bet_ip_mults.push(mult);
                            } else {
                                stats.three_bet_oop_mults.push(mult);
                            }
                        }
                    }
                } else if pf_raises == 2 {
                    stats.four_bet_opps += 1;
                    if matches!(action.kind, ActionKind::Bet | ActionKind::Raise) {
                        stats.four_bets_total += 1;
                        if action.amount.unwrap_or(0) < legal.max_to {
                            stats.four_bets_non_allin += 1;
                        }
                    }
                }
                if matches!(action.kind, ActionKind::Call | ActionKind::Bet | ActionKind::Raise) {
                    seat_vpip[seat] = true;
                }
                if matches!(action.kind, ActionKind::Bet | ActionKind::Raise) {
                    seat_pfr[seat] = true;
                }
            } else {
                if !legal.can_check {
                    stats.postflop_facing_bet += 1;
                    if matches!(action.kind, ActionKind::Bet | ActionKind::Raise) {
                        if action.amount.unwrap_or(0) >= legal.max_to {
                            stats.postflop_reraise_allin += 1;
                        } else {
                            stats.postflop_reraise_non_allin += 1;
                        }
                    }
                }
                if matches!(action.kind, ActionKind::Bet | ActionKind::Raise) {
                    stats.postflop_bets_raises += 1;
                } else if action.kind == ActionKind::Call {
                    stats.postflop_calls += 1;
                }
            }
            state = apply(&state, action).map_err(|e| e.to_string())?;
        }
        for s in 0..seats {
            stats.seat_hands += 1;
            if seat_vpip[s] {
                stats.vpip += 1;
            }
            if seat_pfr[s] {
                stats.pfr += 1;
            }
            if seat_limp[s] && !seat_pfr[s] {
                stats.limp += 1;
            }
        }
    }
    Ok(stats)
}

fn shove_call_rate(
    model: &FormatModel,
    kind: PlayerKind,
    hole_str: &str,
    stack_bb: i64,
    bp_weight: f64,
) -> Result<f64, String> {
    let config = HandConfig::new(50, 100, 0).map_err(|e| e.to_string())?;
    let stack = stack_bb * config.big_blind;
    let hole = cards(hole_str).ok_or_else(|| format!("bad hole {hole_str}"))?;
    let opp = cards("5h4c").ok_or("bad opp")?;
    let mut deck: Vec<u8> = vec![hole[0], opp[0], hole[1], opp[1]];
    for c in 0..52u8 {
        if !deck.contains(&c) {
            deck.push(c);
        }
    }
    let state = start_hand(config, &[Some(stack), Some(stack)], 0, &deck).map_err(|e| e.to_string())?;
    let state = apply(&state, Action { kind: ActionKind::Raise, amount: Some(stack) }).map_err(|e| e.to_string())?;
    let view = seat_view(&state, 1);
    let mut bot = model.make_bot(kind, bp_weight)?;
    let mut calls = 0u64;
    let trials = 200u64;
    for t in 0..trials {
        bot.new_hand();
        let mut rng = PythonRandom::new(t + 100);
        let a = bot.act(&view, &mut rng).map_err(|e| e.0)?;
        if a.kind == ActionKind::Call {
            calls += 1;
        }
    }
    Ok(calls as f64 / trials as f64)
}

fn river_nuts_fold_rate(model: &FormatModel, kind: PlayerKind, bp_weight: f64) -> Result<f64, String> {
    let config = HandConfig::new(50, 100, 0).map_err(|e| e.to_string())?;
    let stack = 100 * config.big_blind;
    // Exact #43546 river nuts spot: Hero holds AdAc on Qd 8c 8d As Kd (Aces full of eights) facing river shove.
    let bb_hole = cards("Qs8h").ok_or("bad bb")?;
    let btn_hole = cards("AdAc").ok_or("bad btn")?;
    let board = cards("Qd8c8dAsKd").ok_or("bad board")?;
    let mut deck = vec![bb_hole[0], btn_hole[0], bb_hole[1], btn_hole[1]];
    let mut rest: Vec<u8> = (0..52u8).filter(|c| !deck.contains(c) && !board.contains(c)).collect();
    // Burn + flop + burn + turn + burn + river
    deck.push(rest.pop().unwrap());
    deck.extend_from_slice(&board[0..3]);
    deck.push(rest.pop().unwrap());
    deck.push(board[3]);
    deck.push(rest.pop().unwrap());
    deck.push(board[4]);
    deck.extend(rest);

    let mut state = start_hand(config, &[Some(stack), Some(stack)], 0, &deck).map_err(|e| e.to_string())?;
    // Preflop: BTN raises 250, BB calls
    state = apply(&state, Action { kind: ActionKind::Raise, amount: Some(250) }).map_err(|e| e.to_string())?;
    state = apply(&state, Action::CALL).map_err(|e| e.to_string())?;
    // Flop: BB checks, BTN bets 300, BB raises 1200, BTN calls
    state = apply(&state, Action::CHECK).map_err(|e| e.to_string())?;
    state = apply(&state, Action { kind: ActionKind::Bet, amount: Some(300) }).map_err(|e| e.to_string())?;
    state = apply(&state, Action { kind: ActionKind::Raise, amount: Some(1200) }).map_err(|e| e.to_string())?;
    state = apply(&state, Action::CALL).map_err(|e| e.to_string())?;
    // Turn: BB checks, BTN bets 1500, BB raises 4500, BTN calls
    state = apply(&state, Action::CHECK).map_err(|e| e.to_string())?;
    state = apply(&state, Action { kind: ActionKind::Bet, amount: Some(1500) }).map_err(|e| e.to_string())?;
    state = apply(&state, Action { kind: ActionKind::Raise, amount: Some(4500) }).map_err(|e| e.to_string())?;
    state = apply(&state, Action::CALL).map_err(|e| e.to_string())?;
    // River: BB shoves remaining chips
    let shove_to = state.stacks[1] + state.street_bets[1];
    state = apply(&state, Action { kind: ActionKind::Bet, amount: Some(shove_to) }).map_err(|e| e.to_string())?;

    let view = seat_view(&state, 0);
    let mut bot = model.make_bot(kind, bp_weight)?;
    let mut folds = 0u64;
    let trials = 200u64;
    for t in 0..trials {
        bot.new_hand();
        let mut rng = PythonRandom::new(t + 500);
        let a = bot.act(&view, &mut rng).map_err(|e| e.0)?;
        if a.kind == ActionKind::Fold {
            folds += 1;
        }
    }
    Ok(folds as f64 / trials as f64)
}

fn mean_opt(v: &[f64]) -> Option<f64> {
    if v.is_empty() { None } else { Some(v.iter().sum::<f64>() / v.len() as f64) }
}

fn fmt_res(r: &MatchResult) -> String {
    format!("{:+.2} ({:+.2} to {:+.2}) [{}h]", r.bb_per_100, r.ci95[0], r.ci95[1], r.hands)
}

fn run(args: &[String]) -> Result<(), String> {
    let mut named: BTreeMap<String, String> = BTreeMap::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if let Some(k) = arg.strip_prefix("--") {
            let v = it.next().ok_or_else(|| format!("--{k} needs a value"))?;
            named.insert(k.to_string(), v.clone());
        }
    }
    let hu_path = PathBuf::from(named.get("hu").map_or("artifacts/models/hu-m1-s0-1024m/bundle", String::as_str));
    let six_path = PathBuf::from(named.get("six").map_or("artifacts/models/6max-s1-s0-3600m/bundle", String::as_str));
    let nine_path = PathBuf::from(named.get("nine").map_or("artifacts/models/9max-o1-e50-s0/bundle", String::as_str));
    let hu2_path = named.get("hu2").map(PathBuf::from);
    let deals_hu: u64 = named.get("deals-hu").map_or(2000, |s| s.parse().unwrap_or(2000));
    let deals_six: u64 = named.get("deals-six").map_or(1000, |s| s.parse().unwrap_or(1000));
    let deals_nine: u64 = named.get("deals-nine").map_or(1000, |s| s.parse().unwrap_or(1000));
    let threads: usize = named.get("threads").map_or(3, |s| s.parse().unwrap_or(3));
    let seed: u64 = named.get("seed").map_or(20261204, |s| s.parse().unwrap_or(20261204));
    let bp_weight: f64 = named.get("bp-weight").map_or(MEDIUM_BP_WEIGHT, |s| s.parse().unwrap_or(MEDIUM_BP_WEIGHT));

    let started = Instant::now();
    eprintln!("Loading models (threads={threads}, bp_weight={bp_weight:.2}, seed={seed})...");
    let hu = FormatModel::open(&hu_path, None)?;
    let six = FormatModel::open(&six_path, None)?;
    let nine = FormatModel::open_nine(&nine_path, &six_path)?;
    let hu2 = match hu2_path {
        Some(ref p) => Some(FormatModel::open(p, None)?),
        None => None,
    };

    let mut summary = serde_json::Map::new();
    summary.insert("seed".into(), json!(seed));
    summary.insert("bp_weight".into(), json!(bp_weight));

    let formats: Vec<(&str, &FormatModel, u64)> =
        vec![("hu", &hu, deals_hu), ("6max", &six, deals_six), ("9max", &nine, deals_nine)];

    println!("=== 1. SKILL LADDER & BASELINES (100 bb) ===");
    let mut ladder_json = serde_json::Map::new();
    for (name, model, deals) in &formats {
        let mut row = serde_json::Map::new();
        let pairs = [
            ("hard_vs_medium", PlayerKind::Hard, PlayerKind::Medium),
            ("medium_vs_easy", PlayerKind::Medium, PlayerKind::Easy),
            ("hard_vs_easy", PlayerKind::Hard, PlayerKind::Easy),
            ("easy_vs_calling", PlayerKind::Easy, PlayerKind::CallingStation),
            ("medium_vs_calling", PlayerKind::Medium, PlayerKind::CallingStation),
            ("easy_vs_v1", PlayerKind::Easy, PlayerKind::EasyV1),
            ("medium_vs_v1", PlayerKind::Medium, PlayerKind::EasyV1),
        ];
        println!("\n[{name} ({} deals)]", deals);
        for (label, c, o) in pairs {
            let r = run_duplicate(model, c, o, 100, *deals, seed, threads, bp_weight)?;
            let ok = r.ci95[0] > 0.0;
            println!("  {label:20} : {}  {}", fmt_res(&r), if ok { "PASS" } else { "CHECK" });
            row.insert(label.into(), json!({"bb_per_100": r.bb_per_100, "ci95": r.ci95, "hands": r.hands}));
        }
        ladder_json.insert((*name).into(), Value::Object(row));
    }
    if let Some(ref hu2_m) = hu2 {
        println!("\n[hu-m2 ({deals_hu} deals)]");
        let mut row = serde_json::Map::new();
        for (label, c, o) in [
            ("hard_vs_medium", PlayerKind::Hard, PlayerKind::Medium),
            ("medium_vs_easy", PlayerKind::Medium, PlayerKind::Easy),
            ("hard_vs_easy", PlayerKind::Hard, PlayerKind::Easy),
        ] {
            let r = run_duplicate(hu2_m, c, o, 100, deals_hu, seed, threads, bp_weight)?;
            println!("  {label:20} : {}  {}", fmt_res(&r), if r.ci95[0] > 0.0 { "PASS" } else { "CHECK" });
            row.insert(label.into(), json!({"bb_per_100": r.bb_per_100, "ci95": r.ci95, "hands": r.hands}));
        }
        ladder_json.insert("hu_m2".into(), Value::Object(row));
    }
    summary.insert("ladder".into(), Value::Object(ladder_json));

    println!("\n=== 2. SHOVER GAUNTLET (40, 100, 200 bb across 2, 6, 9 seats) ===");
    let mut shover_json = serde_json::Map::new();
    for (name, model, deals) in &formats {
        let mut row = serde_json::Map::new();
        let shover_deals = (*deals / 2).max(400);
        for stack_bb in [40i64, 100, 200] {
            for kind in [PlayerKind::Easy, PlayerKind::Medium] {
                let r =
                    run_duplicate(model, kind, PlayerKind::Shover, stack_bb, shover_deals, seed, threads, bp_weight)?;
                let key = format!("{}_{stack_bb}bb", kind.label());
                println!("  {name:4} {key:14} : {}  {}", fmt_res(&r), if r.ci95[0] > 0.0 { "PASS" } else { "FAIL" });
                row.insert(key, json!({"bb_per_100": r.bb_per_100, "ci95": r.ci95, "hands": r.hands}));
            }
        }
        shover_json.insert((*name).into(), Value::Object(row));
    }
    summary.insert("shover".into(), Value::Object(shover_json));

    println!("\n=== 3. BETTING, SIZING, SHOVE-RANGE & NUTS AUDIT ===");
    let mut audit_json = serde_json::Map::new();
    for kind in [PlayerKind::Easy, PlayerKind::Medium] {
        let mut kind_map = serde_json::Map::new();
        println!("\n[{}]", kind.label());
        for (name, model, _) in &formats {
            let hands_n = if model.seats == 2 { 1500 } else { 800 };
            let a100 = audit_bot(model, kind, 100, hands_n, seed, bp_weight)?;
            let a200 = audit_bot(model, kind, 200, hands_n / 2, seed + 1, bp_weight)?;
            let sh = a100.seat_hands.max(1) as f64;
            let open0 = mean_opt(&a100.open_sizes_by_limpers[0]).unwrap_or(0.0);
            let open1 = mean_opt(&a100.open_sizes_by_limpers[1]).unwrap_or(0.0);
            let open2 = mean_opt(&a100.open_sizes_by_limpers[2]).unwrap_or(0.0);
            let ip3 = mean_opt(&a100.three_bet_ip_mults).unwrap_or(0.0);
            let oop3 = mean_opt(&a100.three_bet_oop_mults).unwrap_or(0.0);
            let non_allin_3b = if a100.three_bet_non_allin + a100.three_bet_allin > 0 {
                100.0 * a100.three_bet_non_allin as f64 / (a100.three_bet_non_allin + a100.three_bet_allin) as f64
            } else {
                0.0
            };
            let non_allin_4b = if a100.four_bets_total > 0 {
                100.0 * a100.four_bets_non_allin as f64 / a100.four_bets_total as f64
            } else {
                0.0
            };
            let rr_pct = if a100.postflop_facing_bet > 0 {
                100.0 * a100.postflop_reraise_non_allin as f64 / a100.postflop_facing_bet as f64
            } else {
                0.0
            };
            let os100 = 100.0 * a100.open_shoves as f64 / a100.open_shove_opps.max(1) as f64;
            let os200 = 100.0 * a200.open_shoves as f64 / a200.open_shove_opps.max(1) as f64;
            let af = a100.postflop_bets_raises as f64 / a100.postflop_calls.max(1) as f64;
            println!(
                "  {name:4}: VPIP={:.1}% PFR={:.1}% Limp={:.1}% 3B={:.1}% AF={:.2} | Open(0/1/2L)={:.2}/{:.2}/{:.2}bb | 3B(IP/OOP)={:.2}x/{:.2}x ({:.1}% non-AI) | 4B non-AI={:.1}% ({}/{}) | Postflop RR={:.2}% | OpenShove 100/200={:.2}%/{:.2}%",
                100.0 * a100.vpip as f64 / sh,
                100.0 * a100.pfr as f64 / sh,
                100.0 * a100.limp as f64 / sh,
                100.0 * a100.three_bets as f64 / a100.three_bet_opps.max(1) as f64,
                af,
                open0,
                open1,
                open2,
                ip3,
                oop3,
                non_allin_3b,
                non_allin_4b,
                a100.four_bets_non_allin,
                a100.four_bets_total,
                rr_pct,
                os100,
                os200,
            );
            kind_map.insert(
                (*name).into(),
                json!({
                    "vpip_pct": 100.0 * a100.vpip as f64 / sh,
                    "pfr_pct": 100.0 * a100.pfr as f64 / sh,
                    "limp_pct": 100.0 * a100.limp as f64 / sh,
                    "three_bet_pct": 100.0 * a100.three_bets as f64 / a100.three_bet_opps.max(1) as f64,
                    "af": af,
                    "open_bb_0l": open0,
                    "open_bb_1l": open1,
                    "open_bb_2l": open2,
                    "three_bet_ip_x": ip3,
                    "three_bet_oop_x": oop3,
                    "three_bet_non_allin_pct": non_allin_3b,
                    "four_bet_non_allin_pct": non_allin_4b,
                    "four_bets_non_allin": a100.four_bets_non_allin,
                    "four_bets_total": a100.four_bets_total,
                    "postflop_rr_non_allin_pct": rr_pct,
                    "open_shove_100_pct": os100,
                    "open_shove_200_pct": os200,
                }),
            );
        }
        let mut shove_calls = serde_json::Map::new();
        for h in ["AsAd", "KsKd", "QsQd", "JsJd", "TsTd", "AsKs", "AsKd", "9s6s", "3c2d"] {
            let r100 = shove_call_rate(&hu, kind, h, 100, bp_weight)?;
            shove_calls.insert(h.into(), json!(r100));
        }
        let nuts_fold = river_nuts_fold_rate(&hu, kind, bp_weight)?;
        println!(
            "  HU 100bb shove call: KK={:.0}% QQ={:.0}% JJ={:.0}% AKs={:.0}% 96s={:.0}% 32o={:.0}% | River nuts fold={:.2}%",
            100.0 * shove_calls["KsKd"].as_f64().unwrap(),
            100.0 * shove_calls["QsQd"].as_f64().unwrap(),
            100.0 * shove_calls["JsJd"].as_f64().unwrap(),
            100.0 * shove_calls["AsKs"].as_f64().unwrap(),
            100.0 * shove_calls["9s6s"].as_f64().unwrap(),
            100.0 * shove_calls["3c2d"].as_f64().unwrap(),
            100.0 * nuts_fold,
        );
        kind_map.insert("shove_calls_100bb".into(), Value::Object(shove_calls));
        kind_map.insert("river_nuts_fold_rate".into(), json!(nuts_fold));
        audit_json.insert(kind.label().into(), Value::Object(kind_map));
    }
    summary.insert("audit".into(), Value::Object(audit_json));
    summary.insert("seconds".into(), json!(started.elapsed().as_secs_f64()));

    if let Some(out_path) = named.get("out") {
        if let Some(parent) = Path::new(out_path).parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(out_path, serde_json::to_string_pretty(&Value::Object(summary)).unwrap() + "\n")
            .map_err(|e| e.to_string())?;
    }
    eprintln!("Done in {:.1} s.", started.elapsed().as_secs_f64());
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("easy-medium-eval: {e}");
            ExitCode::FAILURE
        }
    }
}
