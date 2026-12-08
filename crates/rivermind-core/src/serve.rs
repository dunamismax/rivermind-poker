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
use std::sync::{Arc, Mutex, OnceLock, Weak};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Value, json};

use crate::abstraction::abstraction_named;
use crate::bundle::ServingBundle;
use crate::cards::{Card, DECK_SIZE};
pub use crate::coach::{CoachAdvice, CoachBotMix, CoachVerdict, HandCoachAnalysis, ServedCoach};
use crate::flop::flop_sizes_named;
use crate::human_prior::{Archetype, HumanPriorModel};
use crate::icm::{
    IcmBotStyle, IcmDecisionMeta, TournamentContext, adjust_tournament_postflop, decide_tournament_preflop,
};
use crate::levels::{CoherentMedium, MEDIUM_BP_WEIGHT, MEDIUM_SHARE, Mixed};
use crate::multiway::{EarlyTable, MultiwayPolicy, NINE_BUNDLE_KIND, load_table};
use crate::multiway_search::{MultiwaySearchPolicy, MultiwaySearchSettings, describe_settings as describe_mw_settings};
use crate::pbs::ValueNet;
use crate::pikl::{LifelikePolicy, PiklConfig, RECOMMENDED_TAU, TableSessionSnapshot};
use crate::policy::BlueprintPolicy;
use crate::pyrandom::PythonRandom;
use crate::registry::sha256_file;
use crate::search::{Carry, Safety, SearchPolicy, SearchSettings, describe_settings};
use crate::simple::{Bot, CallingStation, Heuristic, HeuristicV1, MinBettor, RandomBot, Shover};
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
pub(crate) struct ViewDocument {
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
pub(crate) fn view_from(document: ViewDocument) -> Result<SeatView, String> {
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

/// Parsed heads-up search configuration, including optional PBS value network paths
/// and expected SHA-256 digests (`P9.6`, `P17.3`).
#[derive(Clone, Debug)]
struct SearchConfig {
    settings: SearchSettings,
    value_net: Option<(PathBuf, Option<String>)>,
    flop_value_net: Option<(PathBuf, Option<String>)>,
}

fn search_config_from(text: &str) -> Result<SearchConfig, String> {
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
        value_net: Option<String>,
        value_net_sha256: Option<String>,
        flop_value_net: Option<String>,
        flop_value_net_sha256: Option<String>,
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
    let value_net = match (d.value_net, d.value_net_sha256) {
        (Some(path), sha) => Some((PathBuf::from(path), sha)),
        (None, Some(_)) => return Err("search settings: valueNetSha256 requires valueNet".into()),
        (None, None) => None,
    };
    let flop_value_net = match (d.flop_value_net, d.flop_value_net_sha256) {
        (Some(path), sha) => Some((PathBuf::from(path), sha)),
        (None, Some(_)) => return Err("search settings: flopValueNetSha256 requires flopValueNet".into()),
        (None, None) => None,
    };
    Ok(SearchConfig { settings: s, value_net, flop_value_net })
}

/// The settings a served bot searches with, from JSON (every field optional,
/// in the TypeScript caller's camelCase): `iterations`, `timeLimitMs`, `turn`,
/// `turnIterations`, `riversPerIteration`, `carry`, `turnThreads`,
/// `turnSizes`, `valueNet`, `valueNetSha256`, `flopValueNet`,
/// `flopValueNetSha256`. What is left out is `SearchSettings::default()`'s.
pub fn settings_from(text: &str) -> Result<SearchSettings, String> {
    search_config_from(text).map(|cfg| cfg.settings)
}

/// Reference-counted PBS value networks opened for serving, shared across
/// every table's bot while live and reclaimed automatically once all handles
/// drop (`P9.6`, `P17.3`).
static VALUE_NETS: Mutex<Vec<(PathBuf, String, Weak<ValueNet>)>> = Mutex::new(Vec::new());

fn shared_value_net_inner(
    path: &Path,
    expected_sha256: Option<&str>,
    flop: bool,
) -> Result<(Arc<ValueNet>, String), String> {
    let path = std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let actual_sha256 = sha256_file(&path)?;
    if let Some(want) = expected_sha256 {
        let want_norm = want.trim().to_ascii_lowercase();
        if actual_sha256 != want_norm {
            return Err(format!("{} SHA-256 mismatch: expected {want_norm}, found {actual_sha256}", path.display()));
        }
    }
    let mut nets = VALUE_NETS.lock().unwrap_or_else(|e| e.into_inner());
    nets.retain(|(_, _, weak)| weak.strong_count() > 0);
    if let Some((_, sha, weak)) = nets.iter().find(|(p, s, _)| *p == path && *s == actual_sha256)
        && let Some(net) = weak.upgrade()
    {
        let kind_ok = if flop { net.is_flop() } else { !net.is_flop() };
        if kind_ok {
            return Ok((net, sha.clone()));
        }
    }
    let net = if flop { ValueNet::load_flop(&path)? } else { ValueNet::load(&path)? };
    let net = Arc::new(net);
    nets.push((path, actual_sha256.clone(), Arc::downgrade(&net)));
    Ok((net, actual_sha256))
}

/// Load, SHA-256-verify (when `expected_sha256` is given), and share a river
/// PBS value network across tables (`P9.6`, `P17.3`).
pub fn shared_value_net(path: &Path, expected_sha256: Option<&str>) -> Result<(Arc<ValueNet>, String), String> {
    shared_value_net_inner(path, expected_sha256, false)
}

/// Load, SHA-256-verify (when `expected_sha256` is given), and share a flop
/// PBS value network across tables (`P9.6`, `P17.3`).
pub fn shared_flop_value_net(path: &Path, expected_sha256: Option<&str>) -> Result<(Arc<ValueNet>, String), String> {
    shared_value_net_inner(path, expected_sha256, true)
}

fn open_search_policy(
    bundle: Arc<ServingBundle>,
    settings_json: &str,
) -> Result<(SearchPolicy<'static>, Option<String>, Option<String>), String> {
    let cfg = search_config_from(settings_json)?;
    let mut policy = SearchPolicy::new(bundle, cfg.settings).map_err(|e| e.to_string())?;
    let value_net_sha256 = match cfg.value_net {
        Some((path, expected)) => {
            let (net, sha) = shared_value_net(&path, expected.as_deref())?;
            policy.value_net = Some(net);
            Some(sha)
        }
        None => None,
    };
    let flop_value_net_sha256 = match cfg.flop_value_net {
        Some((path, expected)) => {
            let (net, sha) = shared_flop_value_net(&path, expected.as_deref())?;
            policy.flop_value_net = Some(net);
            Some(sha)
        }
        None => None,
    };
    Ok((policy, value_net_sha256, flop_value_net_sha256))
}

fn describe_served_search(
    policy: &SearchPolicy<'_>,
    value_net_sha256: Option<&str>,
    flop_value_net_sha256: Option<&str>,
) -> Value {
    let mut out = describe_settings(&policy.settings);
    out["time_limit_ms"] = json!(policy.settings.time_limit.map(|t| t.as_millis() as u64));
    if let (Some(net), Some(sha)) = (policy.value_net.as_ref(), value_net_sha256) {
        out["value_net"] = json!({
            "format": net.format,
            "parameters": net.parameters(),
            "sha256": sha,
        });
    }
    if let (Some(net), Some(sha)) = (policy.flop_value_net.as_ref(), flop_value_net_sha256) {
        out["flop_value_net"] = json!({
            "format": net.format,
            "parameters": net.parameters(),
            "sha256": sha,
        });
    }
    out
}

/// Reference-counted bundles opened for serving, shared across every table's
/// bot while live and reclaimed automatically once all handles drop (`P12.3`).
static BUNDLES: Mutex<Vec<(PathBuf, Weak<ServingBundle>)>> = Mutex::new(Vec::new());

/// Any serving bundle (v1 or v2, heads-up or multiway) at `path`, opened and
/// verified against its manifest once while any handle remains alive.
pub fn shared_any_bundle(path: &Path) -> Result<Arc<ServingBundle>, String> {
    let path = std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut bundles = BUNDLES.lock().unwrap_or_else(|e| e.into_inner());
    bundles.retain(|(_, weak)| weak.strong_count() > 0);
    if let Some((_, weak)) = bundles.iter().find(|(p, _)| *p == path)
        && let Some(bundle) = weak.upgrade()
    {
        return Ok(bundle);
    }
    let bundle = Arc::new(ServingBundle::open(&path, true).map_err(|e| e.to_string())?);
    bundles.push((path, Arc::downgrade(&bundle)));
    Ok(bundle)
}

/// The heads-up bundle at `path`, opened and its every file checked against
/// its manifest the first time it is asked for while any handle remains alive.
pub fn shared_bundle(path: &Path) -> Result<Arc<ServingBundle>, String> {
    let bundle = shared_any_bundle(path)?;
    // Any heads-up abstraction (`hu-m1`, and `hu-m2` since D-38), never a multiway one.
    if bundle_seats(&bundle)? != 2 {
        return Err(format!("{} is not a heads-up bundle", path.display()));
    }
    Ok(bundle)
}

/// Compact `P10.1` human behavioral prior (`pi-human-v1.json`, 131 KB, trained
/// solely on CC-BY-4.0 PHH human hands with zero site hands; see
/// `licenses/PHH-dataset.txt` and `docs/evaluations/phh-human-prior.md`).
const EMBEDDED_HUMAN_PRIOR_JSON: &str = include_str!("../data/pi-human-v1.json");

static EMBEDDED_HUMAN_PRIOR: OnceLock<Result<HumanPriorModel, String>> = OnceLock::new();

/// The embedded `P10.1` human behavioral prior, parsed once per process.
pub fn shared_human_prior() -> Result<&'static HumanPriorModel, String> {
    EMBEDDED_HUMAN_PRIOR
        .get_or_init(|| {
            serde_json::from_str::<HumanPriorModel>(EMBEDDED_HUMAN_PRIOR_JSON)
                .map_err(|e| format!("embedded human prior: {e}"))
        })
        .as_ref()
        .map_err(|e| e.clone())
}

/// Early-seat tables (`9max-o1` `early.u8`) opened once per process.
static EARLY_TABLES: Mutex<Vec<(PathBuf, EarlyTable)>> = Mutex::new(Vec::new());

pub(crate) fn shared_early_table(path: &Path) -> Result<EarlyTable, String> {
    let path = std::fs::canonicalize(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut tables = EARLY_TABLES.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, table)) = tables.iter().find(|(p, _)| *p == path) {
        return Ok(table.clone());
    }
    let table = load_table(&path)?;
    tables.push((path, table.clone()));
    Ok(table)
}

/// Refuse a legacy nine-seat early table over any six-seat bundle but the one
/// its manifest names (`builds_on.files`), so it never plays over another graph.
pub(crate) fn check_builds_on(nine: &Path, six: &ServingBundle) -> Result<(), String> {
    let text = std::fs::read_to_string(nine.join("manifest.json")).map_err(|e| format!("{}: {e}", nine.display()))?;
    let doc: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", nine.display()))?;
    let wanted = &doc["builds_on"]["files"];
    let found: serde_json::Map<String, Value> = six.manifest["files"]
        .as_object()
        .ok_or("a six-seat bundle without files")?
        .iter()
        .map(|(name, entry)| (name.clone(), entry["sha256"].clone()))
        .collect();
    if wanted != &Value::Object(found) {
        return Err(format!("{} builds on another six-seat bundle", nine.display()));
    }
    Ok(())
}

pub(crate) fn is_early_nine_bundle(path: &Path) -> bool {
    let manifest_path = path.join("manifest.json");
    let Ok(text) = std::fs::read_to_string(&manifest_path) else {
        return false;
    };
    let Ok(doc) = serde_json::from_str::<Value>(&text) else {
        return false;
    };
    doc["kind"].as_str() == Some(NINE_BUNDLE_KIND)
}

fn bundle_seats(bundle: &ServingBundle) -> Result<usize, String> {
    let name = bundle.manifest["abstraction"].as_str().unwrap_or("hu-m1");
    abstraction_named(name).map(|a| a.seats).ok_or_else(|| format!("unknown abstraction {name:?}"))
}

fn parse_archetype(value: &Value) -> Result<Option<Archetype>, String> {
    match value {
        Value::Null => Ok(None),
        Value::Number(n) => {
            let idx = n.as_u64().ok_or_else(|| format!("invalid archetype {n}"))? as usize;
            Archetype::ALL.get(idx).copied().map(Some).ok_or_else(|| format!("archetype {idx} out of range (0..=5)"))
        }
        Value::String(s) => Archetype::ALL
            .iter()
            .copied()
            .find(|a| a.name() == s || a.label() == s)
            .map(Some)
            .ok_or_else(|| format!("unknown archetype {s:?}")),
        other => Err(format!("invalid archetype {other}")),
    }
}

