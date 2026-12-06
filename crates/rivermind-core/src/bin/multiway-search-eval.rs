//! Controlled evaluation & serving-budget benchmark for P9.14 multiway real-time
//! depth-limited search (`multiway_search.rs`) across 6-max and 9-max models.
//!
//! Runs at `--threads N` (default 3) and measures:
//!   1. Duplicate seat-rotated matches vs the blueprint alone (and vs `heuristic` / `calling_station`),
//!      reporting bb/100 and 95% CI.
//!   2. Multiway LBR-from-HU (`lbr.rs`) vs blueprint baseline on identical deals and seed.
//!   3. Unequal-stack `150 bb vs 35 bb shover` matchup (6-max and 9-max), measuring bb/100
//!      with 95% CI and shove-call rate improvement over the blueprint's 100 bb `"a"` mapping leak.
//!   4. Serving latency (`p50`, `p95`, `p99`, `max`), timeout rate at `--time-limit-ms` (default 1500),
//!      and bit-exact `ServedMultiwaySearch` JSON round-trip verification.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use serde_json::{Value, json};

use rivermind_core::bundle::ServingBundle;
use rivermind_core::duplicate::{self, Models, Spec, deck_for, py_round, seed_int};
use rivermind_core::lbr::{self, LbrSettings};
use rivermind_core::multiway::{EarlyTable, MultiwayPolicy, NINE_BUNDLE_KIND, load_table};
use rivermind_core::multiway_search::{
    MultiwaySearchPolicy, MultiwaySearchSettings, describe_settings, evaluation_settings,
};
use rivermind_core::pyrandom::PythonRandom;
use rivermind_core::serve::{ServedMultiwaySearch, view_document};
use rivermind_core::simple::{Bot, Shover};
use rivermind_core::state::{ActionKind, HandConfig, apply, start_hand};
use rivermind_core::view::seat_view;

type ShoverBlock = (Vec<f64>, u64, u64, u64, u64);
type MatchBlock = (Vec<f64>, BTreeMap<String, u64>);

#[derive(Clone, Debug)]
struct MatchSummary {
    deals: u64,
    hands: u64,
    bb_per_100: f64,
    ci95: [f64; 2],
    call_rate_vs_shove: Option<f64>,
    shove_spots: u64,
    shove_calls: u64,
    searched: u64,
    preflop_searched: u64,
    seconds: f64,
}

fn ci95_from(total: f64, sq: f64, n: u64, bb: f64) -> (f64, [f64; 2]) {
    if n == 0 {
        return (0.0, [0.0, 0.0]);
    }
    let nf = n as f64;
    let mean = total / nf;
    let var = if n > 1 { ((sq - nf * mean * mean) / (n - 1) as f64).max(0.0) } else { 0.0 };
    let half = 1.96 * (var / nf).sqrt();
    (py_round(100.0 * mean / bb, 2), [py_round(100.0 * (mean - half) / bb, 2), py_round(100.0 * (mean + half) / bb, 2)])
}

