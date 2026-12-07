//! Versioned JSON for hand states and histories, replay and plain-text
//! histories: a port of `rivermind/engine/history.py`.
//!
//! Documents written here are byte-identical to the Python engine's: `dumps`
//! writes what Python's `json.dumps(..., separators=(",", ":"),
//! sort_keys=True)` writes, since `serde_json`'s map keeps its keys sorted and
//! every string the engine writes is ASCII.

use serde_json::{Map, Value, json};

use crate::cards::{Card, card, card_str, pretty};
use crate::evaluator::describe;
use crate::state::{
    Action, ActionKind, ActionRecord, HandConfig, HandResult, HandState, IllegalAction, PostKind, RunOutcome, Street,
    apply, start_hand,
};

pub const FORMAT: i64 = 1;
pub const STATE_KIND: &str = "hand_state";
pub const HISTORY_KIND: &str = "hand_history";

/// A document has an unknown format, the wrong kind or bad contents, or its
/// replay disagrees with what it records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormatError(pub String);

impl std::fmt::Display for FormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FormatError {}

impl From<IllegalAction> for FormatError {
    fn from(error: IllegalAction) -> FormatError {
        FormatError(error.0)
    }
}

/// The inputs of a hand: enough to replay it exactly.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandHistory {
    pub config: HandConfig,
    pub starting_stacks: Vec<Option<i64>>,
    pub button: usize,
    pub deck: Vec<Card>,
    pub actions: Vec<Action>,
}

/// The history of the hand so far.
pub fn history_of(state: &HandState) -> HandHistory {
    HandHistory {
        config: state.config,
        starting_stacks: state.starting_stacks.clone(),
        button: state.button,
        deck: state.deck.clone(),
        actions: state.actions.iter().map(as_action).collect(),
    }
}

fn as_action(record: &ActionRecord) -> Action {
    match record.kind {
        ActionKind::Bet | ActionKind::Raise => Action { kind: record.kind, amount: Some(record.to) },
        kind => Action { kind, amount: None },
    }
}

/// Replay a history from its first state.
pub fn replay(history: &HandHistory) -> Result<HandState, IllegalAction> {
    let mut state = start_hand(history.config, &history.starting_stacks, history.button, &history.deck)?;
    for &action in &history.actions {
        state = apply(&state, action)?;
    }
    Ok(state)
}

// JSON documents

fn cards_doc(cards: &[Card]) -> Value {
    Value::Array(cards.iter().map(|&c| Value::String(card_str(c))).collect())
}

fn config_doc(config: &HandConfig) -> Value {
    let mut doc = Map::new();
    doc.insert("small_blind".into(), config.small_blind.into());
    doc.insert("big_blind".into(), config.big_blind.into());
    doc.insert("ante".into(), config.ante.into());
    if config.run_it_twice {
        doc.insert("run_it_twice".into(), Value::Bool(true));
    }
    Value::Object(doc)
}

fn action_doc(action: &Action) -> Value {
    let mut doc = Map::new();
    doc.insert("action".into(), action.kind.name().into());
    if let Some(amount) = action.amount {
        doc.insert("amount".into(), amount.into());
    }
    Value::Object(doc)
}

fn optional<T: Into<Value> + Copy>(values: &[Option<T>]) -> Value {
    Value::Array(values.iter().map(|v| v.map_or(Value::Null, Into::into)).collect())
}

/// A history document.
pub fn history_to_dict(history: &HandHistory) -> Value {
    json!({
        "format": FORMAT,
        "kind": HISTORY_KIND,
        "game": "no_limit_holdem",
        "config": config_doc(&history.config),
        "starting_stacks": optional(&history.starting_stacks),
        "button": history.button,
        "deck": cards_doc(&history.deck),
        "actions": history.actions.iter().map(action_doc).collect::<Vec<_>>(),
    })
}

fn bad(what: &str) -> FormatError {
    FormatError(format!("bad hand history: {what}"))
}

fn check(data: &Value, kind: &str) -> Result<(), FormatError> {
    let object = data.as_object().ok_or_else(|| FormatError("a document must be a JSON object".into()))?;
    if object.get("format").and_then(Value::as_i64) != Some(FORMAT) {
        return Err(FormatError(format!("unsupported format; this engine reads format {FORMAT}")));
    }
    if object.get("kind").and_then(Value::as_str) != Some(kind) {
        return Err(FormatError(format!("expected a {kind} document")));
    }
    Ok(())
}

