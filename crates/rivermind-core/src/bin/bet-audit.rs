//! Betting, raising, and shove-calling audit (P9.11).
//!
//! Measures how Easy, Medium, Hard (blueprints at 2, 6, and 9 seats) and
//! heads-up real-time search raise, re-raise, shove, and call shoves across
//! stack depths (40, 100, 200+ bb) and matchups (self-play, Easy, calling
//! station, and `shover`), and replays the 2026-12-02 Q8 / Q-8-8-A-K lines
//! through the heads-up blueprint and searching bots.
//!
//!   cargo run --release --bin bet-audit -- static
//!   cargo run --release --bin bet-audit -- q8
//!   cargo run --release --bin bet-audit -- measure [--deals 2000] [--seed 0] [--seats 2,6,9]
//!
//! `--nine` takes either a nine-seat model built on the six-seat bundle (an
//! `early.u8` table, `9max-o1`) or a native nine-seat bundle (`9max-s2`,
//! P9.13), which then plays every seat at seven to nine players.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rivermind_core::abstraction::{abstract_actions, street_level};
use rivermind_core::bundle::ServingBundle;
use rivermind_core::cards::{Card, DECK_SIZE, card_str, cards, rank, suit};
use rivermind_core::duplicate::{deck_for, seed_int};
use rivermind_core::levels::medium;
use rivermind_core::multiway::{ACTIONS, EarlyTable, MultiwayPolicy, is_early_first, load_nine, rows};
use rivermind_core::policy::{BlueprintPolicy, Served, served};
use rivermind_core::pyrandom::PythonRandom;
use rivermind_core::search::{Safety, SearchPolicy, SearchSettings, evaluation_settings};
use rivermind_core::simple::{Bot, CallingStation, Heuristic, Shover, chen_score};
use rivermind_core::state::{Action, ActionKind, HandConfig, HandState, Street, apply, start_hand};
use rivermind_core::view::{SeatView, seat_view};

const DEFAULT_HU: &str = "../artifacts/models/hu-m1-s0-1024m/bundle";
const DEFAULT_SIX: &str = "../artifacts/models/6max-s1-s0-3600m/bundle";
const DEFAULT_NINE: &str = "../artifacts/models/9max-o1-e50-s0/bundle";
const DEFAULT_NINE_OLD: &str = "../artifacts/models/9max-o1-s0/bundle";

/// Canonical 169-hand label for a two-card pair (e.g. "AA", "AKs", "AQo").
fn hand_label(h: [Card; 2]) -> String {
    let ranks = b"23456789TJQKA";
    let (r0, r1) = (rank(h[0]), rank(h[1]));
    let (hi, lo) = (r0.max(r1), r0.min(r1));
    let a = ranks[hi as usize] as char;
    let b = ranks[lo as usize] as char;
    if hi == lo {
        format!("{a}{b}")
    } else if suit(h[0]) == suit(h[1]) {
        format!("{a}{b}s")
    } else {
        format!("{a}{b}o")
    }
}

/// Coarse hand group for shove-calling breakdowns.
fn hand_group(h: [Card; 2]) -> &'static str {
    let (r0, r1) = (rank(h[0]), rank(h[1]));
    let (hi, lo) = (r0.max(r1), r0.min(r1));
    let suited = suit(h[0]) == suit(h[1]);
    if hi == lo {
        return match hi {
            12 => "AA",
            11 => "KK",
            10 => "QQ",
            9 => "JJ",
            8 => "TT",
            4..=7 => "66-99",
            _ => "22-55",
        };
    }
    if hi == 12 && lo == 11 {
        return "AK";
    }
    if hi == 12 && lo >= 9 {
        return "AQ-AJ";
    }
    if hi >= 10 && lo >= 8 {
        return "KQ-JT/AT";
    }
    if suited { "other_s" } else { "other_o" }
}

const GROUPS: [&str; 12] =
    ["AA", "KK", "QQ", "JJ", "TT", "66-99", "22-55", "AK", "AQ-AJ", "KQ-JT/AT", "other_s", "other_o"];

/// The nine-seat Hard model: the six-seat bundle with an early table
/// (`9max-o1`), or a native nine-seat bundle (`9max-s2`, P9.13).
enum NineModel {
    Early(EarlyTable),
    Native(Box<ServingBundle>),
}

fn open_nine(nine_path: &Path, six_path: &Path) -> Result<NineModel, String> {
    if nine_path.join("early.u8").exists() {
        Ok(NineModel::Early(load_nine(nine_path, Some(six_path))?.1))
    } else {
        Ok(NineModel::Native(Box::new(ServingBundle::open(nine_path, false).map_err(|e| e.to_string())?)))
    }
}

fn nine_policy<'a>(six: &'a ServingBundle, nine: &'a NineModel) -> MultiwayPolicy<'a> {
    match nine {
        NineModel::Early(early) => MultiwayPolicy::new(six, Some(early.clone())).unwrap(),
        NineModel::Native(bundle) => MultiwayPolicy::new(bundle, None).unwrap(),
    }
}

/// Preflop position names in acting order (UTG first, the big blind last).
fn position_names(seats: usize) -> Vec<&'static str> {
    let all = ["UTG", "UTG1", "UTG2", "LJ", "HJ", "CO", "BTN", "SB", "BB"];
    match seats {
        2 => vec!["BTN", "BB"],
        3 => vec!["BTN", "SB", "BB"],
        6 => vec!["UTG", "HJ", "CO", "BTN", "SB", "BB"],
        n => all[9 - n..].to_vec(),
    }
}