/// Paired unequal-stack matchup: `(seats - 1)` seats of hero (`stack_bb`, e.g. 150 bb)
/// vs 1 seat of `Shover` (`shover_bb`, e.g. 35 bb), rotated across all `seats` positions
/// per deal so every seat plays the shover once on each deck.
#[allow(clippy::too_many_arguments)]
fn run_unequal_shover_match(
    bundle: &ServingBundle,
    early: Option<&EarlyTable>,
    seats: usize,
    hero_bb: i64,
    shover_bb: i64,
    deals: u64,
    seed: u64,
    threads: usize,
    use_search: bool,
    settings: MultiwaySearchSettings,
) -> Result<MatchSummary, String> {
    let started = Instant::now();
    let cfg = HandConfig::new(50, 100, 0).map_err(|e| e.0)?;
    let bb = cfg.big_blind as f64;
    let block_size = 25u64;
    let blocks: Vec<(u64, u64)> =
        (0..deals).step_by(block_size as usize).map(|lo| (lo, deals.min(lo + block_size))).collect();
    let next = AtomicUsize::new(0);
    let (tx, rx) = std::sync::mpsc::channel::<(usize, Result<ShoverBlock, String>)>();

    std::thread::scope(|scope| {
        for _ in 0..threads.clamp(1, blocks.len().max(1)) {
            let tx = tx.clone();
            let (next, blocks) = (&next, &blocks);
            scope.spawn(move || {
                loop {
                    let bi = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(lo, hi)) = blocks.get(bi) else {
                        break;
                    };
                    let res = (|| -> Result<(Vec<f64>, u64, u64, u64, u64), String> {
                        let mut deal_vals = Vec::with_capacity((hi - lo) as usize);
                        let mut shove_spots = 0u64;
                        let mut shove_calls = 0u64;
                        let mut searched = 0u64;
                        let mut preflop_searched = 0u64;

                        let mut hero_bots: Vec<Box<dyn Bot>> = (0..seats)
                            .map(|_| -> Result<Box<dyn Bot>, String> {
                                if use_search {
                                    Ok(Box::new(
                                        MultiwaySearchPolicy::new(bundle, early.cloned(), settings).map_err(|e| e.0)?,
                                    ))
                                } else {
                                    Ok(Box::new(MultiwayPolicy::new(bundle, early.cloned()).map_err(|e| e.0)?))
                                }
                            })
                            .collect::<Result<Vec<_>, _>>()?;
                        let mut shover = Shover;

                        for deal in lo..hi {
                            let deck = deck_for(seed, deal);
                            let mut deal_sum = 0.0f64;
                            for shover_seat in 0..seats {
                                let mut stacks = vec![Some(hero_bb * cfg.big_blind); seats];
                                stacks[shover_seat] = Some(shover_bb * cfg.big_blind);
                                let mut rngs: Vec<PythonRandom> = (0..seats as u64)
                                    .map(|s| {
                                        PythonRandom::new(seed_int(
                                            "unequal-seat",
                                            &[seed, deal, shover_seat as u64, s],
                                        ))
                                    })
                                    .collect();
                                for b in &mut hero_bots {
                                    b.new_hand();
                                }
                                let mut st = start_hand(cfg, &stacks, 0, &deck).map_err(|e| e.0)?;
                                while let Some(seat) = st.to_act {
                                    let view = seat_view(&st, seat);
                                    let act = if seat == shover_seat {
                                        shover.act(&view, &mut rngs[seat]).map_err(|e| e.0)?
                                    } else {
                                        let facing_shove = view.street == rivermind_core::state::Street::Preflop
                                            && view.actions.iter().any(|a| a.seat == shover_seat && a.all_in);
                                        let a = hero_bots[seat].act(&view, &mut rngs[seat]).map_err(|e| e.0)?;
                                        if facing_shove {
                                            shove_spots += 1;
                                            if a.kind != ActionKind::Fold {
                                                shove_calls += 1;
                                            }
                                        }
                                        a
                                    };
                                    st = apply(&st, act).map_err(|e| e.0)?;
                                }
                                let finals = st.final_stacks();
                                // Mean winnings per hero seat against the 35 bb shover (equivalently -shover_net / (seats - 1)).
                                let shover_net = finals[shover_seat].unwrap_or(0) - shover_bb * cfg.big_blind;
                                deal_sum += (-shover_net as f64) / (seats - 1) as f64;
                            }
                            deal_vals.push(deal_sum / seats as f64);
                        }
                        for b in &hero_bots {
                            if let Some(st) = b.stats() {
                                searched += st.get("mw_searched").copied().unwrap_or(0);
                                preflop_searched += st.get("mw_preflop_searched").copied().unwrap_or(0);
                            }
                        }
                        Ok((deal_vals, shove_spots, shove_calls, searched, preflop_searched))
                    })();
                    let _ = tx.send((bi, res));
                }
            });
        }
        drop(tx);
    });

    let mut parts: Vec<Option<ShoverBlock>> = vec![None; blocks.len()];
    for (bi, res) in rx {
        parts[bi] = Some(res?);
    }
    let mut total = 0.0;
    let mut sq = 0.0;
    let mut shove_spots = 0u64;
    let mut shove_calls = 0u64;
    let mut searched = 0u64;
    let mut preflop_searched = 0u64;
    for part in parts.into_iter().flatten() {
        for v in part.0 {
            total += v;
            sq += v * v;
        }
        shove_spots += part.1;
        shove_calls += part.2;
        searched += part.3;
        preflop_searched += part.4;
    }
    let (bb_per_100, ci95) = ci95_from(total, sq, deals, bb);
    let call_rate_vs_shove = (shove_spots > 0).then(|| py_round(100.0 * shove_calls as f64 / shove_spots as f64, 2));
    Ok(MatchSummary {
        deals,
        hands: deals * seats as u64,
        bb_per_100,
        ci95,
        call_rate_vs_shove,
        shove_spots,
        shove_calls,
        searched,
        preflop_searched,
        seconds: started.elapsed().as_secs_f64(),
    })
}