fn int(value: &Value, what: &str) -> Result<i64, FormatError> {
    value.as_i64().ok_or_else(|| bad(what))
}

fn parse_cards(value: &Value) -> Result<Vec<Card>, FormatError> {
    value
        .as_array()
        .ok_or_else(|| bad("cards"))?
        .iter()
        .map(|v| v.as_str().and_then(card).ok_or_else(|| bad("card")))
        .collect()
}

fn parse_stacks(value: &Value) -> Result<Vec<Option<i64>>, FormatError> {
    value
        .as_array()
        .ok_or_else(|| bad("starting_stacks"))?
        .iter()
        .map(|v| if v.is_null() { Ok(None) } else { int(v, "stack").map(Some) })
        .collect()
}

/// Read a history document.
pub fn history_from_dict(data: &Value) -> Result<HandHistory, FormatError> {
    check(data, HISTORY_KIND)?;
    let config = &data["config"];
    let ante = if config.get("ante").is_some() { int(&config["ante"], "ante")? } else { 0 };
    let run_it_twice = match config.get("run_it_twice") {
        None => false,
        Some(v) => v.as_bool().ok_or_else(|| bad("run_it_twice"))?,
    };
    let config =
        HandConfig::new(int(&config["small_blind"], "small_blind")?, int(&config["big_blind"], "big_blind")?, ante)?
            .with_run_it_twice(run_it_twice);
    let actions = data["actions"]
        .as_array()
        .ok_or_else(|| bad("actions"))?
        .iter()
        .map(|a| {
            let kind = a["action"].as_str().and_then(ActionKind::from_name).ok_or_else(|| bad("action"))?;
            let amount = match a.get("amount") {
                None | Some(Value::Null) => None,
                Some(v) => Some(int(v, "amount")?),
            };
            Ok(Action { kind, amount })
        })
        .collect::<Result<Vec<_>, FormatError>>()?;
    Ok(HandHistory {
        config,
        starting_stacks: parse_stacks(&data["starting_stacks"])?,
        button: usize::try_from(int(&data["button"], "button")?).map_err(|_| bad("button"))?,
        deck: parse_cards(&data["deck"])?,
        actions,
    })
}

/// A history document for a hand, with a summary used to check the replay.
pub fn hand_record(state: &HandState) -> Value {
    let mut doc = history_to_dict(&history_of(state));
    if state.result.is_some() {
        doc["final_stacks"] = optional(&state.final_stacks());
        doc["board"] = cards_doc(&state.board);
        if let Some(board_two) = &state.second_board {
            doc["second_board"] = cards_doc(board_two);
        }
    }
    doc
}

/// Replay a history document and check it against its recorded summary.
pub fn replay_record(data: &Value) -> Result<HandState, FormatError> {
    let state = replay(&history_from_dict(data)?)?;
    if let Some(finals) = data.get("final_stacks")
        && *finals != optional(&state.final_stacks())
    {
        return Err(FormatError("replay does not reproduce the recorded final stacks".into()));
    }
    if let Some(board) = data.get("board")
        && *board != cards_doc(&state.board)
    {
        return Err(FormatError("replay does not reproduce the recorded board".into()));
    }
    match (data.get("second_board"), &state.second_board) {
        (Some(recorded), Some(replayed)) if *recorded == cards_doc(replayed) => {}
        (None, None) => {}
        _ => return Err(FormatError("replay does not reproduce the recorded second board".into())),
    }
    Ok(state)
}

/// A complete, versioned snapshot of a state.
pub fn state_to_dict(state: &HandState) -> Value {
    let mut doc = json!({
        "format": FORMAT,
        "kind": STATE_KIND,
        "game": "no_limit_holdem",
        "config": config_doc(&state.config),
        "button": state.button,
        "small_blind_seat": state.small_blind_seat,
        "big_blind_seat": state.big_blind_seat,
        "starting_stacks": optional(&state.starting_stacks),
        "deck": cards_doc(&state.deck),
        "dealt_in": state.dealt_in,
        "hole_cards": state.hole_cards.iter().map(|h| h.map_or(Value::Null, |h| cards_doc(&h))).collect::<Vec<_>>(),
        "stacks": state.stacks,
        "street_bets": state.street_bets,
        "contributions": state.contributions,
        "folded": state.folded,
        "acted_at": optional(&state.acted_at),
        "street": state.street.name(),
        "board": cards_doc(&state.board),
        "current_bet": state.current_bet,
        "min_raise": state.min_raise,
        "to_act": state.to_act,
        "posts": state.posts.iter().map(|p| json!({
            "seat": p.seat, "kind": p.kind.name(), "amount": p.amount, "all_in": p.all_in,
        })).collect::<Vec<_>>(),
        "actions": state.actions.iter().map(|r| json!({
            "seat": r.seat,
            "street": r.street.name(),
            "action": r.kind.name(),
            "to": r.to,
            "added": r.added,
            "all_in": r.all_in,
        })).collect::<Vec<_>>(),
        "result": state.result.as_ref().map_or(Value::Null, result_doc),
    });
    if let Some(board_two) = &state.second_board {
        doc["second_board"] = cards_doc(board_two);
    }
    doc
}

