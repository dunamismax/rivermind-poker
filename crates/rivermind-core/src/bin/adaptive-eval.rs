//! Controlled duplicate session evaluation & safety benchmark for `P9.15`
//! (Safe Session Adaptation for RiverMind Hard).
//!
//! Runs paired duplicate sessions (identical decks, RNG seeds, and seat
//! rotations) comparing **Adaptive Hard** (`session = Some(...)`) directly
//! against **Static Hard** (`session = None`) across:
//! - Heads-up (`hu-m1-s0-1024m` + `SearchPolicy` river search):
//!   - `shover` at 40, 100, and 200 bb (measuring widening within a few orbits)
//!   - `calling_station` at 100 bb
//!   - `nit` (`NitProbe`, deterministic over-folding nit) at 100 bb
//!   - `trap_switcher` (`TrapSwitcher(15)`: 15 wide shoves, then `QQ+/AK` only,
//!     reporting Overall, Phase 1, and Phase 2 safety bound!)
//!   - `blueprint` (`hu-m1-s0-1024m` balanced equilibrium opponent, proving zero
//!     self-exploitation against balanced play)
//! - 6-max (`6max-s1-s0-3600m` + `MultiwaySearchPolicy`):
//!   - `shover` at 40, 100, and 200 bb
//!   - `calling_station` at 100 bb
//!   - `nit` (`NitProbe`) at 100 bb
//!   - `trap_switcher` (`TrapSwitcher(15)`) at 100 bb (Overall / Phase 1 / Phase 2)
//!   - `blueprint` (`6max-s1-s0-3600m`) at 100 bb
//! - Serving latency benchmark (`ServedSearch::act_json` with vs without session
//!   snapshot under the live `2000 ms` limit).

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Instant;

use rivermind_core::adaptive::{AdaptConfig, NitProbe, TrapSwitcher};
use rivermind_core::bundle::ServingBundle;
use rivermind_core::cards::Card;
use rivermind_core::fuzz::shuffled_deck;
use rivermind_core::multiway::MultiwayPolicy;
use rivermind_core::multiway_search::{MultiwaySearchPolicy, MultiwaySearchSettings};
use rivermind_core::pikl::SessionTracker;
use rivermind_core::policy::BlueprintPolicy;
use rivermind_core::pyrandom::PythonRandom;
use rivermind_core::search::{SearchPolicy, SearchSettings};
use rivermind_core::serve::{ServedSearch, view_document};
use rivermind_core::simple::{Bot, CallingStation, Shover};
use rivermind_core::state::{Action, ActionKind, HandConfig, Street, apply, start_hand};
use rivermind_core::view::seat_view;
use serde_json::{Value, json};

const SMALL_BLIND: i64 = 50;
const BIG_BLIND: i64 = 100;

#[derive(Clone, Copy, Debug)]
enum VillainKind {
    Shover,
    CallingStation,
    Nit,
    TrapSwitcher(usize),
    Blueprint,
}

impl VillainKind {
    fn label(self) -> &'static str {
        match self {
            VillainKind::Shover => "shover",
            VillainKind::CallingStation => "calling_station",
            VillainKind::Nit => "nit",
            VillainKind::TrapSwitcher(_) => "trap_switcher",
            VillainKind::Blueprint => "blueprint",
        }
    }
}

#[derive(Clone, Debug, Default)]
struct SessionMetrics {
    static_chips: f64,
    adapt_chips: f64,
    static_p1_chips: f64,
    adapt_p1_chips: f64,
    static_p2_chips: f64,
    adapt_p2_chips: f64,
    hands: usize,
    p1_hands: usize,
    p2_hands: usize,
    static_shove_calls: usize,
    static_shove_spots: usize,
    adapt_shove_calls: usize,
    adapt_shove_spots: usize,
    adapt_decisions: usize,
    total_decisions: usize,
}

#[derive(Clone, Debug)]
struct MatchupSummary {
    name: String,
    format: String,
    villain: String,
    stack_bb: i64,
    sessions: usize,
    hands_per_session: usize,
    total_hands: usize,
    static_bb100: f64,
    static_ci95: [f64; 2],
    adapt_bb100: f64,
    adapt_ci95: [f64; 2],
    delta_bb100: f64,
    delta_ci95: [f64; 2],
    phase1_delta_bb100: Option<f64>,
    phase1_delta_ci95: Option<[f64; 2]>,
    phase2_delta_bb100: Option<f64>,
    phase2_delta_ci95: Option<[f64; 2]>,
    phase2_static_bb100: Option<f64>,
    phase2_adapt_bb100: Option<f64>,
    static_shove_call_pct: Option<f64>,
    adapt_shove_call_pct: Option<f64>,
    adapted_decision_pct: f64,
}

