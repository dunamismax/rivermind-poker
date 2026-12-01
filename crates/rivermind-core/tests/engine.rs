//! The Rust engine against the hand-worked rule hands and a fuzz of its
//! invariants. The byte-for-byte check against the Python reference over
//! many random hands is `cargo run --release --bin engine-parity`.

use std::path::PathBuf;

use rivermind_core::history::{
    dumps, format_text, hand_record, history_from_dict, history_to_dict, replay, replay_record, state_to_dict,
};
use rivermind_core::parity::SplitMix32;
use rivermind_core::pots::{build_pots, split, uncalled_bet};
use rivermind_core::state::{
    Action, ActionKind, HandConfig, HandState, LegalActions, apply, legal_actions, start_hand, timeout_action,
};
use serde_json::Value;

fn rules() -> Vec<Value> {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web/src/lib/server/engine/rules.json");
    let text = std::fs::read_to_string(&path).expect("rules.json, written by test/engine/export_fixtures.py");
    let doc: Value = serde_json::from_str(&text).unwrap();
    doc["fixtures"].as_array().unwrap().clone()
}

/// Every hand-worked rule hand of `test/engine/fixtures.py`: the expected
/// stacks and pots worked out by hand, and the Python engine's documents and
/// text byte for byte.
#[test]
fn rule_hands() {
    let fixtures = rules();
    assert!(fixtures.len() >= 30);
    for fixture in &fixtures {
        let name = fixture["name"].as_str().unwrap();
        let record: Value = serde_json::from_str(fixture["reference"]["record"].as_str().unwrap()).unwrap();
        let state = replay_record(&record).unwrap_or_else(|e| panic!("{name}: {e}"));
        let result = state.result.as_ref().unwrap_or_else(|| panic!("{name}: not over"));
        let finals: Vec<Option<i64>> = serde_json::from_value(fixture["final"].clone()).unwrap();
        assert_eq!(state.final_stacks(), finals, "{name}");
        if !fixture["pots"].is_null() {
            let pots: Vec<(i64, Vec<usize>)> = serde_json::from_value(fixture["pots"].clone()).unwrap();
            let ours: Vec<(i64, Vec<usize>)> = result.pots.iter().map(|p| (p.amount, p.winners.clone())).collect();
            assert_eq!(ours, pots, "{name}");
        }
        let uncalled: Option<(usize, i64)> = serde_json::from_value(fixture["uncalled"].clone()).unwrap();
        assert_eq!(result.uncalled, uncalled, "{name}");
        if !fixture["shown"].is_null() {
            assert_eq!(serde_json::to_value(&result.shown).unwrap(), fixture["shown"], "{name}");
        }
        if !fixture["mucked"].is_null() {
            assert_eq!(serde_json::to_value(&result.mucked).unwrap(), fixture["mucked"], "{name}");
        }
        if let Some(tabled) = fixture["tabled"].as_bool() {
            assert_eq!(result.tabled, tabled, "{name}");
        }
        assert_eq!(dumps(&hand_record(&state)), fixture["reference"]["record"].as_str().unwrap(), "{name}");
        assert_eq!(dumps(&state_to_dict(&state)), fixture["reference"]["state"].as_str().unwrap(), "{name}");
        assert_eq!(format_text(&state, None), fixture["reference"]["text"].as_str().unwrap(), "{name}");
    }
}

#[test]
fn payouts() {
    let pots = build_pots(&[100, 300, 600, 600, 200], &[0, 1, 2, 3]);
    let table: Vec<(i64, Vec<usize>)> = pots.into_iter().map(|p| (p.amount, p.eligible)).collect();
    assert_eq!(table, vec![(500, vec![0, 1, 2, 3]), (700, vec![1, 2, 3]), (600, vec![2, 3])]);
    assert_eq!(uncalled_bet(&[50, 100, 0]), Some((1, 50)));
    assert_eq!(uncalled_bet(&[1000, 400, 50, 100]), Some((0, 600)));
    assert_eq!(uncalled_bet(&[300, 300, 100]), None);
    assert_eq!(split(301, &[2, 5], 4, 6), (vec![5, 2], vec![151, 150]));
    assert_eq!(split(100, &[1, 3, 6], 6, 9), (vec![1, 3, 6], vec![34, 33, 33]));
}

