//! The PBS value network's targets, training and measurement (P9.6, `pbs.rs`).
//!
//!   pbs-value generate <bundle> --out <samples.pbs> [--deals 1000] [--seed 0]
//!     [--threads 3] [--iterations 200] [--stacks 50,100,200] [--perturb 1]
//!     [--sigma 1.0] [--floor 0.002] [--no-verify]
//!     [--turn-net <net.json> [--turn-leaves 4] [--turn-iterations 100]]
//!   pbs-value train <samples.pbs>... --out <net.json> [--valid <samples.pbs>]
//!     [--hidden 128,128] [--epochs 60] [--batch 64] [--lr 0.001] [--seed 0]
//!     [--huber 1] [--weight-decay 0] [--weighting uniform|share|reach] [--reach-cap 20]
//!   pbs-value eval <net.json> <samples.pbs> [--out report.json]
//!
//! `generate` plays the bundle's blueprint against itself, deal `i` from
//! Python's deck (`deck_for(seed, i)`) at the `i`-th stack of `--stacks`
//! (cycling), and at every river start with chips behind keeps a solved PBS:
//! the blueprint's ranges there (`blueprint_ranges`, `--floor`), solved by
//! `RiverSolve` with `SEARCH_RIVER`'s sizes for `--iterations` CFR+ iterations,
//! and every hand's value (`RiverSolve::hand_values`). `--perturb K` adds K
//! copies of each with both ranges reweighted by strength bin (log-normal
//! factors of spread `--sigma`), so the network sees beliefs a turn search's
//! strategy may reach and the blueprint's does not. With `--turn-net`, the
//! targets are turn-carried instead: the blueprint plays to the turn's start,
//! a turn search with that network's leaves solves the turn from the
//! blueprint's ranges there (`--turn-iterations`), and up to `--turn-leaves`
//! of its leaves, each on a drawn river card, are solved as river PBSs with
//! the ranges the search's average strategy carries there
//! (`TurnSolve::leaf_beliefs`): the beliefs a net-led search queries. Deals are shared among
//! threads and written in deal order, so a file is a function of its settings.
//!
//! `train` fits a network to the samples (`ValueNet::train`) and reports the
//! loss on `--valid` beside the training loss. `eval` measures a network on
//! samples it never saw, against checking the river down and against the
//! targets' own bins (the most the representation can carry), as the mean
//! absolute error of each hand's value in pots, weighted by how often the pair
//! is dealt from the ranges.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rivermind_core::abstraction::abstraction_named;
use rivermind_core::bundle::ServingBundle;
use rivermind_core::cards::suit;
use rivermind_core::duplicate::{deck_for, seed_int};
use rivermind_core::pbs::{
    BINS, Example, FLOP_BINS, FlopHandProfile, FlopSample, Sample, SplitMix, TrainSettings, ValueNet, Weighting,
    check_down_values, flop_strength_percentiles, is_flop_sample_file, read_flop_samples, read_samples, soft_bin,
    soft_bin_stratum, strength_percentiles, write_flop_samples, write_samples,
};
use rivermind_core::policy::BlueprintPolicy;
use rivermind_core::pyrandom::PythonRandom;
use rivermind_core::search::{F, RiverSolve, SEARCH_RIVER, blueprint_ranges, hands_off};
use rivermind_core::state::{HandConfig, Street, apply, start_hand};
use rivermind_core::turn::{TurnSolve, turn_sizes_named};
use rivermind_core::view::seat_view;
use serde_json::json;
use sha2::{Digest, Sha256};

fn commit() -> String {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    };
    let head = git(&["rev-parse", "HEAD"]);
    if git(&["status", "--porcelain", "--", "."]).is_empty() { head } else { format!("{head}-dirty") }
}

fn sha256(path: &Path) -> Result<String, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect())
}

struct Generate {
    bundle: PathBuf,
    out: PathBuf,
    deals: u64,
    seed: u64,
    threads: usize,
    iterations: usize,
    stacks: Vec<i64>,
    perturb: u64,
    sigma: f64,
    floor: f64,
    verify: bool,
    /// Target street (`"river"` or `"flop"`).
    street: String,
    /// Number of turn cards averaged per flop-leaf target when `street == "flop"`.
    turn_cards: usize,
    /// Turn-carried targets (or river value net for flop targets): a network for
    /// the turn solves' leaves, the leaves kept a deal and the turn solve's iterations.
    turn_net: Option<Arc<ValueNet>>,
    turn_leaves: usize,
    turn_iterations: usize,
}

