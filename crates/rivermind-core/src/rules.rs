//! The hand-worked rule hands (P9.3c): `rule-hands.toml`, written by hand
//! from the worked examples in `docs/rules.md`, and `rules.json`, which
//! `engine-reference rules` writes from it for the TypeScript engine's tests
//! (`web/src/lib/server/engine/rules.json`).
//!
//! Each hand lists its stacks, button, cards and an action script, and the
//! final stacks worked out by hand from the rules, never copied from engine
//! output; most also give the pots and their winners, the uncalled bet and who
//! showed or mucked. `rules.json` keeps those expectations and adds the
//! engine's final documents and text history for each hand, which the
//! TypeScript engine must reproduce byte for byte. The hands moved here from
//! Python's deleted `test/engine/fixtures.py`, whose exporter wrote the same
//! bytes but for the note.
//!
//! A script is a space-separated list of `S<seat>:<action>` tokens, such as
//! `"S5:r300 S0:c S1:f"`. Actions are `f` (fold), `k` (check), `c` (call),
//! `b<total>` (bet), `r<total>` (raise) and `a` (all-in: the largest bet or
//! raise, or a call when no raise is allowed). Each token also asserts that
//! its seat is the one to act.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::cards::{Card, DECK_SIZE, cards};
use crate::history::{dumps, format_text, hand_record, state_to_dict};
use crate::seating::deal_order;
use crate::state::{Action, HandConfig, HandState, apply, legal_actions, start_hand};

/// The hand-written source, `crates/rivermind-core/rule-hands.toml`.
pub const HANDS: &str = include_str!("../rule-hands.toml");

/// Where `rules.json` lives, from the repository root.
pub const RULES_JSON: &str = "web/src/lib/server/engine/rules.json";

const NOTE: &str = "Written by `engine-reference rules` from crates/rivermind-core/rule-hands.toml. Do not edit.";

/// One rule hand as `rule-hands.toml` writes it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Written {
    name: String,
    rule: String,
    #[serde(default = "default_blinds")]
    blinds: (i64, i64),
    #[serde(default)]
    ante: i64,
    stacks: String,
    button: usize,
    #[serde(default)]
    holes: BTreeMap<String, String>,
    #[serde(default)]
    board: String,
    script: String,
    #[serde(rename = "final")]
    finals: String,
    pots: Option<Vec<(i64, Vec<usize>)>>,
    uncalled: Option<(usize, i64)>,
    shown: Option<Vec<usize>>,
    mucked: Option<Vec<usize>>,
    tabled: Option<bool>,
}

fn default_blinds() -> (i64, i64) {
    (50, 100)
}

/// Expected pot tuple `(amount, winners, shares)` for Run It Twice rule hands.
pub type ExpectedPotShares = (i64, Vec<usize>, Vec<i64>);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WrittenRunItTwice {
    name: String,
    rule: String,
    #[serde(default = "default_blinds")]
    blinds: (i64, i64),
    #[serde(default)]
    ante: i64,
    stacks: String,
    button: usize,
    #[serde(default)]
    holes: BTreeMap<String, String>,
    #[serde(default)]
    board: String,
    #[serde(default)]
    board_two: String,
    script: String,
    #[serde(rename = "final")]
    finals: String,
    pots: Option<Vec<ExpectedPotShares>>,
    run1_pots: Option<Vec<ExpectedPotShares>>,
    run2_pots: Option<Vec<ExpectedPotShares>>,
    uncalled: Option<(usize, i64)>,
    shown: Option<Vec<usize>>,
    mucked: Option<Vec<usize>>,
    tabled: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    hand: Vec<Written>,
    #[serde(default)]
    run_it_twice_hand: Vec<WrittenRunItTwice>,
}

/// A rule hand: how to deal and play it, and what the rules say happens.
#[derive(Clone, Debug, PartialEq)]
pub struct RuleHand {
    pub name: String,
    pub rule: String,
    pub config: HandConfig,
    pub stacks: Vec<Option<i64>>,
    pub button: usize,
    /// Hole cards by seat, as text; other seats get the lowest unused cards.
    pub holes: BTreeMap<usize, String>,
    pub board: String,
    pub script: String,
    pub finals: Vec<Option<i64>>,
    /// Each pot's amount and winners, in clockwise order from the button.
    pub pots: Option<Vec<(i64, Vec<usize>)>>,
    pub uncalled: Option<(usize, i64)>,
    pub shown: Option<Vec<usize>>,
    pub mucked: Option<Vec<usize>>,
    pub tabled: Option<bool>,
}

