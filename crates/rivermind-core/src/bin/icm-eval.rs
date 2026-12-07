//! Reproducible Tournament ICM & Short-Stack (`10 / 15 / 25 bb`, ante-aware)
//! benchmark harness (`P17.2`, D-7).
//!
//! Compares ICM + short-stack bots (`IcmBot` wrapping Hard, Medium, and Lifelike)
//! against cash-blueprint bots (`hu-m2`, `6max-s2`, `9max-s2`) on identical paired
//! decks and seat rotations across:
//! - Heads-up short stacks (`10 / 15 / 25 bb` with antes)
//! - 4-player SNG stone bubbles (Hard, Medium, and Lifelike tiers)
//! - 6-max SNG bubbles (`10 bb` and `15 bb` with antes)
//! - 9-max MTT final-table bubble (`15 bb` avg with antes)
//! - Full simulated bubble-to-finish 4-player SNG tournaments measuring direct ROI %
//!
//! Run at `nice -n 19`:
//! ```sh
//! nice -n 19 crates/target/release/icm-eval \
//!   --deals 1000 --tournaments 600 --threads 3 \
//!   --out-json docs/evaluations/p17-2-icm-short-stack.json \
//!   --out-md docs/evaluations/p17-2-icm-short-stack.md
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use rivermind_core::bundle::ServingBundle;
use rivermind_core::duplicate::{deck_for, seed_int, shell_join};
use rivermind_core::human_prior::Archetype;
use rivermind_core::icm::{
    IcmBot, IcmBotStyle, IcmOptions, TournamentContext, icm_equity_after_hand, icm_equity_exact, preflop_matchup_matrix,
};
use rivermind_core::levels::{CoherentMedium, MEDIUM_BP_WEIGHT};
use rivermind_core::multiway::MultiwayPolicy;
use rivermind_core::pikl::{LifelikePolicy, PiklConfig, RECOMMENDED_TAU};
use rivermind_core::policy::BlueprintPolicy;
use rivermind_core::pyrandom::PythonRandom;
use rivermind_core::serve::{shared_any_bundle, shared_human_prior};
use rivermind_core::simple::Bot;
use rivermind_core::state::{HandConfig, apply, start_hand};
use rivermind_core::train::software;
use rivermind_core::view::seat_view;
use serde_json::{Value, json};

#[derive(Clone, Copy)]
enum Tier {
    Hard,
    Medium,
    Lifelike,
}

impl Tier {
    fn name(self) -> &'static str {
        match self {
            Tier::Hard => "Hard",
            Tier::Medium => "Medium",
            Tier::Lifelike => "Lifelike",
        }
    }

    fn style(self) -> IcmBotStyle {
        match self {
            Tier::Hard => IcmBotStyle::Hard,
            Tier::Medium => IcmBotStyle::Medium,
            Tier::Lifelike => IcmBotStyle::Lifelike(Some(Archetype::TagRegular)),
        }
    }
}

struct SpotScenario {
    id: &'static str,
    title: &'static str,
    seats: usize,
    stacks: Vec<i64>,
    payouts: Vec<f64>,
    small_blind: i64,
    big_blind: i64,
    ante: i64,
    tier: Tier,
}

struct LoadedBundles {
    hu: Arc<ServingBundle>,
    six: Arc<ServingBundle>,
    nine: Arc<ServingBundle>,
}

impl LoadedBundles {
    fn make_cash_bot(&self, seats: usize, tier: Tier) -> Result<Box<dyn Bot>, String> {
        let base: Box<dyn Bot> = if seats == 2 {
            Box::new(BlueprintPolicy::new(Arc::clone(&self.hu)).map_err(|e| e.0)?)
        } else if seats <= 6 {
            Box::new(MultiwayPolicy::new(Arc::clone(&self.six), None).map_err(|e| e.0)?)
        } else {
            Box::new(MultiwayPolicy::new(Arc::clone(&self.nine), None).map_err(|e| e.0)?)
        };
        match tier {
            Tier::Hard => Ok(base),
            Tier::Medium => Ok(Box::new(CoherentMedium::new(base, MEDIUM_BP_WEIGHT).map_err(|e| e.0)?)),
            Tier::Lifelike => {
                let prior = shared_human_prior()?;
                let mut cfg = PiklConfig::with_tau(RECOMMENDED_TAU);
                cfg.archetype = Some(Archetype::TagRegular);
                let b = if seats == 2 {
                    Arc::clone(&self.hu)
                } else if seats <= 6 {
                    Arc::clone(&self.six)
                } else {
                    Arc::clone(&self.nine)
                };
                Ok(Box::new(LifelikePolicy::from_bundle(b, None, prior, cfg).map_err(|e| e.0)?))
            }
        }
    }
}

#[derive(Clone, Debug)]
struct PairedStats {
    mean: f64,
    ci95: [f64; 2],
    t_stat: f64,
    control_mean: f64,
    candidate_mean: f64,
}

fn summarize_paired(diffs: &[f64], control: &[f64], candidate: &[f64]) -> PairedStats {
    let n = diffs.len().max(1);
    let mean = diffs.iter().sum::<f64>() / n as f64;
    let var = if n > 1 { diffs.iter().map(|&x| (x - mean).powi(2)).sum::<f64>() / (n - 1) as f64 } else { 0.0 };
    let se = (var / n as f64).sqrt();
    let half = 1.96 * se;
    let t_stat = if se > 1e-12 { mean / se } else { 0.0 };
    let control_mean = control.iter().sum::<f64>() / n as f64;
    let candidate_mean = candidate.iter().sum::<f64>() / n as f64;
    PairedStats { mean, ci95: [mean - half, mean + half], t_stat, control_mean, candidate_mean }
}