#[test]
fn refuses_bad_starts_and_actions() {
    let deck: Vec<u8> = (0..52).collect();
    let config = HandConfig::new(50, 100, 0).unwrap();
    assert!(HandConfig::new(0, 100, 0).is_err());
    assert!(start_hand(config, &[Some(1000)], 0, &deck).is_err());
    assert!(start_hand(config, &[Some(1000), None], 0, &deck).is_err());
    assert!(start_hand(config, &[Some(1000), Some(1000)], 0, &deck[..51]).is_err());
    let state = start_hand(config, &[Some(1000), Some(1000)], 0, &deck).unwrap();
    // Heads-up the button is the small blind and acts first before the flop.
    assert_eq!(state.small_blind_seat, 0);
    assert_eq!(state.to_act, Some(0));
    assert!(apply(&state, Action::CHECK).is_err());
    assert!(apply(&state, Action::raise_to(150)).is_err());
    assert!(apply(&state, Action::bet(200)).is_err());
    assert!(apply(&state, Action::raise_to(1001)).is_err());
    assert_eq!(timeout_action(&state).unwrap(), Action::FOLD);
    let called = apply(&state, Action::CALL).unwrap();
    assert_eq!(timeout_action(&called).unwrap(), Action::CHECK);
    // The old state is unchanged.
    assert_eq!(state.to_act, Some(0));
    assert!(state.actions.is_empty());
}

struct Rng(SplitMix32);

impl Rng {
    fn below(&mut self, n: u64) -> i64 {
        let wide = (u64::from(self.0.next()) << 32) | u64::from(self.0.next());
        (wide % n) as i64
    }

    fn range(&mut self, lo: i64, hi: i64) -> i64 {
        lo + self.below((hi - lo + 1) as u64)
    }

    fn unit(&mut self) -> f64 {
        f64::from(self.0.next()) / 4_294_967_296.0
    }
}

fn shuffled(rng: &mut Rng) -> Vec<u8> {
    let mut deck: Vec<u8> = (0..52).collect();
    for i in (1..52).rev() {
        deck.swap(i, rng.below(i as u64 + 1) as usize);
    }
    deck
}

fn random_action(state: &HandState, legal: &LegalActions, rng: &mut Rng) -> Action {
    let roll = rng.unit();
    let passive = if legal.can_check { Action::CHECK } else { Action::CALL };
    if legal.can_fold && roll < 0.2 {
        return Action::FOLD;
    }
    let Some(kind) = legal.raise_kind.filter(|_| roll >= 0.8) else { return passive };
    let (lo, hi) = (legal.min_to, legal.max_to);
    let pot_to = state.current_bet + state.pot() + (state.current_bet - state.street_bets[legal.seat]);
    let size = match rng.unit() {
        r if r < 0.4 => lo,
        r if r < 0.6 => pot_to / 2,
        r if r < 0.8 => pot_to,
        r if r < 0.95 => rng.range(lo, hi),
        _ => hi,
    };
    Action { kind, amount: Some(size.clamp(lo, hi)) }
}

fn illegal_near(state: &HandState, legal: &LegalActions) -> Vec<Action> {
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
            let other = if kind == ActionKind::Bet { ActionKind::Raise } else { ActionKind::Bet };
            bad.push(Action { kind: other, amount: Some(legal.min_to) });
            bad.push(Action { kind, amount: Some(legal.min_to - 1) });
            bad.push(Action { kind, amount: Some(legal.max_to + 1) });
            bad.push(Action { kind, amount: None });
        }
    }
    bad.push(Action { kind: ActionKind::Call, amount: Some(legal.call) });
    bad
}