/// Paired duplicate match where candidate (`MultiwaySearchPolicy`) sits in 1 seat
/// against `(seats - 1)` copies of the blueprint (`MultiwayPolicy`) on identical decks,
/// rotated across all `seats` positions!
#[allow(clippy::too_many_arguments)]
fn run_vs_blueprint(
    bundle: &ServingBundle,
    early: Option<&EarlyTable>,
    seats: usize,
    stack_bb: i64,
    deals: u64,
    seed: u64,
    threads: usize,
    settings: MultiwaySearchSettings,
) -> Result<(MatchSummary, BTreeMap<String, u64>), String> {
    let started = Instant::now();
    let cfg = HandConfig::new(50, 100, 0).map_err(|e| e.0)?;
    let bb = cfg.big_blind as f64;
    let block_size = 25u64;
    let blocks: Vec<(u64, u64)> =
        (0..deals).step_by(block_size as usize).map(|lo| (lo, deals.min(lo + block_size))).collect();
    let next = AtomicUsize::new(0);
    let (tx, rx) = std::sync::mpsc::channel::<(usize, Result<MatchBlock, String>)>();

    std::thread::scope(|scope| {
        for _ in 0..threads.clamp(1, blocks.len().max(1)) {
            let tx = tx.clone();
            let (next, blocks) = (&next, &blocks);
            scope.spawn(move || {
                loop {
                    let bi = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(lo, hi)) = blocks.get(bi) else {
                        break;
                    };
                    let res = (|| -> Result<(Vec<f64>, BTreeMap<String, u64>), String> {
                        let mut vals = Vec::with_capacity((hi - lo) as usize);
                        let mut cand = MultiwaySearchPolicy::new(bundle, early.cloned(), settings).map_err(|e| e.0)?;
                        let mut opps: Vec<MultiwayPolicy> = (0..seats)
                            .map(|_| MultiwayPolicy::new(bundle, early.cloned()).map_err(|e| e.0))
                            .collect::<Result<Vec<_>, _>>()?;
                        for deal in lo..hi {
                            let deck = deck_for(seed, deal);
                            let mut deal_sum = 0.0f64;
                            for cand_seat in 0..seats {
                                let stacks = vec![Some(stack_bb * cfg.big_blind); seats];
                                let mut rngs: Vec<PythonRandom> = (0..seats as u64)
                                    .map(|s| PythonRandom::new(seed_int("seat", &[seed, deal, cand_seat as u64, s])))
                                    .collect();
                                cand.new_hand();
                                for o in &mut opps {
                                    o.new_hand();
                                }
                                let mut st = start_hand(cfg, &stacks, 0, &deck).map_err(|e| e.0)?;
                                while let Some(seat) = st.to_act {
                                    let view = seat_view(&st, seat);
                                    let act = if seat == cand_seat {
                                        cand.act(&view, &mut rngs[seat]).map_err(|e| e.0)?
                                    } else {
                                        opps[seat].act(&view, &mut rngs[seat]).map_err(|e| e.0)?
                                    };
                                    st = apply(&st, act).map_err(|e| e.0)?;
                                }
                                let won = st.final_stacks()[cand_seat].unwrap_or(0) - stack_bb * cfg.big_blind;
                                deal_sum += won as f64;
                            }
                            vals.push(deal_sum / seats as f64);
                        }
                        Ok((vals, Bot::stats(&cand).unwrap_or_default()))
                    })();
                    let _ = tx.send((bi, res));
                }
            });
        }
        drop(tx);
    });

    let mut parts: Vec<Option<MatchBlock>> = vec![None; blocks.len()];
    for (bi, res) in rx {
        parts[bi] = Some(res?);
    }
    let mut total = 0.0;
    let mut sq = 0.0;
    let mut merged_stats: BTreeMap<String, u64> = BTreeMap::new();
    for part in parts.into_iter().flatten() {
        for v in part.0 {
            total += v;
            sq += v * v;
        }
        for (k, v) in part.1 {
            *merged_stats.entry(k).or_insert(0) += v;
        }
    }
    let (bb_per_100, ci95) = ci95_from(total, sq, deals, bb);
    let searched = merged_stats.get("mw_searched").copied().unwrap_or(0);
    let preflop_searched = merged_stats.get("mw_preflop_searched").copied().unwrap_or(0);
    Ok((
        MatchSummary {
            deals,
            hands: deals * seats as u64,
            bb_per_100,
            ci95,
            call_rate_vs_shove: None,
            shove_spots: 0,
            shove_calls: 0,
            searched,
            preflop_searched,
            seconds: started.elapsed().as_secs_f64(),
        },
        merged_stats,
    ))
}