impl MatchupSummary {
    fn to_json(&self) -> Value {
        let mut obj = json!({
            "name": self.name,
            "format": self.format,
            "villain": self.villain,
            "stack_bb": self.stack_bb,
            "sessions": self.sessions,
            "hands_per_session": self.hands_per_session,
            "total_hands": self.total_hands,
            "static_bb_per_100": round2(self.static_bb100),
            "static_ci95": [round2(self.static_ci95[0]), round2(self.static_ci95[1])],
            "adaptive_bb_per_100": round2(self.adapt_bb100),
            "adaptive_ci95": [round2(self.adapt_ci95[0]), round2(self.adapt_ci95[1])],
            "delta_bb_per_100": round2(self.delta_bb100),
            "delta_ci95": [round2(self.delta_ci95[0]), round2(self.delta_ci95[1])],
            "adapted_decision_pct": round2(self.adapted_decision_pct),
        });
        if let (Some(p1), Some(p1_ci), Some(p2), Some(p2_ci)) =
            (self.phase1_delta_bb100, self.phase1_delta_ci95, self.phase2_delta_bb100, self.phase2_delta_ci95)
        {
            obj["phase1_delta_bb_per_100"] = json!(round2(p1));
            obj["phase1_delta_ci95"] = json!([round2(p1_ci[0]), round2(p1_ci[1])]);
            obj["phase2_delta_bb_per_100"] = json!(round2(p2));
            obj["phase2_delta_ci95"] = json!([round2(p2_ci[0]), round2(p2_ci[1])]);
            obj["phase2_static_bb_per_100"] = json!(round2(self.phase2_static_bb100.unwrap_or(0.0)));
            obj["phase2_adaptive_bb_per_100"] = json!(round2(self.phase2_adapt_bb100.unwrap_or(0.0)));
        }
        if let (Some(sc), Some(ac)) = (self.static_shove_call_pct, self.adapt_shove_call_pct) {
            obj["static_shove_call_pct"] = json!(round2(sc));
            obj["adaptive_shove_call_pct"] = json!(round2(ac));
        }
        obj
    }
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn mean_ci95(values: &[f64]) -> (f64, [f64; 2]) {
    let n = values.len();
    if n == 0 {
        return (0.0, [0.0, 0.0]);
    }
    let mean = values.iter().sum::<f64>() / n as f64;
    if n == 1 {
        return (mean, [mean, mean]);
    }
    let var = values.iter().map(|&x| (x - mean) * (x - mean)).sum::<f64>() / (n - 1) as f64;
    let se = (var / n as f64).sqrt();
    let half = 1.96 * se;
    (mean, [mean - half, mean + half])
}

fn make_hu_villain<'a>(kind: VillainKind, bundle: &'a ServingBundle) -> Box<dyn Bot + 'a> {
    match kind {
        VillainKind::Shover => Box::new(Shover),
        VillainKind::CallingStation => Box::new(CallingStation),
        VillainKind::Nit => Box::new(NitProbe),
        VillainKind::TrapSwitcher(k) => Box::new(TrapSwitcher::new(k)),
        VillainKind::Blueprint => Box::new(BlueprintPolicy::new(bundle).expect("hu blueprint")),
    }
}

fn make_mw_villain<'a>(kind: VillainKind, bundle: &'a ServingBundle) -> Box<dyn Bot + 'a> {
    match kind {
        VillainKind::Shover => Box::new(Shover),
        VillainKind::CallingStation => Box::new(CallingStation),
        VillainKind::Nit => Box::new(NitProbe),
        VillainKind::TrapSwitcher(k) => Box::new(TrapSwitcher::new(k)),
        VillainKind::Blueprint => Box::new(MultiwayPolicy::new(bundle, None).expect("6max blueprint")),
    }
}

/// Play one HU session (either static or adaptive) over pre-generated `decks`.
#[allow(clippy::too_many_arguments)]
fn run_hu_half(
    bundle: &ServingBundle,
    villain_kind: VillainKind,
    stack_bb: i64,
    decks: &[Vec<Card>],
    hero_seat: usize,
    adaptive: bool,
    base_seed: u64,
    split_phase: Option<usize>,
    search_settings: SearchSettings,
) -> (f64, f64, f64, usize, usize, usize, usize) {
    let cfg = HandConfig::new(SMALL_BLIND, BIG_BLIND, 0).expect("hand config");
    let stack = stack_bb * BIG_BLIND;
    let mut hero = SearchPolicy::new(bundle, search_settings).expect("hu search policy");
    hero.adapt = AdaptConfig { enabled: adaptive, ..AdaptConfig::default() };
    let mut villain = make_hu_villain(villain_kind, bundle);
    let mut tracker = SessionTracker::for_table(2);

    let mut total = 0.0;
    let mut p1 = 0.0;
    let mut p2 = 0.0;
    let mut shove_calls = 0usize;
    let mut shove_spots = 0usize;
    let mut total_decisions = 0usize;

    for (h_idx, deck) in decks.iter().enumerate() {
        let button = h_idx % 2;
        let mut state = start_hand(cfg, &[Some(stack), Some(stack)], button, deck).expect("start_hand");
        hero.new_hand();
        villain.new_hand();
        let mut seat_rngs = [
            PythonRandom::new(base_seed ^ ((h_idx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))),
            PythonRandom::new(base_seed ^ ((h_idx as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)) ^ 1),
        ];

        while !state.is_over() {
            let seat = state.to_act.expect("actor");
            let view = seat_view(&state, seat);
            let action = if seat == hero_seat {
                total_decisions += 1;
                if adaptive {
                    hero.set_session(Some(tracker.snapshot(Some(&view))));
                } else {
                    hero.set_session(None);
                }
                let facing_pf_shove = view.street == Street::Preflop
                    && view.legal.is_some_and(|l| l.can_fold && l.call > 0)
                    && view.actions.iter().any(|a| a.street == Street::Preflop && a.seat != seat && a.all_in);
                let act = hero.act(&view, &mut seat_rngs[seat]).expect("hero act");
                if facing_pf_shove {
                    shove_spots += 1;
                    if act.kind != ActionKind::Fold {
                        shove_calls += 1;
                    }
                }
                act
            } else {
                villain.act(&view, &mut seat_rngs[seat]).expect("villain act")
            };
            state = apply(&state, action).expect("apply");
        }
        tracker.observe_finished_hand(&state);
        let net = (state.stacks[hero_seat] - stack) as f64;
        total += net;
        if let Some(sp) = split_phase {
            if h_idx < sp {
                p1 += net;
            } else {
                p2 += net;
            }
        }
    }
    let adapted_decisions = hero.stats.get("adapted").copied().unwrap_or(0) as usize;
    (total, p1, p2, shove_calls, shove_spots, adapted_decisions, total_decisions)
}