/// A multiway bundle's root (first to act) strategy and every open-shove's
/// call frequencies, combo-weighted over the 1,326 holdings.
fn print_multiway_static(label: &str, bundle: &ServingBundle) {
    let reps = all_169_representatives();
    let call_of = |d: usize, v: usize, idx: usize, pair: [Card; 2]| -> Option<f64> {
        let b = bundle.tables.bucket(pair, &[]).unwrap() as usize;
        match served(bundle, d, v, b) {
            Served::Trained(p) | Served::Borrowed(p) => Some(p[idx]),
            Served::Untrained => None,
        }
    };
    for (d, tree) in bundle.trees.iter().enumerate() {
        let seats = tree.player.iter().copied().max().unwrap_or(1) as usize + 1;
        let names = position_names(seats);
        println!("  --- {label}: depth {}bb, {seats} seats ---", tree.depth);
        let toks = tree.actions(0);
        let mut sums = vec![0.0f64; toks.len()];
        for (_, pair, combos) in &reps {
            let b = bundle.tables.bucket(*pair, &[]).unwrap() as usize;
            if let Served::Trained(p) | Served::Borrowed(p) = served(bundle, d, 0, b) {
                for (j, v) in p.iter().enumerate() {
                    sums[j] += v * (*combos as f64);
                }
            }
        }
        print!("    {} root:", names[0]);
        for (j, t) in toks.iter().enumerate() {
            print!(" {t}={:.3}%", 100.0 * sums[j] / 1326.0);
        }
        println!();
        let mut open_node = 0usize;
        for opener in 0..seats - 1 {
            if let Some(Some(shove_node)) = tree.child(open_node, "a").map(Some) {
                let mut cur = shove_node;
                let mut resp = opener + 1;
                while let Some(v) = cur {
                    if tree.street[v] != 0 || resp >= seats {
                        break;
                    }
                    let toks = tree.actions(v);
                    if let Some(c_idx) = toks.iter().position(|t| t == "c")
                        && (resp == opener + 1 || resp == seats - 1)
                    {
                        let mut total = 0.0;
                        let mut untrained = 0usize;
                        for (_, pair, combos) in &reps {
                            total += match call_of(d, v, c_idx, *pair) {
                                Some(p) => p,
                                None => {
                                    untrained += 1;
                                    1.0
                                }
                            } * (*combos as f64);
                        }
                        print!(
                            "    {} shove -> {} (node {v}, untr={untrained}): all={:.2}% |",
                            names[opener],
                            names[resp],
                            100.0 * total / 1326.0
                        );
                        for lbl in &["AA", "KK", "QQ", "JJ", "TT", "99", "AKs", "AKo", "AQs", "96s", "32o"] {
                            let p = call_of(d, v, c_idx, find_hand(lbl)).unwrap_or(1.0);
                            print!(" {lbl}:{:.0}%", 100.0 * p);
                        }
                        println!();
                    }
                    cur = tree.child(v, "f").flatten();
                    resp += 1;
                }
            }
            match tree.child(open_node, "f").flatten() {
                Some(next) => open_node = next,
                None => break,
            }
        }
    }
}

/// Every 1,326 two-card holding grouped by canonical label and combo count.
fn all_169_representatives() -> Vec<(String, [Card; 2], usize)> {
    let mut by_label: BTreeMap<String, ([Card; 2], usize)> = BTreeMap::new();
    for a in 0..DECK_SIZE as u8 {
        for b in (a + 1)..DECK_SIZE as u8 {
            let pair = [a, b];
            let lbl = hand_label(pair);
            by_label.entry(lbl).and_modify(|e| e.1 += 1).or_insert((pair, 1));
        }
    }
    by_label.into_iter().map(|(l, (p, c))| (l, p, c)).collect()
}

fn find_hand(label: &str) -> [Card; 2] {
    for a in 0..DECK_SIZE as u8 {
        for b in (a + 1)..DECK_SIZE as u8 {
            if hand_label([a, b]) == label {
                return [a, b];
            }
        }
    }
    panic!("no hand {label}");
}