/// `"10000 - 60"`: a seat's chips, or `-` for an empty seat.
fn seats(text: &str, name: &str) -> Result<Vec<Option<i64>>, String> {
    text.split_whitespace()
        .map(|s| match s {
            "-" => Ok(None),
            s => s.parse().map(Some).map_err(|_| format!("{name}: {s:?} is not a stack or -")),
        })
        .collect()
}

/// The rule hands of a `rule-hands.toml` document, in order.
pub fn read_hands(text: &str) -> Result<Vec<RuleHand>, String> {
    let document: Document = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut names = std::collections::BTreeSet::new();
    document
        .hand
        .into_iter()
        .map(|w| {
            if !names.insert(w.name.clone()) {
                return Err(format!("{}: named twice", w.name));
            }
            let config = HandConfig::new(w.blinds.0, w.blinds.1, w.ante).map_err(|e| format!("{}: {}", w.name, e.0))?;
            let holes = w
                .holes
                .into_iter()
                .map(|(seat, text)| {
                    let seat = seat.parse().map_err(|_| format!("{}: hole seat {seat:?}", w.name))?;
                    Ok((seat, text))
                })
                .collect::<Result<_, String>>()?;
            Ok(RuleHand {
                stacks: seats(&w.stacks, &w.name)?,
                finals: seats(&w.finals, &w.name)?,
                name: w.name,
                rule: w.rule,
                config,
                button: w.button,
                holes,
                board: w.board,
                script: w.script,
                pots: w.pots,
                uncalled: w.uncalled,
                shown: w.shown,
                mucked: w.mucked,
                tabled: w.tabled,
            })
        })
        .collect()
}

/// A hand-worked Run It Twice rule hand (P14.1 / rule 14).
#[derive(Clone, Debug, PartialEq)]
pub struct RunItTwiceRuleHand {
    pub name: String,
    pub rule: String,
    pub config: HandConfig,
    pub stacks: Vec<Option<i64>>,
    pub button: usize,
    pub holes: BTreeMap<usize, String>,
    pub board: String,
    pub board_two: String,
    pub script: String,
    pub finals: Vec<Option<i64>>,
    pub pots: Option<Vec<ExpectedPotShares>>,
    pub run1_pots: Option<Vec<ExpectedPotShares>>,
    pub run2_pots: Option<Vec<ExpectedPotShares>>,
    pub uncalled: Option<(usize, i64)>,
    pub shown: Option<Vec<usize>>,
    pub mucked: Option<Vec<usize>>,
    pub tabled: Option<bool>,
}

/// The Run It Twice rule hands of a `rule-hands.toml` document, in order.
pub fn read_run_it_twice_hands(text: &str) -> Result<Vec<RunItTwiceRuleHand>, String> {
    let document: Document = toml::from_str(text).map_err(|e| e.to_string())?;
    let mut names = std::collections::BTreeSet::new();
    document
        .run_it_twice_hand
        .into_iter()
        .map(|w| {
            if !names.insert(w.name.clone()) {
                return Err(format!("{}: named twice", w.name));
            }
            let config = HandConfig::new(w.blinds.0, w.blinds.1, w.ante)
                .map_err(|e| format!("{}: {}", w.name, e.0))?
                .with_run_it_twice(true);
            let holes = w
                .holes
                .into_iter()
                .map(|(seat, text)| {
                    let seat = seat.parse().map_err(|_| format!("{}: hole seat {seat:?}", w.name))?;
                    Ok((seat, text))
                })
                .collect::<Result<_, String>>()?;
            Ok(RunItTwiceRuleHand {
                stacks: seats(&w.stacks, &w.name)?,
                finals: seats(&w.finals, &w.name)?,
                name: w.name,
                rule: w.rule,
                config,
                button: w.button,
                holes,
                board: w.board,
                board_two: w.board_two,
                script: w.script,
                pots: w.pots,
                run1_pots: w.run1_pots,
                run2_pots: w.run2_pots,
                uncalled: w.uncalled,
                shown: w.shown,
                mucked: w.mucked,
                tabled: w.tabled,
            })
        })
        .collect()
}