#[allow(clippy::too_many_arguments)]
fn evaluate_hu_matchup(
    bundle: &Arc<ServingBundle>,
    name: &str,
    villain: VillainKind,
    stack_bb: i64,
    sessions: usize,
    hands_per_session: usize,
    seed: u64,
    threads: usize,
    search_settings: SearchSettings,
) -> MatchupSummary {
    let split_phase = match villain {
        VillainKind::TrapSwitcher(k) => Some(k),
        _ => None,
    };
    let workers = threads.max(1).min(sessions.max(1));
    let mut handles = Vec::with_capacity(workers);

    for w in 0..workers {
        let bundle = Arc::clone(bundle);
        handles.push(thread::spawn(move || {
            let mut local = Vec::new();
            for s in (w..sessions).step_by(workers) {
                let mut deck_rng = PythonRandom::new(seed ^ ((s as u64).wrapping_mul(0xD1B5_4A32_D192_ED03)) ^ 0x55AA);
                let decks: Vec<Vec<Card>> = (0..hands_per_session).map(|_| shuffled_deck(&mut deck_rng)).collect();
                let mut m = SessionMetrics::default();
                for hero_seat in 0..2 {
                    let hseed = seed ^ ((s as u64) << 16) ^ ((hero_seat as u64) << 8) ^ (stack_bb as u64);
                    let (st, st_p1, st_p2, st_sc, st_ss, _, _) = run_hu_half(
                        &bundle,
                        villain,
                        stack_bb,
                        &decks,
                        hero_seat,
                        false,
                        hseed,
                        split_phase,
                        search_settings,
                    );
                    let (ad, ad_p1, ad_p2, ad_sc, ad_ss, ad_dec, tot_dec) = run_hu_half(
                        &bundle,
                        villain,
                        stack_bb,
                        &decks,
                        hero_seat,
                        true,
                        hseed,
                        split_phase,
                        search_settings,
                    );
                    m.static_chips += st;
                    m.adapt_chips += ad;
                    m.static_p1_chips += st_p1;
                    m.adapt_p1_chips += ad_p1;
                    m.static_p2_chips += st_p2;
                    m.adapt_p2_chips += ad_p2;
                    m.hands += hands_per_session;
                    if let Some(sp) = split_phase {
                        m.p1_hands += sp.min(hands_per_session);
                        m.p2_hands += hands_per_session.saturating_sub(sp);
                    }
                    m.static_shove_calls += st_sc;
                    m.static_shove_spots += st_ss;
                    m.adapt_shove_calls += ad_sc;
                    m.adapt_shove_spots += ad_ss;
                    m.adapt_decisions += ad_dec;
                    m.total_decisions += tot_dec;
                }
                local.push((s, m));
            }
            local
        }));
    }

    let mut all = Vec::with_capacity(sessions);
    for h in handles {
        all.extend(h.join().expect("worker join"));
    }
    all.sort_by_key(|(s, _)| *s);

    let scale = 100.0 / (BIG_BLIND as f64);
    let st_vals: Vec<f64> = all.iter().map(|(_, m)| m.static_chips / m.hands as f64 * scale).collect();
    let ad_vals: Vec<f64> = all.iter().map(|(_, m)| m.adapt_chips / m.hands as f64 * scale).collect();
    let dl_vals: Vec<f64> = st_vals.iter().zip(&ad_vals).map(|(s, a)| a - s).collect();
    let (static_bb100, static_ci95) = mean_ci95(&st_vals);
    let (adapt_bb100, adapt_ci95) = mean_ci95(&ad_vals);
    let (delta_bb100, delta_ci95) = mean_ci95(&dl_vals);

    let (p1_d, p1_ci, p2_d, p2_ci, p2_st, p2_ad) = if split_phase.is_some() {
        let p1_v: Vec<f64> = all
            .iter()
            .map(|(_, m)| (m.adapt_p1_chips - m.static_p1_chips) / m.p1_hands.max(1) as f64 * scale)
            .collect();
        let p2_st_v: Vec<f64> = all.iter().map(|(_, m)| m.static_p2_chips / m.p2_hands.max(1) as f64 * scale).collect();
        let p2_ad_v: Vec<f64> = all.iter().map(|(_, m)| m.adapt_p2_chips / m.p2_hands.max(1) as f64 * scale).collect();
        let p2_v: Vec<f64> = p2_st_v.iter().zip(&p2_ad_v).map(|(s, a)| a - s).collect();
        let (m1, c1) = mean_ci95(&p1_v);
        let (m2, c2) = mean_ci95(&p2_v);
        let (ms2, _) = mean_ci95(&p2_st_v);
        let (ma2, _) = mean_ci95(&p2_ad_v);
        (Some(m1), Some(c1), Some(m2), Some(c2), Some(ms2), Some(ma2))
    } else {
        (None, None, None, None, None, None)
    };

    let tot_st_sc: usize = all.iter().map(|(_, m)| m.static_shove_calls).sum();
    let tot_st_ss: usize = all.iter().map(|(_, m)| m.static_shove_spots).sum();
    let tot_ad_sc: usize = all.iter().map(|(_, m)| m.adapt_shove_calls).sum();
    let tot_ad_ss: usize = all.iter().map(|(_, m)| m.adapt_shove_spots).sum();
    let tot_ad_dec: usize = all.iter().map(|(_, m)| m.adapt_decisions).sum();
    let tot_dec: usize = all.iter().map(|(_, m)| m.total_decisions).sum();

    let (st_sc_pct, ad_sc_pct) = if tot_st_ss > 0 && tot_ad_ss > 0 {
        (Some(100.0 * tot_st_sc as f64 / tot_st_ss as f64), Some(100.0 * tot_ad_sc as f64 / tot_ad_ss as f64))
    } else {
        (None, None)
    };

    MatchupSummary {
        name: name.to_string(),
        format: "hu".to_string(),
        villain: villain.label().to_string(),
        stack_bb,
        sessions,
        hands_per_session,
        total_hands: sessions * hands_per_session * 2,
        static_bb100,
        static_ci95,
        adapt_bb100,
        adapt_ci95,
        delta_bb100,
        delta_ci95,
        phase1_delta_bb100: p1_d,
        phase1_delta_ci95: p1_ci,
        phase2_delta_bb100: p2_d,
        phase2_delta_ci95: p2_ci,
        phase2_static_bb100: p2_st,
        phase2_adapt_bb100: p2_ad,
        static_shove_call_pct: st_sc_pct,
        adapt_shove_call_pct: ad_sc_pct,
        adapted_decision_pct: if tot_dec > 0 { 100.0 * tot_ad_dec as f64 / tot_dec as f64 } else { 0.0 },
    }
}