/// Static inspection of trained blueprint open-shove responses and nine-seat early tables.
fn run_static(hu_path: &Path, six_path: &Path, nine_path: &Path, nine_old_path: &Path) -> Result<(), String> {
    let hu = ServingBundle::open(hu_path, false).map_err(|e| e.to_string())?;
    let six = ServingBundle::open(six_path, false).map_err(|e| e.to_string())?;
    let nine = open_nine(nine_path, six_path)?;
    let nine_old_early = match &nine {
        NineModel::Early(_) if nine_old_path.exists() => Some(load_nine(nine_old_path, Some(six_path))?.1),
        _ => None,
    };

    let reps = all_169_representatives();
    let sample_hands =
        ["AA", "KK", "QQ", "JJ", "TT", "99", "77", "22", "AKs", "AKo", "AQs", "AQo", "KQs", "96s", "32o"];

    println!("=== 1. Heuristic (Easy) preflop open-shove call range ===");
    let mut easy_call_combos = 0usize;
    let mut easy_hands = Vec::new();
    for (lbl, pair, combos) in &reps {
        if chen_score(*pair) >= 12 {
            easy_call_combos += combos;
            easy_hands.push(lbl.as_str());
        }
    }
    println!(
        "Easy calls a single preflop shove (raises==1, call_share>0.15) iff chen_score>=12: {}/1326 ({:.2}%): {:?}",
        easy_call_combos,
        100.0 * easy_call_combos as f64 / 1326.0,
        easy_hands
    );

    println!("\n=== 2. Heads-up champion (hu-m1) BB facing BTN open-shove ===");
    for (d, tree) in hu.trees.iter().enumerate() {
        let Some(node) = tree.child(0, "a").flatten() else {
            println!("  d={}bb: no open-shove node", tree.depth);
            continue;
        };
        let toks = tree.actions(node);
        let c_idx = toks.iter().position(|t| t == "c").unwrap();
        let mut total_call = 0.0;
        for (_, pair, combos) in &reps {
            let b = hu.tables.bucket(*pair, &[]).unwrap() as usize;
            let p = match served(&hu, d, node, b) {
                Served::Trained(p) | Served::Borrowed(p) => p[c_idx],
                Served::Untrained => 1.0,
            };
            total_call += p * (*combos as f64);
        }
        print!("  d={}bb (node {}): overall={:.2}% |", tree.depth, node, 100.0 * total_call / 1326.0);
        for lbl in &sample_hands {
            let b = hu.tables.bucket(find_hand(lbl), &[]).unwrap() as usize;
            let p = match served(&hu, d, node, b) {
                Served::Trained(p) | Served::Borrowed(p) => p[c_idx],
                Served::Untrained => 1.0,
            };
            print!(" {lbl}:{:.0}%", 100.0 * p);
        }
        println!();
    }

    println!("\n=== 3. Six-max champion (6max-s1) facing open-shove ===");
    let pos_names = ["UTG(g3)", "HJ(g4)", "CO(g5)", "BTN(g0)", "SB(g1)", "BB(g2)"];
    for (d, tree) in six.trees.iter().enumerate() {
        println!("  --- depth {}bb ---", tree.depth);
        // Walk folds to each opener position, then 'a', then inspect each responder's call freq
        let mut open_node = 0usize;
        for opener in 0..5 {
            if let Some(Some(shove_node)) = tree.child(open_node, "a").map(Some) {
                let mut cur = shove_node;
                let mut resp = opener + 1;
                while let Some(v) = cur {
                    if tree.street[v] != 0 {
                        break;
                    }
                    let toks = tree.actions(v);
                    if let Some(c_idx) = toks.iter().position(|t| t == "c") {
                        let mut total_call = 0.0;
                        let mut untrained = 0usize;
                        for (_, pair, combos) in &reps {
                            let b = six.tables.bucket(*pair, &[]).unwrap() as usize;
                            let p = match served(&six, d, v, b) {
                                Served::Trained(p) | Served::Borrowed(p) => p[c_idx],
                                Served::Untrained => {
                                    untrained += 1;
                                    1.0
                                }
                            };
                            total_call += p * (*combos as f64);
                        }
                        if resp == 5 || (opener == 0 && resp == 1) || (opener == 3 && resp == 5) {
                            print!(
                                "    {} shove -> {} (node {}, untr={}): all={:.2}% |",
                                pos_names[opener],
                                pos_names[resp],
                                v,
                                untrained,
                                100.0 * total_call / 1326.0
                            );
                            for lbl in &["AA", "KK", "QQ", "JJ", "TT", "99", "AKs", "AKo", "AQs", "96s", "32o"] {
                                let b = six.tables.bucket(find_hand(lbl), &[]).unwrap() as usize;
                                let p = match served(&six, d, v, b) {
                                    Served::Trained(p) | Served::Borrowed(p) => p[c_idx],
                                    Served::Untrained => 1.0,
                                };
                                print!(" {lbl}:{:.0}%", 100.0 * p);
                            }
                            println!();
                        }
                    }
                    cur = tree.child(v, "f").flatten();
                    resp += 1;
                }
            }
            match tree.child(open_node, "f").flatten() {
                Some(next) => open_node = next,
                None => break,
            }
        }
        // Also inspect 1-limp and 3-limp then SB shove -> BB call rate!
        let mut n = 0usize;
        if let Some(n1) = tree.child(n, "c").flatten()
            && let Some(n2) = tree.child(n1, "c").flatten()
            && let Some(n3) = tree.child(n2, "c").flatten()
            && let Some(n4) = tree.child(n3, "f").flatten()
            && let Some(n5) = tree.child(n4, "a").flatten()
        {
            n = n5;
            let toks = tree.actions(n);
            if let Some(c_idx) = toks.iter().position(|t| t == "c") {
                let mut total_call = 0.0;
                for (_, pair, combos) in &reps {
                    let b = six.tables.bucket(*pair, &[]).unwrap() as usize;
                    let p = match served(&six, d, n, b) {
                        Served::Trained(p) | Served::Borrowed(p) => p[c_idx],
                        Served::Untrained => 1.0,
                    };
                    total_call += p * (*combos as f64);
                }
                print!("    3-limps + SB shove -> BB (node {}): all={:.2}% |", n, 100.0 * total_call / 1326.0);
                for lbl in &["AA", "KK", "QQ", "JJ", "96s", "73o", "32o"] {
                    let b = six.tables.bucket(find_hand(lbl), &[]).unwrap() as usize;
                    let p = match served(&six, d, n, b) {
                        Served::Trained(p) | Served::Borrowed(p) => p[c_idx],
                        Served::Untrained => 1.0,
                    };
                    print!(" {lbl}:{:.0}%", 100.0 * p);
                }
                println!();
            }
        }
    }

    println!("\n=== 3b. Six-seat root strategy and open-shove calls, every seat ===");
    print_multiway_static(&six_path.display().to_string(), &six);

    let nine_early = match &nine {
        NineModel::Early(early) => early,
        NineModel::Native(bundle) => {
            println!("\n=== 4. Native nine-seat bundle: root strategy and open-shove calls ===");
            print_multiway_static(&nine_path.display().to_string(), bundle);
            return Ok(());
        }
    };
    println!("\n=== 4. Nine-seat early tables (combo-weighted action frequencies) ===");
    let print_early = |label: &str, early: &EarlyTable| {
        println!("  --- {label} ---");
        for &(depth, k, i, ref ctx) in &rows() {
            if k != 9 || (!ctx.is_empty() && ctx != "f" && ctx != "ff" && ctx != "a" && ctx != "c" && ctx != "cc") {
                continue;
            }
            let row = early.row(depth, k, i, ctx).unwrap();
            let mut sum = [0.0f64; 4];
            let mut missing = 0usize;
            for (_, pair, combos) in &reps {
                let cls = six.tables.bucket(*pair, &[]).unwrap() as usize;
                if let Some(p) = early.probs(row, cls) {
                    for j in 0..4 {
                        sum[j] += p[j] * (*combos as f64);
                    }
                } else {
                    missing += combos;
                }
            }
            let denom = (1326 - missing).max(1) as f64;
            print!(
                "    d={} k=9 pos={} ctx={:?}: f={:.1}% c={:.1}% r={:.1}% a={:.1}%",
                depth,
                i,
                ctx,
                100.0 * sum[0] / denom,
                100.0 * sum[1] / denom,
                100.0 * sum[2] / denom,
                100.0 * sum[3] / denom
            );
            if ctx.is_empty() || ctx == "a" || ctx == "cc" {
                print!(" |");
                for lbl in &["AA", "KK", "JJ", "AQo", "97s", "32o"] {
                    let cls = six.tables.bucket(find_hand(lbl), &[]).unwrap() as usize;
                    if let Some(p) = early.probs(row, cls) {
                        let best = p
                            .iter()
                            .enumerate()
                            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
                            .map(|(idx, v)| format!("{}:{:.0}%", ACTIONS[idx], 100.0 * v))
                            .unwrap();
                        print!(" {lbl}={best}(a:{:.0}%)", 100.0 * p[3]);
                    }
                }
            }
            println!();
        }
    };
    print_early("9max-o1-e50-s0 (champion)", nine_early);
    if let Some(old) = &nine_old_early {
        print_early("9max-o1-s0 (previous)", old);
    }

    Ok(())
}

/// Build a heads-up deck with specific hole cards and board cards (the rest filled with unused cards).
fn make_hu_deck(bb_hole: [Card; 2], btn_hole: [Card; 2], board: &[Card]) -> Vec<Card> {
    // In heads-up (`deal_order(button)` starts left of button = BB first):
    // deck[0]=bb[0], deck[1]=btn[0], deck[2]=bb[1], deck[3]=btn[1],
    // burn=deck[4], flop=deck[5..8], burn=deck[8], turn=deck[9], burn=deck[10], river=deck[11].
    let mut used = [false; DECK_SIZE];
    let mut take = |c: Card| {
        assert!(!used[c as usize], "duplicate card {}", card_str(c));
        used[c as usize] = true;
        c
    };
    let bb0 = take(bb_hole[0]);
    let bb1 = take(bb_hole[1]);
    let btn0 = take(btn_hole[0]);
    let btn1 = take(btn_hole[1]);
    let b: Vec<Card> = board.iter().map(|&c| take(c)).collect();
    let mut rest: Vec<Card> = (0..DECK_SIZE as u8).filter(|&c| !used[c as usize]).collect();
    let mut deck = Vec::with_capacity(DECK_SIZE);
    deck.push(bb0);
    deck.push(btn0);
    deck.push(bb1);
    deck.push(btn1);
    deck.push(rest.pop().unwrap()); // burn before flop
    deck.extend_from_slice(&b[0..3]);
    deck.push(rest.pop().unwrap()); // burn before turn
    deck.push(b[3]);
    deck.push(rest.pop().unwrap()); // burn before river
    deck.push(b[4]);
    deck.extend(rest);
    deck
}