/// A 52-card order that deals `holes`, Board 1 (`board_one`) and, when
/// non-empty, Board 2 (`board_two`) at the exact Run It Twice deck positions
/// (rule 14.2), sharing any common street prefix (0, 3 or 4 cards).
pub fn build_deck_run_it_twice(
    holes: &[[Card; 2]],
    board_one: &[Card],
    board_two: &[Card],
) -> Result<Vec<Card>, String> {
    if board_two.is_empty() {
        return build_deck(holes, board_one);
    }
    let n = holes.len();
    if !(2..=9).contains(&n) || board_one.len() != 5 || board_two.len() != 5 {
        return Err("Run It Twice deck requires 2 to 9 players and two 5-card boards".into());
    }
    let shared = if board_one[..4] == board_two[..4] {
        4
    } else if board_one[..3] == board_two[..3] {
        3
    } else {
        0
    };
    let mut order: Vec<Option<Card>> = vec![None; DECK_SIZE];
    for (i, hole) in holes.iter().enumerate() {
        order[i] = Some(hole[0]);
        order[n + i] = Some(hole[1]);
    }
    for (&position, &c) in [2 * n + 1, 2 * n + 2, 2 * n + 3, 2 * n + 5, 2 * n + 7].iter().zip(board_one) {
        order[position] = Some(c);
    }
    let mut cursor = 2 * n + 8;
    let mut idx = shared;
    if idx < 3 {
        cursor += 1; // burn before flop 2
        for k in 0..3 {
            order[cursor + k] = Some(board_two[k]);
        }
        cursor += 3;
        idx = 3;
    }
    if idx < 4 {
        cursor += 1; // burn before turn 2
        order[cursor] = Some(board_two[3]);
        cursor += 1;
        idx = 4;
    }
    if idx < 5 {
        cursor += 1; // burn before river 2
        order[cursor] = Some(board_two[4]);
    }
    let mut used = [false; DECK_SIZE];
    for c in order.iter().flatten() {
        if *c as usize >= DECK_SIZE || std::mem::replace(&mut used[*c as usize], true) {
            return Err("cards must be distinct".into());
        }
    }
    let mut fill = (0..DECK_SIZE as Card).filter(|&c| !used[c as usize]);
    Ok(order.into_iter().map(|c| c.unwrap_or_else(|| fill.next().expect("52 cards"))).collect())
}

impl RunItTwiceRuleHand {
    /// The Run It Twice hand dealt and played through its script.
    pub fn played(&self) -> Result<HandState, String> {
        let dealt: Vec<bool> = self.stacks.iter().map(|s| s.is_some_and(|s| s > 0)).collect();
        let mut given = BTreeMap::new();
        for (&seat, text) in &self.holes {
            match cards(text).as_deref() {
                Some(&[a, b]) => given.insert(seat, [a, b]),
                _ => return Err(format!("{}: hole cards {text:?}", self.name)),
            };
        }
        let board_one = if self.board.is_empty() {
            Vec::new()
        } else {
            cards(&self.board).ok_or_else(|| format!("{}: board {:?}", self.name, self.board))?
        };
        let board_two = if self.board_two.is_empty() {
            Vec::new()
        } else {
            cards(&self.board_two).ok_or_else(|| format!("{}: board_two {:?}", self.name, self.board_two))?
        };
        let mut used = [false; DECK_SIZE];
        for &c in given.values().flatten().chain(&board_one).chain(&board_two) {
            used[c as usize] = true;
        }
        let mut spare = (0..DECK_SIZE as Card).filter(|&c| !used[c as usize]);
        let mut next = || spare.next().expect("enough cards");
        let hole_list: Vec<[Card; 2]> = deal_order(self.button, &dealt)
            .into_iter()
            .map(|seat| given.get(&seat).copied().unwrap_or_else(|| [next(), next()]))
            .collect();
        let deck = build_deck_run_it_twice(&hole_list, &board_one, &board_two)?;
        let state = start_hand(self.config, &self.stacks, self.button, &deck).map_err(|e| e.0)?;
        play(state, &self.script).map_err(|e| format!("{}: {e}", self.name))
    }
}