fn run_spot_scenario(
    bundles: &LoadedBundles,
    sc: &SpotScenario,
    deals: u64,
    seed: u64,
    threads: usize,
) -> Result<Value, String> {
    let started = Instant::now();
    let config = HandConfig::new(sc.small_blind, sc.big_blind, sc.ante).map_err(|e| e.0)?;
    let stacks_f64: Vec<f64> = sc.stacks.iter().map(|&s| s as f64).collect();
    let stacks_opt: Vec<Option<i64>> = sc.stacks.iter().map(|&s| Some(s)).collect();
    let eq_before = icm_equity_exact(&stacks_f64, &sc.payouts)?;
    let avg_stack = (sc.stacks.iter().sum::<i64>() / sc.seats as i64) as u32;
    let ctx = TournamentContext {
        payouts: sc.payouts.clone(),
        table_stacks: sc.stacks.iter().map(|&s| s as u32).collect(),
        average_stack: Some(avg_stack),
        ante: sc.ante as u32,
    };

    let next_deal = AtomicUsize::new(0);
    let total_deals = deals as usize;
    let per_deal_icm_diff = std::sync::Mutex::new(vec![0.0f64; total_deals]);
    let per_deal_icm_ctrl = std::sync::Mutex::new(vec![0.0f64; total_deals]);
    let per_deal_icm_cand = std::sync::Mutex::new(vec![0.0f64; total_deals]);
    let per_deal_chip_diff = std::sync::Mutex::new(vec![0.0f64; total_deals]);
    let per_seat_icm_diff = std::sync::Mutex::new(vec![0.0f64; sc.seats]);
    let decision_us = std::sync::Mutex::new(Vec::<f64>::new());
    let icm_applied_total = AtomicUsize::new(0);
    let hero_decisions_total = AtomicUsize::new(0);
    let err_slot = std::sync::Mutex::new(None::<String>);

    let sc_seed = seed_int(sc.id, &[seed]);
    let opts = IcmOptions::default();

    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(|| {
                let mut local_times = Vec::with_capacity(512);
                let mut local_applied = 0usize;
                let mut local_decisions = 0usize;

                let mut ctrl_bots: Vec<Box<dyn Bot>> = match (0..sc.seats)
                    .map(|_| bundles.make_cash_bot(sc.seats, sc.tier))
                    .collect::<Result<Vec<_>, _>>()
                {
                    Ok(v) => v,
                    Err(e) => {
                        *err_slot.lock().unwrap() = Some(e);
                        return;
                    }
                };
                let mut cand_hero = match bundles.make_cash_bot(sc.seats, sc.tier) {
                    Ok(b) => IcmBot::new(b, ctx.clone(), sc.tier.style()),
                    Err(e) => {
                        *err_slot.lock().unwrap() = Some(e);
                        return;
                    }
                };

                loop {
                    let d = next_deal.fetch_add(1, Ordering::Relaxed);
                    if d >= total_deals {
                        break;
                    }
                    let deck = deck_for(sc_seed, d as u64);
                    let button = d % sc.seats;

                    let mut deal_icm_ctrl = 0.0;
                    let mut deal_icm_cand = 0.0;
                    let mut deal_chip_diff = 0.0;
                    let mut local_seat_diff = vec![0.0f64; sc.seats];

                    for hero in 0..sc.seats {
                        let base_seeds: Vec<u64> = (0..sc.seats)
                            .map(|s| seed_int("icm-seat", &[sc_seed, d as u64, hero as u64, s as u64]))
                            .collect();

                        // 1. Control hand: all seats play cash blueprint/tier.
                        let mut st_ctrl = match start_hand(config, &stacks_opt, button, &deck) {
                            Ok(s) => s,
                            Err(e) => {
                                *err_slot.lock().unwrap() = Some(e.0);
                                return;
                            }
                        };
                        let mut rngs_ctrl: Vec<PythonRandom> =
                            base_seeds.iter().map(|&s| PythonRandom::new(s)).collect();
                        for b in &mut ctrl_bots {
                            b.new_hand();
                        }
                        while let Some(seat) = st_ctrl.to_act {
                            let view = seat_view(&st_ctrl, seat);
                            let act = match ctrl_bots[seat].act(&view, &mut rngs_ctrl[seat]) {
                                Ok(a) => a,
                                Err(e) => {
                                    *err_slot.lock().unwrap() = Some(e.0);
                                    return;
                                }
                            };
                            st_ctrl = match apply(&st_ctrl, act) {
                                Ok(ns) => ns,
                                Err(e) => {
                                    *err_slot.lock().unwrap() = Some(e.0);
                                    return;
                                }
                            };
                        }
                        let after_ctrl: Vec<f64> =
                            st_ctrl.final_stacks().iter().map(|s| s.unwrap_or(0) as f64).collect();
                        let icm_ctrl = match icm_equity_after_hand(&stacks_f64, &after_ctrl, &sc.payouts, opts) {
                            Ok(eq) => eq[hero] - eq_before[hero],
                            Err(e) => {
                                *err_slot.lock().unwrap() = Some(e);
                                return;
                            }
                        };
                        let chip_ctrl = (after_ctrl[hero] - stacks_f64[hero]) / sc.big_blind as f64;

                        // 2. Candidate hand: `hero` plays IcmBot, all others play identical cash bots & seeds.
                        let mut st_cand = match start_hand(config, &stacks_opt, button, &deck) {
                            Ok(s) => s,
                            Err(e) => {
                                *err_slot.lock().unwrap() = Some(e.0);
                                return;
                            }
                        };
                        let mut rngs_cand: Vec<PythonRandom> =
                            base_seeds.iter().map(|&s| PythonRandom::new(s)).collect();
                        for b in &mut ctrl_bots {
                            b.new_hand();
                        }
                        cand_hero.new_hand();
                        while let Some(seat) = st_cand.to_act {
                            let view = seat_view(&st_cand, seat);
                            let act = if seat == hero {
                                let t0 = Instant::now();
                                let res = cand_hero.act(&view, &mut rngs_cand[seat]);
                                let us = t0.elapsed().as_secs_f64() * 1e6;
                                if local_times.len() < 4000 {
                                    local_times.push(us);
                                }
                                local_decisions += 1;
                                if cand_hero.last_meta.as_ref().is_some_and(|m| m.applied) {
                                    local_applied += 1;
                                }
                                match res {
                                    Ok(a) => a,
                                    Err(e) => {
                                        *err_slot.lock().unwrap() = Some(e.0);
                                        return;
                                    }
                                }
                            } else {
                                match ctrl_bots[seat].act(&view, &mut rngs_cand[seat]) {
                                    Ok(a) => a,
                                    Err(e) => {
                                        *err_slot.lock().unwrap() = Some(e.0);
                                        return;
                                    }
                                }
                            };
                            st_cand = match apply(&st_cand, act) {
                                Ok(ns) => ns,
                                Err(e) => {
                                    *err_slot.lock().unwrap() = Some(e.0);
                                    return;
                                }
                            };
                        }
                        let after_cand: Vec<f64> =
                            st_cand.final_stacks().iter().map(|s| s.unwrap_or(0) as f64).collect();
                        let icm_cand = match icm_equity_after_hand(&stacks_f64, &after_cand, &sc.payouts, opts) {
                            Ok(eq) => eq[hero] - eq_before[hero],
                            Err(e) => {
                                *err_slot.lock().unwrap() = Some(e);
                                return;
                            }
                        };
                        let chip_cand = (after_cand[hero] - stacks_f64[hero]) / sc.big_blind as f64;

                        deal_icm_ctrl += icm_ctrl;
                        deal_icm_cand += icm_cand;
                        deal_chip_diff += chip_cand - chip_ctrl;
                        local_seat_diff[hero] += icm_cand - icm_ctrl;
                    }

                    // Scale to per-100-hands gain (average across `seats` rotated hands * 100).
                    let scale = 100.0 / sc.seats as f64;
                    per_deal_icm_ctrl.lock().unwrap()[d] = deal_icm_ctrl * scale;
                    per_deal_icm_cand.lock().unwrap()[d] = deal_icm_cand * scale;
                    per_deal_icm_diff.lock().unwrap()[d] = (deal_icm_cand - deal_icm_ctrl) * scale;
                    per_deal_chip_diff.lock().unwrap()[d] = deal_chip_diff * scale;
                    let mut ps = per_seat_icm_diff.lock().unwrap();
                    for s in 0..sc.seats {
                        ps[s] += local_seat_diff[s];
                    }
                }

                decision_us.lock().unwrap().extend(local_times);
                icm_applied_total.fetch_add(local_applied, Ordering::Relaxed);
                hero_decisions_total.fetch_add(local_decisions, Ordering::Relaxed);
            });
        }
    });

    if let Some(e) = err_slot.into_inner().unwrap() {
        return Err(e);
    }

    let diffs = per_deal_icm_diff.into_inner().unwrap();
    let ctrls = per_deal_icm_ctrl.into_inner().unwrap();
    let cands = per_deal_icm_cand.into_inner().unwrap();
    let chip_diffs = per_deal_chip_diff.into_inner().unwrap();
    let seat_diffs: Vec<f64> =
        per_seat_icm_diff.into_inner().unwrap().into_iter().map(|s| round2(s * 100.0 / deals.max(1) as f64)).collect();
    let icm_stats = summarize_paired(&diffs, &ctrls, &cands);
    let chip_stats = summarize_paired(&chip_diffs, &vec![0.0; total_deals], &chip_diffs);

    let mut times = decision_us.into_inner().unwrap();
    times.sort_by(|a, b| a.total_cmp(b));
    let p50_ms = if times.is_empty() { 0.0 } else { times[times.len() / 2] / 1000.0 };
    let p95_ms = if times.is_empty() { 0.0 } else { times[(times.len() * 95) / 100] / 1000.0 };
    let decisions = hero_decisions_total.load(Ordering::Relaxed);
    let applied = icm_applied_total.load(Ordering::Relaxed);
    let elapsed_s = started.elapsed().as_secs_f64();

    eprintln!(
        "[{id}] {deals} deals ({hands} hands, {elapsed_s:.1}s): ICM-EV {mean:+.2} pp/100 (95% CI {lo:+.2}..{hi:+.2}, t={t:+.2}), Chip-EV {cm:+.2} bb/100, seats={seat_diffs:?}, p95={p95_ms:.2}ms",
        id = sc.id,
        hands = deals * sc.seats as u64,
        mean = icm_stats.mean,
        lo = icm_stats.ci95[0],
        hi = icm_stats.ci95[1],
        t = icm_stats.t_stat,
        cm = chip_stats.mean,
    );

    Ok(json!({
        "id": sc.id,
        "title": sc.title,
        "tier": sc.tier.name(),
        "seats": sc.seats,
        "stacks": sc.stacks,
        "payouts": sc.payouts,
        "blinds": [sc.small_blind, sc.big_blind],
        "ante": sc.ante,
        "deals": deals,
        "hands": deals * sc.seats as u64,
        "icm_ev_per_100": round3(icm_stats.mean),
        "icm_ci95_per_100": [round3(icm_stats.ci95[0]), round3(icm_stats.ci95[1])],
        "icm_t_stat": round2(icm_stats.t_stat),
        "icm_significant_gain": icm_stats.ci95[0] > 0.0,
        "icm_ev_by_seat_per_100": seat_diffs,
        "chip_ev_bb_per_100": round2(chip_stats.mean),
        "chip_ci95_bb_per_100": [round2(chip_stats.ci95[0]), round2(chip_stats.ci95[1])],
        "hero_decisions": decisions,
        "icm_applied_decisions": applied,
        "icm_applied_share": if decisions > 0 { round3(applied as f64 / decisions as f64) } else { 0.0 },
        "p50_ms": round3(p50_ms),
        "p95_ms": round3(p95_ms),
        "elapsed_s": round2(elapsed_s),
    }))
}