fn replay_q8_scenario(
    hu: &ServingBundle,
    title: &str,
    bb_text: &str,
    board_text: &str,
    actions: &[Action],
    test_hands: &[(&str, &str)],
) -> Result<(), String> {
    println!("\n=== {title} ===");
    println!("Board: {board_text}, Villain (BB): {bb_text}");
    let bb_cards = cards(bb_text).ok_or_else(|| format!("bad cards {bb_text}"))?;
    let bb_hole = [bb_cards[0], bb_cards[1]];
    let board = cards(board_text).ok_or_else(|| format!("bad board {board_text}"))?;

    // Use AdAc (or first test hand) as BTN's placeholder to reach the river state
    let placeholder_cards = cards(test_hands[0].1).ok_or_else(|| format!("bad hand {}", test_hands[0].1))?;
    let placeholder = [placeholder_cards[0], placeholder_cards[1]];
    let deck = make_hu_deck(bb_hole, placeholder, &board);
    let cfg = HandConfig::new(100, 200, 0).map_err(|e| e.to_string())?;
    let mut state = start_hand(cfg, &[Some(20_000), Some(20_000)], 0, &deck).map_err(|e| e.to_string())?;
    // Button is seat 0 (Hard / BTN), BB is seat 1 (Human / BB)
    for &a in actions {
        state = apply(&state, a).map_err(|e| format!("{e} on {a:?}"))?;
    }
    assert_eq!(state.to_act, Some(0), "expected BTN (seat 0) to act on river");
    assert_eq!(state.street, Street::River);
    let view = seat_view(&state, 0);
    println!(
        "River decision for BTN (S0): pot={}, to_call={}, stack_behind={}",
        view.pot,
        view.legal.unwrap().call,
        view.stacks[0].unwrap()
    );

    // 1. Blueprint (hu-m1-s0-1024m)
    let mut bp = BlueprintPolicy::new(hu).map_err(|e| e.to_string())?;
    let mut rng_bp = PythonRandom::new(0);
    let located = bp.locate(&view, &mut rng_bp);
    println!("Blueprint locate: {:?}, stats={:?}, path_len={}", located, bp.stats, bp.last_path.len());

    // 2. River search (unsafe and Maxmargin)
    let mut river_search = SearchPolicy::new(hu, evaluation_settings(false)).map_err(|e| e.to_string())?;
    let mut rng_rs = PythonRandom::new(0);
    let rsolve = river_search.solve(&view, &mut rng_rs).map_err(|e| e.to_string())?;
    println!(
        "River search solved: {} nodes, exploitability={:.2} chips",
        rsolve.decision_nodes(),
        rsolve.exploitability()
    );

    let mut safe_river =
        SearchPolicy::new(hu, SearchSettings { safety: Safety::Maxmargin, ..evaluation_settings(false) })
            .map_err(|e| e.to_string())?;
    let mut rng_srs = PythonRandom::new(0);
    let srsolve = safe_river.solve(&view, &mut rng_srs).map_err(|e| e.to_string())?;
    println!(
        "River search-maxmargin solved: {} nodes, exploitability={:.2} chips",
        srsolve.decision_nodes(),
        srsolve.exploitability()
    );

    // 3. Turn+river search (unsafe and Maxmargin: play through the turn so ranges carry!)
    let mut turn_search = SearchPolicy::new(hu, evaluation_settings(true)).map_err(|e| e.to_string())?;
    let mut rng_ts = PythonRandom::new(0);
    let mut safe_turn =
        SearchPolicy::new(hu, SearchSettings { safety: Safety::Maxmargin, ..evaluation_settings(true) })
            .map_err(|e| e.to_string())?;
    let mut rng_sts = PythonRandom::new(0);
    // Walk state to BTN's turn decision(s), solve turn, then solve river with carried ranges
    let mut s_walk = start_hand(cfg, &[Some(20_000), Some(20_000)], 0, &deck).map_err(|e| e.to_string())?;
    for &a in actions {
        if s_walk.to_act == Some(0) && s_walk.street == Street::Turn {
            let tv = seat_view(&s_walk, 0);
            let _ = turn_search.act(&tv, &mut rng_ts);
            let _ = safe_turn.act(&tv, &mut rng_sts);
        }
        s_walk = apply(&s_walk, a).map_err(|e| e.to_string())?;
    }
    let tview = seat_view(&s_walk, 0);
    let tsolve = turn_search.solve(&tview, &mut rng_ts).map_err(|e| e.to_string())?;
    let stsolve = safe_turn.solve(&tview, &mut rng_sts).map_err(|e| e.to_string())?;
    println!(
        "Turn+river search solved: {} nodes, exploitability={:.2} chips (maxmargin: {:.2} chips)",
        tsolve.decision_nodes(),
        tsolve.exploitability(),
        stsolve.exploitability()
    );

    println!(
        "  {:<18} {:<6} | {:<18} | {:<16} | {:<18} | {:<16} | {:<18}",
        "Hand", "Cards", "HU Blueprint", "River Unsafe", "River Maxmargin", "Turn Unsafe", "Turn Maxmargin"
    );
    for &(desc, htext) in test_hands {
        let c = cards(htext).ok_or_else(|| format!("bad hand {htext}"))?;
        let hole = [c[0], c[1]];
        let bp_str = if let Some((d, node)) = located {
            let b = hu.tables.bucket(hole, &board).map_err(|e| e.to_string())? as usize;
            let toks = hu.trees[d].actions(node);
            match served(hu, d, node, b) {
                Served::Trained(p) | Served::Borrowed(p) => {
                    toks.iter().zip(&p).map(|(t, v)| format!("{t}:{:.0}%", 100.0 * v)).collect::<Vec<_>>().join(" ")
                }
                Served::Untrained => "UNTRAINED(call)".into(),
            }
        } else {
            "LOST(call)".into()
        };
        let fmt_solve = |opt: Option<(Vec<Action>, Vec<f64>)>| match opt {
            Some((acts, probs)) => acts
                .iter()
                .zip(&probs)
                .map(|(a, p)| {
                    format!(
                        "{}:{:.0}%",
                        match a.kind {
                            ActionKind::Fold => "f",
                            ActionKind::Check => "k",
                            ActionKind::Call => "c",
                            ActionKind::Bet => "b",
                            ActionKind::Raise => "r",
                        },
                        100.0 * p
                    )
                })
                .collect::<Vec<_>>()
                .join(" "),
            None => "N/A".into(),
        };
        let rs_str = fmt_solve(rsolve.strategy_for(hole));
        let srs_str = fmt_solve(srsolve.strategy_for(hole));
        let ts_str = fmt_solve(tsolve.strategy_for(hole));
        let sts_str = fmt_solve(stsolve.strategy_for(hole));
        println!(
            "  {:<18} {:<6} | {:<18} | {:<16} | {:<18} | {:<16} | {:<18}",
            desc, htext, bp_str, rs_str, srs_str, ts_str, sts_str
        );
    }
    Ok(())
}