/// One table's `RiverMind Lifelike` (`piKL`) bot across 2 to 9 seats (P10.4),
/// sharing memory-mapped champion bundles (`v1` or `v2`) and the embedded
/// `P10.1` human behavioral prior (`pi-human-v1.json`) across all tables.
pub struct ServedLifelike {
    heads: LifelikePolicy<'static>,
    multi: Option<LifelikePolicy<'static>>,
    nine: Option<LifelikePolicy<'static>>,
    multi_seats: usize,
    nine_seats: usize,
    tau: f64,
}

impl ServedLifelike {
    /// Open from JSON:
    /// `{"heads": "<hu bundle>", "multi": "<6max bundle>", "nine": "<9max bundle>", "tau": 0.5}`.
    /// `multi` and `nine` are optional; `nine` may be either a legacy `9max-o1`
    /// early-table bundle (requiring `multi`) or a native `9max-s2` graph bundle.
    /// A legacy `nine` plays over `nineBase` when given (the six-seat bundle it
    /// was trained on, when that is no longer `multi`, D-38), else over `multi`,
    /// and is refused unless that bundle's files are the ones its manifest names.
    pub fn open(config_json: &str) -> Result<ServedLifelike, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct Config {
            heads: String,
            multi: Option<String>,
            nine: Option<String>,
            nine_base: Option<String>,
            tau: Option<f64>,
        }
        let cfg: Config = serde_json::from_str(config_json).map_err(|e| format!("lifelike config: {e}"))?;
        let tau = cfg.tau.unwrap_or(RECOMMENDED_TAU);
        if !tau.is_finite() || tau < 0.0 {
            return Err(format!("tau must be a finite non-negative number, not {tau}"));
        }
        let prior = shared_human_prior()?;
        let pikl_cfg = PiklConfig::with_tau(tau);

        let heads_bundle = shared_any_bundle(Path::new(&cfg.heads))?;
        if bundle_seats(&heads_bundle)? != 2 {
            return Err(format!("{} is not a heads-up bundle", cfg.heads));
        }
        let heads =
            LifelikePolicy::from_bundle(heads_bundle, None, prior, pikl_cfg.clone()).map_err(|e| e.to_string())?;

        let mut multi_bundle_ref: Option<Arc<ServingBundle>> = None;
        let mut multi_seats = 2usize;
        let multi = match cfg.multi.as_deref() {
            None => None,
            Some(path) => {
                let b = shared_any_bundle(Path::new(path))?;
                let seats = bundle_seats(&b)?;
                if seats < 3 {
                    return Err(format!("{path} is not a multiway bundle"));
                }
                multi_bundle_ref = Some(Arc::clone(&b));
                multi_seats = seats;
                Some(LifelikePolicy::from_bundle(b, None, prior, pikl_cfg.clone()).map_err(|e| e.to_string())?)
            }
        };

        let mut nine_seats = multi_seats;
        let nine = match cfg.nine.as_deref() {
            None => None,
            Some(path) => {
                let nine_path = Path::new(path);
                if is_early_nine_bundle(nine_path) {
                    if multi_bundle_ref.is_none() {
                        return Err(format!("{path} is an early-seat nine-max bundle and needs multi"));
                    }
                    let six = match cfg.nine_base.as_deref() {
                        Some(base) => shared_any_bundle(Path::new(base))?,
                        None => Arc::clone(multi_bundle_ref.as_ref().expect("checked above")),
                    };
                    check_builds_on(nine_path, &six)?;
                    let early = shared_early_table(nine_path)?;
                    nine_seats = MAX_SEATS;
                    Some(
                        LifelikePolicy::from_bundle(six, Some(early), prior, pikl_cfg.clone())
                            .map_err(|e| e.to_string())?,
                    )
                } else {
                    let b = shared_any_bundle(nine_path)?;
                    let seats = bundle_seats(&b)?;
                    if seats < 3 {
                        return Err(format!("{path} is not a nine-seat multiway bundle"));
                    }
                    nine_seats = seats;
                    Some(LifelikePolicy::from_bundle(b, None, prior, pikl_cfg.clone()).map_err(|e| e.to_string())?)
                }
            }
        };

        Ok(ServedLifelike { heads, multi, nine, multi_seats, nine_seats, tau })
    }

    /// Supported table sizes and operating parameters.
    pub fn describe(&self) -> Value {
        let mut seats = vec![2usize];
        if self.multi.is_some() || self.nine.is_some() {
            let most = self.nine_seats.max(self.multi_seats);
            for n in 3..=most {
                seats.push(n);
            }
        }
        json!({
            "tau": self.tau,
            "seats": seats,
        })
    }

    pub fn new_hand(&mut self) {
        self.heads.backend.new_hand();
        if let Some(m) = &mut self.multi {
            m.backend.new_hand();
        }
        if let Some(n) = &mut self.nine {
            n.backend.new_hand();
        }
    }

    /// Decide `{"view": …, "rng": [625 words] | "seed": u64, "archetype": 0..5 | null, "session": TableSessionSnapshot | null, "tournament": TournamentContext | null}`
    /// and answer `{"action": {"kind", "amount"}, "rng", "probabilities", "entropy", "actionCount", "stats", "seconds"}`.
    pub fn act_json(&mut self, request: &str) -> Result<String, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Request {
            view: ViewDocument,
            rng: Option<Vec<u32>>,
            seed: Option<u64>,
            #[serde(default)]
            archetype: Value,
            #[serde(default)]
            session: Option<TableSessionSnapshot>,
            #[serde(default)]
            tournament: Option<TournamentContext>,
        }
        let request: Request = serde_json::from_str(request).map_err(|e| format!("a lifelike decision: {e}"))?;
        let view = view_from(request.view)?;
        let archetype = parse_archetype(&request.archetype)?;
        let mut rng = match (request.rng, request.seed) {
            (Some(words), _) => PythonRandom::from_state(&words)?,
            (None, Some(seed)) => PythonRandom::new(seed),
            (None, None) => return Err("lifelike decision needs rng or seed".into()),
        };

        let dealt = view.seat_order.len();
        let policy = if dealt == 2 {
            &mut self.heads
        } else if dealt <= self.multi_seats
            && let Some(m) = self.multi.as_mut()
        {
            m
        } else if dealt <= self.nine_seats
            && let Some(n) = self.nine.as_mut()
        {
            n
        } else {
            return Err(format!("lifelike has no model for {dealt} players"));
        };

        policy.config.archetype = archetype;
        policy.set_session(request.session);

        let started = Instant::now();
        let legal = view.legal.expect("a checked view has legal actions");
        if let Some(ctx) = request.tournament.as_ref() {
            let style = IcmBotStyle::Lifelike(archetype);
            if let Some((action, probs, meta)) = decide_tournament_preflop(&view, ctx, style, &mut rng)? {
                let seconds = started.elapsed().as_secs_f64();
                if !legal.allows(&action) {
                    return Err(format!("lifelike tournament ICM chose {action:?}, which the seat may not play"));
                }
                let entropy: f64 = probs.iter().filter(|&&p| p > 1e-12).map(|&p| -p * p.ln()).sum();
                let answer = json!({
                    "action": {"kind": action.kind.name(), "amount": action.amount},
                    "rng": rng.state(),
                    "probabilities": probs,
                    "entropy": entropy,
                    "actionCount": probs.len(),
                    "klToHuman": 0.0,
                    "stats": policy.stats,
                    "seconds": seconds,
                    "icm": meta,
                });
                return Ok(answer.to_string());
            }
        }

        let decision = policy.decide(&view, &mut rng).map_err(|e| e.to_string())?;
        let mut action = decision.action;
        let mut icm_meta: Option<IcmDecisionMeta> = None;
        if let Some(ctx) = request.tournament.as_ref()
            && let Some((adj, meta)) =
                adjust_tournament_postflop(&view, ctx, IcmBotStyle::Lifelike(archetype), action, &mut rng)?
        {
            action = adj;
            icm_meta = Some(meta);
        }
        let seconds = started.elapsed().as_secs_f64();
        if !legal.allows(&action) {
            return Err(format!("lifelike chose {action:?}, which the seat may not play"));
        }

        let mut answer = json!({
            "action": {"kind": action.kind.name(), "amount": action.amount},
            "rng": rng.state(),
            "probabilities": decision.action_probs,
            "entropy": decision.entropy_nats,
            "actionCount": decision.action_probs.len(),
            "klToHuman": decision.kl_to_human,
            "stats": policy.stats,
            "seconds": seconds,
        });
        if let Some(meta) = icm_meta {
            answer["icm"] = json!(meta);
        }
        Ok(answer.to_string())
    }
}

/// Multiway search settings parsed from camelCase JSON (P9.14).
pub fn multiway_settings_from(text: &str) -> Result<MultiwaySearchSettings, String> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase", deny_unknown_fields)]
    struct Document {
        hu_river_iterations: Option<usize>,
        hu_turn_iterations: Option<usize>,
        hu_turn_rivers: Option<usize>,
        multiway_iterations: Option<usize>,
        preflop_shove_iterations: Option<usize>,
        turn: Option<bool>,
        flop: Option<bool>,
        preflop_unequal: Option<bool>,
        floor: Option<f64>,
        unequal_stack_threshold: Option<f64>,
        time_limit_ms: Option<u64>,
    }
    let d: Document = serde_json::from_str(text).map_err(|e| format!("multiway search settings: {e}"))?;
    let mut s = MultiwaySearchSettings::default();
    let positive = |name: &str, n: usize| if n > 0 { Ok(n) } else { Err(format!("{name} must be positive")) };
    if let Some(n) = d.hu_river_iterations {
        s.hu_river_iterations = positive("huRiverIterations", n)?;
    }
    if let Some(n) = d.hu_turn_iterations {
        s.hu_turn_iterations = positive("huTurnIterations", n)?;
    }
    if let Some(n) = d.hu_turn_rivers {
        s.hu_turn_rivers = positive("huTurnRivers", n)?;
    }
    if let Some(n) = d.multiway_iterations {
        s.multiway_iterations = positive("multiwayIterations", n)?;
    }
    if let Some(n) = d.preflop_shove_iterations {
        s.preflop_shove_iterations = positive("preflopShoveIterations", n)?;
    }
    if let Some(v) = d.turn {
        s.turn = v;
    }
    if let Some(v) = d.flop {
        s.flop = v;
    }
    if let Some(v) = d.preflop_unequal {
        s.preflop_unequal = v;
    }
    if let Some(v) = d.floor {
        if !v.is_finite() || v <= 0.0 || v >= 1.0 {
            return Err(format!("floor must be in (0, 1), not {v}"));
        }
        s.floor = v;
    }
    if let Some(v) = d.unequal_stack_threshold {
        if !v.is_finite() || v <= 0.0 || v >= 1.0 {
            return Err(format!("unequalStackThreshold must be in (0, 1), not {v}"));
        }
        s.unequal_stack_threshold = v;
    }
    s.time_limit = d.time_limit_ms.map(Duration::from_millis);
    Ok(s)
}

/// One table's multiway searching bot (P9.14), supporting both v1 (`6max-s1`,
/// `9max-o1`) and v2 (`6max-s2`, native `9max-s2`) serving bundles across 3 to 9 seats.
pub struct ServedMultiwaySearch {
    policy: MultiwaySearchPolicy<'static>,
}

impl ServedMultiwaySearch {
    /// Open from JSON:
    /// `{"bundle": "<6max or native 9max bundle>", "nine": "<optional 9max-o1 early bundle>", "settings": {...}}`
    /// where `"bundle"` can also be omitted if `"nine"` points to a native `9max-s2` bundle.
    pub fn open(config_json: &str) -> Result<ServedMultiwaySearch, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct Config {
            bundle: Option<String>,
            nine: Option<String>,
            #[serde(default)]
            settings: Value,
        }
        let cfg: Config = serde_json::from_str(config_json).map_err(|e| format!("multiway search config: {e}"))?;
        let settings_text = if cfg.settings.is_null() { "{}".to_string() } else { cfg.settings.to_string() };
        let settings = multiway_settings_from(&settings_text)?;

