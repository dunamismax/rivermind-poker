//! The Rust engine, the engine's reference since P9.3c, against the
//! hand-worked rule hands and a fuzz of its invariants. The TypeScript engine
//! is held to it byte for byte over many random hands by `pnpm engine:parity`,
//! which replays `engine-reference hands`.

use std::path::PathBuf;

use rivermind_core::cards::cards;
use rivermind_core::fuzz::{play_random_hand, play_random_hand_run_it_twice};
use rivermind_core::history::{
    dumps, format_text, hand_record, history_from_dict, history_to_dict, replay, replay_record, state_to_dict,
};
use rivermind_core::parity::write_hands;
use rivermind_core::pots::{build_pots, split, uncalled_bet};
use rivermind_core::pyrandom::PythonRandom;
use rivermind_core::rules::{HANDS, RULES_JSON, read_hands, read_run_it_twice_hands, rules_json};
use rivermind_core::state::{Action, HandConfig, Street, apply, rabbit_hunt_next_street, start_hand, timeout_action};
use serde_json::Value;

fn rules_text() -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..").join(RULES_JSON);
    std::fs::read_to_string(&path).expect("rules.json, written by engine-reference rules")
}

fn rules() -> Vec<Value> {
    let doc: Value = serde_json::from_str(&rules_text()).unwrap();
    doc["fixtures"].as_array().unwrap().clone()
}

/// `rules.json`, which the TypeScript engine's tests read, is the one
/// `engine-reference rules` writes from the hand-written `rule-hands.toml`.
/// Its documents and texts were the Python engine's bytes when Python's
/// exporter was deleted (P9.3c).
#[test]
fn rules_json_is_current() {
    let hands = read_hands(HANDS).unwrap();
    assert!(hands.len() >= 30);
    assert!(
        rules_text() == rules_json(&hands).unwrap(),
        "{RULES_JSON} is stale: run `cargo run --release --bin engine-reference -- rules` from crates/"
    );
}

/// Every hand-worked rule hand of `rule-hands.toml`, through `rules.json`: the
/// expected stacks and pots worked out by hand, and the engine's documents and
/// text byte for byte as the Python engine wrote them.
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

/// Random legal play at 2 to 9 seats with the fuzz's stakes and stacks
/// (`fuzz::play_random_hand`): invariants after every action, nearby illegal
/// actions refused, every legal option applying, and every finished hand's
/// history replaying to the same state.
#[test]
fn fuzz_invariants() {
    for num_seats in 2..=9usize {
        let mut rng = PythonRandom::from_text(&format!("engine-test:{num_seats}"));
        for _ in 0..400 {
            let state = play_random_hand(num_seats, &mut rng, true).unwrap();
            let history = history_from_dict(&history_to_dict(&rivermind_core::history::history_of(&state))).unwrap();
            assert_eq!(replay(&history).unwrap(), state);
            assert_eq!(replay_record(&hand_record(&state)).unwrap(), state);
        }
    }
}

/// The differential hands are a function of their seed (`engine-reference
/// hands`), and the first of them is pinned: its digest is the one Python's
/// deleted `differential.py` wrote, so the TypeScript engine is held to the
/// same hands as before.
#[test]
fn differential_hands_repeat() {
    let mut first = Vec::new();
    assert_eq!(write_hands(&mut first, 20, &[2, 6, 9], 3).unwrap(), 60);
    let mut again = Vec::new();
    write_hands(&mut again, 20, &[2, 6, 9], 3).unwrap();
    assert_eq!(first, again);
    for line in String::from_utf8(first).unwrap().lines() {
        let fields: Vec<&str> = line.split('\t').collect();
        let state = replay_record(&serde_json::from_str(fields[0]).unwrap()).unwrap();
        assert_eq!(dumps(&hand_record(&state)), fields[0]);
        assert_eq!(dumps(&state_to_dict(&state)), fields[1]);
        assert_eq!(fields[2].len(), 64);
    }
    let mut pinned = Vec::new();
    write_hands(&mut pinned, 1, &[2], 0).unwrap();
    let pinned = String::from_utf8(pinned).unwrap();
    assert!(pinned.trim_end().ends_with(PINNED_DIGEST), "{pinned}");
}

/// The digest of the first hand of `differential hands --seed 0 --seats 2`, as
/// Python wrote it.
const PINNED_DIGEST: &str = "a83bf750595ddad6ac0b8f514eb1f9965aec8d84f0fdaa3c81473886d7e87b11";