/// The solved PBSs of one deal: none when the hand ends before the river or
/// with nobody behind.
fn deal_samples(g: &Generate, bundle: &ServingBundle, deal: u64) -> Result<Vec<Sample>, String> {
    if let Some(net) = &g.turn_net {
        return turn_samples(g, bundle, deal, net);
    }
    let config = HandConfig::new(50, 100, 0).map_err(|e| e.0)?;
    let stack = g.stacks[(deal % g.stacks.len() as u64) as usize] * config.big_blind;
    let deck = deck_for(g.seed, deal);
    let mut bots = [BlueprintPolicy::new(bundle).map_err(|e| e.0)?, BlueprintPolicy::new(bundle).map_err(|e| e.0)?];
    let mut rngs = [0u64, 1].map(|s| PythonRandom::new(seed_int("pbs-seat", &[g.seed, deal, s])));
    let mut state = start_hand(config, &[Some(stack), Some(stack)], 0, &deck).map_err(|e| e.0)?;
    loop {
        let Some(seat) = state.to_act else { return Ok(Vec::new()) };
        if state.street == Street::River {
            break;
        }
        let action = bots[seat].act(&seat_view(&state, seat), &mut rngs[seat]).map_err(|e| e.0)?;
        state = apply(&state, action).map_err(|e| e.0)?;
    }
    // The river's start, the big blind to act: its blueprint's mapping of the hand.
    let seat = state.to_act.expect("someone acts");
    let view = seat_view(&state, seat);
    let bot = &mut bots[seat];
    bot.probe(&view, &mut rngs[seat].clone());
    let d = bot.depth_index(&view);
    let hands = hands_off(&state.board);
    let base =
        blueprint_ranges(bundle, d, &bot.last_path, &state.board, &hands, g.floor, Street::River).map_err(|e| e.0)?;
    let behind = state.seat_order().iter().map(|&s| state.stacks[s]).min().unwrap_or(0);
    let pct = strength_percentiles(&state.board, &hands);
    let mut out = Vec::new();
    for copy in 0..=g.perturb {
        let mut ranges = base.clone();
        if copy > 0 {
            let mut rng = SplitMix::new(seed_int("pbs-perturb", &[g.seed, deal, copy]));
            for range in ranges.iter_mut() {
                let coarse: Vec<f64> = (0..8).map(|_| rng.normal() * g.sigma).collect();
                for (r, &p) in range.iter_mut().zip(&pct) {
                    let (lo, _, _) = soft_bin(p);
                    *r *= (coarse[lo * 8 / BINS] + 0.25 * g.sigma * rng.normal()).exp();
                }
            }
        }
        let mut solve =
            RiverSolve::new(&state, &[], &SEARCH_RIVER, ranges.clone(), hands.clone(), None).map_err(|e| e.0)?;
        solve.run(g.iterations, None);
        out.push(Sample {
            board: [state.board[0], state.board[1], state.board[2], state.board[3], state.board[4]],
            pot: state.pot() as F,
            behind: behind as F,
            ranges: ranges.map(|r| r.into_iter().map(|x| x as F).collect()),
            values: [solve.hand_values(0), solve.hand_values(1)],
        });
    }
    Ok(out)
}

/// Turn-carried PBSs of one deal (`--turn-net`): the blueprint plays itself
/// to the turn's start, a turn search with the network's leaves solves the
/// turn from the blueprint's ranges there, and up to `turn_leaves` of its
/// leaves (drawn by the square root of their two ranges' masses), each on a
/// drawn river card, are solved as river PBSs: the beliefs a net-led turn
/// search reaches and queries, rather than the blueprint's own.
fn turn_samples(g: &Generate, bundle: &ServingBundle, deal: u64, net: &Arc<ValueNet>) -> Result<Vec<Sample>, String> {
    let config = HandConfig::new(50, 100, 0).map_err(|e| e.0)?;
    let stack = g.stacks[(deal % g.stacks.len() as u64) as usize] * config.big_blind;
    let deck = deck_for(g.seed, deal);
    let mut bots = [BlueprintPolicy::new(bundle).map_err(|e| e.0)?, BlueprintPolicy::new(bundle).map_err(|e| e.0)?];
    let mut rngs = [0u64, 1].map(|s| PythonRandom::new(seed_int("pbs-seat", &[g.seed, deal, s])));
    let mut state = start_hand(config, &[Some(stack), Some(stack)], 0, &deck).map_err(|e| e.0)?;
    loop {
        let Some(seat) = state.to_act else { return Ok(Vec::new()) };
        if state.street == Street::Turn {
            break;
        }
        if state.street > Street::Turn {
            return Ok(Vec::new());
        }
        let action = bots[seat].act(&seat_view(&state, seat), &mut rngs[seat]).map_err(|e| e.0)?;
        state = apply(&state, action).map_err(|e| e.0)?;
    }
    let seat = state.to_act.expect("someone acts");
    let view = seat_view(&state, seat);
    let bot = &mut bots[seat];
    bot.probe(&view, &mut rngs[seat].clone());
    let d = bot.depth_index(&view);
    let hands = hands_off(&state.board);
    let ranges =
        blueprint_ranges(bundle, d, &bot.last_path, &state.board, &hands, g.floor, Street::Turn).map_err(|e| e.0)?;
    let sizes = turn_sizes_named("search-turn").expect("search-turn sizes");
    let mut solve =
        TurnSolve::new_with_value_net(&state, &[], sizes, ranges, hands.clone(), None, bundle, d, 3, net.clone())
            .map_err(|e| e.0)?;
    solve.run(g.turn_iterations, None);
    let leaves = solve.leaf_beliefs();
    let mut rng = SplitMix::new(seed_int("pbs-turn-leaves", &[g.seed, deal]));
    let mut weights: Vec<f64> =
        leaves.iter().map(|(_, r)| (r[0].iter().sum::<f64>() * r[1].iter().sum::<f64>()).max(0.0).sqrt()).collect();
    let n = state.dealt_in.iter().filter(|&&x| x).count();
    let mut out = Vec::new();
    for _ in 0..g.turn_leaves.min(leaves.len()) {
        let total: f64 = weights.iter().sum();
        if total <= 0.0 {
            break;
        }
        let mut x = rng.uniform() * total;
        let mut k = 0;
        while k + 1 < weights.len() && x >= weights[k] {
            x -= weights[k];
            k += 1;
        }
        weights[k] = 0.0;
        let (path, leaf_ranges) = &leaves[k];
        // A river card the board and the dealt hands leave (the state still
        // plays its real hands out), put where the deck deals the river.
        let unseen: Vec<u8> = (0..52u8)
            .filter(|c| !state.board.contains(c) && !state.hole_cards.iter().flatten().any(|h| h.contains(c)))
            .collect();
        let card = unseen[rng.below(unseen.len())];
        let mut river = state.clone();
        let at = river.deck.iter().position(|&c| c == card).expect("a card of the deck");
        river.deck.swap(at, 2 * n + 7);
        for &a in path {
            river = apply(&river, a).map_err(|e| e.0)?;
        }
        if river.street != Street::River || river.to_act.is_none() || river.board.len() != 5 {
            return Err(format!("deal {deal}: a leaf's path did not reach the river's start"));
        }
        let local = hands_off(&river.board);
        let ranges: [Vec<f64>; 2] = [0, 1].map(|role| {
            local
                .iter()
                .map(|h| {
                    let i = hands.iter().position(|x| x == h || *x == [h[1], h[0]]).expect("a turn hand");
                    leaf_ranges[role][i].max(g.floor * 1e-3)
                })
                .collect()
        });
        if ranges.iter().any(|r| r.iter().sum::<f64>() <= 0.0) {
            continue;
        }
        let behind = river.seat_order().iter().map(|&s| river.stacks[s]).min().unwrap_or(0);
        let mut rs =
            RiverSolve::new(&river, &[], &SEARCH_RIVER, ranges.clone(), local.clone(), None).map_err(|e| e.0)?;
        rs.run(g.iterations, None);
        out.push(Sample {
            board: [river.board[0], river.board[1], river.board[2], river.board[3], river.board[4]],
            pot: river.pot() as F,
            behind: behind as F,
            ranges: ranges.map(|r| r.into_iter().map(|x| x as F).collect()),
            values: [rs.hand_values(0), rs.hand_values(1)],
        });
    }
    Ok(out)
}