fn check_state(state: &HandState, total: i64) {
    assert!(state.stacks.iter().chain(&state.contributions).chain(&state.street_bets).all(|&x| x >= 0));
    let in_play = if state.is_over() { 0 } else { state.pot() };
    assert_eq!(state.stacks.iter().sum::<i64>() + in_play, total, "chips were not conserved");
    let Some(result) = &state.result else {
        let seat = state.to_act.expect("a player to act");
        assert!(state.dealt_in[seat] && !state.folded[seat] && state.stacks[seat] > 0);
        return;
    };
    let put_in: i64 = state.contributions.iter().sum();
    assert_eq!(result.pots.iter().map(|p| p.amount).sum::<i64>(), put_in);
    assert_eq!(result.winnings.iter().sum::<i64>(), put_in);
    for (seat, start) in state.starting_stacks.iter().enumerate() {
        if state.dealt_in[seat] {
            assert_eq!(state.stacks[seat], start.unwrap() - state.contributions[seat] + result.winnings[seat]);
        }
    }
    let live = (0..state.num_seats()).filter(|&s| state.dealt_in[s] && !state.folded[s]).count();
    if result.showdown {
        assert_eq!(state.board.len(), 5);
        assert_eq!(result.shown.len() + result.mucked.len(), live);
    } else {
        assert_eq!(live, 1);
    }
}

/// Random legal play at 2 to 9 seats with the fuzz's stakes and stacks:
/// invariants after every action, nearby illegal actions refused, and every
/// finished hand's history replaying to the same state.
#[test]
fn fuzz_invariants() {
    let mut rng = Rng(SplitMix32::new(20261201));
    for num_seats in 2..=9usize {
        for _ in 0..400 {
            let config = if rng.unit() < 0.5 {
                HandConfig::new(50, 100, [0, 0, 10, 25][rng.below(4) as usize]).unwrap()
            } else {
                let small = rng.range(1, 50);
                let big = rng.range(small, 2 * small);
                let ante = if rng.below(4) == 3 { rng.range(1, big) } else { 0 };
                HandConfig::new(small, big, ante).unwrap()
            };
            let stacks: Vec<Option<i64>> = loop {
                let stacks: Vec<Option<i64>> = (0..num_seats)
                    .map(|_| match rng.unit() {
                        r if r < 0.15 => None,
                        r if r < 0.35 => Some(rng.range(1, 3 * config.big_blind)),
                        _ => Some(rng.range(config.big_blind, 300 * config.big_blind)),
                    })
                    .collect();
                if stacks.iter().flatten().count() >= 2 {
                    break stacks;
                }
            };
            let dealt: Vec<usize> = (0..num_seats).filter(|&s| stacks[s].is_some()).collect();
            let button = dealt[rng.below(dealt.len() as u64) as usize];
            let total: i64 = stacks.iter().flatten().sum();
            let mut state = start_hand(config, &stacks, button, &shuffled(&mut rng)).unwrap();
            check_state(&state, total);
            let mut steps = 0;
            while !state.is_over() {
                let legal = legal_actions(&state).unwrap();
                for bad in illegal_near(&state, &legal) {
                    assert!(apply(&state, bad).is_err(), "illegal action accepted: {bad:?}");
                }
                for option in legal.options() {
                    assert!(apply(&state, option).is_ok());
                }
                let action = random_action(&state, &legal, &mut rng);
                state = apply(&state, action).unwrap();
                check_state(&state, total);
                steps += 1;
                assert!(steps < 4000, "the hand did not end");
            }
            let history = history_from_dict(&history_to_dict(&rivermind_core::history::history_of(&state))).unwrap();
            assert_eq!(replay(&history).unwrap(), state);
            assert_eq!(replay_record(&hand_record(&state)).unwrap(), state);
        }
    }
}