/// Play one 6-max session (either static or adaptive) over pre-generated `decks`.
/// When `one_villain` is true (`Shover` / `TrapSwitcher`), 5 seats are Hard and 1 seat is villain
/// (returning mean net chips per hero seat); otherwise 1 seat is Hard and 5 seats are villains.
#[allow(clippy::too_many_arguments)]
fn run_6max_half(
    bundle: &ServingBundle,
    villain_kind: VillainKind,
    stack_bb: i64,
    decks: &[Vec<Card>],
    one_villain: bool,
    adaptive: bool,
    base_seed: u64,
    split_phase: Option<usize>,
    mw_settings: MultiwaySearchSettings,
) -> (f64, f64, f64, usize, usize, usize, usize) {
    let cfg = HandConfig::new(SMALL_BLIND, BIG_BLIND, 0).expect("hand config");
    let stack = stack_bb * BIG_BLIND;
    let seats = 6usize;

    let mut heroes: Vec<Option<MultiwaySearchPolicy<'_>>> = (0..seats)
        .map(|s| {
            let is_hero = if one_villain { s != 0 } else { s == 0 };
            if is_hero {
                let mut p = MultiwaySearchPolicy::new(bundle, None, mw_settings).expect("mw search");
                p.adapt = AdaptConfig { enabled: adaptive, ..AdaptConfig::default() };
                Some(p)
            } else {
                None
            }
        })
        .collect();
    let mut villains: Vec<Option<Box<dyn Bot + '_>>> = (0..seats)
        .map(|s| {
            let is_villain = if one_villain { s == 0 } else { s != 0 };
            is_villain.then(|| make_mw_villain(villain_kind, bundle))
        })
        .collect();
    let mut tracker = SessionTracker::for_table(seats);

    let hero_count = if one_villain { 5.0 } else { 1.0 };
    let mut total = 0.0;
    let mut p1 = 0.0;
    let mut p2 = 0.0;
    let mut shove_calls = 0usize;
    let mut shove_spots = 0usize;
    let mut total_decisions = 0usize;

    for (h_idx, deck) in decks.iter().enumerate() {
        let button = h_idx % seats;
        let stacks = vec![Some(stack); seats];
        let mut state = start_hand(cfg, &stacks, button, deck).expect("start_hand");
        for p in heroes.iter_mut().flatten() {
            p.new_hand();
        }
        for v in villains.iter_mut().flatten() {
            v.new_hand();
        }
        let mut seat_rngs: Vec<PythonRandom> = (0..seats)
            .map(|s| {
                PythonRandom::new(
                    base_seed
                        ^ ((h_idx as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15))
                        ^ ((s as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9)),
                )
            })
            .collect();

        while !state.is_over() {
            let seat = state.to_act.expect("actor");
            let view = seat_view(&state, seat);
            let action = if let Some(hero) = heroes[seat].as_mut() {
                total_decisions += 1;
                if adaptive {
                    hero.set_session(Some(tracker.snapshot(Some(&view))));
                } else {
                    hero.set_session(None);
                }
                let facing_pf_shove = view.street == Street::Preflop
                    && view.legal.is_some_and(|l| l.can_fold && l.call > 0)
                    && view.actions.iter().any(|a| a.street == Street::Preflop && a.seat != seat && a.all_in);
                let act = hero.act(&view, &mut seat_rngs[seat]).expect("mw hero act");
                if facing_pf_shove {
                    shove_spots += 1;
                    if act.kind != ActionKind::Fold {
                        shove_calls += 1;
                    }
                }
                act
            } else {
                villains[seat].as_mut().expect("villain").act(&view, &mut seat_rngs[seat]).expect("villain act")
            };
            state = apply(&state, action).expect("apply");
        }
        tracker.observe_finished_hand(&state);
        let hand_hero_net: f64 =
            (0..seats).filter(|&s| heroes[s].is_some()).map(|s| (state.stacks[s] - stack) as f64).sum::<f64>()
                / hero_count;
        total += hand_hero_net;
        if let Some(sp) = split_phase {
            if h_idx < sp {
                p1 += hand_hero_net;
            } else {
                p2 += hand_hero_net;
            }
        }
    }
    let adapted_decisions: usize =
        heroes.iter().flatten().map(|p| p.stats.get("adapted").copied().unwrap_or(0) as usize).sum();
    (total, p1, p2, shove_calls, shove_spots, adapted_decisions, total_decisions)
}