/// Flop-leaf PBS targets of one deal (`--street flop`): plays the blueprint to
/// the start of the turn (the flop's closing state), lifts the flop-closing
/// ranges over all 1,176 flop hands, solves `g.turn_cards` deterministic unseen
/// turn cards with `TurnSolve` (using `--turn-net` if given, else continuation
/// leaves), and averages each hand's solved turn values across unblocked cards.
fn flop_deal_samples(g: &Generate, bundle: &ServingBundle, deal: u64) -> Result<Vec<FlopSample>, String> {
    let config = HandConfig::new(50, 100, 0).map_err(|e| e.0)?;
    let stack = g.stacks[(deal % g.stacks.len() as u64) as usize] * config.big_blind;
    let deck = deck_for(g.seed, deal);
    let mut bots = [BlueprintPolicy::new(bundle).map_err(|e| e.0)?, BlueprintPolicy::new(bundle).map_err(|e| e.0)?];
    let mut rngs = [0u64, 1].map(|s| PythonRandom::new(seed_int("pbs-seat", &[g.seed, deal, s])));
    let mut state = start_hand(config, &[Some(stack), Some(stack)], 0, &deck).map_err(|e| e.0)?;
    loop {
        let Some(seat) = state.to_act else { return Ok(Vec::new()) };
        if state.street == Street::Turn {
            break;
        }
        if state.street > Street::Turn {
            return Ok(Vec::new());
        }
        let action = bots[seat].act(&seat_view(&state, seat), &mut rngs[seat]).map_err(|e| e.0)?;
        state = apply(&state, action).map_err(|e| e.0)?;
    }
    let seat = state.to_act.expect("someone acts");
    let view = seat_view(&state, seat);
    let bot = &mut bots[seat];
    bot.probe(&view, &mut rngs[seat].clone());
    let d = bot.depth_index(&view);
    let flop_board = [state.board[0], state.board[1], state.board[2]];
    let flop_hands = hands_off(&flop_board);
    let base = blueprint_ranges(bundle, d, &bot.last_path, &flop_board, &flop_hands, g.floor, Street::Turn)
        .map_err(|e| e.0)?;
    let behind = state.seat_order().iter().map(|&s| state.stacks[s]).min().unwrap_or(0);
    let pct = flop_strength_percentiles(&flop_board, &flop_hands);
    let sizes = turn_sizes_named("search-turn").expect("search-turn sizes");
    let unseen: Vec<u8> = (0..52u8)
        .filter(|c| !flop_board.contains(c) && !state.hole_cards.iter().flatten().any(|h| h.contains(c)))
        .collect();
    let n_players = state.dealt_in.iter().filter(|&&x| x).count();
    let mut out = Vec::new();
    for copy in 0..=g.perturb {
        let mut ranges = base.clone();
        if copy > 0 {
            let mut rng = SplitMix::new(seed_int("pbs-flop-perturb", &[g.seed, deal, copy]));
            for range in ranges.iter_mut() {
                let coarse: Vec<f64> = (0..8).map(|_| rng.normal() * g.sigma).collect();
                for (r, &p) in range.iter_mut().zip(&pct) {
                    let (lo, _, _) = soft_bin(p);
                    *r *= (coarse[lo * 8 / BINS] + 0.25 * g.sigma * rng.normal()).exp();
                }
            }
        }
        let mut rng_cards = SplitMix::new(seed_int("pbs-flop-turns", &[g.seed, deal, copy]));
        let k_turns = g.turn_cards.clamp(1, unseen.len());
        // Suit-stratified, rank-balanced turn-card selection with exact unbiased
        // stratum importance weights (`pool_s.len() / take_s`) so flush-completing
        // and overcard turn cards occur at exact expectation with minimal variance.
        let mut by_suit: [Vec<u8>; 4] = std::array::from_fn(|_| Vec::new());
        for &c in &unseen {
            by_suit[suit(c) as usize].push(c);
        }
        for s_cards in &mut by_suit {
            s_cards.sort_unstable();
        }
        let mut suit_order = [0usize, 1, 2, 3];
        for i in (1..4).rev() {
            let j = rng_cards.below(i + 1);
            suit_order.swap(i, j);
        }
        let mut take = [0usize; 4];
        let mut rem = k_turns;
        while rem > 0 {
            let mut progressed = false;
            for &s in &suit_order {
                if rem == 0 {
                    break;
                }
                if take[s] < by_suit[s].len() {
                    take[s] += 1;
                    rem -= 1;
                    progressed = true;
                }
            }
            if !progressed {
                break;
            }
        }
        let mut selected: Vec<(u8, f64)> = Vec::with_capacity(k_turns);
        for s in 0..4usize {
            let t_s = take[s];
            if t_s == 0 {
                continue;
            }
            let m = by_suit[s].len();
            let w_s = m as f64 / t_s as f64;
            for b in 0..t_s {
                let lo = b * m / t_s;
                let hi = ((b + 1) * m / t_s).max(lo + 1).min(m);
                let idx = lo + rng_cards.below(hi - lo);
                selected.push((by_suit[s][idx], w_s));
            }
        }
        let mut sum_val = [vec![0.0f64; flop_hands.len()], vec![0.0f64; flop_hands.len()]];
        let mut wt_val = vec![0.0f64; flop_hands.len()];

        for (card, card_w) in selected {
            let mut tstate = state.clone();
            tstate.board[3] = card;
            if let Some(at) = tstate.deck.iter().position(|&c| c == card) {
                tstate.deck.swap(at, 2 * n_players + 5);
            }
            let local_idx: Vec<usize> = (0..flop_hands.len()).filter(|&i| !flop_hands[i].contains(&card)).collect();
            let local_hands: Vec<[u8; 2]> = local_idx.iter().map(|&i| flop_hands[i]).collect();
            let local_ranges: [Vec<f64>; 2] = [0, 1].map(|role| local_idx.iter().map(|&i| ranges[role][i]).collect());
            let mut tsolve = match &g.turn_net {
                Some(net) => TurnSolve::new_with_value_net(
                    &tstate,
                    &[],
                    sizes,
                    local_ranges,
                    local_hands,
                    None,
                    bundle,
                    d,
                    3,
                    net.clone(),
                )
                .map_err(|e| e.0)?,
                None => {
                    let abs_name = bundle.manifest["abstraction"].as_str().unwrap_or("hu-m1");
                    let abs = abstraction_named(abs_name).ok_or_else(|| format!("unknown abstraction {abs_name:?}"))?;
                    TurnSolve::new(&tstate, &[], sizes, local_ranges, local_hands, None, bundle, d, abs, 3)
                        .map_err(|e| e.0)?
                }
            };
            tsolve.run(g.turn_iterations, None);
            let hv = [tsolve.hand_values(0), tsolve.hand_values(1)];
            for (li, &fi) in local_idx.iter().enumerate() {
                sum_val[0][fi] += card_w * hv[0][li] as f64;
                sum_val[1][fi] += card_w * hv[1][li] as f64;
                wt_val[fi] += card_w;
            }
        }
        let values: [Vec<F>; 2] = [0, 1].map(|role| {
            (0..flop_hands.len())
                .map(|i| if wt_val[i] > 0.0 { (sum_val[role][i] / wt_val[i]) as F } else { 0.0 })
                .collect()
        });
        out.push(FlopSample {
            board: flop_board,
            pot: state.pot() as F,
            behind: behind as F,
            ranges: ranges.map(|r| r.into_iter().map(|x| x as F).collect()),
            values,
        });
    }
    Ok(out)
}

