//! Self-play fuzzing: random legal play with random stakes and stacks,
//! checking the engine's invariants (P9.3c, ported from
//! `rivermind/engine/fuzz.py`).
//!
//! Every draw is `random.Random`'s, in Python's order, so a hand seeded the
//! same way is the same hand in both: the differential hands
//! (`engine-reference hands`) are the ones Python's `differential.py` wrote.
//! Each hand checks after every action that:
//!
//! - chips are conserved and no stack, bet or contribution goes negative;
//! - the chosen legal action applies, and nearby illegal actions are refused;
//! - the hand ends within a bounded number of actions;
//! - once the hand is over, the pots and returned bet equal what was put in,
//!   and every final stack equals its start minus what it put in plus what it
//!   won.

use serde_json::{Map, Value, json};

use crate::cards::Card;
use crate::pyrandom::PythonRandom;
use crate::state::{Action, ActionKind, HandConfig, HandState, LegalActions, apply, legal_actions, start_hand};

pub const MAX_ACTIONS: usize = 4_000;

/// `random_config`: the usual stakes half the time, else random blinds and ante.
pub fn random_config(rng: &mut PythonRandom) -> HandConfig {
    if rng.random() < 0.5 {
        let ante = *rng.choice(&[0, 0, 10, 25]);
        return HandConfig::new(50, 100, ante).expect("valid stakes");
    }
    let small = rng.randint(1, 50);
    let big = rng.randint(small, 2 * small);
    // Python builds the tuple, drawing the last ante, before choosing.
    let last = rng.randint(1, big);
    let ante = *rng.choice(&[0, 0, 0, last]);
    HandConfig::new(small, big, ante).expect("valid stakes")
}

/// `random_stacks`: mostly deep stacks, with empty seats and short stacks mixed in.
pub fn random_stacks(num_seats: usize, config: &HandConfig, rng: &mut PythonRandom) -> Vec<Option<i64>> {
    loop {
        let mut stacks = Vec::with_capacity(num_seats);
        for _ in 0..num_seats {
            let roll = rng.random();
            stacks.push(if roll < 0.15 {
                None
            } else if roll < 0.35 {
                Some(rng.randint(1, 3 * config.big_blind))
            } else {
                Some(rng.randint(config.big_blind, 300 * config.big_blind))
            });
        }
        if stacks.iter().filter(|s| s.is_some_and(|s| s > 0)).count() >= 2 {
            return stacks;
        }
    }
}

/// `random_action`: folds, passive and aggressive actions weighted 2:6:2 (when
/// legal), and bet sizes mixing the minimum, half pot, pot, a uniform pick and
/// all-in.
pub fn random_action(state: &HandState, legal: &LegalActions, rng: &mut PythonRandom) -> Action {
    let roll = rng.random();
    let passive = if legal.can_check { Action::CHECK } else { Action::CALL };
    if legal.can_fold && roll < 0.2 {
        return Action::FOLD;
    }
    let Some(kind) = legal.raise_kind.filter(|_| roll >= 0.8) else { return passive };
    let (lo, hi) = (legal.min_to, legal.max_to);
    let pot_to = state.current_bet + state.pot() + (state.current_bet - state.street_bets[legal.seat]);
    let size_roll = rng.random();
    let size = if size_roll < 0.4 {
        lo
    } else if size_roll < 0.6 {
        pot_to.div_euclid(2)
    } else if size_roll < 0.8 {
        pot_to
    } else if size_roll < 0.95 {
        rng.randint(lo, hi)
    } else {
        hi
    };
    Action { kind, amount: Some(size.max(lo).min(hi)) }
}

/// Actions just outside the legal set, all of which must be refused.
pub fn illegal_near(state: &HandState, legal: &LegalActions) -> Vec<Action> {
    let mut bad = Vec::new();
    if !legal.can_fold {
        bad.push(Action::FOLD);
    }
    if !legal.can_check {
        bad.push(Action::CHECK);
    }
    if legal.call == 0 {
        bad.push(Action::CALL);
    }
    match legal.raise_kind {
        None => {
            bad.push(Action::bet(state.current_bet + state.config.big_blind));
            bad.push(Action::raise_to(state.current_bet + state.config.big_blind));
        }
        Some(kind) => {
            let other = if kind == ActionKind::Raise { ActionKind::Bet } else { ActionKind::Raise };
            bad.push(Action { kind: other, amount: Some(legal.min_to) });
            bad.push(Action { kind, amount: Some(legal.min_to - 1) });
            bad.push(Action { kind, amount: Some(legal.max_to + 1) });
            bad.push(Action { kind, amount: None });
        }
    }
    bad.push(Action { kind: ActionKind::Call, amount: Some(legal.call) });
    bad
}