/// The evaluator's ranks on seeded samples, pinned as Python pinned them
/// (`web/src/lib/engine/evaluator.spec.ts` pins the same), with SplitMix32's
/// first draws.
#[test]
fn evaluator_digests_are_pinned() {
    let mut generator = rivermind_core::parity::SplitMix32::new(0);
    assert_eq!([generator.next(), generator.next(), generator.next()], [1_684_164_658, 3_653_269_916, 2_939_563_536]);
    for (size, sha256) in [
        (5, "27101dbe21b9c95b24dc06c454f5736d0f3b7b7ef720995171400fab8154e5e4"),
        (6, "dee2357219ae639274628510a5fc074c7b571ca14d9baa1dec72cc955e6415b7"),
        (7, "e90ab8e3284b0da1adbdbba801df36544f70480bd337980abb956529b96a860a"),
    ] {
        let report = rivermind_core::parity::evaluator_report(
            rivermind_core::parity::sample_hands(size, 50_000, 0),
            serde_json::Map::new(),
        );
        assert_eq!(report["sha256"], sha256);
        assert_eq!(report["hands"], 50_000);
    }
}

/// Every hand-worked Run It Twice rule hand in `rule-hands.toml` (`[[run_it_twice_hand]]`),
/// verifying final stacks, both boards, per-run and combined pots/winners/shares,
/// odd-chip assignment (Board 1 first, then clockwise from left of button), uncalled bets,
/// JSON record/state round-trips, chip conservation, and readable text output.
#[test]
fn run_it_twice_rule_hands() {
    let hands = read_run_it_twice_hands(HANDS).unwrap();
    assert!(hands.len() >= 8);
    for hand in &hands {
        let state = hand.played().unwrap_or_else(|e| panic!("{}: {e}", hand.name));
        let result = state.result.as_ref().unwrap_or_else(|| panic!("{}: not over", hand.name));
        assert_eq!(state.final_stacks(), hand.finals, "{}", hand.name);
        let initial_sum: i64 = hand.stacks.iter().flatten().sum();
        let final_sum: i64 = state.final_stacks().iter().flatten().sum();
        assert_eq!(final_sum, initial_sum, "{}: chip conservation", hand.name);

        if let Some(expected_pots) = &hand.pots {
            let ours: Vec<(i64, Vec<usize>, Vec<i64>)> =
                result.pots.iter().map(|p| (p.amount, p.winners.clone(), p.shares.clone())).collect();
            assert_eq!(&ours, expected_pots, "{}: combined pots", hand.name);
        }
        if let Some(expected_r1) = &hand.run1_pots {
            assert_eq!(result.runs.len(), 2, "{}: expected 2 runs", hand.name);
            let ours: Vec<(i64, Vec<usize>, Vec<i64>)> =
                result.runs[0].pots.iter().map(|p| (p.amount, p.winners.clone(), p.shares.clone())).collect();
            assert_eq!(&ours, expected_r1, "{}: run 1 pots", hand.name);
        }
        if let Some(expected_r2) = &hand.run2_pots {
            assert_eq!(result.runs.len(), 2, "{}: expected 2 runs", hand.name);
            let ours: Vec<(i64, Vec<usize>, Vec<i64>)> =
                result.runs[1].pots.iter().map(|p| (p.amount, p.winners.clone(), p.shares.clone())).collect();
            assert_eq!(&ours, expected_r2, "{}: run 2 pots", hand.name);
        }
        if hand.board_two.is_empty() {
            assert!(state.second_board.is_none(), "{}: expected single board", hand.name);
            assert!(result.runs.is_empty(), "{}: expected no runs", hand.name);
        } else {
            let expected_b1 = cards(&hand.board).unwrap();
            let expected_b2 = cards(&hand.board_two).unwrap();
            assert_eq!(state.board, expected_b1, "{}: board 1", hand.name);
            assert_eq!(state.second_board.as_ref(), Some(&expected_b2), "{}: board 2", hand.name);
            assert_eq!(result.runs.len(), 2, "{}: runs len", hand.name);
        }
        assert_eq!(result.uncalled, hand.uncalled, "{}: uncalled", hand.name);
        if let Some(shown) = &hand.shown {
            assert_eq!(&result.shown, shown, "{}: shown", hand.name);
        }
        if let Some(mucked) = &hand.mucked {
            assert_eq!(&result.mucked, mucked, "{}: mucked", hand.name);
        }
        if let Some(tabled) = hand.tabled {
            assert_eq!(result.tabled, tabled, "{}: tabled", hand.name);
        }

        // JSON record & replay round-trip (preserves both boards & exact state).
        let record = hand_record(&state);
        assert_eq!(record["config"]["run_it_twice"], Value::Bool(true), "{}: config flag", hand.name);
        if !hand.board_two.is_empty() {
            assert!(record.get("second_board").is_some(), "{}: second_board in record", hand.name);
            let state_doc = state_to_dict(&state);
            assert!(state_doc.get("second_board").is_some(), "{}: second_board in state", hand.name);
            assert_eq!(state_doc["result"]["runs"].as_array().map(Vec::len), Some(2), "{}: runs in state", hand.name);
        }
        let replayed = replay_record(&record).unwrap_or_else(|e| panic!("{}: replay_record: {e}", hand.name));
        assert_eq!(replayed, state, "{}: replay equality", hand.name);

        // Tampering with second_board must fail replay_record.
        if !hand.board_two.is_empty() {
            let mut bad = record.clone();
            bad.as_object_mut().unwrap().remove("second_board");
            assert!(replay_record(&bad).is_err(), "{}: missing second_board must fail", hand.name);
        }

        // Plain-text history renders cleanly without panicking.
        let text = format_text(&state, None);
        if !hand.board_two.is_empty() {
            assert!(text.contains("*** Run 1 ***"), "{}: missing Run 1 header", hand.name);
            assert!(text.contains("*** Run 2 ***"), "{}: missing Run 2 header", hand.name);
        }
    }
}