fn generate(args: &[String]) -> Result<(), String> {
    let mut g = Generate {
        bundle: PathBuf::new(),
        out: PathBuf::new(),
        deals: 1000,
        seed: 0,
        threads: 3,
        iterations: 200,
        stacks: vec![50, 100, 200],
        perturb: 1,
        sigma: 1.0,
        floor: 0.002,
        verify: true,
        street: "river".into(),
        turn_cards: 4,
        turn_net: None,
        turn_leaves: 4,
        turn_iterations: 100,
    };
    let mut turn_net_path = None;
    let (mut bundle, mut out) = (None, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{arg} needs a value"));
        let num = |v: String| v.parse::<f64>().map_err(|e| format!("{arg}: {e}"));
        match arg.as_str() {
            "--out" => out = Some(PathBuf::from(value()?)),
            "--deals" => g.deals = num(value()?)? as u64,
            "--seed" => g.seed = num(value()?)? as u64,
            "--threads" => g.threads = num(value()?)? as usize,
            "--iterations" => g.iterations = num(value()?)? as usize,
            "--perturb" => g.perturb = num(value()?)? as u64,
            "--sigma" => g.sigma = num(value()?)?,
            "--floor" => g.floor = num(value()?)?,
            "--stacks" => {
                g.stacks = value()?
                    .split(',')
                    .map(|s| s.parse().map_err(|e| format!("--stacks: {e}")))
                    .collect::<Result<_, _>>()?
            }
            "--no-verify" => g.verify = false,
            "--street" => g.street = value()?,
            "--turn-cards" => g.turn_cards = num(value()?)? as usize,
            "--turn-net" => turn_net_path = Some(PathBuf::from(value()?)),
            "--turn-leaves" => g.turn_leaves = num(value()?)? as usize,
            "--turn-iterations" => g.turn_iterations = num(value()?)? as usize,
            _ if !arg.starts_with('-') && bundle.is_none() => bundle = Some(PathBuf::from(arg)),
            _ => return Err(format!("unknown argument {arg}")),
        }
    }
    g.bundle = bundle.ok_or("usage: pbs-value generate <bundle> --out <samples.pbs>")?;
    g.out = out.ok_or("generate needs --out")?;
    let turn_net_sha = match &turn_net_path {
        Some(path) => {
            g.turn_net = Some(Arc::new(ValueNet::load(path)?));
            Some(sha256(path)?)
        }
        None => None,
    };
    if g.street != "river" && g.street != "flop" {
        return Err(format!("--street must be river or flop, got {:?}", g.street));
    }
    let bundle = ServingBundle::open(&g.bundle, g.verify).map_err(|e| e.0)?;
    let started = Instant::now();
    let block = 30u64;
    let mut written = 0usize;
    let mut first = true;
    let mut start = 0u64;
    while start < g.deals {
        let end = (start + block).min(g.deals);
        let next = AtomicUsize::new(start as usize);
        if g.street == "flop" {
            let found: Mutex<Vec<(u64, Vec<FlopSample>)>> = Mutex::new(Vec::new());
            let failed: Mutex<Option<String>> = Mutex::new(None);
            std::thread::scope(|scope| {
                for _ in 0..g.threads.max(1) {
                    scope.spawn(|| {
                        loop {
                            let deal = next.fetch_add(1, Ordering::Relaxed) as u64;
                            if deal >= end {
                                return;
                            }
                            match flop_deal_samples(&g, &bundle, deal) {
                                Ok(s) => found.lock().expect("samples").push((deal, s)),
                                Err(e) => *failed.lock().expect("error") = Some(format!("deal {deal}: {e}")),
                            }
                        }
                    });
                }
            });
            if let Some(e) = failed.into_inner().expect("error") {
                return Err(e);
            }
            let mut found = found.into_inner().expect("samples");
            found.sort_by_key(|(d, _)| *d);
            let samples: Vec<FlopSample> = found.into_iter().flat_map(|(_, s)| s).collect();
            write_flop_samples(&g.out, &samples, first).map_err(|e| format!("{}: {e}", g.out.display()))?;
            first = false;
            written += samples.len();
        } else {
            let found: Mutex<Vec<(u64, Vec<Sample>)>> = Mutex::new(Vec::new());
            let failed: Mutex<Option<String>> = Mutex::new(None);
            std::thread::scope(|scope| {
                for _ in 0..g.threads.max(1) {
                    scope.spawn(|| {
                        loop {
                            let deal = next.fetch_add(1, Ordering::Relaxed) as u64;
                            if deal >= end {
                                return;
                            }
                            match deal_samples(&g, &bundle, deal) {
                                Ok(s) => found.lock().expect("samples").push((deal, s)),
                                Err(e) => *failed.lock().expect("error") = Some(format!("deal {deal}: {e}")),
                            }
                        }
                    });
                }
            });
            if let Some(e) = failed.into_inner().expect("error") {
                return Err(e);
            }
            let mut found = found.into_inner().expect("samples");
            found.sort_by_key(|(d, _)| *d);
            let samples: Vec<Sample> = found.into_iter().flat_map(|(_, s)| s).collect();
            write_samples(&g.out, &samples, first).map_err(|e| format!("{}: {e}", g.out.display()))?;
            first = false;
            written += samples.len();
        }
        start = end;
        let secs = started.elapsed().as_secs_f64();
        eprintln!(
            "{end}/{} deals, {written} samples, {secs:.0} s ({:.2} s a sample)",
            g.deals,
            secs / written.max(1) as f64
        );
    }
    let manifest = json!({
        "format": if g.street == "flop" { "rivermind-pbs-flop-samples-1" } else { "rivermind-pbs-samples-1" },
        "street": g.street,
        "file": g.out.file_name().map(|f| f.to_string_lossy().to_string()),
        "sha256": sha256(&g.out)?,
        "samples": written,
        "bundle": g.bundle.to_string_lossy(),
        "deals": g.deals,
        "seed": g.seed,
        "iterations": g.iterations,
        "river_sizes": SEARCH_RIVER.name,
        "stacks_bb": g.stacks,
        "perturb": g.perturb,
        "sigma": g.sigma,
        "floor": g.floor,
        "turn_cards": (g.street == "flop").then_some(g.turn_cards),
        "turn_sampling": (g.street == "flop").then_some("suit-stratified"),
        "turn_net": turn_net_path.as_ref().map(|p| p.to_string_lossy().to_string()),
        "turn_net_sha256": turn_net_sha,
        "turn_leaves": (g.street == "river" && g.turn_net.is_some()).then_some(g.turn_leaves),
        "turn_iterations": (g.street == "flop" || g.turn_net.is_some()).then_some(g.turn_iterations),
        "seconds": started.elapsed().as_secs_f64(),
        "threads": g.threads,
        "commit": commit(),
    });
    let path = g.out.with_extension("json");
    std::fs::write(&path, serde_json::to_string_pretty(&manifest).expect("json") + "\n")
        .map_err(|e| format!("{}: {e}", path.display()))?;
    println!("{}", serde_json::to_string_pretty(&manifest).expect("json"));
    Ok(())
}