/// A 52-card order that deals `holes` (each player dealt in, in dealing order,
/// from the player left of the button) and `board` (up to five cards), the
/// burns and every other position filled with the unused cards in ascending
/// order (rules 1.2 to 1.4).
pub fn build_deck(holes: &[[Card; 2]], board: &[Card]) -> Result<Vec<Card>, String> {
    let n = holes.len();
    if !(2..=9).contains(&n) || board.len() > 5 {
        return Err("2 to 9 players and at most five board cards".into());
    }
    let mut order: Vec<Option<Card>> = vec![None; DECK_SIZE];
    for (i, hole) in holes.iter().enumerate() {
        order[i] = Some(hole[0]);
        order[n + i] = Some(hole[1]);
    }
    for (&position, &c) in [2 * n + 1, 2 * n + 2, 2 * n + 3, 2 * n + 5, 2 * n + 7].iter().zip(board) {
        order[position] = Some(c);
    }
    let mut used = [false; DECK_SIZE];
    for c in order.iter().flatten() {
        if *c as usize >= DECK_SIZE || std::mem::replace(&mut used[*c as usize], true) {
            return Err("cards must be distinct".into());
        }
    }
    let mut fill = (0..DECK_SIZE as Card).filter(|&c| !used[c as usize]);
    Ok(order.into_iter().map(|c| c.unwrap_or_else(|| fill.next().expect("52 cards"))).collect())
}

/// Start a hand whose hole cards and board are given as text.
pub fn deal(
    config: HandConfig,
    stacks: &[Option<i64>],
    button: usize,
    holes: &BTreeMap<usize, String>,
    board: &str,
) -> Result<HandState, String> {
    let dealt: Vec<bool> = stacks.iter().map(|s| s.is_some_and(|s| s > 0)).collect();
    let mut given = BTreeMap::new();
    for (&seat, text) in holes {
        match cards(text).as_deref() {
            Some(&[a, b]) => given.insert(seat, [a, b]),
            _ => return Err(format!("hole cards {text:?}")),
        };
    }
    let board = if board.is_empty() { Vec::new() } else { cards(board).ok_or(format!("board {board:?}"))? };
    let mut used = [false; DECK_SIZE];
    for &c in given.values().flatten().chain(&board) {
        used[c as usize] = true;
    }
    let mut spare = (0..DECK_SIZE as Card).filter(|&c| !used[c as usize]);
    let mut next = || spare.next().expect("enough cards");
    let hole_list: Vec<[Card; 2]> = deal_order(button, &dealt)
        .into_iter()
        .map(|seat| given.get(&seat).copied().unwrap_or_else(|| [next(), next()]))
        .collect();
    start_hand(config, stacks, button, &build_deck(&hole_list, &board)?).map_err(|e| e.0)
}

/// The action a script token's code and amount stand for.
pub fn parse_action(state: &HandState, code: &str) -> Result<Action, String> {
    let amount = || code[1..].parse::<i64>().map_err(|_| format!("amount in {code:?}"));
    Ok(match code.get(..1) {
        Some("f") => Action::FOLD,
        Some("k") => Action::CHECK,
        Some("c") => Action::CALL,
        Some("b") => Action::bet(amount()?),
        Some("r") => Action::raise_to(amount()?),
        Some("a") => {
            let legal = legal_actions(state).map_err(|e| e.0)?;
            match legal.raise_kind {
                Some(kind) => Action { kind, amount: Some(legal.max_to) },
                None => Action::CALL,
            }
        }
        _ => return Err(format!("unknown action code in {code:?}")),
    })
}

/// Apply a script, checking the seat to act before each action.
pub fn play(mut state: HandState, script: &str) -> Result<HandState, String> {
    for token in script.split_whitespace() {
        let (seat, code) = token.split_once(':').ok_or(format!("token {token:?}"))?;
        let seat: usize = seat.strip_prefix('S').and_then(|s| s.parse().ok()).ok_or(format!("token {token:?}"))?;
        if state.to_act != Some(seat) {
            return Err(format!("expected S{seat} to act at {token:?}, but it is {:?}", state.to_act));
        }
        state = apply(&state, parse_action(&state, code)?).map_err(|e| format!("{token}: {}", e.0))?;
    }
    Ok(state)
}

impl RuleHand {
    /// The hand dealt and played through its script.
    pub fn played(&self) -> Result<HandState, String> {
        let state = deal(self.config, &self.stacks, self.button, &self.holes, &self.board)?;
        play(state, &self.script).map_err(|e| format!("{}: {e}", self.name))
    }
}

#[derive(Serialize)]
struct Config {
    small_blind: i64,
    big_blind: i64,
    ante: i64,
}