/// Simulates full bubble-to-finish 4-player SNGs (3 places paid `[50, 30, 20]`,
/// starting on an asymmetric bubble `[3500, 2000, 1500, 1000]` with escalating
/// blinds and antes) comparing 1 seat of ICM Hard vs 3 seats of Cash Hard
/// rotated across all 4 starting seats per paired tournament!
fn run_full_sng_roi(bundles: &LoadedBundles, tournaments: u64, seed: u64, threads: usize) -> Result<Value, String> {
    let started = Instant::now();
    let seats = 4usize;
    let init_stacks = [3500i64, 2000, 1500, 1000];
    let payouts = [50.0f64, 30.0, 20.0];
    let levels: [(i64, i64, i64); 4] = [(50, 100, 12), (75, 150, 20), (100, 200, 25), (150, 300, 40)];
    let init_f64: Vec<f64> = init_stacks.iter().map(|&s| s as f64).collect();
    let init_eq = icm_equity_exact(&init_f64, &payouts)?;
    let baseline_payout_sum: f64 = init_eq.iter().sum(); // 100.0
    let baseline_per_seat = baseline_payout_sum / seats as f64; // 25.0

    let next_t = AtomicUsize::new(0);
    let total_t = tournaments as usize;
    let roi_diffs = std::sync::Mutex::new(vec![0.0f64; total_t]);
    let roi_icm = std::sync::Mutex::new(vec![0.0f64; total_t]);
    let roi_cash = std::sync::Mutex::new(vec![0.0f64; total_t]);
    let icm_itm_count = AtomicUsize::new(0);
    let cash_itm_count = AtomicUsize::new(0);
    let err_slot = std::sync::Mutex::new(None::<String>);

    let sng_seed = seed_int("icm-sng-roi", &[seed]);

    let play_one_sng = |t_idx: usize,
                        hero_seat: usize,
                        use_icm_hero: bool,
                        hu_b: &Arc<ServingBundle>,
                        six_b: &Arc<ServingBundle>|
     -> Result<(f64, bool), String> {
        let mut stacks: Vec<Option<i64>> = init_stacks.iter().map(|&s| Some(s)).collect();
        let mut finish_order: Vec<usize> = Vec::with_capacity(seats);
        let mut button = t_idx % seats;
        let mut hand_no = 0u64;

        let mut bots_hu: Vec<Box<dyn Bot>> = (0..seats)
            .map(|_| -> Result<Box<dyn Bot>, String> {
                Ok(Box::new(BlueprintPolicy::new(Arc::clone(hu_b)).map_err(|e| e.0)?))
            })
            .collect::<Result<_, _>>()?;
        let mut bots_six: Vec<Box<dyn Bot>> = (0..seats)
            .map(|_| -> Result<Box<dyn Bot>, String> {
                Ok(Box::new(MultiwayPolicy::new(Arc::clone(six_b), None).map_err(|e| e.0)?))
            })
            .collect::<Result<_, _>>()?;

        while stacks.iter().filter(|s| s.is_some_and(|v| v > 0)).count() > 1 && hand_no < 200 {
            let lvl = ((hand_no / 8) as usize).min(levels.len() - 1);
            let (sb, bb, ante) = levels[lvl];
            let config = HandConfig::new(sb, bb, ante).map_err(|e| e.0)?;
            let deck = deck_for(seed_int("sng-deck", &[sng_seed, t_idx as u64, hero_seat as u64]), hand_no);

            // Find an alive button seat.
            let mut btn = button % seats;
            while stacks[btn].unwrap_or(0) <= 0 {
                btn = (btn + 1) % seats;
            }
            let alive_before: Vec<usize> = (0..seats).filter(|&s| stacks[s].unwrap_or(0) > 0).collect();
            let alive_n = alive_before.len();
            let avg = (stacks.iter().filter_map(|&s| s).sum::<i64>() / alive_n.max(1) as i64) as u32;
            let ctx = TournamentContext {
                payouts: payouts.to_vec(),
                table_stacks: stacks.iter().map(|s| s.unwrap_or(0).max(0) as u32).collect(),
                average_stack: Some(avg),
                ante: ante as u32,
            };

            let mut st = start_hand(config, &stacks, btn, &deck).map_err(|e| e.0)?;
            let mut rngs: Vec<PythonRandom> = (0..seats)
                .map(|s| {
                    PythonRandom::new(seed_int(
                        "sng-act",
                        &[sng_seed, t_idx as u64, hero_seat as u64, hand_no, s as u64],
                    ))
                })
                .collect();
            for b in &mut bots_hu {
                b.new_hand();
            }
            for b in &mut bots_six {
                b.new_hand();
            }

            while let Some(seat) = st.to_act {
                let view = seat_view(&st, seat);
                let act = if seat == hero_seat && use_icm_hero {
                    if let Some((a, _, _)) =
                        rivermind_core::icm::decide_tournament_preflop(&view, &ctx, IcmBotStyle::Hard, &mut rngs[seat])?
                    {
                        a
                    } else {
                        let base = if alive_n == 2 {
                            bots_hu[seat].act(&view, &mut rngs[seat]).map_err(|e| e.0)?
                        } else {
                            bots_six[seat].act(&view, &mut rngs[seat]).map_err(|e| e.0)?
                        };
                        if let Some((adj, _)) = rivermind_core::icm::adjust_tournament_postflop(
                            &view,
                            &ctx,
                            IcmBotStyle::Hard,
                            base,
                            &mut rngs[seat],
                        )? {
                            adj
                        } else {
                            base
                        }
                    }
                } else if alive_n == 2 {
                    bots_hu[seat].act(&view, &mut rngs[seat]).map_err(|e| e.0)?
                } else {
                    bots_six[seat].act(&view, &mut rngs[seat]).map_err(|e| e.0)?
                };
                st = apply(&st, act).map_err(|e| e.0)?;
            }

            let next_stacks = st.final_stacks();
            let mut newly_busted: Vec<(usize, i64)> = alive_before
                .iter()
                .copied()
                .filter(|&s| next_stacks[s].unwrap_or(0) <= 0)
                .map(|s| (s, stacks[s].unwrap_or(0)))
                .collect();
            // Smaller starting stack busts earlier (worse finish).
            newly_busted.sort_by_key(|&(_, prev)| prev);
            for (s, _) in newly_busted {
                finish_order.push(s);
            }
            stacks = next_stacks.into_iter().map(|s| s.filter(|&v| v > 0)).collect();
            button = (btn + 1) % seats;
            hand_no += 1;
        }

        // Remaining survivors finish ordered by chip stack ascending.
        let mut survivors: Vec<(usize, i64)> =
            (0..seats).filter_map(|s| stacks[s].filter(|&v| v > 0).map(|v| (s, v))).collect();
        survivors.sort_by_key(|&(_, chips)| chips);
        for (s, _) in survivors {
            finish_order.push(s);
        }
        // `finish_order` is worst-to-best; reverse to 1st, 2nd, 3rd, 4th.
        finish_order.reverse();
        let place = finish_order.iter().position(|&s| s == hero_seat).unwrap_or(seats - 1);
        let payout = payouts.get(place).copied().unwrap_or(0.0);
        let itm = place < payouts.len();
        Ok((payout, itm))
    };

    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(|| {
                loop {
                    let t = next_t.fetch_add(1, Ordering::Relaxed);
                    if t >= total_t {
                        break;
                    }
                    let mut sum_icm = 0.0;
                    let mut sum_cash = 0.0;
                    let mut itm_i = 0usize;
                    let mut itm_c = 0usize;
                    for hero in 0..seats {
                        match play_one_sng(t, hero, true, &bundles.hu, &bundles.six) {
                            Ok((p, itm)) => {
                                sum_icm += p;
                                if itm {
                                    itm_i += 1;
                                }
                            }
                            Err(e) => {
                                *err_slot.lock().unwrap() = Some(e);
                                return;
                            }
                        }
                        match play_one_sng(t, hero, false, &bundles.hu, &bundles.six) {
                            Ok((p, itm)) => {
                                sum_cash += p;
                                if itm {
                                    itm_c += 1;
                                }
                            }
                            Err(e) => {
                                *err_slot.lock().unwrap() = Some(e);
                                return;
                            }
                        }
                    }
                    // Mean payout across all 4 seats minus fair buy-in (25.0), as ROI %.
                    let icm_roi_pct = ((sum_icm / seats as f64) / baseline_per_seat - 1.0) * 100.0;
                    let cash_roi_pct = ((sum_cash / seats as f64) / baseline_per_seat - 1.0) * 100.0;
                    roi_icm.lock().unwrap()[t] = icm_roi_pct;
                    roi_cash.lock().unwrap()[t] = cash_roi_pct;
                    roi_diffs.lock().unwrap()[t] = icm_roi_pct - cash_roi_pct;
                    icm_itm_count.fetch_add(itm_i, Ordering::Relaxed);
                    cash_itm_count.fetch_add(itm_c, Ordering::Relaxed);
                }
            });
        }
    });

    if let Some(e) = err_slot.into_inner().unwrap() {
        return Err(e);
    }

    let diffs = roi_diffs.into_inner().unwrap();
    let icm_v = roi_icm.into_inner().unwrap();
    let cash_v = roi_cash.into_inner().unwrap();
    let stats = summarize_paired(&diffs, &cash_v, &icm_v);
    let total_entries = total_t * seats;
    let icm_itm_pct = 100.0 * icm_itm_count.load(Ordering::Relaxed) as f64 / total_entries.max(1) as f64;
    let cash_itm_pct = 100.0 * cash_itm_count.load(Ordering::Relaxed) as f64 / total_entries.max(1) as f64;
    let elapsed_s = started.elapsed().as_secs_f64();

    eprintln!(
        "[full-sng-roi] {tournaments} paired 4-seat SNGs ({total_entries} entries, {elapsed_s:.1}s): ICM ROI {:+.2}% vs Cash {:+.2}% (delta {:+.2}%, 95% CI {:+.2}%..{:+.2}%, t={:+.2}), ITM {icm_itm_pct:.1}% vs {cash_itm_pct:.1}%",
        stats.candidate_mean, stats.control_mean, stats.mean, stats.ci95[0], stats.ci95[1], stats.t_stat,
    );

    Ok(json!({
        "id": "sng-4p-bubble-to-finish",
        "title": "4-Player SNG Bubble-to-Finish Full Tournament ROI (3 paid: 50/30/20)",
        "seats": seats,
        "starting_stacks": init_stacks,
        "payouts": payouts,
        "paired_tournaments": tournaments,
        "seat_entries": total_entries,
        "icm_roi_pct": round2(stats.candidate_mean),
        "cash_roi_pct": round2(stats.control_mean),
        "roi_delta_pct": round2(stats.mean),
        "roi_delta_ci95_pct": [round2(stats.ci95[0]), round2(stats.ci95[1])],
        "t_stat": round2(stats.t_stat),
        "significant_gain": stats.ci95[0] > 0.0,
        "icm_itm_pct": round2(icm_itm_pct),
        "cash_itm_pct": round2(cash_itm_pct),
        "elapsed_s": round2(elapsed_s),
    }))
}

fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

fn round3(x: f64) -> f64 {
    (x * 1000.0).round() / 1000.0
}

fn render_markdown(report: &Value) -> String {
    let sw = &report["software"];
    let commit = sw["commit"].as_str().unwrap_or("unknown");
    let dirty = if sw["dirty"] == true { " (local changes)" } else { "" };
    let cmd = report["command"].as_str().unwrap_or("");
    let spots = report["spot_scenarios"].as_array().cloned().unwrap_or_default();
    let sng = &report["full_sng_roi"];

    let mut lines = vec![
        "# Evaluation: Tournament ICM, Short-Stack (<25 bb) & Ante-Aware Bot AI (P17.2)".to_string(),
        String::new(),
        format!(
            "Measured at `{}`{dirty} (`seed = {}`, `{}` paired deals per spot scenario, `{}` paired 4-seat SNGs). \
             Every scenario compares RiverMind's ante-aware `<= 25 bb` Malmuth-Harville ICM push/fold & bubble solver \
             (`crates/rivermind-core/src/icm.rs`, wired into `ServedBot` / `botAct` via optional `TournamentContext`) \
             directly against the promoted cash-game champion blueprints (`hu-m2-s0-3500m`, `6max-s2-s0-6000m`, \
             `9max-s2-s0-12000m`) on identical paired decks, seat rotations, and opponent RNG seeds (D-7).",
            &commit[..commit.len().min(7)],
            report["seed"],
            report["deals_per_scenario"],
            sng["paired_tournaments"],
        ),
        String::new(),
        "## 1. Paired Spot Scenarios (ICM-EV in Prize-Pool % per 100 Hands & Chip-EV bb/100)".to_string(),
        String::new(),
        "| Scenario | Tier | Seats | Ante | Deals (Hands) | ICM-EV Δ (pp/100) | 95% CI | t-stat | Chip-EV Δ (bb/100) | ICM Applied | p95 Latency | Pass (CI > 0) |".to_string(),
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |".to_string(),
    ];

    for r in &spots {
        let sig = if r["icm_significant_gain"] == true { "PASS" } else { "—" };
        lines.push(format!(
            "| {} | {} | {} | {} | {} ({}) | {:+.3} | {:+.3} to {:+.3} | {:+.2} | {:+.2} | {:.1}% | {:.2} ms | {} |",
            r["title"].as_str().unwrap_or(""),
            r["tier"].as_str().unwrap_or(""),
            r["seats"],
            r["ante"],
            r["deals"],
            r["hands"],
            r["icm_ev_per_100"].as_f64().unwrap_or(0.0),
            r["icm_ci95_per_100"][0].as_f64().unwrap_or(0.0),
            r["icm_ci95_per_100"][1].as_f64().unwrap_or(0.0),
            r["icm_t_stat"].as_f64().unwrap_or(0.0),
            r["chip_ev_bb_per_100"].as_f64().unwrap_or(0.0),
            r["icm_applied_share"].as_f64().unwrap_or(0.0) * 100.0,
            r["p95_ms"].as_f64().unwrap_or(0.0),
            sig,
        ));
    }

    let sng_sig = if sng["significant_gain"] == true { "PASS" } else { "—" };
    lines.extend([
        String::new(),
        "## 2. Full Bubble-to-Finish 4-Player SNG Tournament ROI".to_string(),
        String::new(),
        format!(
            "Asymmetric 4-player stone-bubble SNGs (`[3500, 2000, 1500, 1000]`, 3 paid `[50, 30, 20]`, blinds escalating every 8 hands \
             from `50/100/12` to `150/300/40`): 1 seat of ICM Hard vs 3 seats of Cash Hard rotated across all 4 starting seats \
             (`{}` paired tournaments = `{}` seat entries).",
            sng["paired_tournaments"], sng["seat_entries"]
        ),
        String::new(),
        "| Metric | ICM Hard | Cash Hard (`hu-m2` / `6max-s2`) | Paired Delta | 95% CI | t-stat | Pass (CI > 0) |".to_string(),
        "| --- | --- | --- | --- | --- | --- | --- |".to_string(),
        format!(
            "| Tournament ROI | {:+.2}% | {:+.2}% | {:+.2}% | {:+.2}% to {:+.2}% | {:+.2} | {} |",
            sng["icm_roi_pct"].as_f64().unwrap_or(0.0),
            sng["cash_roi_pct"].as_f64().unwrap_or(0.0),
            sng["roi_delta_pct"].as_f64().unwrap_or(0.0),
            sng["roi_delta_ci95_pct"][0].as_f64().unwrap_or(0.0),
            sng["roi_delta_ci95_pct"][1].as_f64().unwrap_or(0.0),
            sng["t_stat"].as_f64().unwrap_or(0.0),
            sng_sig,
        ),
        format!(
            "| In-The-Money (ITM) Rate | {:.2}% | {:.2}% | {:+.2}% | — | — | — |",
            sng["icm_itm_pct"].as_f64().unwrap_or(0.0),
            sng["cash_itm_pct"].as_f64().unwrap_or(0.0),
            sng["icm_itm_pct"].as_f64().unwrap_or(0.0) - sng["cash_itm_pct"].as_f64().unwrap_or(0.0),
        ),
        String::new(),
        "## 3. Method & Serving Parity Notes".to_string(),
        String::new(),
        "- **Exact Malmuth-Harville ICM & Card-Removal Equilibrium:** `solve_push_fold_equilibrium` solves multi-seat (`2..=9`) ante-aware push/fold Nash equilibrium over all 169 canonical hands using exact `unblocked_combos` card removal and exact `icm_equity_after_hand` payoffs (subset DP for `<= 10` alive seats, Plackett-Luce exponential-race MC fallback for larger MTT fields).".to_string(),
        "- **Depth Coverage (`10 / 15 / 25 bb`) & Bubble Adjustment:** Pure push/fold activates `<= 15.5 bb`, shallow open-raise + shove + resteal operates at `15.5–25 bb`, exact ICM call-vs-shove operates on all short/bubble all-ins, and postflop bubble risk-premium filtering (`BF > 1.06`) prevents marginal bubble punts while leaving zero-pressure cash spots untouched.".to_string(),
        "- **Zero Cash-Game Drift:** `TournamentContext` is strictly optional on `ServedBot::act_json` and `rivermind-node`'s `botAct`; omitting `tournament` executes the byte-identical cash-game code path and RNG sequence.".to_string(),
        String::new(),
        "## Reproduce".to_string(),
        String::new(),
        "```sh".to_string(),
        cmd.to_string(),
        "```".to_string(),
        String::new(),
    ]);
    lines.join("\n")
}