/// The samples' examples, weighted as `weighting` says (`Weighting::Reach`
/// scales each by its pair weight over their mean, capped at `reach_cap`).
fn examples(samples: &[Sample], weighting: Weighting, reach_cap: f64) -> Vec<Example> {
    let mut out: Vec<(Example, f64)> = samples
        .iter()
        .map(|s| {
            let hands = hands_off(&s.board);
            s.weighted_example(&strength_percentiles(&s.board, &hands), &hands, weighting)
        })
        .collect();
    if weighting == Weighting::Reach && !out.is_empty() {
        let mean = out.iter().map(|(_, p)| p).sum::<f64>() / out.len() as f64;
        if mean > 0.0 {
            for (e, p) in out.iter_mut() {
                let scale = (*p / mean).min(reach_cap) as F;
                e.m.iter_mut().for_each(|m| *m *= scale);
            }
        }
    }
    out.into_iter().map(|(e, _)| e).collect()
}

fn flop_examples(samples: &[FlopSample], weighting: Weighting, reach_cap: f64, flop_v1: bool) -> Vec<Example> {
    let mut out: Vec<(Example, f64)> = samples
        .iter()
        .map(|s| {
            let hands = hands_off(&s.board);
            if flop_v1 {
                s.weighted_example(&flop_strength_percentiles(&s.board, &hands), &hands, weighting)
            } else {
                let profile = FlopHandProfile::compute(&s.board, &hands);
                s.weighted_example_v2(&profile, &hands, weighting)
            }
        })
        .collect();
    if weighting == Weighting::Reach && !out.is_empty() {
        let mean = out.iter().map(|(_, p)| p).sum::<f64>() / out.len() as f64;
        if mean > 0.0 {
            for (e, p) in out.iter_mut() {
                let scale = (*p / mean).min(reach_cap) as F;
                e.m.iter_mut().for_each(|m| *m *= scale);
            }
        }
    }
    out.into_iter().map(|(e, _)| e).collect()
}

