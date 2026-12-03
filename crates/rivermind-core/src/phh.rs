//! Pure-Rust Poker Hand History (PHH) parser and replay engine (P10.1, D-32).
//!
//! Ingests openly licensed `.phh` (single-hand TOML) and `.phhs` (multi-hand
//! sectioned TOML) files from the University of Toronto PHH dataset
//! (`uoftcprg/phh-dataset`, Zenodo CC-BY-4.0 DOI `10.5281/zenodo.13997158`)
//! without Python.
//!
//! Only No-Limit Texas Hold'em (`variant = "NT"`) hands with 2 to 9 seats and
//! finite positive blinds and stacks are replayed. Each player decision yields
//! an exact [`SeatView`] plus metadata (player name, hole-card provenance,
//! effective stack in big blinds, and the concrete [`Action`] taken) so that:
//! - macro reference profiles can be computed over millions of hands even when
//!   non-showdown hole cards are hidden (`????`),
//! - the behavioral prior [`crate::human_prior`] extracts features from the
//!   exact same [`SeatView`] representation used by live bots, and
//! - existing CFR blueprints can be scored directly on held-out human decisions.

use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::cards::{self, Card};
use crate::evaluator::evaluate;
use crate::state::{Action, ActionKind, ActionRecord, HandConfig, LegalActions, Post, PostKind, Street};
use crate::view::SeatView;

/// A numeric value in a PHH TOML array (either integer or float, possibly `inf`).
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Num {
    Int(i64),
    Float(f64),
}

impl Num {
    pub fn as_f64(&self) -> f64 {
        match *self {
            Num::Int(v) => v as f64,
            Num::Float(v) => v,
        }
    }
}

/// Raw fields of one PHH hand parsed via `toml`.
#[derive(Clone, Debug, Deserialize)]
pub struct RawPhhHand {
    pub variant: String,
    #[serde(default)]
    pub ante_trimming_status: Option<bool>,
    #[serde(default)]
    pub antes: Vec<Num>,
    #[serde(default)]
    pub blinds_or_straddles: Vec<Num>,
    #[serde(default)]
    pub min_bet: Option<Num>,
    #[serde(default)]
    pub starting_stacks: Vec<Num>,
    #[serde(default)]
    pub actions: Vec<String>,
    #[serde(default)]
    pub players: Vec<String>,
    #[serde(default)]
    pub finishing_stacks: Vec<Num>,
    #[serde(default)]
    pub winnings: Vec<Num>,
    #[serde(default)]
    pub event: Option<String>,
    #[serde(default)]
    pub year: Option<i64>,
    #[serde(default)]
    pub month: Option<i64>,
    #[serde(default)]
    pub day: Option<i64>,
}

/// A parsed PHH action token from the `actions` array.
#[derive(Clone, Debug, PartialEq)]
pub enum PhhEvent {
    /// Deal hole cards to 0-based seat `seat`: `Some([c0, c1])` or `None` for `????`.
    DealHole { seat: usize, cards: Option<[Card; 2]> },
    /// Deal community board cards (flop = 3, turn = 1, river = 1).
    DealBoard { cards: Vec<Card> },
    /// Fold by 0-based seat.
    Fold { seat: usize },
    /// Check or call by 0-based seat.
    CheckCall { seat: usize },
    /// Complete, bet, or raise to `amount` (in raw PHH currency units) by 0-based seat.
    BetRaiseTo { seat: usize, amount: f64 },
    /// Show or muck cards at showdown (`Some([c0, c1])` when shown, `None` when mucked).
    ShowMuck { seat: usize, cards: Option<[Card; 2]> },
    /// Other non-betting PHH events (e.g. `sd` stand pat/discard, `pb` post bring-in).
    Other,
}

/// Reason a PHH hand was skipped during ingestion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    NonNlhVariant,
    InvalidSeatCount,
    InvalidBlinds,
    NonFiniteOrZeroStacks,
    MalformedAction,
    InconsistentState,
}

/// Seat-count format bucket for human macro profiles and modeling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SeatFormat {
    HeadsUp = 0,
    SixMax = 1,
    NineMax = 2,
}

impl SeatFormat {
    pub const ALL: [SeatFormat; 3] = [SeatFormat::HeadsUp, SeatFormat::SixMax, SeatFormat::NineMax];

    pub fn from_seats(n: usize) -> Option<Self> {
        match n {
            2 => Some(Self::HeadsUp),
            3..=6 => Some(Self::SixMax),
            7..=9 => Some(Self::NineMax),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::HeadsUp => "hu",
            Self::SixMax => "6max",
            Self::NineMax => "9max",
        }
    }
}

/// Effective stack-depth bucket (in big blinds).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum DepthBucket {
    /// Short stack (~40 bb target: <= 65 bb).
    Short40 = 0,
    /// Standard cash stack (~100 bb target: > 65 bb and <= 145 bb).
    Mid100 = 1,
    /// Deep stack (~200 bb target: > 145 bb).
    Deep200 = 2,
}

impl DepthBucket {
    pub const ALL: [DepthBucket; 3] = [DepthBucket::Short40, DepthBucket::Mid100, DepthBucket::Deep200];