#[allow(clippy::too_many_arguments)]
fn evaluate_6max_matchup(
    bundle: &Arc<ServingBundle>,
    name: &str,
    villain: VillainKind,
    stack_bb: i64,
    sessions: usize,
    hands_per_session: usize,
    one_villain: bool,
    seed: u64,
    threads: usize,
    mw_settings: MultiwaySearchSettings,
) -> MatchupSummary {
    let split_phase = match villain {
        VillainKind::TrapSwitcher(k) => Some(k),
        _ => None,
    };
    let workers = threads.max(1).min(sessions.max(1));
    let mut handles = Vec::with_capacity(workers);

    for w in 0..workers {
        let bundle = Arc::clone(bundle);
        handles.push(thread::spawn(move || {
            let mut local = Vec::new();
            for s in (w..sessions).step_by(workers) {
                let mut deck_rng = PythonRandom::new(seed ^ ((s as u64).wrapping_mul(0x94D0_49BB_1331_11EB)) ^ 0xA5A5);
                let decks: Vec<Vec<Card>> = (0..hands_per_session).map(|_| shuffled_deck(&mut deck_rng)).collect();
                let hseed = seed ^ ((s as u64) << 16) ^ (stack_bb as u64);
                let (st, st_p1, st_p2, st_sc, st_ss, _, _) = run_6max_half(
                    &bundle,
                    villain,
                    stack_bb,
                    &decks,
                    one_villain,
                    false,
                    hseed,
                    split_phase,
                    mw_settings,
                );
                let (ad, ad_p1, ad_p2, ad_sc, ad_ss, ad_dec, tot_dec) = run_6max_half(
                    &bundle,
                    villain,
                    stack_bb,
                    &decks,
                    one_villain,
                    true,
                    hseed,
                    split_phase,
                    mw_settings,
                );
                let mut m = SessionMetrics {
                    static_chips: st,
                    adapt_chips: ad,
                    static_p1_chips: st_p1,
                    adapt_p1_chips: ad_p1,
                    static_p2_chips: st_p2,
                    adapt_p2_chips: ad_p2,
                    hands: hands_per_session,
                    p1_hands: 0,
                    p2_hands: 0,
                    static_shove_calls: st_sc,
                    static_shove_spots: st_ss,
                    adapt_shove_calls: ad_sc,
                    adapt_shove_spots: ad_ss,
                    adapt_decisions: ad_dec,
                    total_decisions: tot_dec,
                };
                if let Some(sp) = split_phase {
                    m.p1_hands = sp.min(hands_per_session);
                    m.p2_hands = hands_per_session.saturating_sub(sp);
                }
                local.push((s, m));
            }
            local
        }));
    }

    let mut all = Vec::with_capacity(sessions);
    for h in handles {
        all.extend(h.join().expect("worker join"));
    }
    all.sort_by_key(|(s, _)| *s);

    let scale = 100.0 / (BIG_BLIND as f64);
    let st_vals: Vec<f64> = all.iter().map(|(_, m)| m.static_chips / m.hands as f64 * scale).collect();
    let ad_vals: Vec<f64> = all.iter().map(|(_, m)| m.adapt_chips / m.hands as f64 * scale).collect();
    let dl_vals: Vec<f64> = st_vals.iter().zip(&ad_vals).map(|(s, a)| a - s).collect();
    let (static_bb100, static_ci95) = mean_ci95(&st_vals);
    let (adapt_bb100, adapt_ci95) = mean_ci95(&ad_vals);
    let (delta_bb100, delta_ci95) = mean_ci95(&dl_vals);

    let (p1_d, p1_ci, p2_d, p2_ci, p2_st, p2_ad) = if split_phase.is_some() {
        let p1_v: Vec<f64> = all
            .iter()
            .map(|(_, m)| (m.adapt_p1_chips - m.static_p1_chips) / m.p1_hands.max(1) as f64 * scale)
            .collect();
        let p2_st_v: Vec<f64> = all.iter().map(|(_, m)| m.static_p2_chips / m.p2_hands.max(1) as f64 * scale).collect();
        let p2_ad_v: Vec<f64> = all.iter().map(|(_, m)| m.adapt_p2_chips / m.p2_hands.max(1) as f64 * scale).collect();
        let p2_v: Vec<f64> = p2_st_v.iter().zip(&p2_ad_v).map(|(s, a)| a - s).collect();
        let (m1, c1) = mean_ci95(&p1_v);
        let (m2, c2) = mean_ci95(&p2_v);
        let (ms2, _) = mean_ci95(&p2_st_v);
        let (ma2, _) = mean_ci95(&p2_ad_v);
        (Some(m1), Some(c1), Some(m2), Some(c2), Some(ms2), Some(ma2))
    } else {
        (None, None, None, None, None, None)
    };

    let tot_st_sc: usize = all.iter().map(|(_, m)| m.static_shove_calls).sum();
    let tot_st_ss: usize = all.iter().map(|(_, m)| m.static_shove_spots).sum();
    let tot_ad_sc: usize = all.iter().map(|(_, m)| m.adapt_shove_calls).sum();
    let tot_ad_ss: usize = all.iter().map(|(_, m)| m.adapt_shove_spots).sum();
    let tot_ad_dec: usize = all.iter().map(|(_, m)| m.adapt_decisions).sum();
    let tot_dec: usize = all.iter().map(|(_, m)| m.total_decisions).sum();

    let (st_sc_pct, ad_sc_pct) = if tot_st_ss > 0 && tot_ad_ss > 0 {
        (Some(100.0 * tot_st_sc as f64 / tot_st_ss as f64), Some(100.0 * tot_ad_sc as f64 / tot_ad_ss as f64))
    } else {
        (None, None)
    };

    MatchupSummary {
        name: name.to_string(),
        format: "6max".to_string(),
        villain: villain.label().to_string(),
        stack_bb,
        sessions,
        hands_per_session,
        total_hands: sessions * hands_per_session,
        static_bb100,
        static_ci95,
        adapt_bb100,
        adapt_ci95,
        delta_bb100,
        delta_ci95,
        phase1_delta_bb100: p1_d,
        phase1_delta_ci95: p1_ci,
        phase2_delta_bb100: p2_d,
        phase2_delta_ci95: p2_ci,
        phase2_static_bb100: p2_st,
        phase2_adapt_bb100: p2_ad,
        static_shove_call_pct: st_sc_pct,
        adapt_shove_call_pct: ad_sc_pct,
        adapted_decision_pct: if tot_dec > 0 { 100.0 * tot_ad_dec as f64 / tot_dec as f64 } else { 0.0 },
    }
}