/// Random legal play with opt-in Run It Twice enabled across 2 to 9 seats:
/// verifies chip conservation, odd-chip splits, board distinctness, and exact
/// JSON record replay across 2,400 random hands.
#[test]
fn fuzz_invariants_run_it_twice() {
    let mut ran_twice_count = 0usize;
    for num_seats in 2..=9usize {
        let mut rng = PythonRandom::from_text(&format!("engine-rit-test:{num_seats}"));
        for _ in 0..300 {
            let state = play_random_hand_run_it_twice(num_seats, &mut rng, false).unwrap();
            if state.second_board.is_some() {
                ran_twice_count += 1;
            }
            let history = history_from_dict(&history_to_dict(&rivermind_core::history::history_of(&state))).unwrap();
            assert_eq!(replay(&history).unwrap(), state);
            assert_eq!(replay_record(&hand_record(&state)).unwrap(), state);
        }
    }
    assert!(ran_twice_count >= 100, "expected plenty of Run It Twice all-ins, got {ran_twice_count}");
}

/// Opt-in Rabbit Hunting reveals the exact next street from the committed deck
/// after a fold before the river, and returns `None` in progress, at showdown,
/// or on the river.
#[test]
fn rabbit_hunting_next_street() {
    let deck: Vec<u8> = (0..52).collect();
    let cfg = HandConfig::new(50, 100, 0).unwrap();
    let s0 = start_hand(cfg, &[Some(1000), Some(1000)], 0, &deck).unwrap();
    assert_eq!(rabbit_hunt_next_street(&s0), None);

    // Fold pre-flop -> flop would be deck[5..8] (2*2 + 1..4).
    let pre_fold = apply(&s0, Action::FOLD).unwrap();
    assert_eq!(rabbit_hunt_next_street(&pre_fold), Some((Street::Flop, vec![deck[5], deck[6], deck[7]])));

    // Fold on flop -> turn would be deck[9] (2*2 + 5).
    let flop = apply(&apply(&s0, Action::CALL).unwrap(), Action::CHECK).unwrap();
    let flop_fold = apply(&apply(&flop, Action::bet(100)).unwrap(), Action::FOLD).unwrap();
    assert_eq!(rabbit_hunt_next_street(&flop_fold), Some((Street::Turn, vec![deck[9]])));

    // Fold on turn -> river would be deck[11] (2*2 + 7).
    let turn = apply(&apply(&flop, Action::CHECK).unwrap(), Action::CHECK).unwrap();
    let turn_fold = apply(&apply(&turn, Action::bet(100)).unwrap(), Action::FOLD).unwrap();
    assert_eq!(rabbit_hunt_next_street(&turn_fold), Some((Street::River, vec![deck[11]])));

    // Fold on river -> None (all 5 board cards dealt).
    let river = apply(&apply(&turn, Action::CHECK).unwrap(), Action::CHECK).unwrap();
    let river_fold = apply(&apply(&river, Action::bet(100)).unwrap(), Action::FOLD).unwrap();
    assert_eq!(rabbit_hunt_next_street(&river_fold), None);

    // Showdown -> None.
    let showdown = apply(&apply(&river, Action::CHECK).unwrap(), Action::CHECK).unwrap();
    assert_eq!(rabbit_hunt_next_street(&showdown), None);
}