fn train(args: &[String]) -> Result<(), String> {
    let (mut data, mut out, mut valid) = (Vec::new(), None, None);
    let mut hidden = vec![128usize, 128];
    let mut settings = TrainSettings::default();
    let mut weighting = Weighting::Uniform;
    let mut reach_cap = 20.0f64;
    let mut flop_v1 = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{arg} needs a value"));
        let num = |v: String| v.parse::<f64>().map_err(|e| format!("{arg}: {e}"));
        match arg.as_str() {
            "--out" => out = Some(PathBuf::from(value()?)),
            "--valid" => valid = Some(PathBuf::from(value()?)),
            "--hidden" => {
                hidden = value()?
                    .split(',')
                    .map(|s| s.parse().map_err(|e| format!("--hidden: {e}")))
                    .collect::<Result<_, _>>()?
            }
            "--epochs" => settings.epochs = num(value()?)? as usize,
            "--batch" => settings.batch = num(value()?)? as usize,
            "--lr" => settings.learning_rate = num(value()?)?,
            "--final-rate" => settings.final_rate = num(value()?)?,
            "--seed" => settings.seed = num(value()?)? as u64,
            "--huber" => settings.huber = num(value()?)? as F,
            "--weight-decay" => settings.weight_decay = num(value()?)?,
            "--weighting" => weighting = Weighting::parse(&value()?)?,
            "--reach-cap" => reach_cap = num(value()?)?,
            "--flop-v1" => flop_v1 = true,
            _ if !arg.starts_with('-') => data.push(PathBuf::from(arg)),
            _ => return Err(format!("unknown argument {arg}")),
        }
    }
    let out = out.ok_or("train needs --out")?;
    if data.is_empty() {
        return Err("usage: pbs-value train <samples.pbs>... --out <net.json>".into());
    }
    let is_flop = is_flop_sample_file(&data[0]).map_err(|e| format!("{}: {e}", data[0].display()))?;
    let mut sources = Vec::new();
    let (train_set, valid_set) = if is_flop {
        let mut samples = Vec::new();
        for path in &data {
            samples.extend(read_flop_samples(path).map_err(|e| format!("{}: {e}", path.display()))?);
            sources.push(json!({"file": path.to_string_lossy(), "sha256": sha256(path)?}));
        }
        let ts = flop_examples(&samples, weighting, reach_cap, flop_v1);
        drop(samples);
        let vs = match &valid {
            Some(path) => flop_examples(
                &read_flop_samples(path).map_err(|e| format!("{}: {e}", path.display()))?,
                weighting,
                reach_cap,
                flop_v1,
            ),
            None => Vec::new(),
        };
        (ts, vs)
    } else {
        let mut samples = Vec::new();
        for path in &data {
            samples.extend(read_samples(path).map_err(|e| format!("{}: {e}", path.display()))?);
            sources.push(json!({"file": path.to_string_lossy(), "sha256": sha256(path)?}));
        }
        let ts = examples(&samples, weighting, reach_cap);
        drop(samples);
        let vs = match &valid {
            Some(path) => {
                examples(&read_samples(path).map_err(|e| format!("{}: {e}", path.display()))?, weighting, reach_cap)
            }
            None => Vec::new(),
        };
        (ts, vs)
    };
    let mut net = if is_flop {
        if flop_v1 { ValueNet::new_flop_v1(&hidden, settings.seed) } else { ValueNet::new_flop(&hidden, settings.seed) }
    } else {
        ValueNet::new(&hidden, settings.seed)
    };
    eprintln!("{} training examples, {} parameters", train_set.len(), net.parameters());
    let started = Instant::now();
    let mut curve = Vec::new();
    net.train(&train_set, settings, |epoch, loss| {
        eprintln!("epoch {epoch}: train {loss:.5} ({:.0} s)", started.elapsed().as_secs_f64());
        curve.push(loss);
    });
    let train_loss = net.loss(&train_set, settings.huber);
    let valid_loss = (!valid_set.is_empty()).then(|| net.loss(&valid_set, settings.huber));
    net.trained = json!({
        "data": sources,
        "valid": valid.as_ref().map(|p| p.to_string_lossy().to_string()),
        "examples": train_set.len(),
        "hidden": hidden,
        "parameters": net.parameters(),
        "epochs": settings.epochs,
        "batch": settings.batch,
        "learning_rate": settings.learning_rate,
        "final_rate": settings.final_rate,
        "huber": settings.huber,
        "weight_decay": settings.weight_decay,
        "weighting": weighting.name(),
        "reach_cap": (weighting == Weighting::Reach).then_some(reach_cap),
        "seed": settings.seed,
        "train_loss": train_loss,
        "valid_loss": valid_loss,
        "loss_by_epoch": curve,
        "seconds": started.elapsed().as_secs_f64(),
        "commit": commit(),
    });
    net.save(&out)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "net": out.to_string_lossy(),
            "sha256": sha256(&out)?,
            "train_loss": train_loss,
            "valid_loss": valid_loss,
            "parameters": net.parameters(),
            "seconds": started.elapsed().as_secs_f64(),
        }))
        .expect("json")
    );
    Ok(())
}

