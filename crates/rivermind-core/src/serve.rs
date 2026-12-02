//! The searching heads-up bot as the web server plays it (P5.8): one Rust
//! implementation, the one `blueprint evaluate`, `blueprint lbr` and
//! `search-match` measure, reached from Node through the addon
//! (`crates/rivermind-node`).
//!
//! The server sends a decision as JSON: the seat's view, in the shape of the
//! TypeScript engine's `SeatView` (`web/src/lib/server/engine/view.ts`), and
//! the state of the table's bot generator (`PythonRandom::state`). The bot
//! decides from the view, drawing from that generator, and answers with its
//! action, the generator's new state, the probabilities it drew from and its
//! counts. So it draws exactly as a TypeScript bot handed the same generator
//! would, and `pnpm bots:parity` holds it to `bots-reference search` hand for
//! hand (`search.ts`).
//!
//! The view is checked before the bot reads it: a malformed request is an
//! error, never a panic in the server.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::bundle::ServingBundle;
use crate::cards::{Card, DECK_SIZE};
use crate::flop::flop_sizes_named;
use crate::pyrandom::PythonRandom;
use crate::search::{Carry, Safety, SearchPolicy, SearchSettings, describe_settings};
use crate::simple::Bot;
use crate::state::{ActionKind, ActionRecord, HandConfig, LegalActions, Post, PostKind, Street};
use crate::turn::turn_sizes_named;
use crate::view::SeatView;