/// Invariants that hold at every point of a hand.
pub fn check_state(state: &HandState, total: i64) -> Result<(), String> {
    let negative = |values: &[i64]| values.iter().any(|&v| v < 0);
    if negative(&state.stacks) || negative(&state.contributions) || negative(&state.street_bets) {
        return Err("a stack, bet or contribution went negative".into());
    }
    let in_play = if state.is_over() { 0 } else { state.pot() };
    if state.stacks.iter().sum::<i64>() + in_play != total {
        return Err("chips were not conserved".into());
    }
    for seat in 0..state.num_seats() {
        if state.street_bets[seat] > state.contributions[seat] && !state.is_over() {
            return Err("street bet exceeds contribution".into());
        }
        if !state.dealt_in[seat] && (state.stacks[seat] != 0 || state.contributions[seat] != 0) {
            return Err("a seat not dealt in holds chips".into());
        }
    }
    let Some(result) = &state.result else {
        let Some(seat) = state.to_act else { return Err("the player to act cannot act".into()) };
        if !state.dealt_in[seat] || state.folded[seat] || state.stacks[seat] == 0 {
            return Err("the player to act cannot act".into());
        }
        return Ok(());
    };
    if state.to_act.is_some() {
        return Err("a finished hand has a player to act".into());
    }
    let put_in: i64 = state.contributions.iter().sum();
    if result.pots.iter().map(|p| p.amount).sum::<i64>() != put_in {
        return Err("pots do not equal what was put in".into());
    }
    if result.winnings.iter().sum::<i64>() != put_in {
        return Err("winnings do not equal the pots".into());
    }
    if result.uncalled.is_some_and(|(_, amount)| amount < 0) {
        return Err("negative uncalled bet".into());
    }
    for (seat, start) in state.starting_stacks.iter().enumerate() {
        if !state.dealt_in[seat] {
            continue;
        }
        let start = start.ok_or("a seat dealt in has no starting stack")?;
        if state.stacks[seat] != start - state.contributions[seat] + result.winnings[seat] {
            return Err("a final stack does not match its payouts".into());
        }
    }
    let live: Vec<usize> = (0..state.num_seats()).filter(|&s| state.dealt_in[s] && !state.folded[s]).collect();
    if result.showdown {
        if state.board.len() != 5 || live.len() < 2 {
            return Err("a showdown needs a full board and two players".into());
        }
        let mut seen: Vec<usize> = result.shown.iter().chain(&result.mucked).copied().collect();
        seen.sort_unstable();
        if seen != live {
            return Err("every player at showdown shows or mucks".into());
        }
    } else if live.len() != 1 {
        return Err("a hand without showdown has one player left".into());
    }
    if result.runs.is_empty() {
        if state.second_board.is_some() {
            return Err("second_board set without Run It Twice outcomes".into());
        }
    } else {
        if result.runs.len() != 2 || !result.showdown || !result.tabled || !state.config.run_it_twice {
            return Err("invalid Run It Twice outcome shape".into());
        }
        let Some(board_two) = &state.second_board else {
            return Err("Run It Twice outcome missing second_board".into());
        };
        if result.runs[0].board != state.board || result.runs[1].board != *board_two || board_two.len() != 5 {
            return Err("Run It Twice boards do not match state".into());
        }
        if result.runs[0].pots.len() != result.pots.len() || result.runs[1].pots.len() != result.pots.len() {
            return Err("Run It Twice pot count mismatch".into());
        }
        for (i, pot) in result.pots.iter().enumerate() {
            let p1 = &result.runs[0].pots[i];
            let p2 = &result.runs[1].pots[i];
            let half_two = pot.amount / 2;
            let half_one = pot.amount - half_two;
            if p1.amount != half_one || p2.amount != half_two {
                return Err("Run It Twice pot split mismatch".into());
            }
            if p1.shares.iter().sum::<i64>() != p1.amount || p2.shares.iter().sum::<i64>() != p2.amount {
                return Err("Run It Twice per-run pot shares do not sum to half".into());
            }
            if pot.shares.iter().sum::<i64>() != pot.amount {
                return Err("Run It Twice combined pot shares do not sum to pot".into());
            }
        }
        for seat in 0..state.num_seats() {
            if result.runs[0].winnings[seat] + result.runs[1].winnings[seat] != result.winnings[seat] {
                return Err("Run It Twice per-run winnings do not sum to total winnings".into());
            }
        }
    }
    Ok(())
}

/// A shuffled deck, as `random.shuffle(list(range(52)))`.
pub fn shuffled_deck(rng: &mut PythonRandom) -> Vec<Card> {
    let mut deck: Vec<Card> = (0..52).collect();
    rng.shuffle(&mut deck);
    deck
}