fn run_doc(run: &RunOutcome) -> Value {
    json!({
        "board": cards_doc(&run.board),
        "hand_ranks": optional(&run.hand_ranks),
        "pots": run.pots.iter().map(|p| json!({
            "amount": p.amount, "eligible": p.eligible, "winners": p.winners, "shares": p.shares,
        })).collect::<Vec<_>>(),
        "winnings": run.winnings,
    })
}

fn result_doc(result: &HandResult) -> Value {
    let mut doc = json!({
        "uncalled": result.uncalled.map_or(Value::Null, |(seat, amount)| json!([seat, amount])),
        "pots": result.pots.iter().map(|p| json!({
            "amount": p.amount, "eligible": p.eligible, "winners": p.winners, "shares": p.shares,
        })).collect::<Vec<_>>(),
        "showdown": result.showdown,
        "tabled": result.tabled,
        "shown": result.shown,
        "mucked": result.mucked,
        "hand_ranks": optional(&result.hand_ranks),
        "winnings": result.winnings,
    });
    if !result.runs.is_empty() {
        doc["runs"] = Value::Array(result.runs.iter().map(run_doc).collect());
    }
    doc
}

/// Compact, stable JSON text for a document.
pub fn dumps(document: &Value) -> String {
    serde_json::to_string(document).expect("a JSON value always serializes")
}

// Plain-text histories

/// Python's `f"{amount:,}"`.
pub fn chips(amount: i64) -> String {
    let digits = amount.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if amount < 0 {
        out.push('-');
    }
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

fn hand(cards: &[Card]) -> String {
    cards.iter().map(|&c| pretty(c)).collect::<Vec<_>>().join(" ")
}

fn post_words(kind: PostKind) -> &'static str {
    match kind {
        PostKind::Ante => "the ante",
        PostKind::SmallBlind => "the small blind",
        PostKind::BigBlind => "the big blind",
    }
}

fn action_text(record: &ActionRecord) -> String {
    let seat = record.seat;
    let text = match record.kind {
        ActionKind::Fold => format!("S{seat} folds"),
        ActionKind::Check => format!("S{seat} checks"),
        ActionKind::Call => format!("S{seat} calls {}", chips(record.added)),
        ActionKind::Bet => format!("S{seat} bets {}", chips(record.to)),
        ActionKind::Raise => format!("S{seat} raises to {}", chips(record.to)),
    };
    if record.all_in { text + " and is all-in" } else { text }
}

fn street_header(street: Street, board: &[Card]) -> String {
    match street {
        Street::Flop => format!("*** Flop *** {}", hand(&board[..3])),
        Street::Turn => format!("*** Turn *** {} · {}", hand(&board[..3]), pretty(board[3])),
        _ => format!("*** River *** {} · {}", hand(&board[..4]), pretty(board[4])),
    }
}