/// Weighted mean absolute errors, in pots.
#[derive(Default, Clone, Copy)]
struct Errors {
    weight: f64,
    net: f64,
    check_down: f64,
    bins: f64,
    /// The game value's error (the weighted mean of the hands' errors, signed).
    game_net: f64,
    game_check_down: f64,
    /// Each sample's own weighted mean error, summed (every sample counting the same).
    sample_net: f64,
    sample_check_down: f64,
    samples: usize,
}

impl Errors {
    fn add(&mut self, other: &Errors) {
        self.weight += other.weight;
        self.net += other.net;
        self.check_down += other.check_down;
        self.bins += other.bins;
        self.game_net += other.game_net;
        self.game_check_down += other.game_check_down;
        self.sample_net += other.sample_net;
        self.sample_check_down += other.sample_check_down;
        self.samples += other.samples;
    }

    fn report(&self) -> serde_json::Value {
        let w = self.weight.max(1e-300);
        let n = self.samples.max(1) as f64;
        json!({
            "samples": self.samples,
            "net_mae_pots": self.net / w,
            "check_down_mae_pots": self.check_down / w,
            "target_bins_mae_pots": self.bins / w,
            "net_game_value_mae_pots": self.game_net / n,
            "check_down_game_value_mae_pots": self.game_check_down / n,
            "net_mae_pots_sample_mean": self.sample_net / n,
            "check_down_mae_pots_sample_mean": self.sample_check_down / n,
        })
    }
}

fn measure(net: &ValueNet, s: &Sample) -> Errors {
    let hands = hands_off(&s.board);
    let pct = strength_percentiles(&s.board, &hands);
    let ranges = [&s.ranges[0][..], &s.ranges[1][..]];
    let (ev, weight) = net.river_values(&hands, &pct, ranges, s.pot, s.behind, &s.board);
    let target = s.example(&pct);
    let down =
        [check_down_values(&hands, &pct, &s.ranges[1], s.pot), check_down_values(&hands, &pct, &s.ranges[0], s.pot)];
    let pot = s.pot as f64;
    let mut e = Errors { samples: 1, ..Errors::default() };
    let pairs: f64 = (0..hands.len()).map(|h| s.ranges[0][h] as f64 * weight[0][h] as f64).sum();
    for role in 0..2 {
        let (mut g_true, mut g_net, mut g_down) = (0.0, 0.0, 0.0);
        for h in 0..hands.len() {
            let w = s.ranges[role][h] as f64 * weight[role][h] as f64;
            if w <= 0.0 {
                continue;
            }
            let truth = s.values[role][h] as f64 / pot;
            let (lo, hi, t) = soft_bin(pct[h]);
            let binned =
                target.y[role * BINS + lo] as f64 * (1.0 - t as f64) + target.y[role * BINS + hi] as f64 * t as f64;
            e.weight += w;
            e.net += w * (ev[role][h] as f64 / pot - truth).abs();
            e.check_down += w * (down[role][h] as f64 / pot - truth).abs();
            e.bins += w * (binned - truth).abs();
            g_true += w * truth;
            g_net += w * ev[role][h] as f64 / pot;
            g_down += w * down[role][h] as f64 / pot;
        }
        if pairs > 0.0 {
            e.game_net += ((g_net - g_true) / pairs).abs() / 2.0;
            e.game_check_down += ((g_down - g_true) / pairs).abs() / 2.0;
        }
    }
    if e.weight > 0.0 {
        e.sample_net = e.net / e.weight;
        e.sample_check_down = e.check_down / e.weight;
    }
    e
}