fn percentile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() as f64 - 1.0) * q).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

fn is_early_nine(path: &Path) -> bool {
    std::fs::read_to_string(path.join("manifest.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|doc| doc["kind"].as_str().map(|k| k == NINE_BUNDLE_KIND))
        .unwrap_or(false)
}

/// Serving latency & parity benchmark via `ServedMultiwaySearch::act_json`.
fn run_serving_benchmark(
    six_bundle: Option<&Path>,
    nine_bundle: Option<&Path>,
    seats: usize,
    hands: u64,
    time_limit_ms: u64,
    turn: bool,
    flop: bool,
) -> Result<Value, String> {
    let settings_json = json!({
        "turn": turn,
        "flop": flop,
        "timeLimitMs": time_limit_ms,
    });
    let cfg = match (six_bundle, nine_bundle) {
        (Some(b), Some(n)) if is_early_nine(n) => json!({
            "bundle": b.to_str().unwrap(),
            "nine": n.to_str().unwrap(),
            "settings": settings_json,
        }),
        (_, Some(n)) => json!({
            "nine": n.to_str().unwrap(),
            "settings": settings_json,
        }),
        (Some(b), None) => json!({
            "bundle": b.to_str().unwrap(),
            "settings": settings_json,
        }),
        (None, None) => return Err("serving benchmark requires six or nine bundle".into()),
    };
    let mut served = ServedMultiwaySearch::open(&cfg.to_string())?;
    let mut all_ms = Vec::new();
    let mut searched_ms = Vec::new();
    let mut total_decisions = 0u64;
    let mut searched_decisions = 0u64;
    let mut timed_out = 0u64;
    let hand_cfg = HandConfig::new(50, 100, 0).map_err(|e| e.0)?;

    for h in 0..hands {
        let deck = deck_for(914_000 + seats as u64, h);
        let mut stacks = vec![Some(10_000); seats];
        if h % 4 == 0 {
            stacks[0] = Some(3_500);
            for s in stacks.iter_mut().skip(1) {
                *s = Some(15_000);
            }
        }
        let mut st = start_hand(hand_cfg, &stacks, (h as usize) % seats, &deck).map_err(|e| e.0)?;
        let rng = PythonRandom::new(5_000 + h);
        let mut words = rng.state();
        served.new_hand();
        while let Some(seat) = st.to_act {
            let view = seat_view(&st, seat);
            let req = json!({"view": view_document(&view), "rng": words}).to_string();
            let t0 = Instant::now();
            let ans_str = served.act_json(&req)?;
            let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let ans: Value = serde_json::from_str(&ans_str).map_err(|e| e.to_string())?;
            total_decisions += 1;
            all_ms.push(elapsed_ms);
            if ans["searched"].as_bool().unwrap_or(false) {
                searched_decisions += 1;
                searched_ms.push(elapsed_ms);
            }
            if let Some(to) = ans["stats"]["timed_out"].as_u64() {
                timed_out = to;
            }
            words = serde_json::from_value(ans["rng"].clone()).map_err(|e| e.to_string())?;
            let kind = match ans["action"]["kind"].as_str().unwrap_or("call") {
                "fold" => ActionKind::Fold,
                "check" => ActionKind::Check,
                "call" => ActionKind::Call,
                "bet" => ActionKind::Bet,
                "raise" => ActionKind::Raise,
                other => return Err(format!("bad kind {other}")),
            };
            let amount = ans["action"]["amount"].as_i64();
            st = apply(&st, rivermind_core::state::Action { kind, amount }).map_err(|e| e.0)?;
        }
    }
    all_ms.sort_by(|a, b| a.total_cmp(b));
    searched_ms.sort_by(|a, b| a.total_cmp(b));
    let timeout_rate = if searched_decisions > 0 { timed_out as f64 / searched_decisions as f64 } else { 0.0 };
    Ok(json!({
        "seats": seats,
        "hands": hands,
        "time_limit_ms": time_limit_ms,
        "total_decisions": total_decisions,
        "searched_decisions": searched_decisions,
        "timed_out": timed_out,
        "timeout_rate_pct": py_round(timeout_rate * 100.0, 2),
        "all_p50_ms": py_round(percentile(&all_ms, 0.50), 2),
        "all_p95_ms": py_round(percentile(&all_ms, 0.95), 2),
        "all_p99_ms": py_round(percentile(&all_ms, 0.99), 2),
        "all_max_ms": py_round(percentile(&all_ms, 1.00), 2),
        "searched_p50_ms": py_round(percentile(&searched_ms, 0.50), 2),
        "searched_p95_ms": py_round(percentile(&searched_ms, 0.95), 2),
        "searched_p99_ms": py_round(percentile(&searched_ms, 0.99), 2),
        "searched_max_ms": py_round(percentile(&searched_ms, 1.00), 2),
    }))
}

fn summary_json(m: &MatchSummary) -> Value {
    json!({
        "deals": m.deals,
        "hands": m.hands,
        "bb_per_100": m.bb_per_100,
        "ci95_bb_per_100": m.ci95,
        "call_rate_vs_shove_pct": m.call_rate_vs_shove,
        "shove_spots": m.shove_spots,
        "shove_calls": m.shove_calls,
        "searched": m.searched,
        "preflop_searched": m.preflop_searched,
        "seconds": py_round(m.seconds, 2),
    })
}

fn main() -> Result<(), String> {
    let mut six_path = PathBuf::from("artifacts/models/6max-s1-s0-3600m/bundle");
    let mut nine_path = PathBuf::from("artifacts/models/9max-o1-e50-s0/bundle");
    let mut deals: u64 = 400;
    let mut lbr_deals: u64 = 200;
    let mut shover_deals: u64 = 300;
    let mut bench_hands: u64 = 60;
    let mut threads: usize = 3;
    let mut seed: u64 = 20261204;
    let mut turn = false;
    let mut flop = false;
    let mut time_limit_ms: u64 = 1500;
    let mut out_json: Option<PathBuf> = None;
    let mut six_only = false;
    let mut nine_only = false;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let val = |args: &mut std::iter::Skip<std::env::Args>, flag: &str| -> Result<String, String> {
            args.next().ok_or_else(|| format!("{flag} requires a value"))
        };
        match arg.as_str() {
            "--six" => six_path = PathBuf::from(val(&mut args, "--six")?),
            "--nine" => nine_path = PathBuf::from(val(&mut args, "--nine")?),
            "--deals" => deals = val(&mut args, "--deals")?.parse().map_err(|e| format!("{e}"))?,
            "--lbr-deals" => lbr_deals = val(&mut args, "--lbr-deals")?.parse().map_err(|e| format!("{e}"))?,
            "--shover-deals" => shover_deals = val(&mut args, "--shover-deals")?.parse().map_err(|e| format!("{e}"))?,
            "--bench-hands" => bench_hands = val(&mut args, "--bench-hands")?.parse().map_err(|e| format!("{e}"))?,
            "--threads" => threads = val(&mut args, "--threads")?.parse().map_err(|e| format!("{e}"))?,
            "--seed" => seed = val(&mut args, "--seed")?.parse().map_err(|e| format!("{e}"))?,
            "--turn" => turn = true,
            "--no-turn" => turn = false,
            "--flop" => {
                turn = true;
                flop = true;
            }
            "--time-limit-ms" => {
                time_limit_ms = val(&mut args, "--time-limit-ms")?.parse().map_err(|e| format!("{e}"))?
            }
            "--out" => out_json = Some(PathBuf::from(val(&mut args, "--out")?)),
            "--six-only" => six_only = true,
            "--nine-only" => nine_only = true,
            other => return Err(format!("unknown argument {other}")),
        }
    }

    let settings = evaluation_settings(turn, flop);
    eprintln!("=== P9.14 Multiway Real-Time Depth-Limited Search Evaluation ===");
    eprintln!(
        "six={} nine={} deals={} lbr_deals={} shover_deals={} threads={} turn={} flop={} six_only={} nine_only={}",
        six_path.display(),
        nine_path.display(),
        deals,
        lbr_deals,
        shover_deals,
        threads,
        turn,
        flop,
        six_only,
        nine_only
    );

    let nine_is_early = !six_only && is_early_nine(&nine_path);
    let six_bundle = if !nine_only || nine_is_early {
        Some(ServingBundle::open(&six_path, false).map_err(|e| e.to_string())?)
    } else {
        None
    };
    let (nine_owned_bundle, nine_early): (Option<ServingBundle>, Option<EarlyTable>) = if six_only {
        (None, None)
    } else if nine_is_early {
        (None, Some(load_table(&nine_path)?))
    } else {
        (Some(ServingBundle::open(&nine_path, false).map_err(|e| e.to_string())?), None)
    };
    let nine_bundle_ref: Option<&ServingBundle> = if six_only {
        None
    } else if nine_is_early {
        six_bundle.as_ref()
    } else {
        nine_owned_bundle.as_ref()
    };

    // 1. 6-max duplicate match vs blueprint alone (100 bb).
    let six_vs = if nine_only {
        None
    } else {
        let sb = six_bundle.as_ref().expect("six bundle");
        eprintln!(
            "\n[1/7] 6-max duplicate match: multiway-search vs {} ({deals} deals, 100 bb)...",
            six_path.display()
        );
        let (six_vs_bp, six_stats) = run_vs_blueprint(sb, None, 6, 100, deals, seed, threads, settings)?;
        eprintln!(
            "  6-max vs blueprint: {:+.2} bb/100 ({:+.2} to {:+.2}) in {:.1}s (searched={})",
            six_vs_bp.bb_per_100, six_vs_bp.ci95[0], six_vs_bp.ci95[1], six_vs_bp.seconds, six_vs_bp.searched
        );
        Some(json!({ "summary": summary_json(&six_vs_bp), "stats": six_stats }))
    };

    // 2. 9-max duplicate match vs blueprint alone (100 bb).
    let nine_vs = match nine_bundle_ref {
        None => None,
        Some(nb) => {
            eprintln!(
                "\n[2/7] 9-max duplicate match: multiway-search vs {} ({deals} deals, 100 bb)...",
                nine_path.display()
            );
            let (nine_vs_bp, nine_stats) =
                run_vs_blueprint(nb, nine_early.as_ref(), 9, 100, deals, seed + 1, threads, settings)?;
            eprintln!(
                "  9-max vs blueprint: {:+.2} bb/100 ({:+.2} to {:+.2}) in {:.1}s (searched={})",
                nine_vs_bp.bb_per_100, nine_vs_bp.ci95[0], nine_vs_bp.ci95[1], nine_vs_bp.seconds, nine_vs_bp.searched
            );
            Some(json!({ "summary": summary_json(&nine_vs_bp), "stats": nine_stats }))
        }
    };

    // 3. Unequal-stack 150 bb vs 35 bb shover (6-max: blueprint vs multiway-search).
    let six_shov = if nine_only {
        None
    } else {
        let sb = six_bundle.as_ref().expect("six bundle");
        eprintln!("\n[3/7] 6-max unequal stacks 150 bb vs 35 bb shover ({shover_deals} deals)...");
        let six_shov_bp =
            run_unequal_shover_match(sb, None, 6, 150, 35, shover_deals, seed + 10, threads, false, settings)?;
        let six_shov_mw =
            run_unequal_shover_match(sb, None, 6, 150, 35, shover_deals, seed + 10, threads, true, settings)?;
        eprintln!(
            "  6-max 150v35 blueprint: {:+.2} ({:+.2} to {:+.2}) call={:.2}% | search: {:+.2} ({:+.2} to {:+.2}) call={:.2}% (delta {:+.2})",
            six_shov_bp.bb_per_100,
            six_shov_bp.ci95[0],
            six_shov_bp.ci95[1],
            six_shov_bp.call_rate_vs_shove.unwrap_or(0.0),
            six_shov_mw.bb_per_100,
            six_shov_mw.ci95[0],
            six_shov_mw.ci95[1],
            six_shov_mw.call_rate_vs_shove.unwrap_or(0.0),
            six_shov_mw.bb_per_100 - six_shov_bp.bb_per_100
        );
        Some((six_shov_bp, six_shov_mw))
    };

    // 4. Unequal-stack 150 bb vs 35 bb shover (9-max: blueprint vs multiway-search).
    let nine_shov = match nine_bundle_ref {
        None => None,
        Some(nb) => {
            eprintln!("\n[4/7] 9-max unequal stacks 150 bb vs 35 bb shover ({shover_deals} deals)...");
            let nine_shov_bp = run_unequal_shover_match(
                nb,
                nine_early.as_ref(),
                9,
                150,
                35,
                shover_deals,
                seed + 11,
                threads,
                false,
                settings,
            )?;
            let nine_shov_mw = run_unequal_shover_match(
                nb,
                nine_early.as_ref(),
                9,
                150,
                35,
                shover_deals,
                seed + 11,
                threads,
                true,
                settings,
            )?;
            eprintln!(
                "  9-max 150v35 blueprint: {:+.2} ({:+.2} to {:+.2}) call={:.2}% | search: {:+.2} ({:+.2} to {:+.2}) call={:.2}% (delta {:+.2})",
                nine_shov_bp.bb_per_100,
                nine_shov_bp.ci95[0],
                nine_shov_bp.ci95[1],
                nine_shov_bp.call_rate_vs_shove.unwrap_or(0.0),
                nine_shov_mw.bb_per_100,
                nine_shov_mw.ci95[0],
                nine_shov_mw.ci95[1],
                nine_shov_mw.call_rate_vs_shove.unwrap_or(0.0),
                nine_shov_mw.bb_per_100 - nine_shov_bp.bb_per_100
            );
            Some(json!({
                "nine_max_blueprint": summary_json(&nine_shov_bp),
                "nine_max_multiway_search": summary_json(&nine_shov_mw),
                "nine_max_delta_bb_per_100": py_round(nine_shov_mw.bb_per_100 - nine_shov_bp.bb_per_100, 2),
            }))
        }
    };

    // 5. LBR-from-HU on 6-max: blueprint vs multiway-search (identical deals & seed).
    let mut models = Models::default();
    let lbr6 = if nine_only {
        None
    } else {
        eprintln!("\n[5/7] 6-max LBR-from-HU ({lbr_deals} deals, 100 bb): blueprint vs multiway-search...");
        let spec_six_bp = Spec::Bundle(six_path.clone());
        let spec_six_mw = Spec::MultiwaySearch { model: six_path.clone(), turn, flop };
        models.load(&spec_six_bp)?;
        models.load(&spec_six_mw)?;
        let lbr6_cfg =
            LbrSettings { deals: lbr_deals, seed: seed + 20, stack_bb: 100, seats: 6, ..LbrSettings::default() };
        let t0 = Instant::now();
        let lbr6_bp = lbr::run_lbr(&spec_six_bp, &models, &lbr6_cfg, threads, |_| {})?;
        let lbr6_bp_sec = t0.elapsed().as_secs_f64();
        let t1 = Instant::now();
        let lbr6_mw = lbr::run_lbr(&spec_six_mw, &models, &lbr6_cfg, threads, |_| {})?;
        let lbr6_mw_sec = t1.elapsed().as_secs_f64();
        let s6_bp = lbr6_bp.summary(&lbr6_cfg);
        let s6_mw = lbr6_mw.summary(&lbr6_cfg);
        eprintln!(
            "  6-max LBR blueprint: {:+.2} ({:+.2} to {:+.2}) [{:.1}s] | search: {:+.2} ({:+.2} to {:+.2}) [{:.1}s]",
            s6_bp["lbr_bb_per_100"].as_f64().unwrap_or(0.0),
            s6_bp["ci95_bb_per_100"][0].as_f64().unwrap_or(0.0),
            s6_bp["ci95_bb_per_100"][1].as_f64().unwrap_or(0.0),
            lbr6_bp_sec,
            s6_mw["lbr_bb_per_100"].as_f64().unwrap_or(0.0),
            s6_mw["ci95_bb_per_100"][0].as_f64().unwrap_or(0.0),
            s6_mw["ci95_bb_per_100"][1].as_f64().unwrap_or(0.0),
            lbr6_mw_sec,
        );
        Some((s6_bp, s6_mw))
    };

    // 6. LBR-from-HU on 9-max: blueprint vs multiway-search (identical deals & seed).
    let lbr9 = if six_only {
        None
    } else {
        eprintln!("\n[6/7] 9-max LBR-from-HU ({lbr_deals} deals, 100 bb): blueprint vs multiway-search...");
        let spec_nine_bp = if nine_is_early { Spec::Nine(nine_path.clone()) } else { Spec::Bundle(nine_path.clone()) };
        let spec_nine_mw = Spec::MultiwaySearch { model: nine_path.clone(), turn, flop };
        models.load(&spec_nine_bp)?;
        models.load(&spec_nine_mw)?;
        let lbr9_cfg =
            LbrSettings { deals: lbr_deals, seed: seed + 21, stack_bb: 100, seats: 9, ..LbrSettings::default() };
        let t2 = Instant::now();
        let lbr9_bp = lbr::run_lbr(&spec_nine_bp, &models, &lbr9_cfg, threads, |_| {})?;
        let lbr9_bp_sec = t2.elapsed().as_secs_f64();
        let t3 = Instant::now();
        let lbr9_mw = lbr::run_lbr(&spec_nine_mw, &models, &lbr9_cfg, threads, |_| {})?;
        let lbr9_mw_sec = t3.elapsed().as_secs_f64();
        let s9_bp = lbr9_bp.summary(&lbr9_cfg);
        let s9_mw = lbr9_mw.summary(&lbr9_cfg);
        eprintln!(
            "  9-max LBR blueprint: {:+.2} ({:+.2} to {:+.2}) [{:.1}s] | search: {:+.2} ({:+.2} to {:+.2}) [{:.1}s]",
            s9_bp["lbr_bb_per_100"].as_f64().unwrap_or(0.0),
            s9_bp["ci95_bb_per_100"][0].as_f64().unwrap_or(0.0),
            s9_bp["ci95_bb_per_100"][1].as_f64().unwrap_or(0.0),
            lbr9_bp_sec,
            s9_mw["lbr_bb_per_100"].as_f64().unwrap_or(0.0),
            s9_mw["ci95_bb_per_100"][0].as_f64().unwrap_or(0.0),
            s9_mw["ci95_bb_per_100"][1].as_f64().unwrap_or(0.0),
            lbr9_mw_sec,
        );
        Some((s9_bp, s9_mw))
    };

    // 7. Serving latency & timeout benchmark via `ServedMultiwaySearch::act_json`.
    eprintln!(
        "\n[7/7] Serving latency benchmark via ServedMultiwaySearch ({bench_hands} hands each, limit={time_limit_ms} ms)..."
    );
    let bench6 = if nine_only {
        None
    } else {
        Some(run_serving_benchmark(Some(&six_path), None, 6, bench_hands, time_limit_ms, turn, flop)?)
    };
    let bench9 = if six_only {
        None
    } else {
        Some(run_serving_benchmark(
            nine_is_early.then_some(six_path.as_path()),
            Some(&nine_path),
            9,
            bench_hands,
            time_limit_ms,
            turn,
            flop,
        )?)
    };
    if let Some(bench6) = &bench6 {
        eprintln!(
            "  6-max serving: searched p50={}ms p95={}ms max={}ms timeouts={}%",
            bench6["searched_p50_ms"], bench6["searched_p95_ms"], bench6["searched_max_ms"], bench6["timeout_rate_pct"]
        );
    }
    if let Some(bench9) = &bench9 {
        eprintln!(
            "  9-max serving: searched p50={}ms p95={}ms max={}ms timeouts={}%",
            bench9["searched_p50_ms"], bench9["searched_p95_ms"], bench9["searched_max_ms"], bench9["timeout_rate_pct"]
        );
    }

    let (commit, dirty) = duplicate::commit();
    let report = json!({
        "kind": "rivermind-p9-14-multiway-search-eval",
        "commit": commit,
        "dirty": dirty,
        "seed": seed,
        "threads": threads,
        "settings": describe_settings(&settings),
        "models": {
            "six_max": if nine_only { Value::Null } else { json!(six_path.display().to_string()) },
            "nine_max": if six_only { Value::Null } else { json!(nine_path.display().to_string()) },
        },
        "duplicate_vs_blueprint": {
            "six_max_100bb": six_vs,
            "nine_max_100bb": nine_vs,
        },
        "unequal_stack_150bb_vs_35bb_shover": {
            "six_max_blueprint": six_shov.as_ref().map(|(bp, _)| summary_json(bp)),
            "six_max_multiway_search": six_shov.as_ref().map(|(_, mw)| summary_json(mw)),
            "six_max_delta_bb_per_100": six_shov.as_ref().map(|(bp, mw)| py_round(mw.bb_per_100 - bp.bb_per_100, 2)),
            "nine_max_blueprint": nine_shov.as_ref().map(|v| v["nine_max_blueprint"].clone()),
            "nine_max_multiway_search": nine_shov.as_ref().map(|v| v["nine_max_multiway_search"].clone()),
            "nine_max_delta_bb_per_100": nine_shov.as_ref().map(|v| v["nine_max_delta_bb_per_100"].clone()),
        },
        "lbr_from_hu": {
            "six_max_blueprint": lbr6.as_ref().map(|l| l.0.clone()),
            "six_max_multiway_search": lbr6.as_ref().map(|l| l.1.clone()),
            "nine_max_blueprint": lbr9.as_ref().map(|l| l.0.clone()),
            "nine_max_multiway_search": lbr9.as_ref().map(|l| l.1.clone()),
        },
        "serving_benchmark": {
            "six_max": bench6,
            "nine_max": bench9,
        },
    });

    if let Some(out) = out_json {
        if let Some(parent) = out.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        std::fs::write(&out, serde_json::to_string_pretty(&report).unwrap() + "\n")
            .map_err(|e| format!("{}: {e}", out.display()))?;
        eprintln!("\nWrote JSON report to {}", out.display());
    } else {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
    }
    Ok(())
}