    pub fn from_bb(eff_bb: f64) -> Self {
        if eff_bb <= 65.0 {
            Self::Short40
        } else if eff_bb <= 145.0 {
            Self::Mid100
        } else {
            Self::Deep200
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Short40 => "40bb",
            Self::Mid100 => "100bb",
            Self::Deep200 => "200bb",
        }
    }
}

/// How the acting seat's hole cards were obtained for a decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CardSource {
    /// Cards were hidden (`????`) and never revealed.
    Unknown,
    /// Cards were explicitly dealt in `d dh` (zero showdown selection bias, e.g. Pluribus/WSOP).
    Dealt,
    /// Cards were hidden at deal time and back-propagated from `sm` at showdown.
    ShowdownRevealed,
}

/// One replayed player decision extracted from a PHH hand.
#[derive(Clone, Debug)]
pub struct PhhDecision {
    pub seat: usize,
    pub player: String,
    pub format: SeatFormat,
    pub depth_bucket: DepthBucket,
    pub effective_stack_bb: f64,
    pub card_source: CardSource,
    pub view: SeatView,
    pub action: Action,
    pub all_in: bool,
    /// Number of limpers before this action on preflop (only meaningful on preflop).
    pub preflop_limpers: u8,
    /// Preflop raise count prior to this action (0 = unopened/limped, 1 = facing open, 2 = facing 3-bet...).
    pub preflop_raises_before: u8,
    /// Whether this seat was the last preflop aggressor.
    pub is_preflop_aggressor: bool,
    /// Whether this seat already checked on the current street (check-raise opportunity).
    pub checked_earlier_this_street: bool,
    /// Pot size in integer chips immediately before this action.
    pub pot_before: i64,
    /// Chips to call immediately before this action.
    pub to_call: i64,
}

/// Per-seat summary of one replayed PHH hand (for unbiased macro stats & player clustering).
#[derive(Clone, Debug)]
pub struct SeatHandSummary {
    pub seat: usize,
    pub player: String,
    pub starting_stack_bb: f64,
    pub vpip: bool,
    pub pfr: bool,
    pub limped: bool,
    pub open_shoved: bool,
    pub three_bet_opp: bool,
    pub three_bet: bool,
    pub four_bet_opp: bool,
    pub four_bet: bool,
    pub saw_flop: bool,
    pub cbet_opp: bool,
    pub cbet: bool,
    pub check_raise_opp: bool,
    pub check_raise: bool,
    pub went_to_showdown: bool,
    pub won_at_showdown: Option<bool>,
    pub postflop_bets_raises: u32,
    pub postflop_calls: u32,
}

/// Complete replay output for one NLH PHH hand.
#[derive(Clone, Debug)]
pub struct ReplayedHand {
    pub num_seats: usize,
    pub format: SeatFormat,
    pub depth_bucket: DepthBucket,
    pub effective_stack_bb: f64,
    pub big_blind: i64,
    pub decisions: Vec<PhhDecision>,
    pub seat_summaries: Vec<SeatHandSummary>,
}

/// Parse a `p<1-based>` player designator into a 0-based seat index.
fn parse_player_idx(tok: &str) -> Option<usize> {
    let rest = tok.strip_prefix('p')?;
    let one_based: usize = rest.parse().ok()?;
    one_based.checked_sub(1)
}

/// Parse two hole cards or `????` (unknown).
fn parse_hole_cards(tok: &str) -> Option<Option<[Card; 2]>> {
    if tok == "????" || tok == "??" {
        return Some(None);
    }
    let parsed = cards::cards(tok)?;
    if parsed.len() == 2 && parsed[0] != parsed[1] { Some(Some([parsed[0], parsed[1]])) } else { None }
}

/// Parse one PHH action string such as `"p3 cbr 250"`, `"d dh p1 AsKd"`, `"d db 9hTsJh"`.
pub fn parse_action_token(raw: &str) -> Option<PhhEvent> {
    let mut parts = raw.split_whitespace();
    let first = parts.next()?;
    if first == "d" {
        let kind = parts.next()?;
        match kind {
            "dh" => {
                let seat = parse_player_idx(parts.next()?)?;
                let cards_tok = parts.next()?;
                let hole = parse_hole_cards(cards_tok)?;
                Some(PhhEvent::DealHole { seat, cards: hole })
            }
            "db" => {
                let cards_tok = parts.next()?;
                let board = cards::cards(cards_tok)?;
                if board.is_empty() || board.len() > 5 {
                    return None;
                }
                Some(PhhEvent::DealBoard { cards: board })
            }
            _ => Some(PhhEvent::Other),
        }
    } else if let Some(seat) = parse_player_idx(first) {
        let kind = parts.next()?;
        match kind {
            "f" => Some(PhhEvent::Fold { seat }),
            "cc" => Some(PhhEvent::CheckCall { seat }),
            "cbr" => {
                let amt_tok = parts.next()?;
                let amount: f64 = amt_tok.parse().ok()?;
                if !amount.is_finite() || amount < 0.0 {
                    return None;
                }
                Some(PhhEvent::BetRaiseTo { seat, amount })
            }
            "sm" => {
                let cards = match parts.next() {
                    None => None,
                    Some(tok) => parse_hole_cards(tok).unwrap_or(None),
                };
                Some(PhhEvent::ShowMuck { seat, cards })
            }
            _ => Some(PhhEvent::Other),
        }
    } else {
        None
    }
}