/// Play one random hand with opt-in Run It Twice enabled, checking all
/// standard and Run It Twice invariants after every action.
pub fn play_random_hand_run_it_twice(
    num_seats: usize,
    rng: &mut PythonRandom,
    check_illegal: bool,
) -> Result<HandState, String> {
    let config = random_config(rng).with_run_it_twice(true);
    let stacks = random_stacks(num_seats, &config, rng);
    let dealt: Vec<usize> = (0..num_seats).filter(|&s| stacks[s].is_some_and(|s| s > 0)).collect();
    let button = *rng.choice(&dealt);
    let deck = shuffled_deck(rng);
    let mut state = start_hand(config, &stacks, button, &deck).map_err(|e| e.to_string())?;
    let total: i64 = stacks.iter().flatten().sum();
    check_state(&state, total)?;
    let mut steps = 0;
    while !state.is_over() {
        let legal = legal_actions(&state).map_err(|e| e.to_string())?;
        if check_illegal {
            for bad in illegal_near(&state, &legal) {
                if apply(&state, bad).is_ok() {
                    return Err(format!("illegal action accepted: {bad:?}"));
                }
            }
            for option in legal.options() {
                apply(&state, option).map_err(|e| format!("a legal option was refused: {option:?}: {e}"))?;
            }
        }
        let action = random_action(&state, &legal, rng);
        if !legal.allows(&action) {
            return Err(format!("chooser picked an illegal action: {action:?}"));
        }
        state = apply(&state, action).map_err(|e| e.to_string())?;
        check_state(&state, total)?;
        steps += 1;
        if steps > MAX_ACTIONS {
            return Err("the hand did not end".into());
        }
    }
    Ok(state)
}

/// Play one random hand, checking invariants after every action. With
/// `check_illegal`, every action near the legal set must be refused and every
/// one of `LegalActions::options` must apply (neither draws a number).
pub fn play_random_hand(num_seats: usize, rng: &mut PythonRandom, check_illegal: bool) -> Result<HandState, String> {
    let config = random_config(rng);
    let stacks = random_stacks(num_seats, &config, rng);
    let dealt: Vec<usize> = (0..num_seats).filter(|&s| stacks[s].is_some_and(|s| s > 0)).collect();
    let button = *rng.choice(&dealt);
    let deck = shuffled_deck(rng);
    let mut state = start_hand(config, &stacks, button, &deck).map_err(|e| e.to_string())?;
    let total: i64 = stacks.iter().flatten().sum();
    check_state(&state, total)?;
    let mut steps = 0;
    while !state.is_over() {
        let legal = legal_actions(&state).map_err(|e| e.to_string())?;
        if check_illegal {
            for bad in illegal_near(&state, &legal) {
                if apply(&state, bad).is_ok() {
                    return Err(format!("illegal action accepted: {bad:?}"));
                }
            }
            for option in legal.options() {
                apply(&state, option).map_err(|e| format!("a legal option was refused: {option:?}: {e}"))?;
            }
        }
        let action = random_action(&state, &legal, rng);
        if !legal.allows(&action) {
            return Err(format!("chooser picked an illegal action: {action:?}"));
        }
        state = apply(&state, action).map_err(|e| e.to_string())?;
        check_state(&state, total)?;
        steps += 1;
        if steps > MAX_ACTIONS {
            return Err("the hand did not end".into());
        }
    }
    Ok(state)
}

/// Seat counts such as `2-9` or `2,6,9`.
pub fn parse_seats(text: &str) -> Result<Vec<usize>, String> {
    let number = |s: &str| s.trim().parse::<usize>().map_err(|e| format!("seat count {s:?}: {e}"));
    let seats = match text.split_once('-') {
        Some((lo, hi)) => (number(lo)?..=number(hi)?).collect(),
        None => text.split(',').map(number).collect::<Result<Vec<_>, _>>()?,
    };
    if seats.is_empty() || seats.iter().any(|n| !(2..=9).contains(n)) {
        return Err(format!("seat counts must be 2 to 9, not {text}"));
    }
    Ok(seats)
}

/// `fuzz.run`: `hands` hands at each seat count, summarized; each count's
/// generator is `random.Random(f"{seed}:{num_seats}")`, as Python's.
pub fn run(hands: usize, seat_counts: &[usize], seed: i64) -> Result<Value, String> {
    let mut counts_by_seats = Map::new();
    for &num_seats in seat_counts {
        let mut rng = PythonRandom::from_text(&format!("{seed}:{num_seats}"));
        let mut counts = [0u64; 8];
        let mut longest = 0usize;
        for _ in 0..hands {
            let state = play_random_hand(num_seats, &mut rng, true)?;
            let result = state.result.as_ref().expect("a finished hand");
            counts[usize::from(!result.showdown)] += 1;
            counts[2] += u64::from(result.tabled);
            counts[3] += u64::from(result.showdown && !result.tabled);
            counts[4] += u64::from(!result.mucked.is_empty());
            counts[5] += u64::from(result.pots.len() > 1);
            counts[6] += u64::from(result.uncalled.is_some());
            counts[7] += state.actions.len() as u64;
            longest = longest.max(state.actions.len());
        }
        let names = [
            "showdown",
            "fold_out",
            "tabled",
            "ordered_showdown",
            "with_muck",
            "side_pots",
            "uncalled_returned",
            "actions",
        ];
        let mut entry: Map<String, Value> = names.iter().zip(counts).map(|(n, c)| ((*n).into(), c.into())).collect();
        entry.insert("longest_hand".into(), longest.into());
        counts_by_seats.insert(num_seats.to_string(), Value::Object(entry));
    }
    Ok(json!({
        "hands_per_seat_count": hands,
        "seed": seed,
        "seat_counts": counts_by_seats,
        "failures": 0,
    }))
}