fn percentile_ms(samples: &[f64], p: f64) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let mut s = samples.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let idx = ((s.len() - 1) as f64 * p).round() as usize;
    s[idx.min(s.len() - 1)] * 1000.0
}

fn bench_served_hu_latency(hu_path: &Path, hands: usize, seed: u64) -> Value {
    let settings = r#"{"iterations": 400, "timeLimitMs": 2000}"#;
    let mut served_static = ServedSearch::open(hu_path, settings).expect("open static served");
    let mut served_adapt = ServedSearch::open(hu_path, settings).expect("open adaptive served");
    let cfg = HandConfig::new(SMALL_BLIND, BIG_BLIND, 0).expect("cfg");

    let run = |served: &mut ServedSearch, with_session: bool| -> (Vec<f64>, Vec<f64>, u64) {
        let mut deck_rng = PythonRandom::new(seed ^ 0x1234_5678);
        let mut bot_rng = PythonRandom::new(seed ^ 0x9999);
        let mut tracker = SessionTracker::for_table(2);
        let mut station = CallingStation;
        let mut all_s = Vec::new();
        let mut searched_s = Vec::new();
        let mut timeouts = 0u64;

        for h in 0..hands {
            let deck = shuffled_deck(&mut deck_rng);
            let mut state = start_hand(cfg, &[Some(10_000), Some(10_000)], h % 2, &deck).expect("start");
            served.new_hand();
            let mut words = bot_rng.state();
            while !state.is_over() {
                let seat = state.to_act.expect("actor");
                let view = seat_view(&state, seat);
                let action = if seat == 0 {
                    let req = if with_session {
                        json!({"view": view_document(&view), "rng": words, "session": tracker.snapshot(Some(&view))})
                    } else {
                        json!({"view": view_document(&view), "rng": words})
                    };
                    let ans: Value = serde_json::from_str(&served.act_json(&req.to_string()).expect("act")).unwrap();
                    let secs = ans["seconds"].as_f64().unwrap_or(0.0);
                    all_s.push(secs);
                    if ans["searched"].as_bool().unwrap_or(false) {
                        searched_s.push(secs);
                    }
                    timeouts = ans["stats"]["timed_out"].as_u64().unwrap_or(0);
                    words = serde_json::from_value(ans["rng"].clone()).unwrap();
                    bot_rng = PythonRandom::from_state(&words).unwrap();
                    let kind = match ans["action"]["kind"].as_str().unwrap() {
                        "fold" => ActionKind::Fold,
                        "check" => ActionKind::Check,
                        "call" => ActionKind::Call,
                        "bet" => ActionKind::Bet,
                        _ => ActionKind::Raise,
                    };
                    Action { kind, amount: ans["action"]["amount"].as_i64() }
                } else {
                    station.act(&view, &mut bot_rng).expect("station")
                };
                state = apply(&state, action).expect("apply");
            }
            tracker.observe_finished_hand(&state);
        }
        (all_s, searched_s, timeouts)
    };

    let (st_all, st_srch, st_to) = run(&mut served_static, false);
    let (ad_all, ad_srch, ad_to) = run(&mut served_adapt, true);

    json!({
        "hands": hands,
        "time_limit_ms": 2000,
        "static": {
            "decisions": st_all.len(),
            "searched": st_srch.len(),
            "all_p50_ms": round2(percentile_ms(&st_all, 0.50)),
            "all_p95_ms": round2(percentile_ms(&st_all, 0.95)),
            "searched_p50_ms": round2(percentile_ms(&st_srch, 0.50)),
            "searched_p95_ms": round2(percentile_ms(&st_srch, 0.95)),
            "searched_max_ms": round2(percentile_ms(&st_srch, 1.00)),
            "timeouts": st_to,
        },
        "adaptive": {
            "decisions": ad_all.len(),
            "searched": ad_srch.len(),
            "all_p50_ms": round2(percentile_ms(&ad_all, 0.50)),
            "all_p95_ms": round2(percentile_ms(&ad_all, 0.95)),
            "searched_p50_ms": round2(percentile_ms(&ad_srch, 0.50)),
            "searched_p95_ms": round2(percentile_ms(&ad_srch, 0.95)),
            "searched_max_ms": round2(percentile_ms(&ad_srch, 1.00)),
            "timeouts": ad_to,
        }
    })
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut hu_bundle = PathBuf::from("artifacts/models/hu-m1-s0-1024m/bundle");
    let mut six_bundle = PathBuf::from("artifacts/models/6max-s1-s0-3600m/bundle");
    let mut out_path = PathBuf::from("docs/evaluations/p9-15-safe-adaptation.json");
    let mut hu_sessions = 150usize;
    let mut hu_river_sessions = 40usize;
    let mut hu_iters = 100usize;
    let mut mw_sessions = 30usize;
    let mut mw_river_sessions = 20usize;
    let mut mw_hu_river_iters = 80usize;
    let mut mw_iters = 800usize;
    let mut bench_hands = 80usize;
    let mut threads = 3usize;
    let mut seed = 20261204u64;
    let mut filter: Option<String> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--filter" => {
                i += 1;
                filter = Some(args[i].clone());
            }
            "--hu-bundle" => {
                i += 1;
                hu_bundle = PathBuf::from(&args[i]);
            }
            "--six-bundle" => {
                i += 1;
                six_bundle = PathBuf::from(&args[i]);
            }
            "--out" => {
                i += 1;
                out_path = PathBuf::from(&args[i]);
            }
            "--hu-sessions" => {
                i += 1;
                hu_sessions = args[i].parse().expect("hu-sessions");
            }
            "--hu-river-sessions" => {
                i += 1;
                hu_river_sessions = args[i].parse().expect("hu-river-sessions");
            }
            "--hu-iters" => {
                i += 1;
                hu_iters = args[i].parse().expect("hu-iters");
            }
            "--mw-sessions" => {
                i += 1;
                mw_sessions = args[i].parse().expect("mw-sessions");
            }
            "--mw-river-sessions" => {
                i += 1;
                mw_river_sessions = args[i].parse().expect("mw-river-sessions");
            }
            "--mw-hu-river-iters" => {
                i += 1;
                mw_hu_river_iters = args[i].parse().expect("mw-hu-river-iters");
            }
            "--mw-iters" => {
                i += 1;
                mw_iters = args[i].parse().expect("mw-iters");
            }
            "--bench-hands" => {
                i += 1;
                bench_hands = args[i].parse().expect("bench-hands");
            }
            "--threads" => {
                i += 1;
                threads = args[i].parse().expect("threads");
            }
            "--seed" => {
                i += 1;
                seed = args[i].parse().expect("seed");
            }
            other => panic!("unknown arg: {other}"),
        }
        i += 1;
    }

    let started = Instant::now();
    println!("Loading HU bundle: {}", hu_bundle.display());
    let hu = Arc::new(ServingBundle::open(&hu_bundle, true).expect("open hu bundle"));
    println!("Loading 6-max bundle: {}", six_bundle.display());
    let six = Arc::new(ServingBundle::open(&six_bundle, true).expect("open 6max bundle"));

    // Warm the 169-class preflop equity table once before timing/parallel runs.
    let _ = rivermind_core::adaptive::preflop_equity_table();

    let hu_settings = SearchSettings { iterations: hu_iters, ..SearchSettings::default() };
    let mw_settings = MultiwaySearchSettings {
        hu_river_iterations: mw_hu_river_iters,
        multiway_iterations: mw_iters,
        preflop_shove_iterations: mw_iters,
        ..MultiwaySearchSettings::default()
    };

    let mut results = Vec::new();
    let print_row = |r: &MatchupSummary| {
        println!(
            "[{:4}] {:24} stack={:3}bb | static={:+7.2} | adapt={:+7.2} | delta={:+7.2} [{:+.2}, {:+.2}] | adapt%={:.1}%",
            r.format,
            r.name,
            r.stack_bb,
            r.static_bb100,
            r.adapt_bb100,
            r.delta_bb100,
            r.delta_ci95[0],
            r.delta_ci95[1],
            r.adapted_decision_pct
        );
        if let (Some(sc), Some(ac)) = (r.static_shove_call_pct, r.adapt_shove_call_pct) {
            println!("       shove call rate: static={sc:.1}% -> adaptive={ac:.1}%");
        }
        if let (Some(p1), Some(p1_ci), Some(p2), Some(p2_ci)) =
            (r.phase1_delta_bb100, r.phase1_delta_ci95, r.phase2_delta_bb100, r.phase2_delta_ci95)
        {
            println!(
                "       Phase 1 (15 wide shoves) delta={p1:+.2} [{:+.2}, {:+.2}] | Phase 2 (QQ+/AK only) delta={p2:+.2} [{:+.2}, {:+.2}] (static={:+.2}, adapt={:+.2})",
                p1_ci[0],
                p1_ci[1],
                p2_ci[0],
                p2_ci[1],
                r.phase2_static_bb100.unwrap_or(0.0),
                r.phase2_adapt_bb100.unwrap_or(0.0)
            );
        }
    };

    // 1. Heads-Up evaluations (exact live SearchPolicy river search)
    let hu_plan: [(&str, VillainKind, i64, usize, usize); 7] = [
        ("hu_shover_40bb", VillainKind::Shover, 40, hu_sessions, 30),
        ("hu_shover_100bb", VillainKind::Shover, 100, hu_sessions, 30),
        ("hu_shover_200bb", VillainKind::Shover, 200, hu_sessions, 30),
        ("hu_calling_station_100bb", VillainKind::CallingStation, 100, hu_river_sessions, 35),
        ("hu_nit_100bb", VillainKind::Nit, 100, (hu_sessions * 2).min(320), 50),
        ("hu_trap_switcher_100bb", VillainKind::TrapSwitcher(15), 100, hu_sessions, 45),
        ("hu_blueprint_100bb", VillainKind::Blueprint, 100, hu_river_sessions, 35),
    ];

    for (idx, (name, villain, stack_bb, sess, hps)) in hu_plan.into_iter().enumerate() {
        if filter.as_deref().is_some_and(|f| !name.contains(f)) {
            continue;
        }
        let r = evaluate_hu_matchup(
            &hu,
            name,
            villain,
            stack_bb,
            sess,
            hps,
            seed.wrapping_add((idx as u64 + 1) * 1000),
            threads,
            hu_settings,
        );
        print_row(&r);
        results.push(r);
    }

    // 2. 6-Max evaluations (MultiwaySearchPolicy)
    let mw_plan: [(&str, VillainKind, i64, usize, usize, bool); 7] = [
        ("6max_shover_40bb", VillainKind::Shover, 40, mw_sessions, 30, true),
        ("6max_shover_100bb", VillainKind::Shover, 100, mw_sessions, 30, true),
        ("6max_shover_200bb", VillainKind::Shover, 200, mw_sessions, 30, true),
        ("6max_calling_station_100bb", VillainKind::CallingStation, 100, mw_river_sessions, 30, false),
        ("6max_nit_100bb", VillainKind::Nit, 100, mw_sessions, 40, false),
        ("6max_trap_switcher_100bb", VillainKind::TrapSwitcher(15), 100, mw_sessions, 45, true),
        ("6max_blueprint_100bb", VillainKind::Blueprint, 100, mw_river_sessions, 30, false),
    ];

    for (idx, (name, villain, stack_bb, sess, hps, one_v)) in mw_plan.into_iter().enumerate() {
        if filter.as_deref().is_some_and(|f| !name.contains(f)) {
            continue;
        }
        let r = evaluate_6max_matchup(
            &six,
            name,
            villain,
            stack_bb,
            sess,
            hps,
            one_v,
            seed.wrapping_add((idx as u64 + 20) * 1000),
            threads,
            mw_settings,
        );
        print_row(&r);
        results.push(r);
    }

    // 3. Serving latency benchmark (ServedSearch::act_json with vs without session)
    let latency = if filter.is_none() || filter.as_deref() == Some("latency") {
        let l = bench_served_hu_latency(&hu_bundle, bench_hands, seed);
        println!("ServedSearch latency benchmark: {l}");
        l
    } else {
        json!({})
    };

    let elapsed = started.elapsed().as_secs_f64();
    let cfg_def = AdaptConfig::default();
    let doc = json!({
        "kind": "rivermind-p9-15-safe-adaptation",
        "seed": seed,
        "threads": threads,
        "elapsed_seconds": round2(elapsed),
        "hu_bundle": hu_bundle.display().to_string(),
        "six_bundle": six_bundle.display().to_string(),
        "search_settings": {
            "hu_river_iterations": hu_iters,
            "mw_hu_river_iterations": mw_hu_river_iters,
            "mw_iterations": mw_iters,
            "served_bench_hu_iterations": 400,
        },
        "adapt_config": {
            "max_range_blend": cfg_def.max_range_blend,
            "max_rnr_eps": cfg_def.max_rnr_eps,
            "max_kl_nats": cfg_def.max_kl_nats,
            "shove_safety_floor": cfg_def.shove_safety_floor,
        },
        "results": results.iter().map(MatchupSummary::to_json).collect::<Vec<_>>(),
        "latency": latency,
    });
    if let Some(parent) = out_path.parent() {
        fs::create_dir_all(parent).expect("create out dir");
    }
    fs::write(&out_path, serde_json::to_string_pretty(&doc).expect("json")).expect("write out");
    println!("Wrote {} in {:.1}s", out_path.display(), elapsed);
}