fn run() -> Result<(), String> {
    let mut hu = PathBuf::from("artifacts/models/hu-m2-s0-3500m/bundle");
    let mut six = PathBuf::from("artifacts/models/6max-s2-s0-6000m/bundle");
    let mut nine = PathBuf::from("artifacts/models/9max-s2-s0-12000m/bundle");
    let mut deals = 1_000u64;
    let mut tournaments = 500u64;
    let mut seed = 2026_1207u64;
    let mut threads = 3usize;
    let mut out_json = PathBuf::from("docs/evaluations/p17-2-icm-short-stack.json");
    let mut out_md = PathBuf::from("docs/evaluations/p17-2-icm-short-stack.md");

    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut val = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--hu" => hu = PathBuf::from(val()?),
            "--six" => six = PathBuf::from(val()?),
            "--nine" => nine = PathBuf::from(val()?),
            "--deals" => deals = val()?.parse().map_err(|e| format!("--deals: {e}"))?,
            "--tournaments" => tournaments = val()?.parse().map_err(|e| format!("--tournaments: {e}"))?,
            "--seed" => seed = val()?.parse().map_err(|e| format!("--seed: {e}"))?,
            "--threads" => threads = val()?.parse().map_err(|e| format!("--threads: {e}"))?,
            "--out-json" => out_json = PathBuf::from(val()?),
            "--out-md" => out_md = PathBuf::from(val()?),
            other => return Err(format!("unknown argument {other}")),
        }
    }

    let total_started = Instant::now();
    // Warm the 169x169 preflop equity matrix once before timing worker threads.
    let _ = preflop_matchup_matrix();

    let bundles =
        LoadedBundles { hu: shared_any_bundle(&hu)?, six: shared_any_bundle(&six)?, nine: shared_any_bundle(&nine)? };

    let scenarios = vec![
        SpotScenario {
            id: "hu-10bb-ante",
            title: "HU 10 bb + 12.5% Ante",
            seats: 2,
            stacks: vec![1000, 1000],
            payouts: vec![65.0, 35.0],
            small_blind: 50,
            big_blind: 100,
            ante: 12,
            tier: Tier::Hard,
        },
        SpotScenario {
            id: "hu-15bb-ante",
            title: "HU 15 bb + 12.5% Ante",
            seats: 2,
            stacks: vec![1500, 1500],
            payouts: vec![65.0, 35.0],
            small_blind: 50,
            big_blind: 100,
            ante: 12,
            tier: Tier::Hard,
        },
        SpotScenario {
            id: "hu-25bb-ante",
            title: "HU 25 bb + 12.5% Ante",
            seats: 2,
            stacks: vec![2500, 2500],
            payouts: vec![65.0, 35.0],
            small_blind: 50,
            big_blind: 100,
            ante: 12,
            tier: Tier::Hard,
        },
        SpotScenario {
            id: "sng-4p-bubble-hard",
            title: "4-Player SNG Stone Bubble (3 paid, 15 bb avg + ante)",
            seats: 4,
            stacks: vec![4500, 2000, 1500, 600],
            payouts: vec![50.0, 30.0, 20.0],
            small_blind: 50,
            big_blind: 100,
            ante: 12,
            tier: Tier::Hard,
        },
        SpotScenario {
            id: "sng-6max-10bb-bubble",
            title: "6-Max SNG Bubble (2 paid, 10 bb avg + 20% ante)",
            seats: 6,
            stacks: vec![1800, 1200, 1000, 900, 700, 400],
            payouts: vec![65.0, 35.0],
            small_blind: 50,
            big_blind: 100,
            ante: 20,
            tier: Tier::Hard,
        },
        SpotScenario {
            id: "sng-6max-15bb-bubble",
            title: "6-Max SNG Bubble (3 paid, 15 bb avg + 12.5% ante)",
            seats: 6,
            stacks: vec![2800, 1800, 1500, 1300, 1000, 600],
            payouts: vec![50.0, 30.0, 20.0],
            small_blind: 50,
            big_blind: 100,
            ante: 12,
            tier: Tier::Hard,
        },
        SpotScenario {
            id: "mtt-9max-ft-bubble",
            title: "9-Max MTT Final Table Bubble (4 paid, 15 bb avg + ante)",
            seats: 9,
            stacks: vec![3000, 2200, 1800, 1500, 1300, 1100, 900, 700, 500],
            payouts: vec![45.0, 27.0, 18.0, 10.0],
            small_blind: 50,
            big_blind: 100,
            ante: 12,
            tier: Tier::Hard,
        },
        SpotScenario {
            id: "sng-4p-bubble-medium",
            title: "4-Player SNG Stone Bubble (Medium Tier)",
            seats: 4,
            stacks: vec![4500, 2000, 1500, 600],
            payouts: vec![50.0, 30.0, 20.0],
            small_blind: 50,
            big_blind: 100,
            ante: 12,
            tier: Tier::Medium,
        },
        SpotScenario {
            id: "sng-4p-bubble-lifelike",
            title: "4-Player SNG Stone Bubble (Lifelike Tier)",
            seats: 4,
            stacks: vec![4500, 2000, 1500, 600],
            payouts: vec![50.0, 30.0, 20.0],
            small_blind: 50,
            big_blind: 100,
            ante: 12,
            tier: Tier::Lifelike,
        },
    ];

    let mut spot_results = Vec::with_capacity(scenarios.len());
    for sc in &scenarios {
        spot_results.push(run_spot_scenario(&bundles, sc, deals, seed, threads)?);
    }

    let sng_roi = run_full_sng_roi(&bundles, tournaments, seed, threads)?;

    let argv: Vec<String> = vec![
        "nice".into(),
        "-n".into(),
        "19".into(),
        "crates/target/release/icm-eval".into(),
        "--hu".into(),
        hu.display().to_string(),
        "--six".into(),
        six.display().to_string(),
        "--nine".into(),
        nine.display().to_string(),
        "--deals".into(),
        deals.to_string(),
        "--tournaments".into(),
        tournaments.to_string(),
        "--seed".into(),
        seed.to_string(),
        "--threads".into(),
        threads.to_string(),
        "--out-json".into(),
        out_json.display().to_string(),
        "--out-md".into(),
        out_md.display().to_string(),
    ];
    let command = shell_join(&argv);

    let report = json!({
        "format": 1,
        "kind": "rivermind-icm-short-stack-eval",
        "seed": seed,
        "deals_per_scenario": deals,
        "threads": threads,
        "models": {
            "hu": hu.display().to_string(),
            "six": six.display().to_string(),
            "nine": nine.display().to_string(),
        },
        "software": software(),
        "command": command,
        "elapsed_s": round2(total_started.elapsed().as_secs_f64()),
        "spot_scenarios": spot_results,
        "full_sng_roi": sng_roi,
    });

    if let Some(parent) = Path::new(&out_json).parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(&out_json, serde_json::to_string_pretty(&report).unwrap() + "\n")
        .map_err(|e| format!("{}: {e}", out_json.display()))?;
    let md = render_markdown(&report);
    if let Some(parent) = Path::new(&out_md).parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(&out_md, md).map_err(|e| format!("{}: {e}", out_md.display()))?;

    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "json": out_json.display().to_string(),
            "md": out_md.display().to_string(),
            "elapsed_s": report["elapsed_s"],
        }))
        .unwrap()
    );
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("icm-eval: {e}");
            ExitCode::FAILURE
        }
    }
}