/// The six-seat speed the engine is held to (P2.6): complete hands a second
/// in random self-play on one core.
pub const TARGET_SIX_SEAT_HANDS_PER_SECOND: u64 = 2_000;

/// Random self-play speed on one core (P2.6), as Python's deleted
/// `bench.py` measured it: every seat starts each hand with 100 big blinds at
/// 50/100, the button moves each hand, a shuffled deck from
/// `random.Random(seed + repeat)` and `random_action`'s choices, so hands
/// reach every street and showdown. Only `start_hand`, `legal_actions` and
/// `apply` are timed, with a `seat_view` built for every decision too when
/// `view` is set, as a bot at a table would.
pub fn bench(seat_counts: &[usize], hands: usize, repeats: usize, seed: u64, view: bool) -> Value {
    let config = HandConfig::new(50, 100, 0).expect("valid stakes");
    let median = |mut values: Vec<f64>| {
        values.sort_by(f64::total_cmp);
        let n = values.len();
        if n % 2 == 1 { values[n / 2] } else { (values[n / 2 - 1] + values[n / 2]) / 2.0 }
    };
    let mut results = Map::new();
    for &num_seats in seat_counts {
        let stacks = vec![Some(10_000); num_seats];
        // (hands a second, actions a second, actions, showdowns) per repeat.
        let mut rates = Vec::with_capacity(repeats);
        for repeat in 0..repeats {
            let mut rng = PythonRandom::new(seed + repeat as u64);
            let (mut actions, mut showdowns) = (0u64, 0u64);
            let started = std::time::Instant::now();
            for hand in 0..hands {
                let deck = shuffled_deck(&mut rng);
                let mut state = start_hand(config, &stacks, hand % num_seats, &deck).expect("a valid hand");
                while let Some(seat) = state.to_act {
                    if view {
                        std::hint::black_box(crate::view::seat_view(&state, seat));
                    }
                    let legal = legal_actions(&state).expect("a seat to act");
                    state = apply(&state, random_action(&state, &legal, &mut rng)).expect("a legal action");
                    actions += 1;
                }
                showdowns += u64::from(state.result.as_ref().expect("a finished hand").showdown);
            }
            let seconds = started.elapsed().as_secs_f64();
            rates.push((hands as f64 / seconds, actions as f64 / seconds, actions, showdowns));
        }
        let best = rates.iter().copied().max_by(|a, b| a.0.total_cmp(&b.0)).expect("one repeat");
        results.insert(
            num_seats.to_string(),
            json!({
                "hands_per_second_median": median(rates.iter().map(|r| r.0).collect()).round() as u64,
                "hands_per_second_best": best.0.round() as u64,
                "actions_per_second_median": median(rates.iter().map(|r| r.1).collect()).round() as u64,
                "actions_per_hand": (best.2 as f64 / hands as f64 * 100.0).round() / 100.0,
                "showdown_share": (best.3 as f64 / hands as f64 * 1000.0).round() / 1000.0,
            }),
        );
    }
    let meets = results
        .get("6")
        .map(|six| six["hands_per_second_median"].as_u64().unwrap_or(0) >= TARGET_SIX_SEAT_HANDS_PER_SECOND);
    json!({
        "mode": if view { "view" } else { "engine" },
        "hands_per_repeat": hands,
        "repeats": repeats,
        "seed": seed,
        "engine": "rust",
        "machine": format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        "seat_counts": results,
        "target_six_seat_hands_per_second": TARGET_SIX_SEAT_HANDS_PER_SECOND,
        "meets_target": meets,
    })
}

#[cfg(test)]
mod bench_tests {
    #[test]
    fn the_bench_plays_whole_hands() {
        let report = super::bench(&[2, 6], 50, 2, 0, true);
        assert_eq!(report["mode"], "view");
        let six = &report["seat_counts"]["6"];
        assert!(six["hands_per_second_best"].as_u64().unwrap() > 0);
        assert!(six["actions_per_hand"].as_f64().unwrap() > 1.0);
        assert!(report["meets_target"].is_boolean());
    }
}