/// Parse one single-hand `.phh` TOML document using the `toml` crate.
pub fn parse_phh_str(text: &str) -> Result<RawPhhHand, String> {
    toml::from_str::<RawPhhHand>(text).map_err(|e| format!("invalid PHH TOML: {e}"))
}

/// Stream-parse a `.phhs` multi-hand file (sections `[1]`, `[2]`, ...) calling `f` for each hand.
///
/// Each section is parsed with `toml::from_str` after stripping its `[section]`
/// header so memory stays O(1) even on multi-gigabyte HandHQ `.phhs` archives.
pub fn stream_phhs_reader<R: BufRead, F>(reader: R, mut on_hand: F) -> Result<usize, String>
where
    F: FnMut(RawPhhHand),
{
    let mut section = String::with_capacity(1024);
    let mut count = 0usize;
    let mut in_section = false;

    let flush = |buf: &mut String, count: &mut usize, cb: &mut F| {
        if buf.trim().is_empty() {
            buf.clear();
            return;
        }
        if let Ok(hand) = toml::from_str::<RawPhhHand>(buf) {
            cb(hand);
            *count += 1;
        }
        buf.clear();
    };

    for line_res in reader.lines() {
        let line = line_res.map_err(|e| format!("read error: {e}"))?;
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') && !trimmed.starts_with("[[") {
            if in_section {
                flush(&mut section, &mut count, &mut on_hand);
            }
            in_section = true;
            continue;
        }
        if !in_section && !trimmed.is_empty() && !trimmed.starts_with('#') {
            // Bare single-hand content without a section header.
            in_section = true;
        }
        if in_section {
            section.push_str(&line);
            section.push('\n');
        }
    }
    if in_section {
        flush(&mut section, &mut count, &mut on_hand);
    }
    Ok(count)
}