        let (bundle_ref, early) = match (cfg.bundle.as_deref(), cfg.nine.as_deref()) {
            (Some(b_path), Some(n_path)) => {
                let nine_path = Path::new(n_path);
                if is_early_nine_bundle(nine_path) {
                    let b = shared_any_bundle(Path::new(b_path))?;
                    let early = shared_early_table(nine_path)?;
                    (b, Some(early))
                } else {
                    let b = shared_any_bundle(nine_path)?;
                    (b, None)
                }
            }
            (Some(b_path), None) => {
                let path = Path::new(b_path);
                if is_early_nine_bundle(path) {
                    return Err(format!("{b_path} is an early-seat nine-max bundle and needs a six-seat bundle"));
                }
                (shared_any_bundle(path)?, None)
            }
            (None, Some(n_path)) => {
                let path = Path::new(n_path);
                if is_early_nine_bundle(path) {
                    return Err(format!("{n_path} is an early-seat nine-max bundle and needs bundle"));
                }
                (shared_any_bundle(path)?, None)
            }
            (None, None) => return Err("multiway search config needs bundle or nine".into()),
        };

        let seats = bundle_seats(&bundle_ref)?;
        if seats < 3 {
            return Err(format!("multiway search requires a 3..=9-seat bundle, got {seats} seats"));
        }
        let policy = MultiwaySearchPolicy::new(bundle_ref, early, settings).map_err(|e| e.to_string())?;
        Ok(ServedMultiwaySearch { policy })
    }

    pub fn describe(&self) -> Value {
        let mut out = describe_mw_settings(&self.policy.settings);
        out["time_limit_ms"] = json!(self.policy.settings.time_limit.map(|t| t.as_millis() as u64));
        out["max_seats"] = json!(self.policy.blueprint.table());
        out["abstraction"] = json!(self.policy.blueprint.abstraction.name);
        out
    }

    pub fn new_hand(&mut self) {
        self.policy.new_hand();
    }

    /// Decide `{"view": …, "rng": [625 words], "session": TableSessionSnapshot | null}` and answer
    /// `{"action": {"kind", "amount"}, "rng", "probabilities", "stats", "seconds", "searched"}`.
    pub fn act_json(&mut self, request: &str) -> Result<String, String> {
        #[derive(Deserialize)]
        struct Request {
            view: ViewDocument,
            rng: Vec<u32>,
            #[serde(default)]
            session: Option<TableSessionSnapshot>,
        }
        let request: Request = serde_json::from_str(request).map_err(|e| format!("a multiway search decision: {e}"))?;
        let view = view_from(request.view)?;
        let mut rng = PythonRandom::from_state(&request.rng)?;
        self.policy.set_session(request.session);
        let searches = self.policy.searches(&view);
        let started = Instant::now();
        let action = self.policy.act(&view, &mut rng).map_err(|e| e.to_string())?;
        let seconds = started.elapsed().as_secs_f64();
        let legal = view.legal.expect("a checked view has legal actions");
        if !legal.allows(&action) {
            return Err(format!("multiway search chose {action:?}, which the seat may not play"));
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

/// One table's searching bot, with the hand's memory its blueprint keeps.
pub struct ServedSearch {
    policy: SearchPolicy<'static>,
    value_net_sha256: Option<String>,
    flop_value_net_sha256: Option<String>,
}

impl ServedSearch {
    pub fn open(bundle: &Path, settings: &str) -> Result<ServedSearch, String> {
        let (policy, value_net_sha256, flop_value_net_sha256) = open_search_policy(shared_bundle(bundle)?, settings)?;
        Ok(ServedSearch { policy, value_net_sha256, flop_value_net_sha256 })
    }

    /// The settings, as a report records them, with the time limit and optional value-net digest.
    pub fn describe(&self) -> Value {
        describe_served_search(&self.policy, self.value_net_sha256.as_deref(), self.flop_value_net_sha256.as_deref())
    }

    pub fn new_hand(&mut self) {
        self.policy.new_hand();
    }

    /// Decide `{"view": …, "rng": [625 words], "session": TableSessionSnapshot | null}` and answer
    /// `{"action": {"kind", "amount"}, "rng", "probabilities", "stats", "seconds", "searched"}`.
    pub fn act_json(&mut self, request: &str) -> Result<String, String> {
        #[derive(Deserialize)]
        struct Request {
            view: ViewDocument,
            rng: Vec<u32>,
            #[serde(default)]
            session: Option<TableSessionSnapshot>,
        }
        let request: Request = serde_json::from_str(request).map_err(|e| format!("a decision: {e}"))?;
        let view = view_from(request.view)?;
        let mut rng = PythonRandom::from_state(&request.rng)?;
        self.policy.set_session(request.session);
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

/// Heads-up engine for unified `ServedBot` Hard: blueprint alone or with real-time search.
enum HardHeads {
    Blueprint(BlueprintPolicy<'static>),
    Search {
        policy: Box<SearchPolicy<'static>>,
        value_net_sha256: Option<String>,
        flop_value_net_sha256: Option<String>,
    },
}

impl HardHeads {
    fn new_hand(&mut self) {
        match self {
            HardHeads::Blueprint(p) => p.new_hand(),
            HardHeads::Search { policy, .. } => policy.new_hand(),
        }
    }

    fn set_session(&mut self, session: Option<TableSessionSnapshot>) {
        if let HardHeads::Search { policy, .. } = self {
            policy.set_session(session);
        }
    }

    fn searches(&self, view: &SeatView) -> bool {
        match self {
            HardHeads::Blueprint(_) => false,
            HardHeads::Search { policy, .. } => policy.searches(view),
        }
    }

    fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<crate::state::Action, String> {
        match self {
            HardHeads::Blueprint(p) => p.act(view, rng).map_err(|e| e.to_string()),
            HardHeads::Search { policy, .. } => policy.act(view, rng).map_err(|e| e.to_string()),
        }
    }

    fn last_probabilities(&self) -> Option<Vec<f64>> {
        match self {
            HardHeads::Blueprint(p) => Bot::last_probabilities(p),
            HardHeads::Search { policy, .. } => Bot::last_probabilities(policy.as_ref()),
        }
    }

    fn stats(&self) -> BTreeMap<String, u64> {
        match self {
            HardHeads::Blueprint(p) => Bot::stats(p).unwrap_or_default(),
            HardHeads::Search { policy, .. } => Bot::stats(policy.as_ref()).unwrap_or_default(),
        }
    }
}

/// Multiway engine (3–9 seats) for unified `ServedBot` Hard: blueprint alone or with multiway search.
enum HardMulti {
    Blueprint(Box<MultiwayPolicy<'static>>),
    Search(Box<MultiwaySearchPolicy<'static>>),
}

impl HardMulti {
    fn new_hand(&mut self) {
        match self {
            HardMulti::Blueprint(p) => p.new_hand(),
            HardMulti::Search(p) => p.new_hand(),
        }
    }

    fn set_session(&mut self, session: Option<TableSessionSnapshot>) {
        if let HardMulti::Search(p) = self {
            p.set_session(session);
        }
    }

    fn searches(&self, view: &SeatView) -> bool {
        match self {
            HardMulti::Blueprint(_) => false,
            HardMulti::Search(p) => p.searches(view),
        }
    }

    fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<crate::state::Action, String> {
        match self {
            HardMulti::Blueprint(p) => p.act(view, rng).map_err(|e| e.to_string()),
            HardMulti::Search(p) => p.act(view, rng).map_err(|e| e.to_string()),
        }
    }

    fn last_probabilities(&self) -> Option<Vec<f64>> {
        match self {
            HardMulti::Blueprint(p) => Bot::last_probabilities(p.as_ref()),
            HardMulti::Search(p) => Bot::last_probabilities(p.as_ref()),
        }
    }

    fn stats(&self) -> BTreeMap<String, u64> {
        match self {
            HardMulti::Blueprint(p) => Bot::stats(p.as_ref()).unwrap_or_default(),
            HardMulti::Search(p) => Bot::stats(p.as_ref()).unwrap_or_default(),
        }
    }
}

/// Internal strategy backend for [`ServedBot`].
enum BotBackend {
    Simple {
        kind: String,
        bot: Box<dyn Bot>,
    },
    Medium {
        legacy: bool,
        bp_weight: f64,
        heads: Option<Box<dyn Bot>>,
        multi: Option<Box<dyn Bot>>,
        nine: Option<Box<dyn Bot>>,
        multi_seats: usize,
        nine_seats: usize,
    },
    Hard {
        heads: Option<HardHeads>,
        multi: Option<HardMulti>,
        nine: Option<HardMulti>,
        multi_seats: usize,
        nine_seats: usize,
    },
    Lifelike(Box<ServedLifelike>),
}

fn merge_stats(into: &mut BTreeMap<String, u64>, other: BTreeMap<String, u64>) {
    for (k, v) in other {
        *into.entry(k).or_insert(0) += v;
    }
}

fn load_nine_bundle(
    nine_path: &Path,
    multi_bundle_ref: Option<&Arc<ServingBundle>>,
    nine_base: Option<&str>,
) -> Result<(Arc<ServingBundle>, Option<EarlyTable>, usize), String> {
    if is_early_nine_bundle(nine_path) {
        let six = match nine_base {
            Some(base) => shared_any_bundle(Path::new(base))?,
            None => match multi_bundle_ref {
                Some(m) => Arc::clone(m),
                None => {
                    return Err(format!(
                        "{} is an early-seat nine-max bundle and needs multi or nineBase",
                        nine_path.display()
                    ));
                }
            },
        };
        check_builds_on(nine_path, &six)?;
        let early = shared_early_table(nine_path)?;
        Ok((six, Some(early), MAX_SEATS))
    } else {
        let b = shared_any_bundle(nine_path)?;
        let seats = bundle_seats(&b)?;
        if seats < 3 {
            return Err(format!("{} is not a nine-seat multiway bundle", nine_path.display()));
        }
        Ok((b, None, seats))
    }
}

/// Unified Rust bot server (`P17.1`, D-32(4)) backed by the shared
/// `Weak/Arc<ServingBundle>` memory-mapped pool: serves every RiverMind bot
/// (`random`, `calling_station`, `min_bettor`, `shover`, `heuristic`/`easy`,
/// `heuristic_v1`, `medium`, `medium_v1`, `hard` with optional HU/multiway
/// search + safe session adaptation, and `lifelike` `piKL`) from one surface.
pub struct ServedBot {
    kind: String,
    backend: BotBackend,
}

impl ServedBot {
    /// Open any RiverMind bot from JSON configuration:
    /// ```json
    /// {
    ///   "kind": "random" | "calling_station" | "min_bettor" | "shover"
    ///         | "heuristic" | "easy" | "heuristic_v1"
    ///         | "medium" | "medium_v1" | "hard" | "lifelike",
    ///   "heads": "<optional hu bundle>",
    ///   "multi": "<optional 6max bundle>",
    ///   "nine": "<optional 9max-o1 early or native 9max-s2 bundle>",
    ///   "nineBase": "<optional 6max bundle for legacy 9max-o1>",
    ///   "searchSettings": { ... },
    ///   "multiwaySearchSettings": { ... },
    ///   "bpWeight": 0.44,
    ///   "tau": 0.5
    /// }
    /// ```
    pub fn open(config_json: &str) -> Result<ServedBot, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct Config {
            kind: String,
            #[serde(default)]
            heads: Option<String>,
            #[serde(default)]
            multi: Option<String>,
            #[serde(default)]
            nine: Option<String>,
            #[serde(default)]
            nine_base: Option<String>,
            #[serde(default)]
            search_settings: Option<Value>,
            #[serde(default)]
            multiway_search_settings: Option<Value>,
            #[serde(default)]
            bp_weight: Option<f64>,
            #[serde(default)]
            tau: Option<f64>,
        }

        let cfg: Config = serde_json::from_str(config_json).map_err(|e| format!("bot config: {e}"))?;
        let canonical_kind = match cfg.kind.as_str() {
            "easy" => "heuristic",
            other => other,
        };

        match canonical_kind {
            "random" => Ok(ServedBot {
                kind: "random".into(),
                backend: BotBackend::Simple { kind: "random".into(), bot: Box::new(RandomBot) },
            }),
            "calling_station" => Ok(ServedBot {
                kind: "calling_station".into(),
                backend: BotBackend::Simple { kind: "calling_station".into(), bot: Box::new(CallingStation) },
            }),
            "min_bettor" => Ok(ServedBot {
                kind: "min_bettor".into(),
                backend: BotBackend::Simple { kind: "min_bettor".into(), bot: Box::new(MinBettor) },
            }),
            "shover" => Ok(ServedBot {
                kind: "shover".into(),
                backend: BotBackend::Simple { kind: "shover".into(), bot: Box::new(Shover) },
            }),
            "heuristic" => Ok(ServedBot {
                kind: "heuristic".into(),
                backend: BotBackend::Simple { kind: "heuristic".into(), bot: Box::new(Heuristic::new()) },
            }),
            "heuristic_v1" => Ok(ServedBot {
                kind: "heuristic_v1".into(),
                backend: BotBackend::Simple { kind: "heuristic_v1".into(), bot: Box::new(HeuristicV1::new()) },
            }),
            "medium" | "medium_v1" => {
                let legacy = canonical_kind == "medium_v1";
                let weight = cfg.bp_weight.unwrap_or(if legacy { MEDIUM_SHARE } else { MEDIUM_BP_WEIGHT });
                if !weight.is_finite() || !(0.0..=1.0).contains(&weight) {
                    return Err(format!("bpWeight must be in [0, 1], not {weight}"));
                }
                let wrap = |champion: Box<dyn Bot>| -> Result<Box<dyn Bot>, String> {
                    if legacy {
                        Ok(Box::new(
                            Mixed::new(champion, Box::new(Heuristic::new()), weight).map_err(|e| e.to_string())?,
                        ))
                    } else {
                        Ok(Box::new(CoherentMedium::new(champion, weight).map_err(|e| e.to_string())?))
                    }
                };

                let heads = match cfg.heads.as_deref() {
                    None => None,
                    Some(path) => {
                        let b = shared_bundle(Path::new(path))?;
                        let bp = BlueprintPolicy::new(b).map_err(|e| e.to_string())?;
                        Some(wrap(Box::new(bp))?)
                    }
                };
                let mut multi_bundle_ref: Option<Arc<ServingBundle>> = None;
                let mut multi_seats = 2usize;
                let multi = match cfg.multi.as_deref() {
                    None => None,
                    Some(path) => {
                        let b = shared_any_bundle(Path::new(path))?;
                        let seats = bundle_seats(&b)?;
                        if seats < 3 {
                            return Err(format!("{path} is not a multiway bundle"));
                        }
                        multi_bundle_ref = Some(Arc::clone(&b));
                        multi_seats = seats;
                        let mp = MultiwayPolicy::new(b, None).map_err(|e| e.to_string())?;
                        Some(wrap(Box::new(mp))?)
                    }
                };
                let mut nine_seats = multi_seats;
                let nine = match cfg.nine.as_deref() {
                    None => None,
                    Some(path) => {
                        let (b, early, seats) =
                            load_nine_bundle(Path::new(path), multi_bundle_ref.as_ref(), cfg.nine_base.as_deref())?;
                        nine_seats = seats;
                        let np = MultiwayPolicy::new(b, early).map_err(|e| e.to_string())?;
                        Some(wrap(Box::new(np))?)
                    }
                };
                if heads.is_none() && multi.is_none() && nine.is_none() {
                    return Err(format!("{canonical_kind} requires at least one bundle (heads, multi, or nine)"));
                }
                Ok(ServedBot {
                    kind: canonical_kind.into(),
                    backend: BotBackend::Medium {
                        legacy,
                        bp_weight: weight,
                        heads,
                        multi,
                        nine,
                        multi_seats,
                        nine_seats,
                    },
                })
            }
            "hard" => {
                let hu_search_json = match cfg.search_settings.as_ref() {
                    Some(v) if !v.is_null() => {
                        let text = v.to_string();
                        let _ = search_config_from(&text)?;
                        Some(text)
                    }
                    _ => None,
                };
                let mw_search = match cfg.multiway_search_settings.as_ref() {
                    Some(v) if !v.is_null() => Some(multiway_settings_from(&v.to_string())?),
                    _ => None,
                };

                let heads = match cfg.heads.as_deref() {
                    None => None,
                    Some(path) => {
                        let b = shared_bundle(Path::new(path))?;
                        Some(match hu_search_json.as_deref() {
                            Some(settings_text) => {
                                let (policy, value_net_sha256, flop_value_net_sha256) =
                                    open_search_policy(b, settings_text)?;
                                HardHeads::Search { policy: Box::new(policy), value_net_sha256, flop_value_net_sha256 }
                            }
                            None => HardHeads::Blueprint(BlueprintPolicy::new(b).map_err(|e| e.to_string())?),
                        })
                    }
                };
                let mut multi_bundle_ref: Option<Arc<ServingBundle>> = None;
                let mut multi_seats = 2usize;
                let multi = match cfg.multi.as_deref() {
                    None => None,
                    Some(path) => {
                        let b = shared_any_bundle(Path::new(path))?;
                        let seats = bundle_seats(&b)?;
                        if seats < 3 {
                            return Err(format!("{path} is not a multiway bundle"));
                        }
                        multi_bundle_ref = Some(Arc::clone(&b));
                        multi_seats = seats;
                        Some(match mw_search {
                            Some(settings) => HardMulti::Search(Box::new(
                                MultiwaySearchPolicy::new(b, None, settings).map_err(|e| e.to_string())?,
                            )),
                            None => {
                                HardMulti::Blueprint(Box::new(MultiwayPolicy::new(b, None).map_err(|e| e.to_string())?))
                            }
                        })
                    }
                };
                let mut nine_seats = multi_seats;
                let nine = match cfg.nine.as_deref() {
                    None => None,
                    Some(path) => {
                        let (b, early, seats) =
                            load_nine_bundle(Path::new(path), multi_bundle_ref.as_ref(), cfg.nine_base.as_deref())?;
                        nine_seats = seats;
                        Some(match mw_search {
                            Some(settings) => HardMulti::Search(Box::new(
                                MultiwaySearchPolicy::new(b, early, settings).map_err(|e| e.to_string())?,
                            )),
                            None => HardMulti::Blueprint(Box::new(
                                MultiwayPolicy::new(b, early).map_err(|e| e.to_string())?,
                            )),
                        })
                    }
                };
                if heads.is_none() && multi.is_none() && nine.is_none() {
                    return Err("hard requires at least one bundle (heads, multi, or nine)".into());
                }
                Ok(ServedBot {
                    kind: "hard".into(),
                    backend: BotBackend::Hard { heads, multi, nine, multi_seats, nine_seats },
                })
            }
            "lifelike" => {
                let heads = cfg.heads.ok_or("lifelike requires heads bundle")?;
                let mut lifelike_cfg = json!({ "heads": heads });
                if let Some(m) = cfg.multi {
                    lifelike_cfg["multi"] = json!(m);
                }
                if let Some(n) = cfg.nine {
                    lifelike_cfg["nine"] = json!(n);
                }
                if let Some(nb) = cfg.nine_base {
                    lifelike_cfg["nineBase"] = json!(nb);
                }
                if let Some(t) = cfg.tau {
                    lifelike_cfg["tau"] = json!(t);
                }
                let inner = ServedLifelike::open(&lifelike_cfg.to_string())?;
                Ok(ServedBot { kind: "lifelike".into(), backend: BotBackend::Lifelike(Box::new(inner)) })
            }
            other => Err(format!("unknown bot kind {other:?}")),
        }
    }

    /// Supported seat counts, bot kind, and active settings as JSON.
    pub fn describe(&self) -> Value {
        match &self.backend {
            BotBackend::Simple { kind, .. } => json!({
                "kind": kind,
                "seats": [2, 3, 4, 5, 6, 7, 8, 9],
            }),
            BotBackend::Medium { legacy, bp_weight, heads, multi, nine, multi_seats, nine_seats } => {
                let seats = format_seats(heads.is_some(), multi.is_some(), nine.is_some(), *multi_seats, *nine_seats);
                json!({
                    "kind": self.kind,
                    "legacy": legacy,
                    "bp_weight": bp_weight,
                    "seats": seats,
                })
            }
            BotBackend::Hard { heads, multi, nine, multi_seats, nine_seats } => {
                let seats = format_seats(heads.is_some(), multi.is_some(), nine.is_some(), *multi_seats, *nine_seats);
                let search = match heads {
                    Some(HardHeads::Search { policy, value_net_sha256, flop_value_net_sha256 }) => Some(
                        describe_served_search(policy, value_net_sha256.as_deref(), flop_value_net_sha256.as_deref()),
                    ),
                    _ => None,
                };
                let multiway_search = match multi.as_ref().or(nine.as_ref()) {
                    Some(HardMulti::Search(p)) => {
                        let mut out = describe_mw_settings(&p.settings);
                        out["time_limit_ms"] = json!(p.settings.time_limit.map(|t| t.as_millis() as u64));
                        Some(out)
                    }
                    _ => None,
                };
                json!({
                    "kind": "hard",
                    "seats": seats,
                    "search": search,
                    "multiway_search": multiway_search,
                })
            }
            BotBackend::Lifelike(inner) => {
                let mut desc = inner.describe();
                desc["kind"] = json!("lifelike");
                desc
            }
        }
    }

    /// Reset per-hand memory across all loaded formats.
    pub fn new_hand(&mut self) {
        match &mut self.backend {
            BotBackend::Simple { bot, .. } => bot.new_hand(),
            BotBackend::Medium { heads, multi, nine, .. } => {
                if let Some(h) = heads {
                    h.new_hand();
                }
                if let Some(m) = multi {
                    m.new_hand();
                }
                if let Some(n) = nine {
                    n.new_hand();
                }
            }
            BotBackend::Hard { heads, multi, nine, .. } => {
                if let Some(h) = heads {
                    h.new_hand();
                }
                if let Some(m) = multi {
                    m.new_hand();
                }
                if let Some(n) = nine {
                    n.new_hand();
                }
            }
            BotBackend::Lifelike(inner) => inner.new_hand(),
        }
    }

    /// Decide `{"view": ..., "rng": [625 words] | "seed": u64, "archetype": ..., "session": ..., "tournament": TournamentContext | null}`
    /// and return a unified JSON response matching all RiverMind bot contracts.
    pub fn act_json(&mut self, request: &str) -> Result<String, String> {
        if let BotBackend::Lifelike(inner) = &mut self.backend {
            let raw = inner.act_json(request)?;
            let mut val: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
            if let Some(obj) = val.as_object_mut() {
                obj.entry("strong").or_insert(Value::Null);
                obj.entry("searched").or_insert(json!(false));
            }
            return Ok(val.to_string());
        }

        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Request {
            view: ViewDocument,
            rng: Option<Vec<u32>>,
            seed: Option<u64>,
            #[serde(default)]
            session: Option<TableSessionSnapshot>,
            #[serde(default)]
            tournament: Option<TournamentContext>,
        }
        let req: Request = serde_json::from_str(request).map_err(|e| format!("a bot decision: {e}"))?;
        let view = view_from(req.view)?;
        let mut rng = match (req.rng, req.seed) {
            (Some(words), _) => PythonRandom::from_state(&words)?,
            (None, Some(seed)) => PythonRandom::new(seed),
            (None, None) => return Err("bot decision needs rng or seed".into()),
        };

        let dealt = view.seat_order.len();
        let started = Instant::now();
        let icm_style = match &self.backend {
            BotBackend::Hard { .. } => Some(IcmBotStyle::Hard),
            BotBackend::Medium { .. } => Some(IcmBotStyle::Medium),
            _ => None,
        };
        let mut icm_meta: Option<IcmDecisionMeta> = None;

        // When optional `tournament` context is supplied, Hard and Medium use the
        // ante-aware <=25 bb ICM push/fold & bubble solver before falling back to blueprints.
        if let (Some(ctx), Some(style)) = (req.tournament.as_ref(), icm_style) {
            ctx.validate()?;
            if let Some((action, probs, meta)) = decide_tournament_preflop(&view, ctx, style, &mut rng)? {
                let seconds = started.elapsed().as_secs_f64();
                let legal = view.legal.expect("a checked view has legal actions");
                if !legal.allows(&action) {
                    return Err(format!("{} tournament ICM chose {action:?}, which the seat may not play", self.kind));
                }
                let stats = match &self.backend {
                    BotBackend::Medium { heads, multi, nine, .. } => {
                        let mut total = BTreeMap::new();
                        if let Some(h) = heads.as_ref() {
                            merge_stats(&mut total, h.stats().unwrap_or_default());
                        }
                        if let Some(m) = multi.as_ref() {
                            merge_stats(&mut total, m.stats().unwrap_or_default());
                        }
                        if let Some(n) = nine.as_ref() {
                            merge_stats(&mut total, n.stats().unwrap_or_default());
                        }
                        total
                    }
                    BotBackend::Hard { heads, multi, nine, .. } => {
                        let mut total = BTreeMap::new();
                        if let Some(h) = heads.as_ref() {
                            merge_stats(&mut total, h.stats());
                        }
                        if let Some(m) = multi.as_ref() {
                            merge_stats(&mut total, m.stats());
                        }
                        if let Some(n) = nine.as_ref() {
                            merge_stats(&mut total, n.stats());
                        }
                        total
                    }
                    _ => BTreeMap::new(),
                };
                let answer = json!({
                    "action": {"kind": action.kind.name(), "amount": action.amount},
                    "rng": rng.state(),
                    "probabilities": probs,
                    "strong": Value::Null,
                    "searched": false,
                    "entropy": Value::Null,
                    "actionCount": Value::Null,
                    "klToHuman": Value::Null,
                    "stats": stats,
                    "seconds": seconds,
                    "icm": meta,
                });
                return Ok(answer.to_string());
            }
        }

        let (mut action, probabilities, strong, searched, stats) = match &mut self.backend {
            BotBackend::Simple { bot, .. } => {
                let action = bot.act(&view, &mut rng).map_err(|e| e.to_string())?;
                (action, bot.last_probabilities(), bot.last_strong(), false, bot.stats().unwrap_or_default())
            }
            BotBackend::Medium { heads, multi, nine, multi_seats, nine_seats, .. } => {
                let chosen: &mut Box<dyn Bot> = if dealt == 2 {
                    heads.as_mut().ok_or("medium has no heads-up model")?
                } else if dealt <= *multi_seats
                    && let Some(m) = multi.as_mut()
                {
                    m
                } else if dealt <= *nine_seats
                    && let Some(n) = nine.as_mut()
                {
                    n
                } else {
                    return Err(format!("medium has no model for {dealt} players"));
                };
                let action = chosen.act(&view, &mut rng).map_err(|e| e.to_string())?;
                let probs = chosen.last_probabilities();
                let strong = chosen.last_strong();
                let mut total_stats = BTreeMap::new();
                if let Some(h) = heads.as_ref() {
                    merge_stats(&mut total_stats, h.stats().unwrap_or_default());
                }
                if let Some(m) = multi.as_ref() {
                    merge_stats(&mut total_stats, m.stats().unwrap_or_default());
                }
                if let Some(n) = nine.as_ref() {
                    merge_stats(&mut total_stats, n.stats().unwrap_or_default());
                }
                (action, probs, strong, false, total_stats)
            }
            BotBackend::Hard { heads, multi, nine, multi_seats, nine_seats } => {
                let (action, probs, searched) = if dealt == 2 {
                    let h = heads.as_mut().ok_or("hard has no heads-up model")?;
                    h.set_session(req.session);
                    let s = h.searches(&view);
                    let a = h.act(&view, &mut rng)?;
                    (a, h.last_probabilities(), s)
                } else if dealt <= *multi_seats
                    && let Some(m) = multi.as_mut()
                {
                    m.set_session(req.session);
                    let s = m.searches(&view);
                    let a = m.act(&view, &mut rng)?;
                    (a, m.last_probabilities(), s)
                } else if dealt <= *nine_seats
                    && let Some(n) = nine.as_mut()
                {
                    n.set_session(req.session);
                    let s = n.searches(&view);
                    let a = n.act(&view, &mut rng)?;
                    (a, n.last_probabilities(), s)
                } else {
                    return Err(format!("hard has no model for {dealt} players"));
                };
                let mut total_stats = BTreeMap::new();
                if let Some(h) = heads.as_ref() {
                    merge_stats(&mut total_stats, h.stats());
                }
                if let Some(m) = multi.as_ref() {
                    merge_stats(&mut total_stats, m.stats());
                }
                if let Some(n) = nine.as_ref() {
                    merge_stats(&mut total_stats, n.stats());
                }
                (action, probs, None, searched, total_stats)
            }
            BotBackend::Lifelike(_) => unreachable!("handled above"),
        };

        if let (Some(ctx), Some(style)) = (req.tournament.as_ref(), icm_style)
            && let Some((adj, meta)) = adjust_tournament_postflop(&view, ctx, style, action, &mut rng)?
        {
            action = adj;
            icm_meta = Some(meta);
        }

        let seconds = started.elapsed().as_secs_f64();
        let legal = view.legal.expect("a checked view has legal actions");
        if !legal.allows(&action) {
            return Err(format!("{} chose {action:?}, which the seat may not play", self.kind));
        }

        let mut answer = json!({
            "action": {"kind": action.kind.name(), "amount": action.amount},
            "rng": rng.state(),
            "probabilities": probabilities,
            "strong": strong,
            "searched": searched,
            "entropy": Value::Null,
            "actionCount": Value::Null,
            "klToHuman": Value::Null,
            "stats": stats,
            "seconds": seconds,
        });
        if let Some(meta) = icm_meta {
            answer["icm"] = json!(meta);
        }
        Ok(answer.to_string())
    }
}

fn format_seats(has_heads: bool, has_multi: bool, has_nine: bool, multi_seats: usize, nine_seats: usize) -> Vec<usize> {
    let mut seats = Vec::new();
    if has_heads {
        seats.push(2);
    }
    if has_multi || has_nine {
        let most = if has_nine { nine_seats.max(multi_seats) } else { multi_seats };
        for n in 3..=most {
            seats.push(n);
        }
    }
    seats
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

    #[test]
    fn served_lifelike_plays_hu_six_and_nine_with_personas_sessions_and_entropy() {
        let base = std::env::temp_dir().join(format!("rivermind-serve-lifelike-{}", std::process::id()));
        let hu_path = base.join("hu");
        let six_path = base.join("six");
        let nine_path = base.join("nine");
        synthetic_bundle(&hu_path, 0, "hu-m1", &[50, 100]).unwrap();
        synthetic_bundle(&six_path, 0, "6max-s1", &[50]).unwrap();
        crate::reference::synthetic_nine(&nine_path, &six_path, 0).unwrap();

        let prior = shared_human_prior().unwrap();
        assert_eq!(prior.feature_dim, crate::human_prior::FEATURE_DIM);
        assert_eq!(prior.num_actions, crate::human_prior::NUM_ACTIONS);

        let cfg = json!({
            "heads": hu_path.to_str().unwrap(),
            "multi": six_path.to_str().unwrap(),
            "nine": nine_path.to_str().unwrap(),
            "tau": RECOMMENDED_TAU,
        })
        .to_string();
        let mut served = ServedLifelike::open(&cfg).unwrap();
        let desc = served.describe();
        assert_eq!(desc["tau"], json!(RECOMMENDED_TAU));
        assert_eq!(desc["seats"], json!([2, 3, 4, 5, 6, 7, 8, 9]));

        let config = HandConfig::new(50, 100, 0).unwrap();
        let mut deals = PythonRandom::new(11);
        for &seat_count in &[2usize, 6, 9] {
            let deck = crate::fuzz::shuffled_deck(&mut deals);
            let stacks = vec![Some(10_000); seat_count];
            let mut state = start_hand(config, &stacks, 0, &deck).unwrap();
            let rng = PythonRandom::new(seat_count as u64 + 7);
            let mut words = rng.state();
            served.new_hand();

            let mut steps = 0;
            while !state.is_over() && steps < 40 {
                let seat = state.to_act.unwrap();
                let view = seat_view(&state, seat);
                let session = json!({
                    "seat_count": seat_count,
                    "seats": (0..seat_count).map(|s| json!({
                        "seat": s,
                        "hands_observed": 10,
                        "vpip": 0.45,
                        "vpip_confidence": 0.5,
                        "pfr": 0.30,
                        "pfr_confidence": 0.5,
                        "three_bet": 0.10,
                        "three_bet_confidence": 0.4,
                        "fold_to_cbet": 0.45,
                        "fold_to_cbet_confidence": 0.4,
                        "open_shove_rate": 0.02,
                        "open_shove_confidence": 0.3,
                        "consecutive_open_shoves": 0,
                        "rolling_open_shoves": 0,
                        "rolling_open_shove_opps": 5,
                        "recent_preflop_all_ins": 0,
                        "recent_shown_bluffs": 0.0,
                    })).collect::<Vec<_>>()
                });
                let request = json!({
                    "view": view_document(&view),
                    "rng": words,
                    "archetype": seat % 6,
                    "session": session,
                })
                .to_string();
                let answer: Value = serde_json::from_str(&served.act_json(&request).unwrap()).unwrap();
                let probs: Vec<f64> = serde_json::from_value(answer["probabilities"].clone()).unwrap();
                let sum: f64 = probs.iter().sum();
                assert!((sum - 1.0).abs() < 1e-6, "probs sum {sum}");
                let entropy = answer["entropy"].as_f64().unwrap();
                assert!(entropy.is_finite() && entropy >= 0.0, "bad entropy {entropy}");
                assert_eq!(answer["actionCount"].as_u64().unwrap() as usize, probs.len());
                words = serde_json::from_value(answer["rng"].clone()).unwrap();
                let kind = action_kind(answer["action"]["kind"].as_str().unwrap()).unwrap();
                let amount = answer["action"]["amount"].as_i64();
                let action = crate::state::Action { kind, amount };
                assert!(view.legal.unwrap().allows(&action));
                state = apply(&state, action).unwrap();
                steps += 1;
            }
            assert!(steps > 0);
        }

        // Also accepts `seed` instead of `rng`, string archetype id, and rejects malformed inputs.
        let deck: Vec<Card> = (0..52).collect();
        let state = start_hand(config, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        let good = view_document(&seat_view(&state, state.to_act.unwrap()));
        let seeded = json!({"view": good, "seed": 42, "archetype": "lag_action"}).to_string();
        assert!(served.act_json(&seeded).is_ok());
        assert!(served.act_json(&json!({"view": good, "seed": 42, "archetype": 9}).to_string()).is_err());
        assert!(served.act_json(&json!({"view": good}).to_string()).is_err());
        assert!(ServedLifelike::open(r#"{"heads": "/missing", "tau": -1}"#).is_err());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn search_opens_any_heads_up_bundle_and_no_multiway_one() {
        let base = std::env::temp_dir().join(format!("rivermind-serve-heads-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let v2 = base.join("hu-m2");
        let six = base.join("six");
        synthetic_bundle(&v2, 0, "hu-m2", &[50]).unwrap();
        synthetic_bundle(&six, 0, "6max-s1", &[50]).unwrap();
        assert!(shared_bundle(&v2).is_ok());
        assert!(shared_bundle(&six).err().unwrap().contains("is not a heads-up bundle"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn served_lifelike_plays_a_legacy_nine_on_its_own_six_seat_bundle() {
        // D-38: the six-seat champion moved on, and the legacy nine-seat model stays on the bundle it was trained on.
        let base = std::env::temp_dir().join(format!("rivermind-serve-nine-base-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let hu_path = base.join("hu");
        let six_old = base.join("six-old");
        let six_new = base.join("six-new");
        let nine_path = base.join("nine");
        synthetic_bundle(&hu_path, 0, "hu-m1", &[50]).unwrap();
        synthetic_bundle(&six_old, 0, "6max-s1", &[50]).unwrap();
        synthetic_bundle(&six_new, 1, "6max-s1", &[50]).unwrap();
        crate::reference::synthetic_nine(&nine_path, &six_old, 0).unwrap();
        let open = |base_path: Option<&Path>| {
            let mut cfg = json!({
                "heads": hu_path.to_str().unwrap(),
                "multi": six_new.to_str().unwrap(),
                "nine": nine_path.to_str().unwrap(),
            });
            if let Some(p) = base_path {
                cfg["nineBase"] = json!(p.to_str().unwrap());
            }
            ServedLifelike::open(&cfg.to_string())
        };
        // Over the new six-seat bundle the early table would play another graph: refused.
        assert!(open(None).err().unwrap().contains("builds on another six-seat bundle"));
        assert!(open(Some(&six_new)).is_err());
        let served = open(Some(&six_old)).unwrap();
        assert_eq!(served.describe()["seats"], json!([2, 3, 4, 5, 6, 7, 8, 9]));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn served_multiway_search_matches_direct_policy_across_v1_and_v2() {
        let base = std::env::temp_dir().join(format!("rivermind-serve-mw-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let six_v1 = base.join("6max-s1");
        let nine_v1 = base.join("9max-o1");
        let nine_v2 = base.join("9max-s2");
        synthetic_bundle(&six_v1, 0, "6max-s1", &[50, 100]).unwrap();
        crate::reference::synthetic_nine(&nine_v1, &six_v1, 0).unwrap();
        synthetic_bundle(&nine_v2, 0, "9max-s2", &[50]).unwrap();

        let fast_json = json!({
            "huRiverIterations": 16,
            "huTurnIterations": 6,
            "huTurnRivers": 2,
            "multiwayIterations": 80,
            "preflopShoveIterations": 80,
            "turn": true,
            "flop": true,
            "preflopUnequal": true,
        });
        let settings = multiway_settings_from(&fast_json.to_string()).unwrap();

        // Check bit-exact parity for 6-max v1, 9-max v1 (early table), and native 9-max v2.
        let cases = [
            (
                json!({"bundle": six_v1.to_str().unwrap(), "settings": fast_json}),
                shared_any_bundle(&six_v1).unwrap(),
                None,
                6usize,
            ),
            (
                json!({"bundle": six_v1.to_str().unwrap(), "nine": nine_v1.to_str().unwrap(), "settings": fast_json}),
                shared_any_bundle(&six_v1).unwrap(),
                Some(shared_early_table(&nine_v1).unwrap()),
                9usize,
            ),
            (
                json!({"bundle": nine_v2.to_str().unwrap(), "settings": fast_json}),
                shared_any_bundle(&nine_v2).unwrap(),
                None,
                9usize,
            ),
        ];

        let config = HandConfig::new(50, 100, 0).unwrap();
        for (cfg_val, bundle, early, seats) in cases {
            let mut served = ServedMultiwaySearch::open(&cfg_val.to_string()).unwrap();
            assert_eq!(served.describe()["max_seats"], json!(seats));
            let mut direct = MultiwaySearchPolicy::new(bundle, early, settings).unwrap();
            let mut deals = PythonRandom::new(200 + seats as u64);
            let mut rng = PythonRandom::new(33);
            let mut words = rng.state();

            for h in 0..4 {
                let deck = crate::fuzz::shuffled_deck(&mut deals);
                let mut stacks = vec![Some(10_000); seats];
                if h == 0 {
                    stacks[0] = Some(3_500);
                }
                let mut state = start_hand(config, &stacks, h % seats, &deck).unwrap();
                served.new_hand();
                direct.new_hand();
                while !state.is_over() {
                    let seat = state.to_act.unwrap();
                    let view = seat_view(&state, seat);
                    let req = json!({"view": view_document(&view), "rng": words}).to_string();
                    let ans: Value = serde_json::from_str(&served.act_json(&req).unwrap()).unwrap();
                    let action = direct.act(&view, &mut rng).unwrap();
                    assert_eq!(ans["action"]["kind"], action.kind.name());
                    assert_eq!(ans["action"]["amount"], json!(action.amount));
                    words = serde_json::from_value(ans["rng"].clone()).unwrap();
                    assert_eq!(words, rng.state());
                    assert_eq!(ans["probabilities"], json!(Bot::last_probabilities(&direct)));
                    state = apply(&state, action).unwrap();
                }
            }
        }

        // Validation errors.
        assert!(ServedMultiwaySearch::open(r#"{}"#).is_err());
        assert!(multiway_settings_from(r#"{"huRiverIterations": 0}"#).is_err());
        assert!(multiway_settings_from(r#"{"unknownField": 1}"#).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn served_search_and_multiway_forward_session_and_stay_static_without_it() {
        let base = std::env::temp_dir().join(format!("rivermind-serve-adapt-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let hu_dir = base.join("hu");
        let six_dir = base.join("six");
        synthetic_bundle(&hu_dir, 0, "hu-m1", &[50, 100]).unwrap();
        synthetic_bundle(&six_dir, 0, "6max-s1", &[50, 100]).unwrap();

        let mut hu_a = ServedSearch::open(&hu_dir, r#"{"iterations": 16}"#).unwrap();
        let mut hu_b = ServedSearch::open(&hu_dir, r#"{"iterations": 16}"#).unwrap();
        let mut mw_a = ServedMultiwaySearch::open(
            &json!({
                "bundle": six_dir.to_str().unwrap(),
                "settings": {"huRiverIterations": 16, "multiwayIterations": 40, "preflopShoveIterations": 40}
            })
            .to_string(),
        )
        .unwrap();
        let mut mw_b = ServedMultiwaySearch::open(
            &json!({
                "bundle": six_dir.to_str().unwrap(),
                "settings": {"huRiverIterations": 16, "multiwayIterations": 40, "preflopShoveIterations": 40}
            })
            .to_string(),
        )
        .unwrap();

        let config = HandConfig::new(50, 100, 0).unwrap();
        let deck: Vec<Card> = (0..52).collect();

        // 1. Omitted session vs empty fresh-table session must be byte-identical on HU and 6-max.
        let hu_state = start_hand(config, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        let hu_view = seat_view(&hu_state, hu_state.to_act.unwrap());
        let words = PythonRandom::new(77).state();
        let empty_hu_session = serde_json::to_value(crate::pikl::SessionTracker::for_table(2).snapshot(None)).unwrap();
        let strip_seconds = |raw: String| -> Value {
            let mut v: Value = serde_json::from_str(&raw).unwrap();
            v.as_object_mut().unwrap().remove("seconds");
            v
        };
        let req_omit = json!({"view": view_document(&hu_view), "rng": words}).to_string();
        let req_empty = json!({"view": view_document(&hu_view), "rng": words, "session": empty_hu_session}).to_string();
        assert_eq!(strip_seconds(hu_a.act_json(&req_omit).unwrap()), strip_seconds(hu_b.act_json(&req_empty).unwrap()));

        let mw_state = start_hand(config, &[Some(10_000); 6], 0, &deck).unwrap();
        let mw_view = seat_view(&mw_state, mw_state.to_act.unwrap());
        let empty_mw_session = serde_json::to_value(crate::pikl::SessionTracker::for_table(6).snapshot(None)).unwrap();
        let mw_omit = json!({"view": view_document(&mw_view), "rng": words}).to_string();
        let mw_empty = json!({"view": view_document(&mw_view), "rng": words, "session": empty_mw_session}).to_string();
        assert_eq!(strip_seconds(mw_a.act_json(&mw_omit).unwrap()), strip_seconds(mw_b.act_json(&mw_empty).unwrap()));

        // 2. Repeated-shover session must widen A9o calling probability facing a 100 bb open-shove.
        // Put A9o in BB (seat 1) and force SB (seat 0) to shove all-in.
        // HU deals alternating starting left of the button (BB = seat 1 gets indices 0, 2).
        let as_c = crate::cards::card("As").unwrap();
        let h9_c = crate::cards::card("9h").unwrap();
        let mut custom_deck = vec![as_c, crate::cards::card("2c").unwrap(), h9_c, crate::cards::card("7d").unwrap()];
        for c in 0..52u8 {
            if !custom_deck.contains(&c) {
                custom_deck.push(c);
            }
        }
        let mut st = start_hand(config, &[Some(10_000), Some(10_000)], 0, &custom_deck).unwrap();
        let sb_legal = crate::state::legal_actions(&st).unwrap();
        st = apply(&st, crate::state::Action { kind: ActionKind::Raise, amount: Some(sb_legal.max_to) }).unwrap();
        let bb_view = seat_view(&st, 1);
        assert_eq!(bb_view.hole_cards, Some([as_c, h9_c]));

        let mut shover_snap = crate::pikl::SessionTracker::for_table(2).snapshot(None);
        shover_snap.seats[0].hands_observed = 10;
        shover_snap.seats[0].vpip = 0.90;
        shover_snap.seats[0].vpip_confidence = 0.65;
        shover_snap.seats[0].pfr = 0.85;
        shover_snap.seats[0].pfr_confidence = 0.65;
        shover_snap.seats[0].open_shove_rate = 0.85;
        shover_snap.seats[0].open_shove_confidence = 0.70;
        shover_snap.seats[0].consecutive_open_shoves = 6;
        shover_snap.seats[0].consecutive_non_shoves = 0;
        shover_snap.seats[0].hmm_shove_prob = 0.99;
        shover_snap.seats[0].rolling_open_shoves = 6;
        shover_snap.seats[0].rolling_open_shove_opps = 6;
        shover_snap.seats[0].recent_preflop_all_ins = 6;
        let shover_session = serde_json::to_value(shover_snap).unwrap();

        hu_a.new_hand();
        hu_b.new_hand();
        let ans_static: Value = serde_json::from_str(
            &hu_a.act_json(&json!({"view": view_document(&bb_view), "rng": words}).to_string()).unwrap(),
        )
        .unwrap();
        let ans_adapt: Value = serde_json::from_str(
            &hu_b
                .act_json(
                    &json!({"view": view_document(&bb_view), "rng": words, "session": shover_session}).to_string(),
                )
                .unwrap(),
        )
        .unwrap();
        let p_call_static = ans_static["probabilities"][1].as_f64().unwrap();
        let p_call_adapt = ans_adapt["probabilities"][1].as_f64().unwrap();
        assert!(
            p_call_adapt > p_call_static + 0.05 || p_call_adapt > 0.85,
            "expected shover session to widen A9o call prob: static={p_call_static}, adapt={p_call_adapt}"
        );

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn shared_bundles_deduplicate_while_live_and_reclaim_on_drop() {
        let base = std::env::temp_dir().join(format!("rivermind-serve-arc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let hu_dir = base.join("hu");
        synthetic_bundle(&hu_dir, 0, "hu-m1", &[50]).unwrap();

        let first = shared_bundle(&hu_dir).unwrap();
        let second = shared_bundle(&hu_dir).unwrap();
        assert!(Arc::ptr_eq(&first, &second), "live bundle must be shared by Arc");
        let weak = Arc::downgrade(&first);

        // Opening a ServedSearch shares the exact same Arc without reopening or leaking.
        let served = ServedSearch::open(&hu_dir, "{}").unwrap();
        assert_eq!(weak.strong_count(), 3);
        drop(first);
        drop(second);
        assert_eq!(weak.strong_count(), 1);
        drop(served);
        assert_eq!(weak.strong_count(), 0, "bundle must drop once every handle is released");
        assert!(weak.upgrade().is_none());

        // Re-opening after drop loads cleanly and replaces the dead cache entry.
        let reopened = shared_bundle(&hu_dir).unwrap();
        assert_eq!(Arc::strong_count(&reopened), 1);
        drop(reopened);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn served_bot_and_coach_are_send() {
        fn assert_send<T: Send>() {}
        assert_send::<ServedBot>();
        assert_send::<ServedCoach>();
    }

    #[test]
    fn served_bot_matches_direct_reference_bots_seed_for_seed_across_2_6_and_9_seats() {
        let base = std::env::temp_dir().join(format!("rivermind-serve-unified-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let hu_dir = base.join("hu");
        let six_dir = base.join("six");
        let nine_v1_dir = base.join("nine-v1");
        let nine_v2_dir = base.join("nine-v2");
        synthetic_bundle(&hu_dir, 0, "hu-m1", &[50, 100]).unwrap();
        synthetic_bundle(&six_dir, 0, "6max-s1", &[50, 100]).unwrap();
        crate::reference::synthetic_nine(&nine_v1_dir, &six_dir, 0).unwrap();
        synthetic_bundle(&nine_v2_dir, 0, "9max-s2", &[50]).unwrap();

        let config = HandConfig::new(50, 100, 0).unwrap();

        // 1. All simple bots (`random`, `calling_station`, `min_bettor`, `shover`, `heuristic`, `heuristic_v1`)
        //    match direct `simple_bot` seed-for-seed across 2, 6, and 9 seats.
        for &kind in &["random", "calling_station", "min_bettor", "shover", "heuristic", "heuristic_v1"] {
            let mut served = ServedBot::open(&json!({"kind": kind}).to_string()).unwrap();
            assert_eq!(served.describe()["kind"], json!(kind));
            assert_eq!(served.describe()["seats"], json!([2, 3, 4, 5, 6, 7, 8, 9]));
            let mut direct = crate::simple::simple_bot(kind).unwrap();
            let mut deals = PythonRandom::new(100);
            for &seats in &[2usize, 6, 9] {
                let deck = crate::fuzz::shuffled_deck(&mut deals);
                let stacks = vec![Some(10_000); seats];
                let mut state = start_hand(config, &stacks, 0, &deck).unwrap();
                let mut rng = PythonRandom::new(42 + seats as u64);
                let mut words = rng.state();
                served.new_hand();
                direct.new_hand();
                let mut steps = 0;
                while !state.is_over() && steps < 60 {
                    let seat = state.to_act.unwrap();
                    let view = seat_view(&state, seat);
                    let req = json!({"view": view_document(&view), "rng": words}).to_string();
                    let ans: Value = serde_json::from_str(&served.act_json(&req).unwrap()).unwrap();
                    let action = direct.act(&view, &mut rng).unwrap();
                    assert_eq!(ans["action"]["kind"], action.kind.name(), "kind={kind} seats={seats}");
                    assert_eq!(ans["action"]["amount"], json!(action.amount), "kind={kind} seats={seats}");
                    words = serde_json::from_value(ans["rng"].clone()).unwrap();
                    assert_eq!(words, rng.state(), "rng drift kind={kind} seats={seats}");
                    state = apply(&state, action).unwrap();
                    steps += 1;
                }
                assert!(steps > 0);
            }
        }
        // `"easy"` alias resolves to `"heuristic"`.
        assert_eq!(ServedBot::open(r#"{"kind":"easy"}"#).unwrap().describe()["kind"], json!("heuristic"));

        // 2. Unified `hard` (blueprint mode) matches direct BlueprintPolicy (2), MultiwayPolicy (6),
        //    and both legacy 9max-o1 & native 9max-s2 (9) seed-for-seed.
        let hu_b = shared_bundle(&hu_dir).unwrap();
        let six_b = shared_any_bundle(&six_dir).unwrap();
        let nine_early = shared_early_table(&nine_v1_dir).unwrap();
        let nine_v2_b = shared_any_bundle(&nine_v2_dir).unwrap();

        let hard_cfg_v1 = json!({
            "kind": "hard",
            "heads": hu_dir.to_str().unwrap(),
            "multi": six_dir.to_str().unwrap(),
            "nine": nine_v1_dir.to_str().unwrap(),
        })
        .to_string();
        let mut served_hard = ServedBot::open(&hard_cfg_v1).unwrap();
        assert_eq!(served_hard.describe()["seats"], json!([2, 3, 4, 5, 6, 7, 8, 9]));
        let mut direct_hu = BlueprintPolicy::new(Arc::clone(&hu_b)).unwrap();
        let mut direct_six = MultiwayPolicy::new(Arc::clone(&six_b), None).unwrap();
        let mut direct_nine_v1 = MultiwayPolicy::new(Arc::clone(&six_b), Some(nine_early.clone())).unwrap();

        let mut deals = PythonRandom::new(505);
        for &seats in &[2usize, 6, 9] {
            for hand in 0..3 {
                let deck = crate::fuzz::shuffled_deck(&mut deals);
                let stacks = vec![Some(10_000); seats];
                let mut state = start_hand(config, &stacks, hand % seats, &deck).unwrap();
                let mut rng = PythonRandom::new(700 + hand as u64 + seats as u64);
                let mut words = rng.state();
                served_hard.new_hand();
                direct_hu.new_hand();
                direct_six.new_hand();
                direct_nine_v1.new_hand();
                while !state.is_over() {
                    let seat = state.to_act.unwrap();
                    let view = seat_view(&state, seat);
                    let req = json!({"view": view_document(&view), "rng": words}).to_string();
                    let ans: Value = serde_json::from_str(&served_hard.act_json(&req).unwrap()).unwrap();
                    let (action, probs) = match seats {
                        2 => (direct_hu.act(&view, &mut rng).unwrap(), Bot::last_probabilities(&direct_hu)),
                        6 => (direct_six.act(&view, &mut rng).unwrap(), Bot::last_probabilities(&direct_six)),
                        _ => (direct_nine_v1.act(&view, &mut rng).unwrap(), Bot::last_probabilities(&direct_nine_v1)),
                    };
                    assert_eq!(ans["action"]["kind"], action.kind.name());
                    assert_eq!(ans["action"]["amount"], json!(action.amount));
                    assert_eq!(ans["probabilities"], json!(probs));
                    assert_eq!(ans["searched"], json!(false));
                    words = serde_json::from_value(ans["rng"].clone()).unwrap();
                    assert_eq!(words, rng.state());
                    state = apply(&state, action).unwrap();
                }
            }
        }

        // Native 9max-s2 parity for `hard`.
        let mut served_hard_v2 =
            ServedBot::open(&json!({"kind": "hard", "nine": nine_v2_dir.to_str().unwrap()}).to_string()).unwrap();
        let mut direct_nine_v2 = MultiwayPolicy::new(Arc::clone(&nine_v2_b), None).unwrap();
        {
            let deck = crate::fuzz::shuffled_deck(&mut deals);
            let mut state = start_hand(config, &[Some(10_000); 9], 0, &deck).unwrap();
            let mut rng = PythonRandom::new(999);
            let mut words = rng.state();
            while !state.is_over() {
                let seat = state.to_act.unwrap();
                let view = seat_view(&state, seat);
                let req = json!({"view": view_document(&view), "rng": words}).to_string();
                let ans: Value = serde_json::from_str(&served_hard_v2.act_json(&req).unwrap()).unwrap();
                let action = direct_nine_v2.act(&view, &mut rng).unwrap();
                assert_eq!(ans["action"]["kind"], action.kind.name());
                assert_eq!(ans["action"]["amount"], json!(action.amount));
                words = serde_json::from_value(ans["rng"].clone()).unwrap();
                assert_eq!(words, rng.state());
                state = apply(&state, action).unwrap();
            }
        }

        // 3. Unified `hard` with HU search + multiway search matches direct SearchPolicy & MultiwaySearchPolicy.
        let hu_search_json = json!({"iterations": 16});
        let mw_search_json = json!({"huRiverIterations": 16, "multiwayIterations": 40, "preflopShoveIterations": 40});
        let mut served_hard_search = ServedBot::open(
            &json!({
                "kind": "hard",
                "heads": hu_dir.to_str().unwrap(),
                "multi": six_dir.to_str().unwrap(),
                "searchSettings": hu_search_json,
                "multiwaySearchSettings": mw_search_json,
            })
            .to_string(),
        )
        .unwrap();
        let mut direct_hu_s =
            SearchPolicy::new(Arc::clone(&hu_b), settings_from(&hu_search_json.to_string()).unwrap()).unwrap();
        let mut direct_six_s = MultiwaySearchPolicy::new(
            Arc::clone(&six_b),
            None,
            multiway_settings_from(&mw_search_json.to_string()).unwrap(),
        )
        .unwrap();
        for &seats in &[2usize, 6] {
            let deck = crate::fuzz::shuffled_deck(&mut deals);
            let mut state = start_hand(config, &vec![Some(10_000); seats], 0, &deck).unwrap();
            let mut rng = PythonRandom::new(1200 + seats as u64);
            let mut words = rng.state();
            served_hard_search.new_hand();
            direct_hu_s.new_hand();
            direct_six_s.new_hand();
            while !state.is_over() {
                let seat = state.to_act.unwrap();
                let view = seat_view(&state, seat);
                let req = json!({"view": view_document(&view), "rng": words}).to_string();
                let ans: Value = serde_json::from_str(&served_hard_search.act_json(&req).unwrap()).unwrap();
                let action = if seats == 2 {
                    direct_hu_s.act(&view, &mut rng).unwrap()
                } else {
                    direct_six_s.act(&view, &mut rng).unwrap()
                };
                assert_eq!(ans["action"]["kind"], action.kind.name());
                assert_eq!(ans["action"]["amount"], json!(action.amount));
                words = serde_json::from_value(ans["rng"].clone()).unwrap();
                assert_eq!(words, rng.state());
                state = apply(&state, action).unwrap();
            }
        }

        // 4. Unified `medium` (`CoherentMedium`) matches direct CoherentMedium across 2, 6, and 9 seats.
        let mut served_med = ServedBot::open(
            &json!({
                "kind": "medium",
                "heads": hu_dir.to_str().unwrap(),
                "multi": six_dir.to_str().unwrap(),
                "nine": nine_v1_dir.to_str().unwrap(),
            })
            .to_string(),
        )
        .unwrap();
        assert_eq!(served_med.describe()["bp_weight"], json!(MEDIUM_BP_WEIGHT));
        let mut direct_med_hu =
            CoherentMedium::new(Box::new(BlueprintPolicy::new(Arc::clone(&hu_b)).unwrap()), MEDIUM_BP_WEIGHT).unwrap();
        let mut direct_med_six =
            CoherentMedium::new(Box::new(MultiwayPolicy::new(Arc::clone(&six_b), None).unwrap()), MEDIUM_BP_WEIGHT)
                .unwrap();
        let mut direct_med_nine = CoherentMedium::new(
            Box::new(MultiwayPolicy::new(Arc::clone(&six_b), Some(nine_early)).unwrap()),
            MEDIUM_BP_WEIGHT,
        )
        .unwrap();
        for &seats in &[2usize, 6, 9] {
            let deck = crate::fuzz::shuffled_deck(&mut deals);
            let mut state = start_hand(config, &vec![Some(10_000); seats], 0, &deck).unwrap();
            let mut rng = PythonRandom::new(1500 + seats as u64);
            let mut words = rng.state();
            served_med.new_hand();
            direct_med_hu.new_hand();
            direct_med_six.new_hand();
            direct_med_nine.new_hand();
            while !state.is_over() {
                let seat = state.to_act.unwrap();
                let view = seat_view(&state, seat);
                let req = json!({"view": view_document(&view), "rng": words}).to_string();
                let ans: Value = serde_json::from_str(&served_med.act_json(&req).unwrap()).unwrap();
                let (action, strong, probs) = match seats {
                    2 => (
                        direct_med_hu.act(&view, &mut rng).unwrap(),
                        direct_med_hu.last_strong(),
                        direct_med_hu.last_probabilities(),
                    ),
                    6 => (
                        direct_med_six.act(&view, &mut rng).unwrap(),
                        direct_med_six.last_strong(),
                        direct_med_six.last_probabilities(),
                    ),
                    _ => (
                        direct_med_nine.act(&view, &mut rng).unwrap(),
                        direct_med_nine.last_strong(),
                        direct_med_nine.last_probabilities(),
                    ),
                };
                assert_eq!(ans["action"]["kind"], action.kind.name());
                assert_eq!(ans["action"]["amount"], json!(action.amount));
                assert_eq!(ans["strong"], json!(strong));
                assert_eq!(ans["probabilities"], json!(probs));
                words = serde_json::from_value(ans["rng"].clone()).unwrap();
                assert_eq!(words, rng.state());
                state = apply(&state, action).unwrap();
            }
        }

        // 5. Unified `lifelike` matches direct `ServedLifelike` with personas.
        let mut served_ll = ServedBot::open(
            &json!({
                "kind": "lifelike",
                "heads": hu_dir.to_str().unwrap(),
                "multi": six_dir.to_str().unwrap(),
                "nine": nine_v1_dir.to_str().unwrap(),
            })
            .to_string(),
        )
        .unwrap();
        let mut direct_ll = ServedLifelike::open(
            &json!({
                "heads": hu_dir.to_str().unwrap(),
                "multi": six_dir.to_str().unwrap(),
                "nine": nine_v1_dir.to_str().unwrap(),
            })
            .to_string(),
        )
        .unwrap();
        let deck = crate::fuzz::shuffled_deck(&mut deals);
        let state = start_hand(config, &[Some(10_000); 6], 0, &deck).unwrap();
        let view = seat_view(&state, state.to_act.unwrap());
        let req = json!({"view": view_document(&view), "seed": 77, "archetype": 2}).to_string();
        let a1: Value = serde_json::from_str(&served_ll.act_json(&req).unwrap()).unwrap();
        let a2: Value = serde_json::from_str(&direct_ll.act_json(&req).unwrap()).unwrap();
        assert_eq!(a1["action"], a2["action"]);
        assert_eq!(a1["rng"], a2["rng"]);
        assert_eq!(a1["probabilities"], a2["probabilities"]);
        assert_eq!(a1["entropy"], a2["entropy"]);

        // 6. Validation errors.
        assert!(ServedBot::open(r#"{"kind":"unknown"}"#).is_err());
        assert!(ServedBot::open(r#"{"kind":"hard"}"#).is_err());
        assert!(ServedBot::open(r#"{"kind":"medium","bpWeight":2.0}"#).is_err());
        assert!(ServedBot::open(r#"{"kind":"lifelike"}"#).is_err());

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn served_bot_tournament_context_adjusts_short_stack_bubbles_and_preserves_cash_parity() {
        let base = std::env::temp_dir().join(format!("rivermind-serve-icm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let hu_dir = base.join("hu");
        let six_dir = base.join("six");
        synthetic_bundle(&hu_dir, 0, "hu-m1", &[50, 100]).unwrap();
        synthetic_bundle(&six_dir, 0, "6max-s1", &[50, 100]).unwrap();

        let config = HandConfig::new(50, 100, 12).unwrap();
        let stacks = [Some(6000), Some(1500), Some(1500), Some(500)];
        let deck: Vec<Card> = (0..52).collect();
        let st = start_hand(config, &stacks, 0, &deck).unwrap();
        let seat = st.to_act.unwrap();
        let view = seat_view(&st, seat);
        let words = PythonRandom::new(99).state();

        let tournament = json!({
            "payouts": [50.0, 30.0, 20.0],
            "tableStacks": [6000, 1500, 1500, 500],
            "averageStack": 2375,
            "ante": 12,
        });
        let tournament_snake = json!({
            "payouts": [50.0, 30.0, 20.0],
            "table_stacks": [6000, 1500, 1500, 500],
            "average_stack": 2375,
            "ante": 12,
        });

        for kind in ["hard", "medium", "lifelike"] {
            let mut bot_cash = ServedBot::open(
                &json!({
                    "kind": kind,
                    "heads": hu_dir.to_str().unwrap(),
                    "multi": six_dir.to_str().unwrap(),
                })
                .to_string(),
            )
            .unwrap();
            let mut bot_tourn = ServedBot::open(
                &json!({
                    "kind": kind,
                    "heads": hu_dir.to_str().unwrap(),
                    "multi": six_dir.to_str().unwrap(),
                })
                .to_string(),
            )
            .unwrap();

            // Cash request (omitted tournament) emits no "icm" field and matches null tournament identically.
            let req_omit = json!({"view": view_document(&view), "rng": words}).to_string();
            let req_null = json!({"view": view_document(&view), "rng": words, "tournament": Value::Null}).to_string();
            let a_omit: Value = serde_json::from_str(&bot_cash.act_json(&req_omit).unwrap()).unwrap();
            let a_null: Value = serde_json::from_str(&bot_tourn.act_json(&req_null).unwrap()).unwrap();
            assert!(a_omit.get("icm").is_none());
            assert_eq!(a_omit["action"], a_null["action"]);
            assert_eq!(a_omit["rng"], a_null["rng"]);

            // Tournament request activates ICM short-stack solver and accepts both camelCase and snake_case aliases.
            let req_t = json!({"view": view_document(&view), "rng": words, "tournament": tournament}).to_string();
            let req_ts =
                json!({"view": view_document(&view), "rng": words, "tournament": tournament_snake}).to_string();
            let a_t: Value = serde_json::from_str(&bot_tourn.act_json(&req_t).unwrap()).unwrap();
            let a_ts: Value = serde_json::from_str(&bot_tourn.act_json(&req_ts).unwrap()).unwrap();
            assert_eq!(a_t["icm"]["applied"], json!(true), "{kind}: {a_t}");
            assert_eq!(a_t["action"], a_ts["action"]);
            assert_eq!(a_t["icm"], a_ts["icm"]);

            // Invalid negative payout is rejected cleanly.
            let bad = json!({
                "view": view_document(&view),
                "rng": words,
                "tournament": {"payouts": [-10.0], "tableStacks": [6000, 1500, 1500, 500], "ante": 12}
            })
            .to_string();
            assert!(bot_tourn.act_json(&bad).is_err());
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn shared_value_nets_deduplicate_reclaim_and_reject_tampering() {
        let base = std::env::temp_dir().join(format!("rivermind-serve-vnet-arc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let net_path = base.join("value-net.json");
        let flop_path = base.join("flop-value-net.json");
        let river_net = ValueNet::new(&[16], 7);
        river_net.save(&net_path).unwrap();
        let flop_net = ValueNet::new_flop(&[16], 9);
        flop_net.save(&flop_path).unwrap();
        let digest = sha256_file(&net_path).unwrap();
        let flop_digest = sha256_file(&flop_path).unwrap();

        // Shared Arc deduplication while live.
        let (first, sha1) = shared_value_net(&net_path, Some(&digest)).unwrap();
        let (second, sha2) = shared_value_net(&net_path, None).unwrap();
        assert_eq!(sha1, digest);
        assert_eq!(sha2, digest);
        assert!(Arc::ptr_eq(&first, &second), "live value net must be shared by Arc");
        let weak = Arc::downgrade(&first);

        // Tampered digest is rejected immediately.
        let bad_digest = "0".repeat(64);
        let err = shared_value_net(&net_path, Some(&bad_digest)).unwrap_err();
        assert!(err.contains("SHA-256 mismatch"), "{err}");

        // Wrong network kind is rejected.
        assert!(shared_value_net(&flop_path, Some(&flop_digest)).is_err());
        assert!(shared_flop_value_net(&net_path, Some(&digest)).is_err());
        let (flop_arc, fsha) = shared_flop_value_net(&flop_path, Some(&flop_digest)).unwrap();
        assert_eq!(fsha, flop_digest);
        drop(flop_arc);

        // Automatic reclamation on drop.
        drop(first);
        drop(second);
        assert_eq!(weak.strong_count(), 0, "value net must drop once every handle is released");
        assert!(weak.upgrade().is_none());

        // On-disk tampering after initial load is detected even against original digest.
        let mut altered = std::fs::read_to_string(&net_path).unwrap();
        altered.push(' ');
        std::fs::write(&net_path, altered).unwrap();
        assert!(shared_value_net(&net_path, Some(&digest)).unwrap_err().contains("SHA-256 mismatch"));

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn served_search_and_bot_with_value_net_match_direct_and_timeout_draw_for_draw() {
        let base = std::env::temp_dir().join(format!("rivermind-serve-vnet-play-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let path = synthetic();
        let net_path = base.join("value-net.json");
        let net = ValueNet::new(&[16], 13);
        let expected_params = net.parameters();
        net.save(&net_path).unwrap();
        let digest = sha256_file(&net_path).unwrap();

        // Missing valueNet when valueNetSha256 is set, or wrong digest, must be refused.
        assert!(ServedSearch::open(&path, &json!({"valueNetSha256": digest}).to_string()).is_err());
        assert!(
            ServedSearch::open(
                &path,
                &json!({"turn": true, "valueNet": net_path.to_str().unwrap(), "valueNetSha256": "0".repeat(64)})
                    .to_string()
            )
            .is_err()
        );

        let settings_val = json!({
            "iterations": 20,
            "turn": true,
            "turnIterations": 6,
            "riversPerIteration": 2,
            "carry": "both",
            "turnSizes": "search-turn",
            "valueNet": net_path.to_str().unwrap(),
            "valueNetSha256": digest,
        });
        let settings_str = settings_val.to_string();

        let mut served_search = ServedSearch::open(&path, &settings_str).unwrap();
        let mut served_bot = ServedBot::open(
            &json!({
                "kind": "hard",
                "heads": path.to_str().unwrap(),
                "searchSettings": settings_val,
            })
            .to_string(),
        )
        .unwrap();

        // Describe includes value_net metadata when attached, and omits it on river-only search.
        let desc = served_search.describe();
        assert_eq!(desc["value_net"]["format"], json!(crate::pbs::NET_FORMAT));
        assert_eq!(desc["value_net"]["parameters"], json!(expected_params));
        assert_eq!(desc["value_net"]["sha256"], json!(digest));
        let bot_desc = served_bot.describe();
        assert_eq!(bot_desc["search"]["value_net"], desc["value_net"]);
        let river_only = ServedSearch::open(&path, r#"{"iterations": 20}"#).unwrap();
        assert!(river_only.describe().get("value_net").is_none());

        // Bit-exact parity against direct SearchPolicy with value_net attached.
        let mut direct =
            SearchPolicy::new(shared_bundle(&path).unwrap(), settings_from(&settings_str).unwrap()).unwrap();
        direct.value_net = Some(shared_value_net(&net_path, Some(&digest)).unwrap().0);

        let config = HandConfig::new(50, 100, 0).unwrap();
        let mut deals = PythonRandom::new(23);
        let mut turn_searched = 0u64;
        for hand in 0..30 {
            let deck = crate::fuzz::shuffled_deck(&mut deals);
            let stacks = [Some(10_000), Some(10_000)];
            let mut state = start_hand(config, &stacks, hand % 2, &deck).unwrap();
            let mut rng_direct = PythonRandom::new(100 + hand as u64);
            let mut words_s = rng_direct.state();
            let mut words_b = rng_direct.state();
            served_search.new_hand();
            served_bot.new_hand();
            direct.new_hand();
            while !state.is_over() {
                let seat = state.to_act.unwrap();
                let view = seat_view(&state, seat);
                let req_s = json!({"view": view_document(&view), "rng": words_s}).to_string();
                let req_b = json!({"view": view_document(&view), "rng": words_b}).to_string();
                let ans_s: Value = serde_json::from_str(&served_search.act_json(&req_s).unwrap()).unwrap();
                let ans_b: Value = serde_json::from_str(&served_bot.act_json(&req_b).unwrap()).unwrap();
                let action = direct.act(&view, &mut rng_direct).unwrap();
                assert_eq!(ans_s["action"]["kind"], action.kind.name());
                assert_eq!(ans_s["action"]["amount"], json!(action.amount));
                assert_eq!(ans_b["action"], ans_s["action"]);
                words_s = serde_json::from_value(ans_s["rng"].clone()).unwrap();
                words_b = serde_json::from_value(ans_b["rng"].clone()).unwrap();
                assert_eq!(words_s, rng_direct.state());
                assert_eq!(words_b, rng_direct.state());
                assert_eq!(ans_s["probabilities"], json!(Bot::last_probabilities(&direct)));
                assert_eq!(ans_b["probabilities"], ans_s["probabilities"]);
                state = apply(&state, action).unwrap();
            }
            turn_searched = Bot::stats(&direct).unwrap().get("turn_searched").copied().unwrap_or(0);
        }
        assert!(turn_searched > 0, "expected turn searches with value net");

        // Draw-for-draw blueprint fallback on 0 ms timeout (exact action AND RNG words).
        let mut tight_val = settings_val.clone();
        tight_val["timeLimitMs"] = json!(0);
        let mut tight_search = ServedSearch::open(&path, &tight_val.to_string()).unwrap();
        let mut tight_bot = ServedBot::open(
            &json!({
                "kind": "hard",
                "heads": path.to_str().unwrap(),
                "searchSettings": tight_val,
            })
            .to_string(),
        )
        .unwrap();
        let mut bp = BlueprintPolicy::new(shared_bundle(&path).unwrap()).unwrap();
        let mut deals2 = PythonRandom::new(41);
        let mut timed_out_s = 0u64;
        let mut timed_out_b = 0u64;
        for hand in 0..35 {
            let deck = crate::fuzz::shuffled_deck(&mut deals2);
            let mut state = start_hand(config, &[Some(10_000), Some(10_000)], hand % 2, &deck).unwrap();
            let mut rng_bp = PythonRandom::new(500 + hand as u64);
            let mut words_s = rng_bp.state();
            let mut words_b = rng_bp.state();
            tight_search.new_hand();
            tight_bot.new_hand();
            bp.new_hand();
            while !state.is_over() {
                let seat = state.to_act.unwrap();
                let view = seat_view(&state, seat);
                let expected = bp.act(&view, &mut rng_bp).unwrap();
                let req_s = json!({"view": view_document(&view), "rng": words_s}).to_string();
                let req_b = json!({"view": view_document(&view), "rng": words_b}).to_string();
                let ans_s: Value = serde_json::from_str(&tight_search.act_json(&req_s).unwrap()).unwrap();
                let ans_b: Value = serde_json::from_str(&tight_bot.act_json(&req_b).unwrap()).unwrap();
                assert_eq!(ans_s["action"]["kind"], expected.kind.name());
                assert_eq!(ans_s["action"]["amount"], json!(expected.amount));
                assert_eq!(ans_b["action"], ans_s["action"]);
                words_s = serde_json::from_value(ans_s["rng"].clone()).unwrap();
                words_b = serde_json::from_value(ans_b["rng"].clone()).unwrap();
                assert_eq!(words_s, rng_bp.state(), "ServedSearch timeout must match blueprint RNG draws");
                assert_eq!(words_b, rng_bp.state(), "ServedBot timeout must match blueprint RNG draws");
                timed_out_s = ans_s["stats"]["timed_out"].as_u64().unwrap_or(0);
                timed_out_b = ans_b["stats"]["timed_out"].as_u64().unwrap_or(0);
                assert_eq!(ans_s["stats"]["turn_searched"].as_u64().unwrap_or(0), 0);
                assert_eq!(ans_b["stats"]["turn_searched"].as_u64().unwrap_or(0), 0);
                state = apply(&state, expected).unwrap();
            }
        }
        assert!(timed_out_s > 0 && timed_out_b > 0, "expected 0 ms timeout fallbacks");

        let _ = std::fs::remove_dir_all(&base);
    }
}