fn run_q8(hu_path: &Path) -> Result<(), String> {
    let hu = ServingBundle::open(hu_path, false).map_err(|e| e.to_string())?;

    // Scenario A: exact #43546 postflop betting line (heads-up 100/200, 100bb, limp/check preflop)
    // BTN(S0) limps, BB(S1, Qs8h) checks;
    // Flop Qd 8c 8d: BB checks, BTN bets 450, BB raises 2400, BTN calls;
    // Turn As: BB leads 9850, BTN calls;
    // River Kd: BB shoves remaining 7550 (200 + 2400 + 9850 + 7550 = 20000).
    let actions_a = [
        Action::CALL,           // BTN limp
        Action::CHECK,          // BB check
        Action::CHECK,          // Flop BB check
        Action::bet(450),       // BTN bet 450
        Action::raise_to(2400), // BB check-raise 2400
        Action::CALL,           // BTN call
        Action::bet(9850),      // Turn BB bet 9850
        Action::CALL,           // BTN call
        Action::bet(7550),      // River BB shove 7550
    ];
    let hands_a = [
        ("Aces full (actual)", "AdAc"),
        ("Trip eights (87)", "8s7s"),
        ("Two pair A-Q", "AhQc"),
        ("Two pair A-K", "AcKc"),
        ("Two pair A-8", "Ah5c"),
        ("Two pair Q-8", "QhTc"),
        ("Two pair K-8", "KhTc"),
        ("Two pair J-8", "JhJc"),
        ("Flush (Td9d)", "Td9d"),
        ("Straight (JcTc)", "JcTc"),
        ("Ace high (Ah5s)", "Ah5s"),
        ("King high (Kh9s)", "Kh9s"),
        ("Air (7s6s)", "7s6s"),
    ];
    replay_q8_scenario(
        &hu,
        "Scenario A: Exact #43546 line played heads-up (limp-pot, flop x/r 2400, turn lead 9850, river shove 7550)",
        "Qs8h",
        "Qd 8c 8d As Kd",
        &actions_a,
        &hands_a,
    )?;

    // Scenario B: Playtester's described line (open 500, call; flop x/r; turn x/r; river shove)
    // Stacks 20,000 (100bb).
    // Pre: BTN raise 500, BB call (pot 1000, behind 19500)
    // Flop Qd 8c 8d: BB check, BTN bet 750, BB raise 2250, BTN call (pot 5500, behind 17250)
    // Turn As: BB check, BTN bet 3500, BB raise 8500, BTN call (pot 22500, behind 8750)
    // River Kd: BB shove 8750 (into 22500, needs 22% equity)
    let actions_b = [
        Action::raise_to(500),
        Action::CALL,
        Action::CHECK,
        Action::bet(750),
        Action::raise_to(2250),
        Action::CALL,
        Action::CHECK,
        Action::bet(3500),
        Action::raise_to(8500),
        Action::CALL,
        Action::bet(8750),
    ];
    replay_q8_scenario(
        &hu,
        "Scenario B: Described line (open 500, flop x/r 2250, turn x/r 8500, river shove 8750)",
        "Qs8h",
        "Qd 8c 8d As Kd",
        &actions_b,
        &hands_a,
    )?;
    Ok(())
}

#[derive(Default, Clone)]
struct BetMetrics {
    hands: u64,
    net_chips: i64,
    // Preflop
    open_opp: u64,
    limp: u64,
    open_raise: u64,
    open_shove: u64,
    threebet_opp: u64,
    vs_open_call: u64,
    threebet_raise: u64,
    threebet_shove: u64,
    fourbet_opp: u64,
    vs_3bet_call: u64,
    fourbet_raise: u64,
    fourbet_shove: u64,
    fivebet_opp: u64,
    fivebet_shove: u64,
    pre_vs_shove_opp: u64,
    pre_vs_shove_call: u64,
    // Open-shove calls specifically (raises == 1 and all_in)
    open_shove_opp: u64,
    open_shove_call: u64,
    open_shove_by_group: BTreeMap<&'static str, (u64, u64)>, // (opp, call)
    // First to act before the flop (UTG at a full table)
    utg_open_opp: u64,
    utg_open_shove: u64,
    // Non-all-in opens by limpers in front (0, 1, 2+): count and summed size in big blinds
    open_by_limpers: [(u64, f64); 3],
    // River decisions facing a bet with the bundle's top river bucket: (faced, folded)
    river_top_facing: u64,
    river_top_fold: u64,
    // Postflop
    post_bet_opp: u64,
    post_bet_size: u64,
    post_bet_shove: u64,
    post_raise_opp: u64,
    post_raise_size: u64,
    post_raise_shove: u64,
    post_reraise_opp: u64,
    post_reraise_size: u64,
    post_reraise_shove: u64,
    post_vs_shove_opp: u64,
    post_vs_shove_call: u64,
    // Shove attribution
    shoves_total: u64,
    shoves_tree_only_allin: u64,
    shoves_strategy_chose_a: u64,
    shoves_early_table: u64,
    shoves_sum_bb: f64,
    // Policy diagnostics
    decisions: u64,
    off_tree: u64,
    below_smallest: u64,
    capped: u64,
    reentries: u64,
    lost: u64,
    untrained: u64,
    resized: u64,
}