/// Recursively collect all `.phh` and `.phhs` files under `root` in deterministic sorted order.
pub fn collect_phh_files(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    if root.is_file() {
        out.push(root.to_path_buf());
        return Ok(out);
    }
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let entries = fs::read_dir(&dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
        let mut children: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        children.sort();
        for path in children {
            if path.is_dir() {
                stack.push(path);
            } else if let Some(ext) = path.extension().and_then(|e| e.to_str())
                && (ext == "phh" || ext == "phhs")
            {
                out.push(path);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// Stream every hand from a single `.phh` or `.phhs` file.
pub fn stream_phh_file<F>(path: &Path, mut on_hand: F) -> Result<usize, String>
where
    F: FnMut(RawPhhHand),
{
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if ext == "phhs" {
        let file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
        stream_phhs_reader(BufReader::with_capacity(64 * 1024, file), on_hand)
    } else {
        let text = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        match parse_phh_str(&text) {
            Ok(hand) => {
                on_hand(hand);
                Ok(1)
            }
            Err(e) => Err(format!("{}: {e}", path.display())),
        }
    }
}

/// Compute a deterministic integer scale factor (1, 2, 100, or 200) so all
/// currency values convert cleanly into whole chips with `big_blind >= 2`.
fn choose_chip_scale(values: &[f64], raw_bb: f64) -> f64 {
    let has_fraction = values.iter().any(|&v| v.is_finite() && (v - v.round()).abs() > 1e-6);
    let base = if has_fraction { 100.0 } else { 1.0 };
    if (raw_bb * base).round() < 2.0 { base * 2.0 } else { base }
}

fn to_chips(v: f64, scale: f64) -> i64 {
    (v * scale).round() as i64
}

/// Replay a parsed PHH hand into structured decisions and unbiased per-seat summaries.
///
/// If `exclude_players` contains a player name (e.g. `"Pluribus"`), that seat's
/// actions still advance the hand state faithfully, while its decisions and
/// seat summary are omitted from the returned vectors.
pub fn replay_hand(raw: &RawPhhHand, exclude_players: &[&str]) -> Result<ReplayedHand, SkipReason> {
    if raw.variant != "NT" {
        return Err(SkipReason::NonNlhVariant);
    }
    let n = raw.starting_stacks.len();
    let format = SeatFormat::from_seats(n).ok_or(SkipReason::InvalidSeatCount)?;

    let stacks_f: Vec<f64> = raw.starting_stacks.iter().map(Num::as_f64).collect();
    if stacks_f.iter().any(|&s| !s.is_finite() || s <= 0.0) {
        return Err(SkipReason::NonFiniteOrZeroStacks);
    }

    let blinds_f: Vec<f64> = if raw.blinds_or_straddles.len() == n {
        raw.blinds_or_straddles.iter().map(Num::as_f64).collect()
    } else {
        return Err(SkipReason::InvalidBlinds);
    };
    if blinds_f.iter().any(|&b| !b.is_finite() || b < 0.0) {
        return Err(SkipReason::InvalidBlinds);
    }

    let antes_f: Vec<f64> = if raw.antes.len() == n {
        raw.antes.iter().map(Num::as_f64).collect()
    } else if raw.antes.is_empty() {
        vec![0.0; n]
    } else {
        return Err(SkipReason::InvalidBlinds);
    };
    if antes_f.iter().any(|&a| !a.is_finite() || a < 0.0) {
        return Err(SkipReason::InvalidBlinds);
    }

    // Parse all action strings up front so we can validate syntax, find showdown
    // cards for back-propagation, and determine the chip scale accurately.
    let mut events = Vec::with_capacity(raw.actions.len());
    let mut sample_nums = Vec::with_capacity(n * 3 + 8);
    sample_nums.extend_from_slice(&stacks_f);
    sample_nums.extend_from_slice(&blinds_f);
    sample_nums.extend_from_slice(&antes_f);
    if let Some(mb) = raw.min_bet.as_ref().map(Num::as_f64) {
        if !mb.is_finite() || mb <= 0.0 {
            return Err(SkipReason::InvalidBlinds);
        }
        sample_nums.push(mb);
    }
    for tok in &raw.actions {
        let ev = parse_action_token(tok).ok_or(SkipReason::MalformedAction)?;
        if let PhhEvent::BetRaiseTo { amount, .. } = ev {
            sample_nums.push(amount);
        }
        events.push(ev);
    }

    // Identify big blind and small blind.
    let raw_bb = raw
        .min_bet
        .as_ref()
        .map(Num::as_f64)
        .filter(|&v| v.is_finite() && v > 0.0)
        .or_else(|| {
            blinds_f
                .iter()
                .copied()
                .fold(None, |acc, v| if v > 0.0 { Some(acc.map_or(v, |a: f64| a.max(v))) } else { acc })
        })
        .ok_or(SkipReason::InvalidBlinds)?;
    if raw_bb <= 0.0 {
        return Err(SkipReason::InvalidBlinds);
    }
    let scale = choose_chip_scale(&sample_nums, raw_bb);
    let big_blind = to_chips(raw_bb, scale);
    if big_blind < 2 {
        return Err(SkipReason::InvalidBlinds);
    }

    let blinds: Vec<i64> = blinds_f.iter().map(|&v| to_chips(v, scale)).collect();
    let antes: Vec<i64> = antes_f.iter().map(|&v| to_chips(v, scale)).collect();
    let start_stacks: Vec<i64> = stacks_f.iter().map(|&v| to_chips(v, scale)).collect();
    if start_stacks.iter().any(|&s| s <= 0) {
        return Err(SkipReason::NonFiniteOrZeroStacks);
    }

    // Determine small blind, big blind, button and seat_order.
    // For N >= 3, PHH orders seats [SB=0, BB=1, UTG=2, ..., BTN=N-1].
    // For N == 2, inspect who acts first preflop (the button/SB acts first preflop).
    let (button, small_blind_seat, big_blind_seat) = if n == 2 {
        let first_pf_actor = events.iter().find_map(|ev| match *ev {
            PhhEvent::Fold { seat } | PhhEvent::CheckCall { seat } | PhhEvent::BetRaiseTo { seat, .. } => Some(seat),
            _ => None,
        });
        let btn = match first_pf_actor {
            Some(s) if s < 2 => s,
            _ => {
                if blinds[0] > 0 && (blinds[0] < blinds[1] || blinds[1] == 0) {
                    0
                } else {
                    1
                }
            }
        };
        (btn, btn, 1 - btn)
    } else {
        (n - 1, 0, 1)
    };
    let seat_order: Vec<usize> = (1..=n).map(|step| (button + step) % n).collect();

    let small_blind = blinds[small_blind_seat].clamp(1, big_blind);
    let common_ante = if antes.iter().all(|&a| a == antes[0]) { antes[0] } else { 0 };
    let config = HandConfig::new(small_blind, big_blind, common_ante).map_err(|_| SkipReason::InvalidBlinds)?;

    // Effective stack in BB: second-largest starting stack (deepest stack that can be played).
    let mut sorted_stacks = start_stacks.clone();
    sorted_stacks.sort_unstable();
    let eff_chips = sorted_stacks[n - 2];
    let effective_stack_bb = eff_chips as f64 / big_blind as f64;
    let depth_bucket = DepthBucket::from_bb(effective_stack_bb);

    // Collect known hole cards (explicit `d dh` first, then back-propagated `sm`).
    let mut hole_cards: Vec<Option<[Card; 2]>> = vec![None; n];
    let mut card_sources: Vec<CardSource> = vec![CardSource::Unknown; n];
    for ev in &events {
        if let PhhEvent::DealHole { seat, cards: Some(c) } = *ev
            && seat < n
        {
            hole_cards[seat] = Some(c);
            card_sources[seat] = CardSource::Dealt;
        }
    }
    for ev in &events {
        if let PhhEvent::ShowMuck { seat, cards: Some(c) } = *ev
            && seat < n
            && hole_cards[seat].is_none()
        {
            hole_cards[seat] = Some(c);
            card_sources[seat] = CardSource::ShowdownRevealed;
        }
    }

    // Player labels (fallback to anonymized seat tag if missing).
    let players: Vec<String> = (0..n)
        .map(|i| raw.players.get(i).cloned().filter(|s| !s.is_empty()).unwrap_or_else(|| format!("seat_{i}")))
        .collect();
    let excluded: Vec<bool> = players.iter().map(|p| exclude_players.contains(&p.as_str())).collect();

    // Post antes and blinds into replay state.
    let mut chips = start_stacks.clone();
    let mut contributions = vec![0i64; n];
    let mut street_bets = vec![0i64; n];
    let mut folded = vec![false; n];
    let mut posts = Vec::new();
    for (seat, &ante) in antes.iter().enumerate() {
        if ante > 0 {
            let paid = ante.min(chips[seat]);
            chips[seat] -= paid;
            contributions[seat] += paid;
            posts.push(Post { seat, kind: PostKind::Ante, amount: paid, all_in: chips[seat] == 0 });
        }
    }
    for (seat, &blind) in blinds.iter().enumerate() {
        if blind > 0 {
            let paid = blind.min(chips[seat]);
            chips[seat] -= paid;
            contributions[seat] += paid;
            street_bets[seat] += paid;
            let kind = if seat == small_blind_seat { PostKind::SmallBlind } else { PostKind::BigBlind };
            posts.push(Post { seat, kind, amount: paid, all_in: chips[seat] == 0 });
        }
    }

    let mut street = Street::Preflop;
    let mut board: Vec<Card> = Vec::with_capacity(5);
    let mut current_bet = street_bets.iter().copied().max().unwrap_or(0).max(big_blind);
    let mut min_raise = big_blind;
    let mut action_records: Vec<ActionRecord> = Vec::with_capacity(events.len());
    let mut decisions: Vec<PhhDecision> = Vec::new();

    // Tracking for macro stats.
    let mut vpip = vec![false; n];
    let mut pfr = vec![false; n];
    let mut limped = vec![false; n];
    let mut open_shoved = vec![false; n];
    let mut three_bet_opp = vec![false; n];
    let mut three_bet = vec![false; n];
    let mut four_bet_opp = vec![false; n];
    let mut four_bet = vec![false; n];
    let mut saw_flop = vec![false; n];
    let mut cbet_opp = vec![false; n];
    let mut cbet = vec![false; n];
    let mut check_raise_opp = vec![false; n];
    let mut check_raise = vec![false; n];
    let mut postflop_bets_raises = vec![0u32; n];
    let mut postflop_calls = vec![0u32; n];

    let mut preflop_raises: u8 = 0;
    let mut preflop_limpers: u8 = 0;
    let mut preflop_aggressor: Option<usize> = None;
    let mut flop_bet_happened = false;
    let mut checked_this_street = vec![false; n];
    let mut reached_showdown = false;

    for ev in &events {
        match ev {
            PhhEvent::DealHole { .. } | PhhEvent::Other => {}
            PhhEvent::DealBoard { cards: dealt } => {
                board.extend_from_slice(dealt);
                street = match board.len() {
                    3 => {
                        for (s, f) in folded.iter().enumerate() {
                            if !*f {
                                saw_flop[s] = true;
                            }
                        }
                        Street::Flop
                    }
                    4 => Street::Turn,
                    5 => Street::River,
                    _ => return Err(SkipReason::InconsistentState),
                };
                street_bets.fill(0);
                current_bet = 0;
                min_raise = big_blind;
                checked_this_street.fill(false);
            }
            PhhEvent::ShowMuck { seat, .. } => {
                if *seat < n {
                    reached_showdown = true;
                }
            }
            PhhEvent::Fold { seat } | PhhEvent::CheckCall { seat } | PhhEvent::BetRaiseTo { seat, .. } => {
                let s = *seat;
                if s >= n || folded[s] {
                    return Err(SkipReason::InconsistentState);
                }
                let pot_before: i64 = contributions.iter().sum();
                let to_call_raw = (current_bet - street_bets[s]).max(0);
                let to_call = to_call_raw.min(chips[s]);
                let max_to = street_bets[s] + chips[s];
                let can_fold = to_call > 0;
                let can_check = to_call == 0;
                let raise_kind = if chips[s] > to_call {
                    Some(if current_bet == 0 { ActionKind::Bet } else { ActionKind::Raise })
                } else {
                    None
                };
                let min_to = if let Some(rk) = raise_kind {
                    let raw_min = if rk == ActionKind::Bet { big_blind } else { current_bet + min_raise };
                    raw_min.min(max_to)
                } else {
                    max_to
                };

                // Map PHH action to engine Action.
                let (action, added, new_to, is_all_in) = match *ev {
                    PhhEvent::Fold { .. } => (Action::FOLD, 0, street_bets[s], false),
                    PhhEvent::CheckCall { .. } => {
                        if to_call == 0 {
                            (Action::CHECK, 0, street_bets[s], false)
                        } else {
                            let all_in = to_call >= chips[s];
                            (Action::CALL, to_call, street_bets[s] + to_call, all_in)
                        }
                    }
                    PhhEvent::BetRaiseTo { amount, .. } => {
                        let target = to_chips(amount, scale).min(max_to);
                        if target <= street_bets[s] + to_call {
                            // Degenerate cbr equal to call (some logs encode all-in call as cbr).
                            let call_amt = to_call;
                            let all_in = call_amt >= chips[s];
                            (
                                if call_amt == 0 { Action::CHECK } else { Action::CALL },
                                call_amt,
                                street_bets[s] + call_amt,
                                all_in,
                            )
                        } else {
                            let rk = if current_bet == 0 { ActionKind::Bet } else { ActionKind::Raise };
                            let add = (target - street_bets[s]).min(chips[s]);
                            let final_to = street_bets[s] + add;
                            let all_in = add >= chips[s];
                            (Action { kind: rk, amount: Some(final_to) }, add, final_to, all_in)
                        }
                    }
                    _ => unreachable!(),
                };

                // Build exact LegalActions & SeatView for this decision BEFORE applying.
                // Adjust min_to down if a short-raise occurred legally in the source log.
                let legal_min_to = match action.amount {
                    Some(a) if a < min_to => a,
                    _ => min_to,
                };
                let legal = LegalActions {
                    seat: s,
                    can_fold: can_fold || action.kind == ActionKind::Fold,
                    can_check,
                    call: to_call,
                    raise_kind,
                    min_to: legal_min_to,
                    max_to,
                };

                if !excluded[s] {
                    let stacks_opt: Vec<Option<i64>> = chips.iter().copied().map(Some).collect();
                    let view = SeatView {
                        seat: s,
                        config,
                        hole_cards: hole_cards[s],
                        board: board.clone(),
                        street,
                        button,
                        small_blind_seat,
                        big_blind_seat,
                        seat_order: seat_order.clone(),
                        stacks: stacks_opt,
                        street_bets: street_bets.clone(),
                        contributions: contributions.clone(),
                        folded: folded.clone(),
                        pot: pot_before,
                        current_bet,
                        to_act: Some(s),
                        legal: Some(legal),
                        posts: posts.clone(),
                        actions: action_records.clone(),
                        is_over: false,
                    };
                    decisions.push(PhhDecision {
                        seat: s,
                        player: players[s].clone(),
                        format,
                        depth_bucket,
                        effective_stack_bb,
                        card_source: card_sources[s],
                        view,
                        action,
                        all_in: is_all_in,
                        preflop_limpers,
                        preflop_raises_before: preflop_raises,
                        is_preflop_aggressor: preflop_aggressor == Some(s),
                        checked_earlier_this_street: checked_this_street[s],
                        pot_before,
                        to_call,
                    });
                }

                // Update macro stat trackers BEFORE mutating state.
                if street == Street::Preflop {
                    if preflop_raises == 1 && raise_kind.is_some() {
                        three_bet_opp[s] = true;
                    } else if preflop_raises == 2 && raise_kind.is_some() {
                        four_bet_opp[s] = true;
                    }
                    match action.kind {
                        ActionKind::Call => {
                            vpip[s] = true;
                            if preflop_raises == 0 {
                                limped[s] = true;
                                preflop_limpers = preflop_limpers.saturating_add(1);
                            }
                        }
                        ActionKind::Bet | ActionKind::Raise => {
                            vpip[s] = true;
                            pfr[s] = true;
                            if preflop_raises == 0 && is_all_in {
                                open_shoved[s] = true;
                            } else if preflop_raises == 1 {
                                three_bet[s] = true;
                            } else if preflop_raises == 2 {
                                four_bet[s] = true;
                            }
                            preflop_raises = preflop_raises.saturating_add(1);
                            preflop_aggressor = Some(s);
                        }
                        ActionKind::Fold | ActionKind::Check => {}
                    }
                } else {
                    // Postflop macro stat tracking.
                    if street == Street::Flop && preflop_aggressor == Some(s) && !flop_bet_happened && to_call == 0 {
                        cbet_opp[s] = true;
                        if matches!(action.kind, ActionKind::Bet | ActionKind::Raise) {
                            cbet[s] = true;
                        }
                    }
                    if checked_this_street[s] && to_call > 0 && raise_kind.is_some() {
                        check_raise_opp[s] = true;
                        if matches!(action.kind, ActionKind::Bet | ActionKind::Raise) {
                            check_raise[s] = true;
                        }
                    }
                    match action.kind {
                        ActionKind::Check => {
                            checked_this_street[s] = true;
                        }
                        ActionKind::Call => {
                            postflop_calls[s] += 1;
                        }
                        ActionKind::Bet | ActionKind::Raise => {
                            postflop_bets_raises[s] += 1;
                            if street == Street::Flop {
                                flop_bet_happened = true;
                            }
                        }
                        ActionKind::Fold => {}
                    }
                }

                // Mutate replay state.
                if action.kind == ActionKind::Fold {
                    folded[s] = true;
                } else {
                    chips[s] -= added;
                    contributions[s] += added;
                    street_bets[s] = new_to;
                    if new_to > current_bet {
                        let diff = new_to - current_bet;
                        if diff >= min_raise {
                            min_raise = diff;
                        }
                        current_bet = new_to;
                    }
                }
                action_records.push(ActionRecord {
                    seat: s,
                    street,
                    kind: action.kind,
                    to: new_to,
                    added,
                    all_in: is_all_in,
                });
            }
        }
    }

    // Determine showdown participation & winners (from finishing_stacks, winnings, or shown cards).
    let active_at_end: usize = folded.iter().filter(|&&f| !f).count();
    let showdown = active_at_end >= 2 && (reached_showdown || board.len() == 5);
    let finish_stacks: Option<Vec<i64>> = if raw.finishing_stacks.len() == n {
        let vals: Vec<f64> = raw.finishing_stacks.iter().map(Num::as_f64).collect();
        if vals.iter().all(|v| v.is_finite()) {
            Some(vals.into_iter().map(|v| to_chips(v, scale)).collect())
        } else {
            None
        }
    } else {
        None
    };
    let winnings_chips: Option<Vec<i64>> = if raw.winnings.len() == n {
        let vals: Vec<f64> = raw.winnings.iter().map(Num::as_f64).collect();
        if vals.iter().all(|v| v.is_finite()) {
            Some(vals.into_iter().map(|v| to_chips(v, scale)).collect())
        } else {
            None
        }
    } else {
        None
    };
    // When showdown cards are shown on a 5-card board without finishing_stacks/winnings,
    // compute exact showdown hand ranks via the Deuces evaluator to determine W$SD.
    let mut sd_ranks: Vec<Option<u16>> = vec![None; n];
    let mut best_sd_rank: Option<u16> = None;
    if showdown && board.len() == 5 {
        for s in 0..n {
            if !folded[s]
                && let Some(h) = hole_cards[s]
            {
                let seven = [h[0], h[1], board[0], board[1], board[2], board[3], board[4]];
                let r = evaluate(&seven);
                sd_ranks[s] = Some(r);
                best_sd_rank = Some(best_sd_rank.map_or(r, |b| b.min(r)));
            }
        }
    }

    let mut seat_summaries = Vec::with_capacity(n);
    for s in 0..n {
        if excluded[s] {
            continue;
        }
        let wtsd = showdown && !folded[s];
        let won_sd = if wtsd {
            if let Some(ref fin) = finish_stacks {
                Some(fin[s] > start_stacks[s] || (fin[s] == start_stacks[s] && contributions[s] > 0))
            } else if let Some(ref win) = winnings_chips {
                Some(win[s] > 0)
            } else if let Some(best) = best_sd_rank {
                if let Some(r) = sd_ranks[s] {
                    Some(r == best)
                } else {
                    // Seat reached showdown and mucked while another seat showed cards.
                    Some(false)
                }
            } else {
                None
            }
        } else {
            None
        };
        seat_summaries.push(SeatHandSummary {
            seat: s,
            player: players[s].clone(),
            starting_stack_bb: start_stacks[s] as f64 / big_blind as f64,
            vpip: vpip[s],
            pfr: pfr[s],
            limped: limped[s],
            open_shoved: open_shoved[s],
            three_bet_opp: three_bet_opp[s],
            three_bet: three_bet[s],
            four_bet_opp: four_bet_opp[s],
            four_bet: four_bet[s],
            saw_flop: saw_flop[s],
            cbet_opp: cbet_opp[s],
            cbet: cbet[s],
            check_raise_opp: check_raise_opp[s],
            check_raise: check_raise[s],
            went_to_showdown: wtsd,
            won_at_showdown: won_sd,
            postflop_bets_raises: postflop_bets_raises[s],
            postflop_calls: postflop_calls[s],
        });
    }

    Ok(ReplayedHand { num_seats: n, format, depth_bucket, effective_stack_bb, big_blind, decisions, seat_summaries })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{apply, start_hand};

    const SAMPLE_PLURIBUS: &str = r#"
variant = 'NT'
ante_trimming_status = true
antes = [0, 0, 0, 0, 0, 0]
blinds_or_straddles = [50, 100, 0, 0, 0, 0]
min_bet = 100
starting_stacks = [10000, 10000, 10000, 10000, 10000, 10000]
actions = [
    'd dh p1 7s4h', 'd dh p2 Qc3s', 'd dh p3 9c9s',
    'd dh p4 8h2d', 'd dh p5 KdQs', 'd dh p6 8d3c',
    'p3 cbr 250', 'p4 f', 'p5 cbr 800', 'p6 f', 'p1 f', 'p2 f', 'p3 cc',
    'd db 9hTsJh',
    'p3 cc', 'p5 cbr 600', 'p3 cc',
    'd db Kh',
    'p3 cc', 'p5 cc',
    'd db Ah',
    'p3 cc', 'p5 cc',
    'p3 sm 9c9s', 'p5 sm KdQs'
]
hand = 21
players = ['Eddie', 'Bill', 'Pluribus', 'MrWhite', 'Gogo', 'Budd']
finishing_stacks = [9950, 9900, 8600, 10000, 11550, 10000]
"#;

    const SAMPLE_PHHS: &str = r#"
[1]
variant = "NT"
antes = [0, 0]
blinds_or_straddles = [0.25, 0.50]
min_bet = 0.50
starting_stacks = [50.0, 50.0]
actions = ["d dh p1 ????", "d dh p2 ????", "p1 cbr 1.50", "p2 cc", "d db AsKs2d", "p2 cc", "p1 cbr 2.00", "p2 cc", "d db 3c", "p2 cc", "p1 cc", "d db 9h", "p2 cc", "p1 cc", "p1 sm AcQd", "p2 sm KdJd"]
players = ["Alice", "Bob"]
finishing_stacks = [53.50, 46.50]

[2]
variant = "PO"
antes = [0, 0]
blinds_or_straddles = [1, 2]
starting_stacks = [200, 200]
actions = []
players = ["Alice", "Bob"]
"#;

    #[test]
    fn replays_pluribus_hand_and_matches_engine() {
        let raw = parse_phh_str(SAMPLE_PLURIBUS).expect("parse pluribus");
        // Replay with nobody excluded so we can compare every action against start_hand/apply.
        let replayed = replay_hand(&raw, &[]).expect("replay");
        assert_eq!(replayed.num_seats, 6);
        assert_eq!(replayed.format, SeatFormat::SixMax);
        assert_eq!(replayed.depth_bucket, DepthBucket::Mid100);
        assert!((replayed.effective_stack_bb - 100.0).abs() < 1e-6);

        // Build matching deck for rivermind-core's authoritative engine.
        let holes = [
            cards::cards("7s4h").unwrap(),
            cards::cards("Qc3s").unwrap(),
            cards::cards("9c9s").unwrap(),
            cards::cards("8h2d").unwrap(),
            cards::cards("KdQs").unwrap(),
            cards::cards("8d3c").unwrap(),
        ];
        let board = cards::cards("9hTsJhKhAh").unwrap();
        let mut deck = Vec::with_capacity(52);
        for h in &holes {
            deck.push(h[0]);
        }
        for h in &holes {
            deck.push(h[1]);
        }
        let mut unused: Vec<Card> = (0..52u8).filter(|c| !deck.contains(c) && !board.contains(c)).collect();
        // Rule 1.2: one burn card before flop, turn, and river.
        deck.push(unused.pop().unwrap());
        deck.extend_from_slice(&board[0..3]);
        deck.push(unused.pop().unwrap());
        deck.push(board[3]);
        deck.push(unused.pop().unwrap());
        deck.push(board[4]);
        deck.extend(unused);
        let config = HandConfig::new(50, 100, 0).unwrap();
        let mut eng = start_hand(config, &[Some(10_000); 6], 5, &deck).unwrap();
        for dec in &replayed.decisions {
            assert_eq!(eng.to_act, Some(dec.seat));
            assert_eq!(eng.pot(), dec.view.pot);
            assert_eq!(eng.current_bet, dec.view.current_bet);
            assert_eq!(eng.street, dec.view.street);
            assert_eq!(eng.board, dec.view.board);
            assert_eq!(dec.card_source, CardSource::Dealt);
            eng = apply(&eng, dec.action).expect("engine accepts replayed action");
        }
        assert!(eng.is_over());

        // Check exclusion of Pluribus omits seat 2 while preserving Gogo's 3-bet and c-bet!
        let humans_only = replay_hand(&raw, &["Pluribus"]).expect("replay humans");
        assert!(humans_only.decisions.iter().all(|d| d.player != "Pluribus"));
        let gogo = humans_only.seat_summaries.iter().find(|s| s.player == "Gogo").unwrap();
        assert!(gogo.vpip && gogo.pfr && gogo.three_bet_opp && gogo.three_bet);
        assert!(gogo.saw_flop && gogo.cbet_opp && gogo.cbet);
        assert!(gogo.went_to_showdown);
        assert_eq!(gogo.won_at_showdown, Some(true));
    }

    #[test]
    fn streams_phhs_fractional_hu_and_backpropagates_showdown_cards() {
        let mut hands = Vec::new();
        let count = stream_phhs_reader(SAMPLE_PHHS.as_bytes(), |h| hands.push(h)).expect("stream");
        assert_eq!(count, 2);
        let hu = replay_hand(&hands[0], &[]).expect("replay hu");
        assert_eq!(hu.format, SeatFormat::HeadsUp);
        assert_eq!(hu.big_blind, 50);
        assert!((hu.effective_stack_bb - 100.0).abs() < 1e-6);
        assert_eq!(hu.decisions[0].player, "Alice");
        assert_eq!(hu.decisions[0].card_source, CardSource::ShowdownRevealed);
        assert!(hu.decisions[0].view.hole_cards.is_some());
        assert_eq!(hu.decisions[0].action, Action::raise_to(150));

        // Second hand is Pot-Limit Omaha (`PO`) -> skipped.
        assert_eq!(replay_hand(&hands[1], &[]).unwrap_err(), SkipReason::NonNlhVariant);
    }

    #[test]
    fn rejects_infinite_stacks() {
        let txt = r#"
variant = "NT"
antes = [0, 0]
blinds_or_straddles = [1, 2]
min_bet = 2
starting_stacks = [inf, 200]
actions = ["d dh p1 ????", "d dh p2 ????", "p1 f"]
players = ["A", "B"]
"#;
        let raw = parse_phh_str(txt).expect("parse inf");
        assert_eq!(replay_hand(&raw, &[]).unwrap_err(), SkipReason::NonFiniteOrZeroStacks);
    }
}