#[derive(Serialize)]
struct Reference {
    record: String,
    state: String,
    text: String,
}

/// One hand of `rules.json`, its fields in the order Python's exporter wrote.
#[derive(Serialize)]
struct Exported<'a> {
    name: &'a str,
    rule: &'a str,
    config: Config,
    stacks: &'a [Option<i64>],
    button: usize,
    holes: BTreeMap<String, &'a str>,
    board: &'a str,
    script: &'a str,
    #[serde(rename = "final")]
    finals: &'a [Option<i64>],
    pots: &'a Option<Vec<(i64, Vec<usize>)>>,
    uncalled: &'a Option<(usize, i64)>,
    shown: &'a Option<Vec<usize>>,
    mucked: &'a Option<Vec<usize>>,
    tabled: Option<bool>,
    reference: Reference,
}

#[derive(Serialize)]
struct RulesJson<'a> {
    note: &'a str,
    fixtures: Vec<Exported<'a>>,
}

/// The text of `rules.json` for these hands: each hand's expectations and
/// the engine's final hand record, state document and text history, indented
/// with tabs as Python's `json.dumps(..., indent="\t", ensure_ascii=False)`
/// wrote it.
pub fn rules_json(hands: &[RuleHand]) -> Result<String, String> {
    let mut fixtures = Vec::with_capacity(hands.len());
    for hand in hands {
        let state = hand.played()?;
        fixtures.push(Exported {
            name: &hand.name,
            rule: &hand.rule,
            config: Config {
                small_blind: hand.config.small_blind,
                big_blind: hand.config.big_blind,
                ante: hand.config.ante,
            },
            stacks: &hand.stacks,
            button: hand.button,
            holes: hand.holes.iter().map(|(seat, text)| (seat.to_string(), text.as_str())).collect(),
            board: &hand.board,
            script: &hand.script,
            finals: &hand.finals,
            pots: &hand.pots,
            uncalled: &hand.uncalled,
            shown: &hand.shown,
            mucked: &hand.mucked,
            tabled: hand.tabled,
            reference: Reference {
                record: dumps(&hand_record(&state)),
                state: dumps(&state_to_dict(&state)),
                text: format_text(&state, None),
            },
        });
    }
    let mut out = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(b"\t");
    let mut serializer = serde_json::Serializer::with_formatter(&mut out, formatter);
    RulesJson { note: NOTE, fixtures }.serialize(&mut serializer).map_err(|e| e.to_string())?;
    out.push(b'\n');
    String::from_utf8(out).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decks_deal_the_given_cards() {
        let holes = [[51, 50], [0, 1], [10, 11]];
        let deck = build_deck(&holes, &[20, 21, 22, 23, 24]).unwrap();
        assert_eq!(&deck[..6], &[51, 0, 10, 50, 1, 11]);
        assert_eq!([deck[7], deck[8], deck[9], deck[11], deck[13]], [20, 21, 22, 23, 24]);
        let mut sorted = deck.clone();
        sorted.sort();
        assert_eq!(sorted, (0..52).collect::<Vec<Card>>());
        assert!(build_deck(&[[1, 2], [2, 3]], &[]).is_err());
    }

    #[test]
    fn scripts_check_the_seat_to_act() {
        let hand = &read_hands(HANDS).unwrap()[0];
        let state = deal(hand.config, &hand.stacks, hand.button, &hand.holes, &hand.board).unwrap();
        assert!(play(state.clone(), "S0:f").unwrap_err().contains("expected S0"));
        assert!(play(state, "S5:x").unwrap_err().contains("unknown action"));
    }

    #[test]
    fn written_hands_are_checked() {
        assert!(read_hands("[[hand]]\nname = \"x\"").is_err());
        let one = "[[hand]]\nname = \"x\"\nrule = \"1\"\nstacks = \"100 100\"\nbutton = 0\nscript = \"\"\nfinal = \"100 100\"\n";
        assert_eq!(read_hands(one).unwrap()[0].stacks, vec![Some(100), Some(100)]);
        assert!(read_hands(&format!("{one}{one}")).unwrap_err().contains("named twice"));
        assert!(read_hands(&format!("{one}colour = 1\n")).is_err());
        assert!(read_hands(&one.replace("\"100 100\"\nbutton", "\"100 x\"\nbutton")).is_err());
    }
}