fn measure_flop(net: &ValueNet, s: &FlopSample) -> Errors {
    let hands = hands_off(&s.board);
    let profile = FlopHandProfile::compute(&s.board, &hands);
    let ranges = [&s.ranges[0][..], &s.ranges[1][..]];
    let (ev, weight) = net.flop_values_from_profile(&hands, &profile, ranges, s.pot, s.behind, &s.board);
    let target = if net.is_flop_v2() { s.example_v2(&profile) } else { s.example(&profile.eq_pct) };
    let down = [
        check_down_values(&hands, &profile.eq_pct, &s.ranges[1], s.pot),
        check_down_values(&hands, &profile.eq_pct, &s.ranges[0], s.pot),
    ];
    let pot = s.pot as f64;
    let mut e = Errors { samples: 1, ..Errors::default() };
    let pairs: f64 = (0..hands.len()).map(|h| s.ranges[0][h] as f64 * weight[0][h] as f64).sum();
    for role in 0..2 {
        let (mut g_true, mut g_net, mut g_down) = (0.0, 0.0, 0.0);
        for h in 0..hands.len() {
            let w = s.ranges[role][h] as f64 * weight[role][h] as f64;
            if w <= 0.0 {
                continue;
            }
            let truth = s.values[role][h] as f64 / pot;
            let binned = if net.is_flop_v2() {
                let (lo, hi, t) = soft_bin_stratum(profile.stratum[h], profile.stratum_pct[h]);
                target.y[role * FLOP_BINS + lo] as f64 * (1.0 - t as f64)
                    + target.y[role * FLOP_BINS + hi] as f64 * t as f64
            } else {
                let (lo, hi, t) = soft_bin(profile.eq_pct[h]);
                target.y[role * BINS + lo] as f64 * (1.0 - t as f64) + target.y[role * BINS + hi] as f64 * t as f64
            };
            e.weight += w;
            e.net += w * (ev[role][h] as f64 / pot - truth).abs();
            e.check_down += w * (down[role][h] as f64 / pot - truth).abs();
            e.bins += w * (binned - truth).abs();
            g_true += w * truth;
            g_net += w * ev[role][h] as f64 / pot;
            g_down += w * down[role][h] as f64 / pot;
        }
        if pairs > 0.0 {
            e.game_net += ((g_net - g_true) / pairs).abs() / 2.0;
            e.game_check_down += ((g_down - g_true) / pairs).abs() / 2.0;
        }
    }
    if e.weight > 0.0 {
        e.sample_net = e.net / e.weight;
        e.sample_check_down = e.check_down / e.weight;
    }
    e
}

fn eval(args: &[String]) -> Result<(), String> {
    let (mut paths, mut out) = (Vec::new(), None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--out" => out = Some(PathBuf::from(it.next().ok_or("--out needs a value")?)),
            _ if !arg.starts_with('-') => paths.push(PathBuf::from(arg)),
            _ => return Err(format!("unknown argument {arg}")),
        }
    }
    let [net_path, data_path] = paths.as_slice() else {
        return Err("usage: pbs-value eval <net.json> <samples.pbs>".into());
    };
    let is_flop = is_flop_sample_file(data_path).map_err(|e| format!("{}: {e}", data_path.display()))?;
    let net = if is_flop { ValueNet::load_flop(net_path)? } else { ValueNet::load(net_path)? };
    let mut all = Errors::default();
    let groups = [("spr<1", 0.0, 1.0), ("spr 1-3", 1.0, 3.0), ("spr>=3", 3.0, f64::INFINITY)];
    let mut by = vec![Errors::default(); groups.len()];
    let started = Instant::now();
    let per_query = if is_flop {
        let samples = read_flop_samples(data_path).map_err(|e| format!("{}: {e}", data_path.display()))?;
        for s in &samples {
            let e = measure_flop(&net, s);
            all.add(&e);
            let spr = s.behind as f64 / s.pot as f64;
            if let Some(g) = groups.iter().position(|&(_, lo, hi)| spr >= lo && spr < hi) {
                by[g].add(&e);
            }
        }
        let timed = Instant::now();
        for s in &samples {
            let hands = hands_off(&s.board);
            let profile = FlopHandProfile::compute(&s.board, &hands);
            let _ =
                net.flop_values_from_profile(&hands, &profile, [&s.ranges[0], &s.ranges[1]], s.pot, s.behind, &s.board);
        }
        timed.elapsed().as_secs_f64() / samples.len().max(1) as f64
    } else {
        let samples = read_samples(data_path).map_err(|e| format!("{}: {e}", data_path.display()))?;
        for s in &samples {
            let e = measure(&net, s);
            all.add(&e);
            let spr = s.behind as f64 / s.pot as f64;
            if let Some(g) = groups.iter().position(|&(_, lo, hi)| spr >= lo && spr < hi) {
                by[g].add(&e);
            }
        }
        let timed = Instant::now();
        for s in &samples {
            let hands = hands_off(&s.board);
            let pct = strength_percentiles(&s.board, &hands);
            let _ = net.river_values(&hands, &pct, [&s.ranges[0], &s.ranges[1]], s.pot, s.behind, &s.board);
        }
        timed.elapsed().as_secs_f64() / samples.len().max(1) as f64
    };
    let mut report = json!({
        "net": net_path.to_string_lossy(),
        "net_format": net.format,
        "net_bins": net.bins,
        "net_sha256": sha256(net_path)?,
        "samples_file": data_path.to_string_lossy(),
        "samples_sha256": sha256(data_path)?,
        "all": all.report(),
        "seconds_per_query_with_percentiles": per_query,
        "seconds": started.elapsed().as_secs_f64(),
        "commit": commit(),
    });
    for ((name, _, _), e) in groups.iter().zip(&by) {
        report[name] = e.report();
    }
    let text = serde_json::to_string_pretty(&report).expect("json");
    if let Some(out) = out {
        std::fs::write(&out, text.clone() + "\n").map_err(|e| format!("{}: {e}", out.display()))?;
    }
    println!("{text}");
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("generate") => generate(&args[1..]),
        Some("train") => train(&args[1..]),
        Some("eval") => eval(&args[1..]),
        _ => Err("usage: pbs-value generate|train|eval ...".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("pbs-value: {e}");
            ExitCode::FAILURE
        }
    }
}