enum AnyBot<'a> {
    Easy(Heuristic),
    Calling(CallingStation),
    Shover(Shover),
    HuHard(BlueprintPolicy<'a>),
    HuMedium(rivermind_core::levels::CoherentMedium<'a>),
    HuSearch(Box<SearchPolicy<'a>>),
    SixHard(MultiwayPolicy<'a>),
    SixMedium(rivermind_core::levels::CoherentMedium<'a>),
    NineHard(MultiwayPolicy<'a>),
    NineMedium(rivermind_core::levels::CoherentMedium<'a>),
}

impl<'a> AnyBot<'a> {
    fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Action {
        match self {
            AnyBot::Easy(b) => b.act(view, rng),
            AnyBot::Calling(b) => b.act(view, rng),
            AnyBot::Shover(b) => b.act(view, rng),
            AnyBot::HuHard(b) => b.act(view, rng),
            AnyBot::HuMedium(b) => b.act(view, rng),
            AnyBot::HuSearch(b) => b.act(view, rng),
            AnyBot::SixHard(b) => b.act(view, rng),
            AnyBot::SixMedium(b) => b.act(view, rng),
            AnyBot::NineHard(b) => b.act(view, rng),
            AnyBot::NineMedium(b) => b.act(view, rng),
        }
        .expect("bot act")
    }

    fn new_hand(&mut self) {
        match self {
            AnyBot::Easy(b) => b.new_hand(),
            AnyBot::Calling(b) => b.new_hand(),
            AnyBot::Shover(b) => b.new_hand(),
            AnyBot::HuHard(b) => b.new_hand(),
            AnyBot::HuMedium(b) => b.new_hand(),
            AnyBot::HuSearch(b) => b.new_hand(),
            AnyBot::SixHard(b) => b.new_hand(),
            AnyBot::SixMedium(b) => b.new_hand(),
            AnyBot::NineHard(b) => b.new_hand(),
            AnyBot::NineMedium(b) => b.new_hand(),
        }
    }

    fn stats(&self) -> Option<BTreeMap<String, u64>> {
        match self {
            AnyBot::HuHard(b) => b.stats(),
            AnyBot::HuMedium(b) => b.stats(),
            AnyBot::HuSearch(b) => Some(b.blueprint.stats.clone()),
            AnyBot::SixHard(b) => b.stats(),
            AnyBot::SixMedium(b) => b.stats(),
            AnyBot::NineHard(b) => b.stats(),
            AnyBot::NineMedium(b) => b.stats(),
            _ => None,
        }
    }

    /// Whether a non-all-in bet/raise option exists in this bot's abstraction at `view`.
    fn has_non_allin_size(&self, view: &SeatView) -> Option<bool> {
        let legal = view.legal?;
        legal.raise_kind?;
        let abs = match self {
            AnyBot::HuHard(b) => b.abstraction,
            AnyBot::HuSearch(b) => b.blueprint.abstraction,
            AnyBot::SixHard(b) | AnyBot::NineHard(b) => b.abstraction,
            _ => return None,
        };
        let opts = abstract_actions(
            &legal,
            view.street,
            street_level(&view.actions, view.street),
            view.pot,
            view.current_bet,
            &view.street_bets,
            abs,
        );
        Some(opts.iter().any(|o| o.token.starts_with('b') || o.token.starts_with('r')))
    }

    fn is_nine_early(&self, view: &SeatView) -> bool {
        match self {
            AnyBot::NineHard(b) => b.nine.is_some() && is_early_first(view),
            AnyBot::NineMedium(_) => is_early_first(view),
            _ => false,
        }
    }

    /// The serving bundle a Hard blueprint plays from (for its card buckets).
    fn hard_bundle(&self) -> Option<&ServingBundle> {
        match self {
            AnyBot::HuHard(b) => Some(b.bundle),
            AnyBot::SixHard(b) | AnyBot::NineHard(b) => Some(b.bundle),
            _ => None,
        }
    }
}

fn make_bot<'a>(
    level: &str,
    seats: usize,
    hu: &'a ServingBundle,
    six: &'a ServingBundle,
    nine: &'a NineModel,
) -> AnyBot<'a> {
    match level {
        "easy" => AnyBot::Easy(Heuristic::new()),
        "calling" => AnyBot::Calling(CallingStation),
        "shover" => AnyBot::Shover(Shover),
        "hard" => match seats {
            2 => AnyBot::HuHard(BlueprintPolicy::new(hu).unwrap()),
            3..=6 => AnyBot::SixHard(MultiwayPolicy::new(six, None).unwrap()),
            _ => AnyBot::NineHard(nine_policy(six, nine)),
        },
        "medium" => match seats {
            2 => AnyBot::HuMedium(medium(Box::new(BlueprintPolicy::new(hu).unwrap()))),
            3..=6 => AnyBot::SixMedium(medium(Box::new(MultiwayPolicy::new(six, None).unwrap()))),
            _ => AnyBot::NineMedium(medium(Box::new(nine_policy(six, nine)))),
        },
        "search" => AnyBot::HuSearch(Box::new(SearchPolicy::new(hu, evaluation_settings(false)).unwrap())),
        other => panic!("unknown level {other}"),
    }
}

fn record_decision(m: &mut BetMetrics, view: &SeatView, action: Action, bot: &AnyBot<'_>, bb: i64) {
    let legal = view.legal.unwrap();
    let street_acts: Vec<_> = view.street_actions().collect();
    let raises = street_acts.iter().filter(|a| matches!(a.kind, ActionKind::Bet | ActionKind::Raise)).count();
    let facing_allin = street_acts.iter().any(|a| matches!(a.kind, ActionKind::Bet | ActionKind::Raise) && a.all_in);
    let is_bet_or_raise = matches!(action.kind, ActionKind::Bet | ActionKind::Raise);
    let is_shove = is_bet_or_raise && action.amount == Some(legal.max_to);
    let is_call = action.kind == ActionKind::Call;
    let is_non_allin_raise = is_bet_or_raise && !is_shove;

    if is_shove {
        m.shoves_total += 1;
        m.shoves_sum_bb += action.amount.unwrap_or(0) as f64 / bb as f64;
        if bot.is_nine_early(view) {
            m.shoves_early_table += 1;
        }
        if let Some(has_size) = bot.has_non_allin_size(view) {
            if has_size {
                m.shoves_strategy_chose_a += 1;
            } else {
                m.shoves_tree_only_allin += 1;
            }
        }
    }

    if view.street == Street::River
        && raises >= 1
        && let (Some(bundle), Some(hole)) = (bot.hard_bundle(), view.hole_cards)
        && let Ok(bucket) = bundle.tables.bucket(hole, &view.board)
        && bucket as usize + 1 == bundle.buckets[3]
    {
        m.river_top_facing += 1;
        if action.kind == ActionKind::Fold {
            m.river_top_fold += 1;
        }
    }

    if view.street == Street::Preflop {
        if street_acts.is_empty() {
            m.utg_open_opp += 1;
            if is_shove {
                m.utg_open_shove += 1;
            }
        }
        if !facing_allin && raises == 0 && is_non_allin_raise {
            let limpers = street_acts.iter().filter(|a| a.kind == ActionKind::Call).count().min(2);
            m.open_by_limpers[limpers].0 += 1;
            m.open_by_limpers[limpers].1 += action.amount.unwrap_or(0) as f64 / bb as f64;
        }
        if facing_allin {
            m.pre_vs_shove_opp += 1;
            if is_call {
                m.pre_vs_shove_call += 1;
            }
            if raises == 1 {
                m.open_shove_opp += 1;
                if is_call {
                    m.open_shove_call += 1;
                }
                if let Some(hole) = view.hole_cards {
                    let g = hand_group(hole);
                    let e = m.open_shove_by_group.entry(g).or_insert((0, 0));
                    e.0 += 1;
                    if is_call {
                        e.1 += 1;
                    }
                    // The playtest's trash calls (`#43546`), tracked on their own too.
                    let label = match hand_label(hole).as_str() {
                        "96s" => Some("96s"),
                        "32o" => Some("32o"),
                        _ => None,
                    };
                    if let Some(label) = label {
                        let e = m.open_shove_by_group.entry(label).or_insert((0, 0));
                        e.0 += 1;
                        if is_call {
                            e.1 += 1;
                        }
                    }
                }
            }
        } else if raises == 0 {
            m.open_opp += 1;
            if is_call {
                m.limp += 1;
            } else if is_non_allin_raise {
                m.open_raise += 1;
            } else if is_shove {
                m.open_shove += 1;
            }
        } else if raises == 1 {
            m.threebet_opp += 1;
            if is_call {
                m.vs_open_call += 1;
            } else if is_non_allin_raise {
                m.threebet_raise += 1;
            } else if is_shove {
                m.threebet_shove += 1;
            }
        } else if raises == 2 {
            m.fourbet_opp += 1;
            if is_call {
                m.vs_3bet_call += 1;
            } else if is_non_allin_raise {
                m.fourbet_raise += 1;
            } else if is_shove {
                m.fourbet_shove += 1;
            }
        } else {
            m.fivebet_opp += 1;
            if is_shove {
                m.fivebet_shove += 1;
            }
        }
    } else if facing_allin {
        m.post_vs_shove_opp += 1;
        if is_call {
            m.post_vs_shove_call += 1;
        }
    } else if raises == 0 {
        m.post_bet_opp += 1;
        if is_non_allin_raise {
            m.post_bet_size += 1;
        } else if is_shove {
            m.post_bet_shove += 1;
        }
    } else if raises == 1 {
        m.post_raise_opp += 1;
        if is_non_allin_raise {
            m.post_raise_size += 1;
        } else if is_shove {
            m.post_raise_shove += 1;
        }
    } else {
        m.post_reraise_opp += 1;
        if is_non_allin_raise {
            m.post_reraise_size += 1;
        } else if is_shove {
            m.post_reraise_shove += 1;
        }
    }
}

/// Play `deals` hands. `opponent`:
/// - "self": all seats play `level` (all seats measured)
/// - "easy" / "calling": 1 seat plays `level` vs `k-1` opponents, rotated
/// - "shover": `k-1` seats play `level` vs 1 `shover` (rotated; if `opp_stack_bb` is Some, the shover has that stack)
#[allow(clippy::too_many_arguments)]
fn measure_cell(
    level: &str,
    opponent: &str,
    seats: usize,
    stack_bb: i64,
    opp_stack_bb: Option<i64>,
    deals: u64,
    seed: u64,
    hu: &ServingBundle,
    six: &ServingBundle,
    nine: &NineModel,
) -> BetMetrics {
    let bb = 100i64;
    let cfg = HandConfig::new(50, bb, 0).unwrap();
    let mut bots: Vec<AnyBot<'_>> = (0..seats)
        .map(|s| {
            let role = match opponent {
                "self" => level,
                "shover" => {
                    if s == 0 {
                        "shover"
                    } else {
                        level
                    }
                }
                opp => {
                    if s == 0 {
                        level
                    } else {
                        opp
                    }
                }
            };
            make_bot(role, seats, hu, six, nine)
        })
        .collect();
    let mut m = BetMetrics::default();
    let mut rngs: Vec<PythonRandom> =
        (0..seats).map(|s| PythonRandom::new(seed_int("audit", &[seed, s as u64]))).collect();

    for deal in 0..deals {
        if deal % 50 == 0 {
            for b in &mut bots {
                b.new_hand();
            }
        }
        let deck = deck_for(seed, deal);
        let button = (deal as usize) % seats;
        let stacks: Vec<Option<i64>> = (0..seats)
            .map(|s| {
                let st = if opponent == "shover" && s == 0 { opp_stack_bb.unwrap_or(stack_bb) } else { stack_bb };
                Some(st * bb)
            })
            .collect();
        let mut state: HandState = start_hand(cfg, &stacks, button, &deck).unwrap();
        while let Some(seat) = state.to_act {
            let view = seat_view(&state, seat);
            let act = bots[seat].act(&view, &mut rngs[seat]);
            let tracked = match opponent {
                "self" => true,
                "shover" => seat != 0,
                _ => seat == 0,
            };
            if tracked {
                record_decision(&mut m, &view, act, &bots[seat], bb);
            }
            state = apply(&state, act).unwrap();
        }
        let finals = state.final_stacks();
        for s in 0..seats {
            let tracked = match opponent {
                "self" => true,
                "shover" => s != 0,
                _ => s == 0,
            };
            if tracked {
                m.hands += 1;
                m.net_chips += finals[s].unwrap() - stacks[s].unwrap();
            }
        }
    }
    for (s, b) in bots.iter().enumerate() {
        let tracked = match opponent {
            "self" => true,
            "shover" => s != 0,
            _ => s == 0,
        };
        if tracked && let Some(st) = b.stats() {
            m.decisions += st.get("decisions").copied().unwrap_or(0);
            m.off_tree += st.get("off_tree").copied().unwrap_or(0);
            m.below_smallest += st.get("below_smallest").copied().unwrap_or(0);
            m.capped += st.get("capped").copied().unwrap_or(0);
            m.reentries += st.get("reentries").copied().unwrap_or(0);
            m.lost += st.get("lost").copied().unwrap_or(0);
            m.untrained += st.get("untrained_node").copied().unwrap_or(0);
            m.resized += st.get("resized").copied().unwrap_or(0);
        }
    }
    m
}

fn pct(num: u64, den: u64) -> String {
    if den == 0 { "-".into() } else { format!("{:.1}%", 100.0 * num as f64 / den as f64) }
}

fn mean_open((n, sum): (u64, f64)) -> String {
    if n == 0 { "-".into() } else { format!("{:.2}bb({n})", sum / n as f64) }
}

fn print_row(tag: &str, m: &BetMetrics) {
    let bb100 = if m.hands > 0 { m.net_chips as f64 / m.hands as f64 } else { 0.0 };
    let mean_shove = if m.shoves_total > 0 { m.shoves_sum_bb / m.shoves_total as f64 } else { 0.0 };
    println!(
        "{:<24} | bb100={:+7.1} | PRE open:{} shv:{} limp:{} utgShv:{}/{} openBB(0L/1L/2L+):{}/{}/{} | 3b:{} shv:{} | 4b:{} shv:{} | 5bshv:{} | vsShv:{} | POST b:{} bshv:{} r:{} rshv:{} rr:{} rrshv:{} vsShv:{} rTopFold:{}/{} | SHV tot={} (onlyA={} stratA={} early={} avg={:.0}bb) | off={} low={} cap={} re={} lost={} untr={}",
        tag,
        bb100,
        pct(m.open_raise, m.open_opp),
        pct(m.open_shove, m.open_opp),
        pct(m.limp, m.open_opp),
        m.utg_open_shove,
        m.utg_open_opp,
        mean_open(m.open_by_limpers[0]),
        mean_open(m.open_by_limpers[1]),
        mean_open(m.open_by_limpers[2]),
        pct(m.threebet_raise, m.threebet_opp),
        pct(m.threebet_shove, m.threebet_opp),
        pct(m.fourbet_raise, m.fourbet_opp),
        pct(m.fourbet_shove, m.fourbet_opp),
        pct(m.fivebet_shove, m.fivebet_opp),
        pct(m.pre_vs_shove_call, m.pre_vs_shove_opp),
        pct(m.post_bet_size, m.post_bet_opp),
        pct(m.post_bet_shove, m.post_bet_opp),
        pct(m.post_raise_size, m.post_raise_opp),
        pct(m.post_raise_shove, m.post_raise_opp),
        pct(m.post_reraise_size, m.post_reraise_opp),
        pct(m.post_reraise_shove, m.post_reraise_opp),
        pct(m.post_vs_shove_call, m.post_vs_shove_opp),
        m.river_top_fold,
        m.river_top_facing,
        m.shoves_total,
        m.shoves_tree_only_allin,
        m.shoves_strategy_chose_a,
        m.shoves_early_table,
        mean_shove,
        m.off_tree,
        m.below_smallest,
        m.capped,
        m.reentries,
        m.lost,
        m.untrained,
    );
}

fn print_shove_row(tag: &str, m: &BetMetrics) {
    let bb100 = if m.hands > 0 { m.net_chips as f64 / m.hands as f64 } else { 0.0 };
    print!(
        "{:<24} | bb100={:+7.1} | openShvCall={}/{} ({}) allShvCall={} |",
        tag,
        bb100,
        m.open_shove_call,
        m.open_shove_opp,
        pct(m.open_shove_call, m.open_shove_opp),
        pct(m.pre_vs_shove_call, m.pre_vs_shove_opp),
    );
    for g in GROUPS.iter().chain(&["96s", "32o"]) {
        if let Some(&(opp, call)) = m.open_shove_by_group.get(g)
            && opp > 0
        {
            print!(" {g}:{:.0}%({call}/{opp})", 100.0 * call as f64 / opp as f64);
        }
    }
    println!();
}

fn run_measure(
    hu_path: &Path,
    six_path: &Path,
    nine_path: &Path,
    deals: u64,
    search_deals: u64,
    seed: u64,
    tables: &[usize],
) -> Result<(), String> {
    let hu = ServingBundle::open(hu_path, false).map_err(|e| e.to_string())?;
    let six = ServingBundle::open(six_path, false).map_err(|e| e.to_string())?;
    let nine = open_nine(nine_path, six_path)?;

    println!("=== PART A: Raising, Re-raising & Shoving in Self-Play ({deals} deals/cell, seed={seed}) ===");
    for &seats in tables {
        for level in ["easy", "medium", "hard"] {
            for stack in [40i64, 100, 200] {
                let m = measure_cell(level, "self", seats, stack, None, deals, seed, &hu, &six, &nine);
                print_row(&format!("{seats}p {level} {stack}bb self"), &m);
            }
        }
        if seats == 9 {
            let m = measure_cell("hard", "self", 9, 300, None, deals, seed, &hu, &six, &nine);
            print_row("9p hard 300bb self", &m);
        }
    }

    println!("\n=== PART B: Against Simple Bots (Easy & Calling Station, 100bb, {deals} deals/cell) ===");
    for &seats in tables {
        for level in ["easy", "medium", "hard"] {
            for opp in ["easy", "calling"] {
                if level == "easy" && opp == "easy" {
                    continue;
                }
                let m = measure_cell(level, opp, seats, 100, None, deals, seed, &hu, &six, &nine);
                print_row(&format!("{seats}p {level} vs {opp}"), &m);
            }
        }
    }

    println!("\n=== PART C: Calling and Folding to Shoves (`shover` probe, {deals} deals/cell) ===");
    for &seats in tables {
        for level in ["easy", "medium", "hard"] {
            for stack in [40i64, 100, 200] {
                let m = measure_cell(level, "shover", seats, stack, None, deals, seed, &hu, &six, &nine);
                print_shove_row(&format!("{seats}p {level} {stack}bb vs shv"), &m);
            }
        }
    }
    // Reproduce the playtester's 9-seat short-stack shove streak: 35bb shover vs 150bb Hard bots!
    if tables.contains(&9) {
        let m_short = measure_cell("hard", "shover", 9, 150, Some(35), deals, seed, &hu, &six, &nine);
        print_shove_row("9p hard 150bb vs 35bbShv", &m_short);
        print_row("9p hard 150bb vs 35bbShv", &m_short);
    }
    if tables.contains(&6) {
        let m_short6 = measure_cell("hard", "shover", 6, 150, Some(35), deals, seed, &hu, &six, &nine);
        print_shove_row("6p hard 150bb vs 35bbShv", &m_short6);
    }

    if search_deals > 0 && tables.contains(&2) {
        println!("\n=== PART D: Heads-Up River Search ({search_deals} deals, 100bb) ===");
        let ms = measure_cell("search", "self", 2, 100, None, search_deals, seed, &hu, &six, &nine);
        print_row("2p search 100bb self", &ms);
        let me = measure_cell("search", "easy", 2, 100, None, search_deals, seed, &hu, &six, &nine);
        print_row("2p search 100bb vs easy", &me);
    }

    Ok(())
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    let Some(cmd) = args.next() else {
        eprintln!(
            "usage: bet-audit static|q8|measure [--hu PATH] [--six PATH] [--nine PATH] [--deals N] [--search-deals N] [--seed N] [--seats 2,6,9]"
        );
        return ExitCode::from(2);
    };
    let mut hu = PathBuf::from(DEFAULT_HU);
    let mut six = PathBuf::from(DEFAULT_SIX);
    let mut nine = PathBuf::from(DEFAULT_NINE);
    let mut nine_old = PathBuf::from(DEFAULT_NINE_OLD);
    let mut deals = 2_000u64;
    let mut search_deals = 300u64;
    let mut seed = 0u64;
    let mut tables = vec![2usize, 6, 9];
    while let Some(arg) = args.next() {
        let val = args.next().unwrap_or_default();
        match arg.as_str() {
            "--hu" => hu = PathBuf::from(val),
            "--six" => six = PathBuf::from(val),
            "--nine" => nine = PathBuf::from(val),
            "--nine-old" => nine_old = PathBuf::from(val),
            "--deals" => deals = val.parse().expect("--deals"),
            "--search-deals" => search_deals = val.parse().expect("--search-deals"),
            "--seed" => seed = val.parse().expect("--seed"),
            "--seats" => tables = val.split(',').map(|t| t.parse().expect("--seats")).collect(),
            other => {
                eprintln!("unknown option {other}");
                return ExitCode::from(2);
            }
        }
    }
    let res = match cmd.as_str() {
        "static" => run_static(&hu, &six, &nine, &nine_old),
        "q8" => run_q8(&hu),
        "measure" => run_measure(&hu, &six, &nine, deals, search_deals, seed, &tables),
        other => Err(format!("unknown subcommand {other}")),
    };
    match res {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