/// The most seats a table has.
const MAX_SEATS: usize = 9;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConfigDocument {
    small_blind: i64,
    big_blind: i64,
    ante: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LegalDocument {
    seat: usize,
    can_fold: bool,
    can_check: bool,
    call: i64,
    raise_kind: Option<String>,
    min_to: i64,
    max_to: i64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PostDocument {
    seat: usize,
    kind: String,
    amount: i64,
    all_in: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ActionDocument {
    seat: usize,
    street: u8,
    kind: String,
    to: i64,
    added: i64,
    all_in: bool,
}

/// A `SeatView` as the TypeScript engine writes it with `JSON.stringify`.
/// Its other fields (`revealed`) are not read.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ViewDocument {
    seat: usize,
    config: ConfigDocument,
    hole_cards: Option<[u8; 2]>,
    board: Vec<u8>,
    street: u8,
    button: usize,
    small_blind_seat: usize,
    big_blind_seat: usize,
    seat_order: Vec<usize>,
    stacks: Vec<Option<i64>>,
    street_bets: Vec<i64>,
    contributions: Vec<i64>,
    folded: Vec<bool>,
    pot: i64,
    current_bet: i64,
    to_act: Option<usize>,
    legal: Option<LegalDocument>,
    posts: Vec<PostDocument>,
    actions: Vec<ActionDocument>,
    is_over: bool,
}

fn street_of(n: u8) -> Result<Street, String> {
    Street::ALL.get(n as usize).copied().ok_or_else(|| format!("no street {n}"))
}

fn action_kind(name: &str) -> Result<ActionKind, String> {
    [ActionKind::Fold, ActionKind::Check, ActionKind::Call, ActionKind::Bet, ActionKind::Raise]
        .into_iter()
        .find(|k| k.name() == name)
        .ok_or_else(|| format!("no action {name:?}"))
}

fn post_kind(name: &str) -> Result<PostKind, String> {
    [PostKind::Ante, PostKind::SmallBlind, PostKind::BigBlind]
        .into_iter()
        .find(|k| k.name() == name)
        .ok_or_else(|| format!("no post {name:?}"))
}

/// Read and check a view: every seat number at the table, every card a card
/// and none twice, the board as long as its street's, and the seat to act the
/// view's own, with its legal actions.
fn view_from(document: ViewDocument) -> Result<SeatView, String> {
    let n = document.stacks.len();
    if !(2..=MAX_SEATS).contains(&n) {
        return Err(format!("a table of {n} seats"));
    }
    for (name, len) in [
        ("streetBets", document.street_bets.len()),
        ("contributions", document.contributions.len()),
        ("folded", document.folded.len()),
    ] {
        if len != n {
            return Err(format!("{name} has {len} seats, stacks {n}"));
        }
    }
    let seat_ok = |s: usize| if s < n { Ok(s) } else { Err(format!("no seat {s} at a table of {n}")) };
    let seat = seat_ok(document.seat)?;
    for s in [document.button, document.small_blind_seat, document.big_blind_seat] {
        seat_ok(s)?;
    }
    let mut seen = std::collections::BTreeSet::new();
    for &s in &document.seat_order {
        seat_ok(s)?;
        if !seen.insert(s) || document.stacks[s].is_none() {
            return Err(format!("seat {s} is not dealt in once"));
        }
    }
    if document.seat_order.len() < 2 || !seen.contains(&seat) {
        return Err("the seat is not dealt in".into());
    }
    let street = street_of(document.street)?;
    let board_size = [0, 3, 4, 5][street as usize];
    if document.board.len() != board_size {
        return Err(format!("a {} board of {} cards", street.name(), document.board.len()));
    }
    let mut cards: Vec<Card> = document.board.clone();
    let hole_cards = document.hole_cards.ok_or("the seat holds no cards")?;
    cards.extend(hole_cards);
    let mut distinct = std::collections::BTreeSet::new();
    for &c in &cards {
        if c as usize >= DECK_SIZE || !distinct.insert(c) {
            return Err(format!("card {c} is not a card, or is dealt twice"));
        }
    }
    if document.is_over || document.to_act != Some(seat) {
        return Err("the seat is not the one to act".into());
    }
    let legal = document.legal.ok_or("the seat to act has no legal actions")?;
    if legal.seat != seat {
        return Err("the legal actions are another seat's".into());
    }
    let raise_kind = match legal.raise_kind.as_deref() {
        None => None,
        Some("bet") => Some(ActionKind::Bet),
        Some("raise") => Some(ActionKind::Raise),
        Some(other) => return Err(format!("no raise kind {other:?}")),
    };
    let config = HandConfig::new(document.config.small_blind, document.config.big_blind, document.config.ante)
        .map_err(|e| e.to_string())?;
    let posts = document
        .posts
        .iter()
        .map(|p| Ok(Post { seat: seat_ok(p.seat)?, kind: post_kind(&p.kind)?, amount: p.amount, all_in: p.all_in }))
        .collect::<Result<Vec<_>, String>>()?;
    let actions = document
        .actions
        .iter()
        .map(|a| {
            let record_street = street_of(a.street)?;
            if record_street > street {
                return Err(format!("an action on the {} before it", record_street.name()));
            }
            Ok(ActionRecord {
                seat: seat_ok(a.seat)?,
                street: record_street,
                kind: action_kind(&a.kind)?,
                to: a.to,
                added: a.added,
                all_in: a.all_in,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(SeatView {
        seat,
        config,
        hole_cards: Some(hole_cards),
        board: document.board,
        street,
        button: document.button,
        small_blind_seat: document.small_blind_seat,
        big_blind_seat: document.big_blind_seat,
        seat_order: document.seat_order,
        stacks: document.stacks,
        street_bets: document.street_bets,
        contributions: document.contributions,
        folded: document.folded,
        pot: document.pot,
        current_bet: document.current_bet,
        to_act: document.to_act,
        legal: Some(LegalActions {
            seat,
            can_fold: legal.can_fold,
            can_check: legal.can_check,
            call: legal.call,
            raise_kind,
            min_to: legal.min_to,
            max_to: legal.max_to,
        }),
        posts,
        actions,
        is_over: false,
    })
}

/// A view in the TypeScript engine's shape: what `JSON.stringify` writes of a
/// `SeatView` (without `revealed`), for the tests and the reference.
pub fn view_document(view: &SeatView) -> Value {
    json!({
        "seat": view.seat,
        "config": {"smallBlind": view.config.small_blind, "bigBlind": view.config.big_blind, "ante": view.config.ante},
        "holeCards": view.hole_cards,
        "board": view.board,
        "street": view.street as u8,
        "button": view.button,
        "smallBlindSeat": view.small_blind_seat,
        "bigBlindSeat": view.big_blind_seat,
        "seatOrder": view.seat_order,
        "stacks": view.stacks,
        "streetBets": view.street_bets,
        "contributions": view.contributions,
        "folded": view.folded,
        "pot": view.pot,
        "currentBet": view.current_bet,
        "toAct": view.to_act,
        "legal": view.legal.map(|l| json!({
            "seat": l.seat, "canFold": l.can_fold, "canCheck": l.can_check, "call": l.call,
            "raiseKind": l.raise_kind.map(|k| k.name()), "minTo": l.min_to, "maxTo": l.max_to,
        })),
        "posts": view.posts.iter().map(|p| json!({
            "seat": p.seat, "kind": p.kind.name(), "amount": p.amount, "allIn": p.all_in,
        })).collect::<Vec<_>>(),
        "actions": view.actions.iter().map(|a| json!({
            "seat": a.seat, "street": a.street as u8, "kind": a.kind.name(), "to": a.to,
            "added": a.added, "allIn": a.all_in,
        })).collect::<Vec<_>>(),
        "isOver": view.is_over,
    })
}

/// The settings a served bot searches with, from JSON (every field optional,
/// in the TypeScript caller's camelCase): `iterations`, `timeLimitMs`, `turn`,
/// `turnIterations`, `riversPerIteration`, `carry`, `turnThreads`,
/// `turnSizes`. What is left out is `SearchSettings::default()`'s.
pub fn settings_from(text: &str) -> Result<SearchSettings, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Document {
        iterations: Option<usize>,
        time_limit_ms: Option<u64>,
        safety: Option<String>,
        turn: Option<bool>,
        turn_iterations: Option<usize>,
        rivers_per_iteration: Option<usize>,
        carry: Option<String>,
        turn_threads: Option<usize>,
        turn_sizes: Option<String>,
        flop: Option<bool>,
        flop_iterations: Option<usize>,
        runouts_per_iteration: Option<usize>,
        flop_runout_pool: Option<usize>,
        flop_sizes: Option<String>,
    }
    let d: Document = serde_json::from_str(text).map_err(|e| format!("search settings: {e}"))?;
    let mut s = SearchSettings::default();
    let positive = |name: &str, n: usize| if n > 0 { Ok(n) } else { Err(format!("{name} must be positive")) };
    if let Some(n) = d.iterations {
        s.iterations = positive("iterations", n)?;
    }
    s.time_limit = d.time_limit_ms.map(Duration::from_millis);
    if let Some(name) = d.safety {
        s.safety = Safety::named(&name).ok_or_else(|| format!("no safety {name:?}"))?;
    }
    s.turn = d.turn.unwrap_or(s.turn);
    if let Some(n) = d.turn_iterations {
        s.turn_iterations = positive("turnIterations", n)?;
    }
    if let Some(n) = d.rivers_per_iteration {
        s.rivers_per_iteration = positive("riversPerIteration", n)?;
    }
    if let Some(c) = d.carry {
        s.carry = Carry::named(&c).ok_or_else(|| format!("no carry {c:?}"))?;
    }
    if let Some(n) = d.turn_threads {
        s.turn_threads = positive("turnThreads", n)?;
    }
    if let Some(name) = d.turn_sizes {
        s.turn_sizes = turn_sizes_named(&name).ok_or_else(|| format!("no turn sizes {name:?}"))?.name;
    }
    s.flop = d.flop.unwrap_or(s.flop);
    if let Some(n) = d.flop_iterations {
        s.flop_iterations = positive("flopIterations", n)?;
    }
    if let Some(n) = d.runouts_per_iteration {
        s.runouts_per_iteration = positive("runoutsPerIteration", n)?;
    }
    if let Some(n) = d.flop_runout_pool {
        s.flop_runout_pool = positive("flopRunoutPool", n)?;
    }
    if let Some(name) = d.flop_sizes {
        s.flop_sizes = flop_sizes_named(&name).ok_or_else(|| format!("no flop sizes {name:?}"))?.name;
    }
    Ok(s)
}

/// Bundles opened for serving, once each for the life of the process and
/// shared by every table's bot: a bundle's files are mapped, not read.
static BUNDLES: Mutex<Vec<(PathBuf, &'static ServingBundle)>> = Mutex::new(Vec::new());

/// The heads-up bundle at `path`, opened and its every file checked against
/// its manifest the first time it is asked for.
pub fn shared_bundle(path: &Path) -> Result<&'static ServingBundle, String> {
    let path = std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut bundles = BUNDLES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, bundle)) = bundles.iter().find(|(p, _)| *p == path) {
        return Ok(bundle);
    }
    let bundle = ServingBundle::open(&path, true).map_err(|e| e.to_string())?;
    if bundle.manifest["abstraction"] != "hu-m1" {
        return Err(format!("{} is not a heads-up bundle", path.display()));
    }
    let bundle: &'static ServingBundle = Box::leak(Box::new(bundle));
    bundles.push((path, bundle));
    Ok(bundle)
}

/// One table's searching bot, with the hand's memory its blueprint keeps.
pub struct ServedSearch {
    policy: SearchPolicy<'static>,
}

impl ServedSearch {
    pub fn open(bundle: &Path, settings: &str) -> Result<ServedSearch, String> {
        let settings = settings_from(settings)?;
        let policy = SearchPolicy::new(shared_bundle(bundle)?, settings).map_err(|e| e.to_string())?;
        Ok(ServedSearch { policy })
    }

    /// The settings, as a report records them, with the time limit.
    pub fn describe(&self) -> Value {
        let mut out = describe_settings(&self.policy.settings);
        out["time_limit_ms"] = json!(self.policy.settings.time_limit.map(|t| t.as_millis() as u64));
        out
    }

    pub fn new_hand(&mut self) {
        self.policy.new_hand();
    }

    /// Decide `{"view": …, "rng": [625 words]}` and answer
    /// `{"action": {"kind", "amount"}, "rng", "probabilities", "stats", "seconds", "searched"}`.
    pub fn act_json(&mut self, request: &str) -> Result<String, String> {
        #[derive(Deserialize)]
        struct Request {
            view: ViewDocument,
            rng: Vec<u32>,
        }
        let request: Request = serde_json::from_str(request).map_err(|e| format!("a decision: {e}"))?;
        let view = view_from(request.view)?;
        let mut rng = PythonRandom::from_state(&request.rng)?;
        let searches = self.policy.searches(&view);
        let started = Instant::now();
        let action = self.policy.act(&view, &mut rng).map_err(|e| e.to_string())?;
        let seconds = started.elapsed().as_secs_f64();
        let legal = view.legal.expect("a checked view has legal actions");
        if !legal.allows(&action) {
            return Err(format!("the bot chose {action:?}, which the seat may not play"));
        }
        let stats: BTreeMap<String, u64> = Bot::stats(&self.policy).unwrap_or_default();
        let answer = json!({
            "action": {"kind": action.kind.name(), "amount": action.amount},
            "rng": rng.state(),
            "probabilities": Bot::last_probabilities(&self.policy),
            "stats": stats,
            "seconds": seconds,
            "searched": searches,
        });
        Ok(answer.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reference::synthetic_bundle;
    use crate::state::{apply, start_hand};
    use crate::view::seat_view;

    /// A synthetic heads-up bundle, written once for the tests that share it.
    fn synthetic() -> PathBuf {
        static PATH: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
        PATH.get_or_init(|| {
            let path = std::env::temp_dir().join(format!("rivermind-serve-{}", std::process::id())).join("bundle");
            synthetic_bundle(&path, 0, "hu-m1", &[50, 100]).unwrap();
            path
        })
        .clone()
    }

    #[test]
    fn settings_read_with_the_defaults_beside_them() {
        assert_eq!(settings_from("{}").unwrap(), SearchSettings::default());
        let s = settings_from(
            r#"{"iterations": 50, "timeLimitMs": 2000, "safety": "resolve", "turn": true, "carry": "own"}"#,
        )
        .unwrap();
        assert_eq!(s.iterations, 50);
        assert_eq!(s.time_limit, Some(Duration::from_secs(2)));
        assert_eq!(s.safety, Safety::Resolve);
        assert!(s.turn && s.carry == Carry::Own);
        assert_eq!(settings_from(r#"{"safety": "maxmargin"}"#).unwrap().safety, Safety::Maxmargin);
        assert!(settings_from(r#"{"safety": "magic"}"#).is_err());
        assert!(settings_from(r#"{"iterations": 0}"#).is_err());
        assert!(settings_from(r#"{"turnSizes": "huge"}"#).is_err());
        assert!(settings_from(r#"{"iteration": 5}"#).is_err());
    }

    /// Hands played with the bot reached through JSON, against itself, make
    /// the decisions and draws of the same bot played directly.
    #[test]
    fn a_served_bot_plays_as_the_bot_itself() {
        let path = synthetic();
        let settings = r#"{"iterations": 30, "turn": true, "turnIterations": 8}"#;
        let mut served = ServedSearch::open(&path, settings).unwrap();
        let mut direct = SearchPolicy::new(shared_bundle(&path).unwrap(), settings_from(settings).unwrap()).unwrap();
        let config = HandConfig::new(50, 100, 0).unwrap();
        let mut deals = PythonRandom::new(5);
        let mut searched = 0;
        for hand in 0..40 {
            let deck = crate::fuzz::shuffled_deck(&mut deals);
            let stacks = [Some(deals.randint(2_000, 20_000)), Some(deals.randint(2_000, 20_000))];
            let mut state = start_hand(config, &stacks, hand % 2, &deck).unwrap();
            let mut rng = PythonRandom::new(hand as u64);
            let mut state_words = rng.state();
            served.new_hand();
            direct.new_hand();
            while !state.is_over() {
                let seat = state.to_act.unwrap();
                let view = seat_view(&state, seat);
                let request = json!({"view": view_document(&view), "rng": state_words}).to_string();
                let answer: Value = serde_json::from_str(&served.act_json(&request).unwrap()).unwrap();
                let action = direct.act(&view, &mut rng).unwrap();
                assert_eq!(answer["action"]["kind"], action.kind.name());
                assert_eq!(answer["action"]["amount"], json!(action.amount));
                state_words = serde_json::from_value(answer["rng"].clone()).unwrap();
                assert_eq!(state_words, rng.state());
                assert_eq!(answer["probabilities"], json!(Bot::last_probabilities(&direct)));
                searched += answer["searched"].as_bool().unwrap() as usize;
                state = apply(&state, action).unwrap();
            }
        }
        assert!(searched > 0, "no decision was searched");
        let stats = Bot::stats(&direct).unwrap();
        assert!(stats.get("searched").copied().unwrap_or(0) + stats.get("turn_searched").copied().unwrap_or(0) > 0);
        assert_eq!(stats, Bot::stats(&served.policy).unwrap());
    }

    #[test]
    fn malformed_decisions_are_errors() {
        let path = synthetic();
        let mut served = ServedSearch::open(&path, "{}").unwrap();
        let config = HandConfig::new(50, 100, 0).unwrap();
        let deck: Vec<Card> = (0..52).collect();
        let state = start_hand(config, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        let seat = state.to_act.unwrap();
        let good = view_document(&seat_view(&state, seat));
        let words = PythonRandom::new(1).state();
        let ask = |served: &mut ServedSearch, view: &Value, rng: &[u32]| {
            served.act_json(&json!({"view": view, "rng": rng}).to_string())
        };
        assert!(ask(&mut served, &good, &words).is_ok());
        let other = view_document(&seat_view(&state, 1 - seat));
        assert!(ask(&mut served, &other, &words).is_err(), "not the seat to act");
        let mut v = good.clone();
        v["holeCards"] = json!([3, 3]);
        assert!(ask(&mut served, &v, &words).is_err(), "a card twice");
        let mut v = good.clone();
        v["board"] = json!([60, 1, 2]);
        assert!(ask(&mut served, &v, &words).is_err(), "a pre-flop board");
        let mut v = good.clone();
        v["seatOrder"] = json!([0, 7]);
        assert!(ask(&mut served, &v, &words).is_err(), "no seat 7");
        let mut v = good.clone();
        v["folded"] = json!([false]);
        assert!(ask(&mut served, &v, &words).is_err(), "seats disagree");
        assert!(ask(&mut served, &good, &words[..10]).is_err(), "a short generator");
        assert!(served.act_json("{").is_err());
        assert!(ServedSearch::open(&path, r#"{"carry": "nobody"}"#).is_err());
        assert!(ServedSearch::open(&path.join("missing"), "{}").is_err());
    }
}