/// A readable hand history.
///
/// With `viewer` `None` every hole card is shown, as the server sees the hand.
/// With a seat number, only that seat's cards and the hands shown at showdown
/// appear; mucked and folded hands stay hidden (rule 12.4).
pub fn format_text(state: &HandState, viewer: Option<usize>) -> String {
    let config = &state.config;
    let result = state.result.as_ref();
    let ante = if config.ante != 0 { format!(" · Ante {}", chips(config.ante)) } else { String::new() };
    let mut lines = vec![
        format!(
            "RiverMind Poker · No-limit hold'em · {} seats · Blinds {}/{}{ante}",
            state.num_seats(),
            chips(config.small_blind),
            chips(config.big_blind)
        ),
        format!(
            "Button S{} · Small blind S{} · Big blind S{}",
            state.button, state.small_blind_seat, state.big_blind_seat
        ),
    ];
    for (seat, stack) in state.starting_stacks.iter().enumerate() {
        if state.dealt_in[seat] {
            lines.push(format!("S{seat}: {} chips", chips(stack.unwrap_or(0))));
        }
    }
    for post in &state.posts {
        let all_in = if post.all_in { " and is all-in" } else { "" };
        lines.push(format!("S{} posts {} {}{all_in}", post.seat, post_words(post.kind), chips(post.amount)));
    }
    let visible = |seat: usize| viewer.is_none_or(|v| v == seat);

    lines.push("*** Hole cards ***".into());
    for seat in state.seat_order() {
        if let Some(hole) = state.hole_cards[seat]
            && visible(seat)
        {
            lines.push(format!("S{seat}: {}", hand(&hole)));
        }
    }

    let mut street = Street::Preflop;
    lines.push("*** Pre-flop ***".into());
    let tabled = result.is_some_and(|r| r.tabled);
    for record in &state.actions {
        while record.street > street {
            street = street.next();
            lines.push(street_header(street, &state.board));
        }
        lines.push(action_text(record));
    }
    if let Some(result) = result {
        if tabled {
            lines.push("*** All in: hands shown ***".into());
            for &seat in &result.shown {
                lines.push(format!("S{seat} shows {}", hand(&state.hole_cards[seat].unwrap())));
            }
        }
        if result.runs.len() == 2 {
            for (idx, run) in result.runs.iter().enumerate() {
                lines.push(format!("*** Run {} ***", idx + 1));
                let mut run_street = street;
                while run_street < Street::River && run.board.len() >= 3 + run_street as usize {
                    run_street = run_street.next();
                    lines.push(street_header(run_street, &run.board));
                }
                lines.push(format!("*** Showdown (Run {}) ***", idx + 1));
                for &seat in &result.shown {
                    let hole = state.hole_cards[seat].unwrap();
                    let rank = run.hand_ranks[seat].unwrap();
                    lines.push(format!("S{seat} shows {} ({})", hand(&hole), describe(rank)));
                }
            }
        } else {
            while street < Street::River && state.board.len() >= 3 + street as usize {
                street = street.next();
                lines.push(street_header(street, &state.board));
            }
            if result.showdown {
                lines.push("*** Showdown ***".into());
                let seats: Vec<usize> =
                    if result.tabled { result.shown.clone() } else { [&result.shown[..], &result.mucked[..]].concat() };
                for seat in seats {
                    let hole = state.hole_cards[seat].unwrap();
                    let rank = result.hand_ranks[seat].unwrap();
                    if result.shown.contains(&seat) {
                        lines.push(format!("S{seat} shows {} ({})", hand(&hole), describe(rank)));
                    } else if visible(seat) {
                        lines.push(format!("S{seat} mucks {}", hand(&hole)));
                    } else {
                        lines.push(format!("S{seat} mucks"));
                    }
                }
            }
        }
        lines.push("*** Result ***".into());
        if let Some((seat, amount)) = result.uncalled {
            lines.push(format!("Uncalled bet of {} returned to S{seat}", chips(amount)));
        }
        for (i, pot) in result.pots.iter().enumerate() {
            let name = if result.pots.len() == 1 {
                "Pot".to_string()
            } else if i == 0 {
                "Main pot".to_string()
            } else {
                format!("Side pot {i}")
            };
            let wins: Vec<String> =
                pot.winners.iter().zip(&pot.shares).map(|(s, &share)| format!("S{s} wins {}", chips(share))).collect();
            lines.push(format!("{name} {}: {}", chips(pot.amount), wins.join(", ")));
        }
        let finals: Vec<String> = state
            .final_stacks()
            .iter()
            .enumerate()
            .filter_map(|(seat, stack)| stack.map(|s| format!("S{seat} {}", chips(s))))
            .collect();
        lines.push(format!("Final stacks: {}", finals.join(" · ")));
    } else {
        lines.push(format!("(in progress: S{} to act, pot {})", state.to_act.unwrap(), chips(state.pot())));
    }
    lines.join("\n") + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thousands() {
        assert_eq!(chips(0), "0");
        assert_eq!(chips(999), "999");
        assert_eq!(chips(1000), "1,000");
        assert_eq!(chips(1234567), "1,234,567");
    }

    #[test]
    fn keys_are_sorted_and_compact() {
        assert_eq!(dumps(&json!({"b": 1, "a": [null, true]})), r#"{"a":[null,true],"b":1}"#);
    }
}
