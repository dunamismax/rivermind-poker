//! Hand-history parsers for the open Poker Hand History (PHH) TOML format and
//! PokerStars-style text hand histories.
//!
//! Written cleanly from the public format specifications (MIT-licensed original
//! implementation). Converts a raw hand history into a structured [`ParsedHand`] and
//! extracts per-street postflop [`ImportedSpot`] snapshots (exact board, pot,
//! effective stack, OOP/IP positions, and clearly marked heuristic starting-range
//! suggestions) ready to populate Custom Spot Setup without auto-solving.

use std::collections::HashMap;
use std::fmt;

use serde::{Deserialize, Serialize};

use crate::cards::{card_mask, card_to_string, parse_card, Card};
use crate::config::Street;

/// Maximum raw input size accepted by the parser (256 KiB).
pub const MAX_INPUT_BYTES: usize = 256 * 1024;
/// Maximum number of seated players supported in one hand.
const MAX_PLAYERS: usize = 10;
/// Maximum number of action entries processed in one hand.
const MAX_ACTIONS: usize = 1024;
/// Maximum number of text lines processed in a PokerStars hand history.
const MAX_LINES: usize = 2048;
/// Upper bound on any single chip/currency figure to prevent float overflow.
const MAX_AMOUNT: f64 = 1.0e12;

/// Source format of a parsed hand history.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HandHistoryFormat {
    /// Open Poker Hand History (PHH) TOML format.
    Phh,
    /// PokerStars-style plain-text hand history.
    #[serde(rename = "pokerstars")]
    PokerStars,
}

/// Monetary or chip unit recorded by the hand history.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "symbol")]
pub enum AmountUnit {
    /// Tournament or unitless chips.
    Chips,
    /// Cash-game currency code or symbol (e.g. `"USD"`, `"EUR"`, `"GBP"`).
    Currency(String),
}

/// Classification of the preflop betting sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PotType {
    /// No voluntary preflop raise (checks / limps only).
    Limped,
    /// Single-raised pot (1 voluntary preflop raise).
    SingleRaised,
    /// 3-bet pot (2 voluntary preflop raises).
    ThreeBet,
    /// 4-bet or larger pot (3+ voluntary preflop raises).
    FourBetPlus,
}

/// Which postflop player (OOP or IP) made the last voluntary preflop raise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreflopAggressor {
    /// Out-of-position player was the last voluntary preflop aggressor.
    Oop,
    /// In-position player was the last voluntary preflop aggressor.
    Ip,
    /// Neither active player raised preflop.
    None,
}

/// Error returned when a hand history cannot be parsed or is unsupported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HandHistoryError {
    message: String,
}

impl HandHistoryError {
    fn new(msg: impl Into<String>) -> Self {
        Self { message: msg.into() }
    }
}

impl fmt::Display for HandHistoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for HandHistoryError {}

/// One active seated player in a parsed hand, ordered by postflop acting order
/// (index `0` acts first postflop; last index is the button).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParsedSeat {
    /// Table seat number (`1..=10`).
    pub seat_number: u8,
    /// Player name or PHH identifier (`"p1"`, etc.).
    pub name: String,
    /// Standard table position label (`"BTN/SB"`, `"SB"`, `"BB"`, `"UTG"`, `"HJ"`, `"CO"`, `"BTN"`, …).
    pub position: String,
    /// Starting stack at the start of the hand (before blinds/antes).
    pub starting_stack: f64,
    /// Known hole cards if dealt to hero or revealed at showdown.
    pub hole_cards: Option<[Card; 2]>,
    /// Formatted hole cards (e.g. `"Ah Kh"`), if known.
    pub hole_cards_text: Option<String>,
    /// True when this seat was explicitly identified as Hero (`Dealt to ...`).
    pub is_hero: bool,
}

/// Heuristic starting-range suggestion paired with an imported postflop spot.
///
/// Always clearly labelled as an approximation (`is_suggestion == true`) rather than
/// a solved preflop equilibrium or action-filtered turn/river range.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuggestedRanges {
    /// Suggested OOP range in standard solver syntax.
    pub oop_range: String,
    /// Suggested IP range in standard solver syntax.
    pub ip_range: String,
    /// Short matchup label (e.g. `"6-Max · BTN vs BB · SRP"`).
    pub label: String,
    /// Always `true`: indicates these ranges are heuristic starting suggestions.
    pub is_suggestion: bool,
    /// Plain-language explanation of the approximation and any street caveats.
    pub note: String,
}

/// One postflop street snapshot extracted from a parsed hand.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ImportedSpot {
    /// Postflop street (`flop`, `turn`, or `river`).
    pub street: Street,
    /// Space-separated board string (e.g. `"Qs Jh 2h"`).
    pub board: String,
    /// Individual canonical card strings (e.g. `["Qs", "Jh", "2h"]`).
    pub board_cards: Vec<String>,
    /// Number of non-folded players entering this street.
    pub active_players: usize,
    /// True when exactly 2 players enter this street with positive effective stack.
    pub solvable_heads_up: bool,
    /// Explanation when `solvable_heads_up` is `false`.
    pub unsolvable_reason: Option<String>,
    /// Out-of-position seat label (when heads-up).
    pub oop_position: Option<String>,
    /// In-position seat label (when heads-up).
    pub ip_position: Option<String>,
    /// Out-of-position player name (when heads-up).
    pub oop_player: Option<String>,
    /// In-position player name (when heads-up).
    pub ip_player: Option<String>,
    /// Exact pot entering this street in the hand's raw chip/currency units.
    pub starting_pot_raw: f64,
    /// Effective stack entering this street in the hand's raw chip/currency units.
    pub effective_stack_raw: f64,
    /// Exact pot entering this street in big blinds (when `big_blind > 0`).
    pub starting_pot_bb: Option<f64>,
    /// Effective stack entering this street in big blinds (when `big_blind > 0`).
    pub effective_stack_bb: Option<f64>,
    /// Preflop pot classification (`limped`, `single_raised`, `three_bet`, `four_bet_plus`).
    pub pot_type: PotType,
    /// Which remaining player was the last preflop aggressor.
    pub preflop_aggressor: PreflopAggressor,
    /// Heuristic starting ranges for this matchup (present when `solvable_heads_up`).
    pub suggested_ranges: Option<SuggestedRanges>,
    /// Concise summary of the state entering this street.
    pub street_summary: String,
}

/// Complete parsed hand history plus extracted postflop study spots.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ParsedHand {
    /// Detected source format.
    pub format: HandHistoryFormat,
    /// Hand number/identifier, if present.
    pub hand_id: Option<String>,
    /// Table or event name, if present.
    pub table_name: Option<String>,
    /// Whether the hand is from a tournament (rather than a cash game).
    pub is_tournament: bool,
    /// Monetary or chip unit.
    pub unit: AmountUnit,
    /// Small blind size, if detected.
    pub small_blind: Option<f64>,
    /// Big blind size, if detected.
    pub big_blind: Option<f64>,
    /// Per-player or average ante size, if any ante was posted.
    pub ante: Option<f64>,
    /// Number of active players dealt into the hand.
    pub player_count: usize,
    /// Active seated players in postflop acting order.
    pub seats: Vec<ParsedSeat>,
    /// Hero player name, if present.
    pub hero_name: Option<String>,
    /// Hero hole cards formatted as `"Ah Kh"`, if present.
    pub hero_cards: Option<String>,
    /// Preflop pot classification.
    pub pot_type: PotType,
    /// All board cards dealt during the hand (0, 3, 4, or 5 cards).
    pub board: Vec<String>,
    /// Extracted postflop street snapshots (Flop, Turn, River) reached in the hand.
    pub spots: Vec<ImportedSpot>,
    /// Non-fatal warnings encountered while parsing.
    pub warnings: Vec<String>,
}

/// Auto-detects PHH (TOML) vs PokerStars text format and parses the hand history.
pub fn parse_hand_history(input: &str) -> Result<ParsedHand, HandHistoryError> {
    check_input_bounds(input)?;
    let trimmed = strip_bom(input).trim();
    if trimmed.is_empty() {
        return Err(HandHistoryError::new("hand history input is empty"));
    }

    if looks_like_pokerstars(trimmed) {
        return parse_pokerstars(trimmed);
    }
    if looks_like_phh(trimmed) {
        return parse_phh(trimmed);
    }

    // Try PHH first if valid TOML table, otherwise PokerStars, returning the more informative error.
    match parse_phh(trimmed) {
        Ok(hand) => Ok(hand),
        Err(phh_err) => match parse_pokerstars(trimmed) {
            Ok(hand) => Ok(hand),
            Err(ps_err) => Err(HandHistoryError::new(format!(
                "could not recognize hand history format (PHH: {phh_err}; PokerStars: {ps_err})"
            ))),
        },
    }
}

fn check_input_bounds(input: &str) -> Result<(), HandHistoryError> {
    if input.len() > MAX_INPUT_BYTES {
        return Err(HandHistoryError::new(format!(
            "hand history is too large ({} bytes; maximum is {MAX_INPUT_BYTES} bytes)",
            input.len()
        )));
    }
    Ok(())
}

fn strip_bom(s: &str) -> &str {
    s.strip_prefix('\u{feff}').unwrap_or(s)
}

fn looks_like_pokerstars(s: &str) -> bool {
    let first_nonempty = s.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    first_nonempty.starts_with("PokerStars ")
        || s.contains("*** HOLE CARDS ***")
        || (s.contains("Seat ") && s.contains(" in chips)"))
}

fn looks_like_phh(s: &str) -> bool {
    s.lines().any(|line| {
        let t = line.trim();
        t.starts_with("variant") && t.contains('=')
    }) || s.lines().any(|line| {
        let t = line.trim();
        t.starts_with("starting_stacks") && t.contains('=')
    })
}

fn round_clean(v: f64) -> f64 {
    if !v.is_finite() {
        return 0.0;
    }
    let rounded = (v * 10_000.0).round() / 10_000.0;
    if rounded.abs() < 1e-9 {
        0.0
    } else {
        rounded
    }
}

fn validate_amount(v: f64, label: &str) -> Result<f64, HandHistoryError> {
    if !v.is_finite() || v < 0.0 || v > MAX_AMOUNT {
        return Err(HandHistoryError::new(format!("invalid {label} amount: {v}")));
    }
    Ok(v)
}

fn position_labels(n: usize) -> Vec<&'static str> {
    match n {
        2 => vec!["BB", "BTN/SB"],
        3 => vec!["SB", "BB", "BTN"],
        4 => vec!["SB", "BB", "CO", "BTN"],
        5 => vec!["SB", "BB", "HJ", "CO", "BTN"],
        6 => vec!["SB", "BB", "UTG", "HJ", "CO", "BTN"],
        7 => vec!["SB", "BB", "UTG", "LJ", "HJ", "CO", "BTN"],
        8 => vec!["SB", "BB", "UTG", "UTG+1", "LJ", "HJ", "CO", "BTN"],
        9 => vec!["SB", "BB", "UTG", "UTG+1", "UTG+2", "LJ", "HJ", "CO", "BTN"],
        10 => vec!["SB", "BB", "UTG", "UTG+1", "UTG+2", "MP", "LJ", "HJ", "CO", "BTN"],
        _ => (0..n).map(|_| "SEAT").collect(),
    }
}

// =====================================================================================
// Shared Replay State
// =====================================================================================

#[derive(Debug, Clone)]
struct ReplayPlayer {
    seat_number: u8,
    name: String,
    position: String,
    starting_stack: f64,
    remaining_stack: f64,
    street_committed: f64,
    folded: bool,
    hole_cards: Option<[Card; 2]>,
    is_hero: bool,
}

#[derive(Debug, Clone)]
struct HandReplay {
    players: Vec<ReplayPlayer>,
    pot: f64,
    current_bet: f64,
    street: Option<Street>,
    board: Vec<Card>,
    seen_cards_mask: u64,
    preflop_raises: u32,
    preflop_aggressor_idx: Option<usize>,
    spots: Vec<ImportedSpot>,
    warnings: Vec<String>,
    big_blind: Option<f64>,
    is_tournament: bool,
    unit: AmountUnit,
}

impl HandReplay {
    fn new(players: Vec<ReplayPlayer>, big_blind: Option<f64>, is_tournament: bool, unit: AmountUnit) -> Self {
        Self {
            players,
            pot: 0.0,
            current_bet: 0.0,
            street: None,
            board: Vec::new(),
            seen_cards_mask: 0,
            preflop_raises: 0,
            preflop_aggressor_idx: None,
            spots: Vec::new(),
            warnings: Vec::new(),
            big_blind,
            is_tournament,
            unit,
        }
    }

    fn post_ante(&mut self, idx: usize, amount: f64) {
        if let Some(p) = self.players.get_mut(idx) {
            let paid = amount.max(0.0).min(p.remaining_stack);
            p.remaining_stack = (p.remaining_stack - paid).max(0.0);
            self.pot += paid;
        }
    }

    fn post_blind(&mut self, idx: usize, live_amount: f64, dead_amount: f64) {
        if let Some(p) = self.players.get_mut(idx) {
            let dead_paid = dead_amount.max(0.0).min(p.remaining_stack);
            p.remaining_stack = (p.remaining_stack - dead_paid).max(0.0);
            self.pot += dead_paid;

            let live_paid = live_amount.max(0.0).min(p.remaining_stack);
            p.remaining_stack = (p.remaining_stack - live_paid).max(0.0);
            p.street_committed += live_paid;
            self.pot += live_paid;
            if p.street_committed > self.current_bet {
                self.current_bet = p.street_committed;
            }
        }
    }

    fn fold(&mut self, idx: usize) {
        if let Some(p) = self.players.get_mut(idx) {
            p.folded = true;
        }
    }

    fn check_or_call(&mut self, idx: usize, explicit_call: Option<f64>) {
        if let Some(p) = self.players.get_mut(idx) {
            let to_call = match explicit_call {
                Some(amt) => amt.max(0.0),
                None => (self.current_bet - p.street_committed).max(0.0),
            };
            let paid = to_call.min(p.remaining_stack);
            p.remaining_stack = (p.remaining_stack - paid).max(0.0);
            p.street_committed += paid;
            self.pot += paid;
            if p.street_committed > self.current_bet {
                self.current_bet = p.street_committed;
            }
        }
    }

    fn bet_increment(&mut self, idx: usize, increment: f64) {
        if let Some(p) = self.players.get_mut(idx) {
            let paid = increment.max(0.0).min(p.remaining_stack);
            p.remaining_stack = (p.remaining_stack - paid).max(0.0);
            p.street_committed += paid;
            self.pot += paid;
            if p.street_committed > self.current_bet {
                self.current_bet = p.street_committed;
            }
            if self.street.is_none() && paid > 0.0 {
                self.preflop_raises = self.preflop_raises.saturating_add(1);
                self.preflop_aggressor_idx = Some(idx);
            }
        }
    }

    fn commit_to(&mut self, idx: usize, target_total: f64) {
        let Some(p) = self.players.get_mut(idx) else {
            return;
        };
        let was_behind_or_opening = target_total > self.current_bet + 1e-9;
        let needed = (target_total - p.street_committed).max(0.0);
        let paid = needed.min(p.remaining_stack);
        p.remaining_stack = (p.remaining_stack - paid).max(0.0);
        p.street_committed += paid;
        self.pot += paid;
        if p.street_committed > self.current_bet {
            self.current_bet = p.street_committed;
        }
        if self.street.is_none() && was_behind_or_opening && paid > 0.0 {
            self.preflop_raises = self.preflop_raises.saturating_add(1);
            self.preflop_aggressor_idx = Some(idx);
        }
    }

    fn return_uncalled(&mut self, idx: usize, amount: f64) {
        if let Some(p) = self.players.get_mut(idx) {
            let returned = amount.max(0.0).min(p.street_committed.max(self.pot));
            let pot_deduct = returned.min(self.pot);
            self.pot = (self.pot - pot_deduct).max(0.0);
            p.remaining_stack += pot_deduct;
            p.street_committed = (p.street_committed - pot_deduct).max(0.0);
        }
    }

    fn record_hole_cards(&mut self, idx: usize, cards: [Card; 2]) {
        if cards[0] == cards[1] {
            self.warnings.push("ignored duplicate hole cards for a player".to_string());
            return;
        }
        let m = card_mask(cards[0]) | card_mask(cards[1]);
        if self.seen_cards_mask & m != 0 {
            // If we already recorded these exact cards for the same player (e.g. dealt + shown), keep silently.
            if self.players.get(idx).and_then(|p| p.hole_cards) == Some(cards) {
                return;
            }
            self.warnings.push("ignored conflicting duplicate hole card in hand history".to_string());
            return;
        }
        self.seen_cards_mask |= m;
        if let Some(p) = self.players.get_mut(idx) {
            p.hole_cards = Some(cards);
        }
    }

    fn settle_uncalled_on_street_end(&mut self) {
        // If one player committed strictly more on the closing street than any other
        // player, return the uncalled excess before starting the next street.
        if self.players.len() < 2 {
            return;
        }
        let mut max_idx = 0usize;
        let mut max_val = -1.0f64;
        let mut second_val = 0.0f64;
        for (i, p) in self.players.iter().enumerate() {
            if p.street_committed > max_val {
                second_val = max_val.max(0.0);
                max_val = p.street_committed;
                max_idx = i;
            } else if p.street_committed > second_val {
                second_val = p.street_committed;
            }
        }
        let excess = max_val - second_val;
        if excess > 1e-6 {
            let p = &mut self.players[max_idx];
            let refund = excess.min(self.pot);
            self.pot = (self.pot - refund).max(0.0);
            p.remaining_stack += refund;
            p.street_committed = (p.street_committed - refund).max(0.0);
        }
    }

    fn finish_street(&mut self) {
        self.settle_uncalled_on_street_end();
        for p in &mut self.players {
            p.street_committed = 0.0;
        }
        self.current_bet = 0.0;
    }

    fn pot_type(&self) -> PotType {
        match self.preflop_raises {
            0 => PotType::Limped,
            1 => PotType::SingleRaised,
            2 => PotType::ThreeBet,
            _ => PotType::FourBetPlus,
        }
    }

    fn enter_street(&mut self, street: Street, new_cards: &[Card]) -> Result<(), HandHistoryError> {
        self.finish_street();
        for &c in new_cards {
            if self.seen_cards_mask & card_mask(c) != 0 {
                return Err(HandHistoryError::new(format!(
                    "duplicate board card {} conflicts with already dealt cards",
                    card_to_string(c)
                )));
            }
            self.seen_cards_mask |= card_mask(c);
            self.board.push(c);
        }
        if self.board.len() != street.board_len() {
            return Err(HandHistoryError::new(format!(
                "expected {} board cards entering {:?}, got {}",
                street.board_len(),
                street,
                self.board.len()
            )));
        }
        self.street = Some(street);

        let active_indices: Vec<usize> =
            self.players.iter().enumerate().filter(|(_, p)| !p.folded).map(|(i, _)| i).collect();

        let pot_raw = round_clean(self.pot);
        let pot_type = self.pot_type();
        let board_cards: Vec<String> = self.board.iter().map(|&c| card_to_string(c)).collect();
        let board = board_cards.join(" ");

        let (
            solvable_heads_up,
            unsolvable_reason,
            oop_position,
            ip_position,
            oop_player,
            ip_player,
            eff_raw,
            aggressor,
            suggested_ranges,
            street_summary,
        ) = if active_indices.len() == 2 {
            // `self.players` is sorted in postflop acting order, so the smaller index is OOP
            // and the larger index is IP.
            let oop_idx = active_indices[0];
            let ip_idx = active_indices[1];
            let oop = &self.players[oop_idx];
            let ip = &self.players[ip_idx];
            let eff = round_clean(oop.remaining_stack.min(ip.remaining_stack));
            let agg = match self.preflop_aggressor_idx {
                Some(i) if i == oop_idx => PreflopAggressor::Oop,
                Some(i) if i == ip_idx => PreflopAggressor::Ip,
                _ => PreflopAggressor::None,
            };
            let (solvable, reason) = if pot_raw <= 0.0 {
                (false, Some("Pot is zero entering this street.".to_string()))
            } else if eff <= 0.0 {
                (
                    false,
                    Some(
                        "At least one player is already all-in entering this street (effective stack is 0)."
                            .to_string(),
                    ),
                )
            } else {
                (true, None)
            };
            let ranges = if solvable {
                Some(suggest_ranges(
                    self.players.len() == 2,
                    self.is_tournament,
                    &oop.position,
                    &ip.position,
                    pot_type,
                    agg,
                    street,
                ))
            } else {
                None
            };
            let summary = format!(
                "{} (OOP) vs {} (IP) · {} · Pot {}",
                oop.position,
                ip.position,
                pot_type_label(pot_type),
                format_amount_brief(pot_raw, self.big_blind, &self.unit)
            );
            (
                solvable,
                reason,
                Some(oop.position.clone()),
                Some(ip.position.clone()),
                Some(oop.name.clone()),
                Some(ip.name.clone()),
                eff,
                agg,
                ranges,
                summary,
            )
        } else {
            let eff = if active_indices.len() >= 2 {
                // Largest stack covered by at least one opponent.
                let mut stacks: Vec<f64> = active_indices.iter().map(|&i| self.players[i].remaining_stack).collect();
                stacks.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
                round_clean(stacks.get(1).copied().unwrap_or(0.0))
            } else {
                0.0
            };
            let reason = if active_indices.len() > 2 {
                format!(
                    "{} players enter this street (multiway). The postflop solver solves heads-up spots — pick a later heads-up street or edit ranges manually.",
                    active_indices.len()
                )
            } else {
                format!("Only {} active player remains on this street.", active_indices.len())
            };
            let summary = format!(
                "{}-way pot · {} · Pot {}",
                active_indices.len(),
                pot_type_label(pot_type),
                format_amount_brief(pot_raw, self.big_blind, &self.unit)
            );
            (false, Some(reason), None, None, None, None, eff, PreflopAggressor::None, None, summary)
        };

        let (starting_pot_bb, effective_stack_bb) = match self.big_blind {
            Some(bb) if bb > 0.0 => (Some(round_clean(pot_raw / bb)), Some(round_clean(eff_raw / bb))),
            _ => (None, None),
        };

        self.spots.push(ImportedSpot {
            street,
            board,
            board_cards,
            active_players: active_indices.len(),
            solvable_heads_up,
            unsolvable_reason,
            oop_position,
            ip_position,
            oop_player,
            ip_player,
            starting_pot_raw: pot_raw,
            effective_stack_raw: eff_raw,
            starting_pot_bb,
            effective_stack_bb,
            pot_type,
            preflop_aggressor: aggressor,
            suggested_ranges,
            street_summary,
        });

        Ok(())
    }

    fn into_parsed_hand(
        self,
        format: HandHistoryFormat,
        hand_id: Option<String>,
        table_name: Option<String>,
        small_blind: Option<f64>,
        ante: Option<f64>,
    ) -> ParsedHand {
        let hero_name = self.players.iter().find(|p| p.is_hero).map(|p| p.name.clone());
        let hero_cards = self
            .players
            .iter()
            .find(|p| p.is_hero)
            .and_then(|p| p.hole_cards)
            .map(|c| format!("{} {}", card_to_string(c[0]), card_to_string(c[1])));
        let pot_type = self.pot_type();
        let board = self.board.iter().map(|&c| card_to_string(c)).collect();
        let player_count = self.players.len();
        let seats = self
            .players
            .into_iter()
            .map(|p| ParsedSeat {
                seat_number: p.seat_number,
                name: p.name,
                position: p.position,
                starting_stack: round_clean(p.starting_stack),
                hole_cards: p.hole_cards,
                hole_cards_text: p.hole_cards.map(|c| format!("{} {}", card_to_string(c[0]), card_to_string(c[1]))),
                is_hero: p.is_hero,
            })
            .collect();

        ParsedHand {
            format,
            hand_id,
            table_name,
            is_tournament: self.is_tournament,
            unit: self.unit,
            small_blind: small_blind.map(round_clean),
            big_blind: self.big_blind.map(round_clean),
            ante: ante.map(round_clean),
            player_count,
            seats,
            hero_name,
            hero_cards,
            pot_type,
            board,
            spots: self.spots,
            warnings: self.warnings,
        }
    }
}

fn pot_type_label(pt: PotType) -> &'static str {
    match pt {
        PotType::Limped => "Limped Pot",
        PotType::SingleRaised => "SRP",
        PotType::ThreeBet => "3-Bet Pot",
        PotType::FourBetPlus => "4-Bet+ Pot",
    }
}

fn format_amount_brief(raw: f64, big_blind: Option<f64>, unit: &AmountUnit) -> String {
    if let Some(bb) = big_blind.filter(|&b| b > 0.0) {
        let in_bb = round_clean(raw / bb);
        format!("{in_bb:.2} bb")
    } else {
        match unit {
            AmountUnit::Chips => format!("{raw:.2} chips"),
            AmountUnit::Currency(sym) => format!("{raw:.2} {sym}"),
        }
    }
}

// =====================================================================================
// Heuristic Starting-Range Suggestions
// =====================================================================================

/// Produces clearly labelled heuristic starting ranges for an imported heads-up spot.
///
/// These ranges mirror the solver's built-in study presets and are always marked
/// `is_suggestion: true` so the user knows to review and adjust them (especially on
/// Turn or River imports where prior postflop betting has narrowed ranges).
pub fn suggest_ranges(
    is_heads_up_table: bool,
    is_tournament: bool,
    oop_pos: &str,
    ip_pos: &str,
    pot_type: PotType,
    aggressor: PreflopAggressor,
    street: Street,
) -> SuggestedRanges {
    let format_tag = if is_heads_up_table {
        "Heads-Up"
    } else if is_tournament {
        "MTT"
    } else {
        "6-Max"
    };

    let (oop_range, ip_range, base_label): (&str, &str, String) = if is_heads_up_table {
        match pot_type {
            PotType::Limped => (
                "22+,A2s+,K2s+,Q2s+,J2s+,T2s+,92s+,83s+,73s+,63s+,52s+,42s+,32s,A2o+,K2o+,Q4o+,J6o+,T6o+,96o+,86o+,75o+,65o,54o",
                "88-22,A9s-A2s,K9s-K2s,Q9s-Q2s,J8s-J2s,T8s-T2s,97s-92s,87s-83s,76s-73s,65s-63s,54s-52s,43s-42s,32s,ATo-A2o,KTo-K2o,QTo-Q4o,J9o-J5o,T9o-T6o,98o-96o,87o-85o,76o-75o,65o,54o",
                format!("{format_tag} · {ip_pos} vs {oop_pos} · Limped"),
            ),
            PotType::SingleRaised => (
                "99-22,AJs-A2s,KJs-K2s,Q2s+,J2s+,T4s+,95s+,84s+,74s+,63s+,53s+,43s,AJo-A2o,KQo-K5o,QJo-Q7o,JTo-J7o,T9o-T7o,98o-97o,87o-86o,76o,65o",
                "22+,A2s+,K2s+,Q2s+,J2s+,T2s+,94s+,84s+,74s+,63s+,53s+,43s,A2o+,K2o+,Q4o+,J6o+,T6o+,96o+,86o+,76o,65o",
                format!("{format_tag} · {ip_pos} vs {oop_pos} · SRP"),
            ),
            PotType::ThreeBet => {
                if aggressor == PreflopAggressor::Oop {
                    (
                        "88+,A8s+,A5s-A2s,K9s+,Q9s+,J9s+,T8s+,98s,87s,76s,65s,ATo+,KJo+,QJo",
                        "JJ-44,AQs-A2s,KQs-K7s,QJs-Q8s,JTs-J8s,T9s-T8s,98s-97s,87s-86s,76s,65s,54s,AQo-A9o,KQo-KTo,QJo-QTo,JTo",
                        format!("{format_tag} · {oop_pos} 3-Bet vs {ip_pos}"),
                    )
                } else {
                    (
                        "JJ-55,AQs-A7s,KQs-K9s,QJs-Q9s,JTs-J9s,T9s,98s,87s,76s,AQo-ATo,KQo-KJo,QJo",
                        "99+,ATs+,A5s-A3s,KTs+,QTs+,J9s+,T9s,98s,87s,76s,AJo+,KQo",
                        format!("{format_tag} · {ip_pos} 3-Bet vs {oop_pos}"),
                    )
                }
            }
            PotType::FourBetPlus => (
                "TT+,AJs+,KQs,AQo+",
                "JJ+,AQs+,AKo,A5s,KQs",
                format!("{format_tag} · {oop_pos} vs {ip_pos} · 4-Bet+"),
            ),
        }
    } else {
        match pot_type {
            PotType::Limped => (
                "99-22,A9s-A2s,K9s-K2s,Q9s-Q2s,J8s-J4s,T8s-T5s,97s-95s,87s-85s,76s-75s,65s-64s,54s,A9o-A2o,K9o-K5o,Q9o-Q7o,J9o-J7o,T9o-T7o,98o,87o,76o",
                "99-22,ATs-A2s,KTs-K2s,QTs-Q4s,J9s-J6s,T9s-T6s,98s-96s,87s-85s,76s-75s,65s,54s,ATo-A4o,KTo-K7o,QTo-Q8o,J9o+,T9o,98o",
                format!("{format_tag} · {oop_pos} vs {ip_pos} · Limped"),
            ),
            PotType::SingleRaised => {
                if oop_pos == "SB" && ip_pos == "BB" {
                    (
                        "22+,A2s+,K2s+,Q4s+,J6s+,T6s+,96s+,85s+,75s+,64s+,54s,A2o+,K7o+,Q9o+,J9o+,T9o,98o",
                        "99-22,AJs-A2s,KJs-K2s,Q2s+,J4s+,T5s+,95s+,85s+,74s+,63s+,53s+,43s,AJo-A2o,K8o+,Q9o+,J9o+,T8o+,98o,87o",
                        format!("{format_tag} · SB vs BB · SRP"),
                    )
                } else if oop_pos == "BB" && ip_pos == "BTN" {
                    (
                        "JJ-22,AQs-A2s,KQs-K2s,QJs-Q4s,JTs-J6s,T9s-T6s,98s-96s,87s-85s,76s-75s,65s-64s,54s,53s,43s,AQo-A7o,A5o-A4o,KQo-K9o,QJo-Q9o,JTo-J9o,T9o,98o",
                        "22+,A2s+,K2s+,Q2s+,J4s+,T6s+,96s+,85s+,75s+,64s+,54s,A3o+,K8o+,Q9o+,J9o+,T9o,98o",
                        format!("{format_tag} · BTN vs BB · SRP"),
                    )
                } else if oop_pos == "BB" && ip_pos == "CO" {
                    (
                        "JJ-22,AJs-A2s,KQs-K4s,QJs-Q6s,JTs-J7s,T9s-T7s,98s-96s,87s-86s,76s-75s,65s,54s,AJo-A9o,KQo-KTo,QJo-QTo,JTo,T9o",
                        "22+,A2s+,K5s+,Q7s+,J8s+,T8s+,97s+,87s,76s,65s,54s,A9o+,KTo+,QTo+,JTo",
                        format!("{format_tag} · CO vs BB · SRP"),
                    )
                } else if oop_pos == "BB" && matches!(ip_pos, "HJ" | "LJ" | "MP") {
                    (
                        "TT-22,AJs-A2s,KQs-K5s,QJs-Q7s,JTs-J8s,T9s-T8s,98s-97s,87s-86s,76s,65s,54s,AJo-ATo,KQo-KTo,QJo,JTo",
                        "33+,A2s+,K8s+,Q9s+,J9s+,T9s,98s,87s,76s,65s,ATo+,KJo+,QJo",
                        format!("{format_tag} · {ip_pos} vs BB · SRP"),
                    )
                } else if oop_pos == "BB" {
                    (
                        "TT-22,AJs-A2s,KQs-K6s,QJs-Q8s,JTs-J8s,T9s-T8s,98s-97s,87s-86s,76s,65s,54s,AJo-ATo,KQo-KJo,QJo",
                        "55+,A2s+,K9s+,QTs+,JTs,T9s,98s,87s,76s,AJo+,KQo",
                        format!("{format_tag} · {ip_pos} vs BB · SRP"),
                    )
                } else if aggressor == PreflopAggressor::Oop {
                    (
                        "44+,A2s+,K7s+,Q9s+,J9s+,T9s,98s,87s,76s,65s,ATo+,KJo+,QJo",
                        "TT-22,AQs-ATs,KQs-KTs,QJs-QTs,JTs,T9s,98s,87s,76s,AQo-AJo,KQo",
                        format!("{format_tag} · {oop_pos} Open vs {ip_pos} Call · SRP"),
                    )
                } else {
                    (
                        "TT-22,AJs-A2s,KQs-K6s,QJs-Q8s,JTs-J8s,T9s-T8s,98s,87s,76s,65s,AJo-ATo,KQo-KJo,QJo",
                        "33+,A2s+,K6s+,Q8s+,J8s+,T8s+,97s+,87s,76s,65s,A9o+,KTo+,QJo",
                        format!("{format_tag} · {ip_pos} vs {oop_pos} · SRP"),
                    )
                }
            }
            PotType::ThreeBet => {
                if aggressor == PreflopAggressor::Oop {
                    (
                        "88+,A9s+,A5s-A4s,K9s+,QTs+,J9s+,T9s,98s,87s:0.5,76s:0.5,65s:0.5,AJo+,KQo",
                        "JJ-55,AQs-A2s,KQs-K9s,QJs-Q9s,JTs-J9s,T9s,98s,87s,76s,65s,AQo-ATo,KQo-KJo,QJo",
                        format!("{format_tag} · {oop_pos} 3-Bet vs {ip_pos}"),
                    )
                } else {
                    (
                        "JJ-66,AQs-ATs,KQs-KTs,QJs-QTs,JTs,T9s,98s,87s,AQo,KQo:0.5",
                        "TT+,ATs+,A5s-A4s,KTs+,QTs+,JTs,T9s:0.5,98s:0.5,76s:0.5,65s:0.5,AQo+,AJo:0.5,KQo",
                        format!("{format_tag} · {ip_pos} 3-Bet vs {oop_pos}"),
                    )
                }
            }
            PotType::FourBetPlus => {
                if aggressor == PreflopAggressor::Oop {
                    (
                        "JJ+,AQs+,A5s,KQs:0.5,AKo",
                        "QQ-99,AQs-AJs,KQs,AQo",
                        format!("{format_tag} · {oop_pos} 4-Bet vs {ip_pos}"),
                    )
                } else {
                    (
                        "QQ-99,AQs-AJs,KQs,AQo",
                        "JJ+,AQs+,A5s,KQs:0.5,AKo",
                        format!("{format_tag} · {ip_pos} 4-Bet vs {oop_pos}"),
                    )
                }
            }
        }
    };

    let street_caveat = match street {
        Street::Flop => {
            "Suggested preflop starting ranges (heuristic approximation) — review and adjust to match your table before solving."
        }
        Street::Turn => {
            "Suggested preflop starting ranges (heuristic approximation; NOT narrowed for flop betting) — trim both ranges to reflect flop action before solving."
        }
        Street::River => {
            "Suggested preflop starting ranges (heuristic approximation; NOT narrowed for flop/turn betting) — trim both ranges to reflect earlier streets before solving."
        }
    };

    SuggestedRanges {
        oop_range: oop_range.to_string(),
        ip_range: ip_range.to_string(),
        label: base_label,
        is_suggestion: true,
        note: street_caveat.to_string(),
    }
}

// =====================================================================================
// PHH (Poker Hand History TOML) Parser
// =====================================================================================

#[derive(Debug, Deserialize)]
struct RawPhh {
    variant: Option<String>,
    #[serde(default)]
    antes: Option<Vec<f64>>,
    #[serde(default)]
    ante_trimming_status: Option<bool>,
    #[serde(default)]
    blinds_or_straddles: Option<Vec<f64>>,
    #[serde(default)]
    min_bet: Option<f64>,
    starting_stacks: Option<Vec<f64>>,
    #[serde(default)]
    actions: Vec<String>,
    #[serde(default)]
    players: Option<Vec<String>>,
    #[serde(default)]
    currency: Option<String>,
    #[serde(default)]
    hand: Option<toml::Value>,
    #[serde(default)]
    table: Option<toml::Value>,
    #[serde(default)]
    event: Option<String>,
}

/// Parses an open Poker Hand History (PHH) TOML document.
pub fn parse_phh(input: &str) -> Result<ParsedHand, HandHistoryError> {
    check_input_bounds(input)?;
    let trimmed = strip_bom(input).trim();
    if trimmed.is_empty() {
        return Err(HandHistoryError::new("PHH input is empty"));
    }

    let raw: RawPhh = toml::from_str(trimmed).map_err(|e| HandHistoryError::new(format!("invalid PHH TOML: {e}")))?;

    let variant = raw
        .variant
        .as_deref()
        .map(str::trim)
        .ok_or_else(|| HandHistoryError::new("PHH file is missing required `variant` field"))?;

    if !variant.eq_ignore_ascii_case("NT") {
        return Err(HandHistoryError::new(format!(
            "unsupported PHH variant `{variant}`: RiverMind supports No-Limit Texas Hold'em (`variant = \"NT\"`)"
        )));
    }

    let starting_stacks = raw
        .starting_stacks
        .ok_or_else(|| HandHistoryError::new("PHH file is missing required `starting_stacks` array"))?;
    let n = starting_stacks.len();
    if !(2..=MAX_PLAYERS).contains(&n) {
        return Err(HandHistoryError::new(format!(
            "PHH `starting_stacks` must have between 2 and {MAX_PLAYERS} players, got {n}"
        )));
    }
    for (i, &s) in starting_stacks.iter().enumerate() {
        validate_amount(s, &format!("starting_stacks[{i}]"))?;
        if s <= 0.0 {
            return Err(HandHistoryError::new(format!("starting_stacks[{i}] must be positive, got {s}")));
        }
    }

    if raw.actions.len() > MAX_ACTIONS {
        return Err(HandHistoryError::new(format!(
            "PHH `actions` has {} entries; maximum supported is {MAX_ACTIONS}",
            raw.actions.len()
        )));
    }

    let blinds = match raw.blinds_or_straddles {
        Some(b) => {
            if b.len() != n {
                return Err(HandHistoryError::new(format!(
                    "PHH `blinds_or_straddles` length ({}) does not match player count ({n})",
                    b.len()
                )));
            }
            for (i, &v) in b.iter().enumerate() {
                validate_amount(v, &format!("blinds_or_straddles[{i}]"))?;
            }
            b
        }
        None => vec![0.0; n],
    };

    let antes = match raw.antes {
        Some(a) => {
            if a.len() != n {
                return Err(HandHistoryError::new(format!(
                    "PHH `antes` length ({}) does not match player count ({n})",
                    a.len()
                )));
            }
            for (i, &v) in a.iter().enumerate() {
                validate_amount(v, &format!("antes[{i}]"))?;
            }
            a
        }
        None => vec![0.0; n],
    };

    let min_bet = match raw.min_bet {
        Some(mb) => Some(validate_amount(mb, "min_bet")?),
        None => None,
    };

    let player_names: Vec<String> = match raw.players {
        Some(names) if names.len() == n => names
            .into_iter()
            .enumerate()
            .map(|(i, name)| {
                let t = name.trim();
                if t.is_empty() {
                    format!("p{}", i + 1)
                } else {
                    t.to_string()
                }
            })
            .collect(),
        Some(names) => {
            return Err(HandHistoryError::new(format!(
                "PHH `players` length ({}) does not match player count ({n})",
                names.len()
            )));
        }
        None => (1..=n).map(|i| format!("p{i}")).collect(),
    };

    // Determine postflop acting order.
    // For 3+ players in PHH, p1 (index 0) is SB and pN (index N-1) is BTN, so index order IS postflop order.
    // For 2 players (heads-up), PHH typically lists [SB/BTN, BB] (blinds = [1, 2]), where BB acts FIRST postflop.
    // We also honor explicit postflop action order if a postflop action is present.
    let phh_to_postflop: Vec<usize> = if n == 2 {
        let first_postflop_phh = detect_first_postflop_phh_actor(&raw.actions);
        let p0_is_oop = match first_postflop_phh {
            Some(0) => true,
            Some(1) => false,
            _ => {
                if (blinds[0] - blinds[1]).abs() > 1e-9 {
                    // Whoever posted the larger blind is BB (OOP postflop).
                    blinds[0] > blinds[1]
                } else {
                    // Fallback: whoever acted first preflop is BTN/SB (IP postflop), so the other is OOP.
                    matches!(detect_first_preflop_phh_actor(&raw.actions), Some(1))
                }
            }
        };
        if p0_is_oop {
            vec![0, 1]
        } else {
            vec![1, 0]
        }
    } else {
        (0..n).collect()
    };

    // Build inverse mapping: postflop_idx -> phh_idx
    let mut postflop_to_phh = vec![0usize; n];
    for (phh_idx, &pf_idx) in phh_to_postflop.iter().enumerate() {
        postflop_to_phh[pf_idx] = phh_idx;
    }

    let pos_labels = position_labels(n);
    let players: Vec<ReplayPlayer> = (0..n)
        .map(|pf_idx| {
            let phh_idx = postflop_to_phh[pf_idx];
            ReplayPlayer {
                seat_number: (phh_idx + 1) as u8,
                name: player_names[phh_idx].clone(),
                position: pos_labels[pf_idx].to_string(),
                starting_stack: starting_stacks[phh_idx],
                remaining_stack: starting_stacks[phh_idx],
                street_committed: 0.0,
                folded: false,
                hole_cards: None,
                is_hero: false,
            }
        })
        .collect();

    let (small_blind, big_blind) = infer_phh_blinds(&blinds, min_bet);
    let max_ante = antes.iter().copied().fold(0.0f64, f64::max);
    let ante_val = if max_ante > 0.0 { Some(max_ante) } else { None };
    let is_tournament = raw.currency.is_none()
        && raw
            .event
            .as_deref()
            .map(|e| {
                e.to_ascii_lowercase().contains("tourney")
                    || e.to_ascii_lowercase().contains("tournament")
                    || e.to_ascii_lowercase().contains("wsop")
            })
            .unwrap_or(false);
    let unit = match raw.currency.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(c) => AmountUnit::Currency(c.to_string()),
        None => AmountUnit::Chips,
    };

    let mut replay = HandReplay::new(players, big_blind, is_tournament, unit);

    // Post antes first (with optional PHH ante trimming).
    let ante_trim = raw.ante_trimming_status.unwrap_or(false);
    let min_stack = starting_stacks.iter().copied().fold(f64::INFINITY, f64::min);
    for (phh_idx, &a) in antes.iter().enumerate() {
        if a > 0.0 {
            let eff_ante = if ante_trim { a.min(min_stack) } else { a };
            replay.post_ante(phh_to_postflop[phh_idx], eff_ante);
        }
    }

    // Post blinds / straddles.
    for (phh_idx, &b) in blinds.iter().enumerate() {
        if b > 0.0 {
            replay.post_blind(phh_to_postflop[phh_idx], b, 0.0);
        }
    }

    // Replay PHH action strings.
    let mut pending_board: Vec<Card> = Vec::new();
    for (action_idx, raw_action) in raw.actions.iter().enumerate() {
        let tokens: Vec<&str> = raw_action.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }
        match tokens[0] {
            "d" => {
                if tokens.len() < 2 {
                    continue;
                }
                match tokens[1] {
                    "dh" => {
                        if tokens.len() >= 4 {
                            if let Some(phh_idx) = parse_phh_player_token(tokens[2], n) {
                                if let Some(cards) = parse_phh_hole_cards(tokens[3]) {
                                    replay.record_hole_cards(phh_to_postflop[phh_idx], cards);
                                }
                            }
                        }
                    }
                    "db" => {
                        if tokens.len() < 3 {
                            return Err(HandHistoryError::new(format!(
                                "PHH action #{action_idx} `{raw_action}` is missing board cards"
                            )));
                        }
                        let card_str = tokens[2..].join("");
                        let dealt = parse_compact_cards(&card_str).map_err(|e| {
                            HandHistoryError::new(format!("PHH action #{action_idx} bad board cards: {e}"))
                        })?;
                        if dealt.is_empty() {
                            continue;
                        }
                        pending_board.extend(dealt);
                        let total_len = replay.board.len() + pending_board.len();
                        if total_len > 5 {
                            return Err(HandHistoryError::new(format!(
                                "PHH action #{action_idx} deals more than 5 board cards ({total_len})"
                            )));
                        }
                        let next_street = match (replay.street, total_len) {
                            (None, 3) => Some(Street::Flop),
                            (Some(Street::Flop), 4) => Some(Street::Turn),
                            (Some(Street::Turn), 5) => Some(Street::River),
                            _ => None,
                        };
                        if let Some(st) = next_street {
                            let batch = std::mem::take(&mut pending_board);
                            replay.enter_street(st, &batch)?;
                        }
                    }
                    _ => {}
                }
            }
            actor => {
                let Some(phh_idx) = parse_phh_player_token(actor, n) else {
                    replay.warnings.push(format!("ignored unrecognized PHH actor `{actor}` at action #{action_idx}"));
                    continue;
                };
                if tokens.len() < 2 {
                    continue;
                }
                let pf_idx = phh_to_postflop[phh_idx];
                match tokens[1] {
                    "f" => replay.fold(pf_idx),
                    "cc" | "c" => replay.check_or_call(pf_idx, None),
                    "cbr" | "b" | "r" => {
                        let amt_tok = tokens.get(2).ok_or_else(|| {
                            HandHistoryError::new(format!(
                                "PHH action #{action_idx} `{raw_action}` is missing bet/raise amount"
                            ))
                        })?;
                        let amt: f64 = amt_tok.parse().map_err(|_| {
                            HandHistoryError::new(format!("PHH action #{action_idx} has invalid amount `{amt_tok}`"))
                        })?;
                        let amt = validate_amount(amt, "cbr")?;
                        replay.commit_to(pf_idx, amt);
                    }
                    "sm" => {
                        if let Some(card_tok) = tokens.get(2) {
                            if let Some(cards) = parse_phh_hole_cards(card_tok) {
                                replay.record_hole_cards(pf_idx, cards);
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    let hand_id = raw.hand.map(toml_value_to_string);
    let table_name = raw.table.map(toml_value_to_string).or(raw.event);

    Ok(replay.into_parsed_hand(HandHistoryFormat::Phh, hand_id, table_name, small_blind, ante_val))
}

fn toml_value_to_string(v: toml::Value) -> String {
    match v {
        toml::Value::String(s) => s,
        other => other.to_string(),
    }
}

fn parse_phh_player_token(tok: &str, player_count: usize) -> Option<usize> {
    let rest = tok.strip_prefix('p')?;
    let num: usize = rest.parse().ok()?;
    if num >= 1 && num <= player_count {
        Some(num - 1)
    } else {
        None
    }
}

fn parse_phh_hole_cards(tok: &str) -> Option<[Card; 2]> {
    if tok.contains('?') {
        return None;
    }
    let cards = parse_compact_cards(tok).ok()?;
    if cards.len() == 2 {
        Some([cards[0], cards[1]])
    } else {
        None
    }
}

fn parse_compact_cards(s: &str) -> Result<Vec<Card>, String> {
    let chars: Vec<char> = s.chars().filter(|c| !c.is_whitespace() && *c != ',' && *c != '[' && *c != ']').collect();
    if chars.is_empty() {
        return Ok(Vec::new());
    }
    if !chars.len().is_multiple_of(2) {
        return Err(format!("odd card string length in `{s}`"));
    }
    let mut out = Vec::with_capacity(chars.len() / 2);
    let mut seen = 0u64;
    for pair in chars.as_chunks::<2>().0 {
        let mut buf = String::with_capacity(2);
        buf.push(pair[0]);
        buf.push(pair[1]);
        let c = parse_card(&buf)?;
        if seen & card_mask(c) != 0 {
            return Err(format!("duplicate card {}", card_to_string(c)));
        }
        seen |= card_mask(c);
        out.push(c);
    }
    Ok(out)
}

fn detect_first_postflop_phh_actor(actions: &[String]) -> Option<usize> {
    let mut saw_board = false;
    for a in actions {
        let mut it = a.split_whitespace();
        let Some(first) = it.next() else {
            continue;
        };
        if first == "d" {
            if it.next() == Some("db") {
                saw_board = true;
            }
            continue;
        }
        if saw_board {
            if let Some(idx) = parse_phh_player_token(first, 2) {
                let verb = it.next().unwrap_or("");
                if matches!(verb, "f" | "cc" | "c" | "cbr" | "b" | "r") {
                    return Some(idx);
                }
            }
        }
    }
    None
}

fn detect_first_preflop_phh_actor(actions: &[String]) -> Option<usize> {
    for a in actions {
        let mut it = a.split_whitespace();
        let Some(first) = it.next() else {
            continue;
        };
        if first == "d" {
            if it.next() == Some("db") {
                return None;
            }
            continue;
        }
        if let Some(idx) = parse_phh_player_token(first, 2) {
            let verb = it.next().unwrap_or("");
            if matches!(verb, "f" | "cc" | "c" | "cbr" | "b" | "r") {
                return Some(idx);
            }
        }
    }
    None
}

fn infer_phh_blinds(blinds: &[f64], min_bet: Option<f64>) -> (Option<f64>, Option<f64>) {
    let mut nonzero: Vec<f64> = blinds.iter().copied().filter(|&b| b > 0.0).collect();
    nonzero.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let sb = nonzero.first().copied();
    let bb = match min_bet.filter(|&m| m > 0.0) {
        Some(m) => Some(m),
        None => {
            if nonzero.len() >= 2 {
                Some(nonzero[1])
            } else {
                nonzero.first().copied()
            }
        }
    };
    (sb, bb)
}

// =====================================================================================
// PokerStars Text Hand History Parser
// =====================================================================================

#[derive(Debug, Clone)]
struct RawPsSeat {
    seat_number: u8,
    name: String,
    stack: f64,
}

/// Parses a PokerStars-style plain-text hand history (cash or tournament, 2–10 max).
pub fn parse_pokerstars(input: &str) -> Result<ParsedHand, HandHistoryError> {
    check_input_bounds(input)?;
    let trimmed = strip_bom(input).trim();
    if trimmed.is_empty() {
        return Err(HandHistoryError::new("PokerStars hand history is empty"));
    }

    let lines: Vec<&str> = trimmed.lines().take(MAX_LINES + 1).collect();
    if lines.len() > MAX_LINES {
        return Err(HandHistoryError::new(format!("PokerStars hand history exceeds maximum line count ({MAX_LINES})")));
    }

    // Locate header line.
    let header_idx = lines
        .iter()
        .position(|l| {
            let t = l.trim();
            t.starts_with("PokerStars ") || t.contains("Hold'em No Limit") || t.contains("No Limit Hold'em")
        })
        .ok_or_else(|| {
            HandHistoryError::new(
                "missing PokerStars header line (expected e.g. `PokerStars Hand #...: Hold'em No Limit (...)`)",
            )
        })?;

    let header = lines[header_idx].trim();
    // Reject non-NLHE poker variants explicitly.
    let header_lower = header.to_ascii_lowercase();
    if !header_lower.contains("hold'em no limit") && !header_lower.contains("no limit hold'em") {
        if header_lower.contains("omaha")
            || header_lower.contains("stud")
            || header_lower.contains("razz")
            || header_lower.contains("draw")
            || header_lower.contains("hold'em limit")
            || header_lower.contains("pot limit")
        {
            return Err(HandHistoryError::new(
                "unsupported poker variant: RiverMind supports No-Limit Texas Hold'em (`Hold'em No Limit`) only",
            ));
        }
        return Err(HandHistoryError::new("could not confirm No-Limit Texas Hold'em in PokerStars header"));
    }

    let is_tournament = header_lower.contains("tournament #");
    let hand_id = extract_ps_hand_id(header);
    let (mut small_blind, mut big_blind, mut unit) = extract_ps_stakes(header, is_tournament);

    let mut table_name: Option<String> = None;
    let mut button_seat: Option<u8> = None;
    let mut raw_seats: Vec<RawPsSeat> = Vec::new();
    let mut action_start_idx = lines.len();

    for (idx, &raw_line) in lines.iter().enumerate().skip(header_idx + 1) {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("Table ") {
            let (tname, btn) = parse_ps_table_line(line);
            if tname.is_some() {
                table_name = tname;
            }
            if btn.is_some() {
                button_seat = btn;
            }
            continue;
        }
        if line.starts_with("Seat ") {
            if let Some(seat) = parse_ps_seat_line(line)? {
                if raw_seats.len() < MAX_PLAYERS {
                    raw_seats.push(seat);
                }
            }
            continue;
        }
        // First non-Table, non-Seat line starts blinds/antes/actions.
        action_start_idx = idx;
        break;
    }

    if raw_seats.len() < 2 {
        return Err(HandHistoryError::new(format!(
            "PokerStars hand history must have at least 2 active seated players, found {}",
            raw_seats.len()
        )));
    }

    // Order active seats clockwise strictly AFTER the button seat:
    // index 0 is first to act postflop (`BB` in HU, `SB` in 3+ handed),
    // last index is the button (`BTN/SB` in HU, `BTN` in 3+ handed).
    let max_seat = raw_seats.iter().map(|s| s.seat_number).max().unwrap_or(9).max(button_seat.unwrap_or(1));
    let btn = button_seat.unwrap_or_else(|| raw_seats.last().map(|s| s.seat_number).unwrap_or(1));
    raw_seats.sort_by_key(|s| clockwise_order_after_button(s.seat_number, btn, max_seat));

    let n = raw_seats.len();
    let labels = position_labels(n);
    let players: Vec<ReplayPlayer> = raw_seats
        .iter()
        .enumerate()
        .map(|(i, s)| ReplayPlayer {
            seat_number: s.seat_number,
            name: s.name.clone(),
            position: labels[i].to_string(),
            starting_stack: s.stack,
            remaining_stack: s.stack,
            street_committed: 0.0,
            folded: false,
            hole_cards: None,
            is_hero: false,
        })
        .collect();

    // Build name -> postflop index lookup, plus longest-name-first ordering for prefix matching.
    let mut name_to_idx: HashMap<String, usize> = HashMap::with_capacity(n);
    let mut names_by_len: Vec<(String, usize)> = Vec::with_capacity(n);
    for (i, p) in players.iter().enumerate() {
        name_to_idx.insert(p.name.clone(), i);
        names_by_len.push((p.name.clone(), i));
    }
    names_by_len.sort_by_key(|a| std::cmp::Reverse(a.0.len()));

    let mut replay = HandReplay::new(players, big_blind, is_tournament, unit.clone());
    let mut ante_seen: Option<f64> = None;
    let mut in_summary_or_second_run = false;
    let mut action_count = 0usize;

    for &raw_line in lines.iter().skip(action_start_idx) {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        // Stop at the start of a second hand if multiple hands were pasted together.
        if line.starts_with("PokerStars ") && !replay.spots.is_empty() {
            replay.warnings.push("multiple hands detected in input; imported the first hand only".to_string());
            break;
        }
        if line.starts_with("*** SUMMARY ***") || line.starts_with("*** SECOND ") {
            in_summary_or_second_run = true;
            continue;
        }
        if line.starts_with("*** SHOW DOWN ***") {
            replay.finish_street();
            in_summary_or_second_run = true;
            continue;
        }
        if in_summary_or_second_run {
            // Still capture revealed cards in showdown if helpful.
            if let Some((idx, rest)) = match_ps_player_action(line, &names_by_len) {
                if let Some(cards) = parse_ps_shows_cards(rest) {
                    replay.record_hole_cards(idx, cards);
                }
            }
            continue;
        }

        if line.starts_with("*** HOLE CARDS ***") {
            continue;
        }

        if line.starts_with("*** FLOP ***") || line.starts_with("*** FIRST FLOP ***") {
            let cards = extract_ps_board_cards_from_header(line)?;
            if cards.len() != 3 {
                return Err(HandHistoryError::new(format!("expected 3 flop cards in `{line}`, got {}", cards.len())));
            }
            replay.enter_street(Street::Flop, &cards)?;
            continue;
        }
        if line.starts_with("*** TURN ***") || line.starts_with("*** FIRST TURN ***") {
            let cards = extract_ps_new_street_card_from_header(line, 4)?;
            replay.enter_street(Street::Turn, &cards)?;
            continue;
        }
        if line.starts_with("*** RIVER ***") || line.starts_with("*** FIRST RIVER ***") {
            let cards = extract_ps_new_street_card_from_header(line, 5)?;
            replay.enter_street(Street::River, &cards)?;
            continue;
        }

        if let Some(rest) = line.strip_prefix("Dealt to ") {
            if let Some((name, cards)) = parse_ps_dealt_to(rest) {
                if let Some(&idx) = name_to_idx.get(name) {
                    replay.players[idx].is_hero = true;
                    replay.record_hole_cards(idx, cards);
                }
            }
            continue;
        }

        if let Some(rest) = line.strip_prefix("Uncalled bet (") {
            if let Some((amt_str, after)) = rest.split_once(") returned to ") {
                if let Some(amt) = parse_money_amount(amt_str) {
                    let amt = validate_amount(amt, "uncalled bet")?;
                    let target = after.trim();
                    if let Some(&idx) = name_to_idx.get(target) {
                        replay.return_uncalled(idx, amt);
                    }
                }
            }
            continue;
        }

        if let Some((idx, rest)) = match_ps_player_action(line, &names_by_len) {
            action_count += 1;
            if action_count > MAX_ACTIONS {
                return Err(HandHistoryError::new(format!(
                    "PokerStars hand exceeds maximum action count ({MAX_ACTIONS})"
                )));
            }
            let r = rest.trim();
            if let Some(after) = r.strip_prefix("posts the ante ") {
                if let Some(amt) = parse_leading_money(after) {
                    let amt = validate_amount(amt, "ante")?;
                    ante_seen = Some(ante_seen.map_or(amt, |prev| prev.max(amt)));
                    replay.post_ante(idx, amt);
                }
            } else if let Some(after) = r.strip_prefix("posts small & big blinds ") {
                if let Some(total) = parse_leading_money(after) {
                    let total = validate_amount(total, "dead+live blinds")?;
                    let live = big_blind.unwrap_or(total * (2.0 / 3.0)).min(total);
                    let dead = (total - live).max(0.0);
                    replay.post_blind(idx, live, dead);
                }
            } else if let Some(after) = r.strip_prefix("posts small blind ") {
                if let Some(amt) = parse_leading_money(after) {
                    let amt = validate_amount(amt, "small blind")?;
                    if small_blind.is_none() {
                        small_blind = Some(amt);
                    }
                    replay.post_blind(idx, amt, 0.0);
                }
            } else if let Some(after) = r.strip_prefix("posts big blind ") {
                if let Some(amt) = parse_leading_money(after) {
                    let amt = validate_amount(amt, "big blind")?;
                    if big_blind.is_none() {
                        big_blind = Some(amt);
                        replay.big_blind = Some(amt);
                    }
                    replay.post_blind(idx, amt, 0.0);
                }
            } else if let Some(after) = r.strip_prefix("posts straddle ") {
                if let Some(amt) = parse_leading_money(after) {
                    let amt = validate_amount(amt, "straddle")?;
                    replay.post_blind(idx, amt, 0.0);
                }
            } else if r.starts_with("folds") {
                replay.fold(idx);
            } else if r.starts_with("checks") {
                replay.check_or_call(idx, Some(0.0));
            } else if let Some(after) = r.strip_prefix("calls ") {
                if let Some(amt) = parse_leading_money(after) {
                    let amt = validate_amount(amt, "call")?;
                    replay.check_or_call(idx, Some(amt));
                } else {
                    replay.check_or_call(idx, None);
                }
            } else if let Some(after) = r.strip_prefix("bets ") {
                if let Some(amt) = parse_leading_money(after) {
                    let amt = validate_amount(amt, "bet")?;
                    replay.bet_increment(idx, amt);
                }
            } else if let Some(after) = r.strip_prefix("raises ") {
                if let Some((_, to_part)) = after.split_once(" to ") {
                    if let Some(total) = parse_leading_money(to_part) {
                        let total = validate_amount(total, "raise total")?;
                        replay.commit_to(idx, total);
                    }
                } else if let Some(inc) = parse_leading_money(after) {
                    let inc = validate_amount(inc, "raise")?;
                    replay.bet_increment(idx, inc);
                }
            } else if let Some(cards) = parse_ps_shows_cards(r) {
                replay.record_hole_cards(idx, cards);
            }
        }
    }

    // Detect currency symbol from stakes if still Chips on a cash hand.
    if !is_tournament && matches!(unit, AmountUnit::Chips) {
        if header.contains('$') {
            unit = AmountUnit::Currency("USD".to_string());
        } else if header.contains('€') {
            unit = AmountUnit::Currency("EUR".to_string());
        } else if header.contains('£') {
            unit = AmountUnit::Currency("GBP".to_string());
        }
        replay.unit = unit;
    }

    Ok(replay.into_parsed_hand(HandHistoryFormat::PokerStars, hand_id, table_name, small_blind, ante_seen))
}

fn clockwise_order_after_button(seat: u8, button: u8, max_seat: u8) -> u8 {
    let m = max_seat.max(1);
    let s = seat.saturating_sub(1) % m;
    let b = button.saturating_sub(1) % m;
    (s + m - ((b + 1) % m)) % m
}

fn extract_ps_hand_id(header: &str) -> Option<String> {
    let idx = header.find('#')?;
    let after = header.get(idx + 1..)?;
    let id: String = after.chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    if id.is_empty() {
        None
    } else {
        Some(id)
    }
}

fn extract_ps_stakes(header: &str, is_tournament: bool) -> (Option<f64>, Option<f64>, AmountUnit) {
    let mut unit = if is_tournament {
        AmountUnit::Chips
    } else if header.contains("EUR") || header.contains('€') {
        AmountUnit::Currency("EUR".to_string())
    } else if header.contains("GBP") || header.contains('£') {
        AmountUnit::Currency("GBP".to_string())
    } else if header.contains("USD") || header.contains('$') {
        AmountUnit::Currency("USD".to_string())
    } else {
        AmountUnit::Chips
    };

    // Scan parenthesized groups from left to right for `<sb>/<bb>`.
    let mut rest = header;
    while let Some(open) = rest.find('(') {
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(')') else {
            break;
        };
        let inside = &after_open[..close];
        if let Some((left, right)) = inside.split_once('/') {
            if let (Some(sb), Some(bb)) = (parse_money_amount(left), parse_leading_money(right)) {
                if !is_tournament {
                    let upper = inside.to_ascii_uppercase();
                    if upper.contains("EUR") || inside.contains('€') {
                        unit = AmountUnit::Currency("EUR".to_string());
                    } else if upper.contains("GBP") || inside.contains('£') {
                        unit = AmountUnit::Currency("GBP".to_string());
                    } else if upper.contains("USD") || inside.contains('$') {
                        unit = AmountUnit::Currency("USD".to_string());
                    }
                }
                return (Some(sb), Some(bb), unit);
            }
        }
        rest = &after_open[close + 1..];
    }
    (None, None, unit)
}

fn parse_ps_table_line(line: &str) -> (Option<String>, Option<u8>) {
    let table_name = if let Some(start) = line.find('\'') {
        let after = &line[start + 1..];
        after.find('\'').map(|end| after[..end].to_string())
    } else {
        None
    };

    let button_seat = if let Some(pos) = line.find("Seat #") {
        let after = &line[pos + "Seat #".len()..];
        let digits: String = after.chars().take_while(|c| c.is_ascii_digit()).collect();
        digits.parse::<u8>().ok().filter(|&s| (1..=MAX_PLAYERS as u8).contains(&s))
    } else {
        None
    };

    (table_name, button_seat)
}

fn parse_ps_seat_line(line: &str) -> Result<Option<RawPsSeat>, HandHistoryError> {
    let rest = match line.strip_prefix("Seat ") {
        Some(r) => r,
        None => return Ok(None),
    };
    let (seat_str, after_colon) = match rest.split_once(": ") {
        Some(pair) => pair,
        None => return Ok(None),
    };
    let seat_number: u8 = match seat_str.trim().parse() {
        Ok(n) if (1..=MAX_PLAYERS as u8).contains(&n) => n,
        _ => return Ok(None),
    };
    if after_colon.ends_with("is sitting out") || after_colon.contains(") is sitting out") {
        return Ok(None);
    }
    let Some(in_chips_pos) = after_colon.rfind(" in chips") else {
        return Ok(None);
    };
    let before_in_chips = &after_colon[..in_chips_pos];
    let Some(open_paren) = before_in_chips.rfind(" (") else {
        return Ok(None);
    };
    let name = before_in_chips[..open_paren].trim();
    if name.is_empty() {
        return Ok(None);
    }
    let stack_str = &before_in_chips[open_paren + 2..];
    let Some(stack) = parse_money_amount(stack_str) else {
        return Err(HandHistoryError::new(format!("invalid stack amount in seat line: `{line}`")));
    };
    let stack = validate_amount(stack, "seat stack")?;
    if stack <= 0.0 {
        return Ok(None);
    }
    Ok(Some(RawPsSeat { seat_number, name: name.to_string(), stack }))
}

fn match_ps_player_action<'a>(line: &'a str, names_by_len: &[(String, usize)]) -> Option<(usize, &'a str)> {
    for (name, idx) in names_by_len {
        if let Some(after_name) = line.strip_prefix(name.as_str()) {
            if let Some(rest) = after_name.strip_prefix(": ") {
                return Some((*idx, rest));
            }
        }
    }
    None
}

fn parse_ps_dealt_to(rest: &str) -> Option<(&str, [Card; 2])> {
    let open = rest.rfind('[')?;
    let after_open = &rest[open + 1..];
    let close = after_open.find(']')?;
    let name = rest[..open].trim();
    let cards = parse_compact_cards(&after_open[..close]).ok()?;
    if cards.len() == 2 && !name.is_empty() {
        Some((name, [cards[0], cards[1]]))
    } else {
        None
    }
}

fn parse_ps_shows_cards(rest: &str) -> Option<[Card; 2]> {
    let after = rest.strip_prefix("shows [")?;
    let close = after.find(']')?;
    let cards = parse_compact_cards(&after[..close]).ok()?;
    if cards.len() == 2 {
        Some([cards[0], cards[1]])
    } else {
        None
    }
}

fn extract_ps_board_cards_from_header(line: &str) -> Result<Vec<Card>, HandHistoryError> {
    let open =
        line.find('[').ok_or_else(|| HandHistoryError::new(format!("missing `[...]` board cards in `{line}`")))?;
    let after = &line[open + 1..];
    let close = after.find(']').ok_or_else(|| HandHistoryError::new(format!("unclosed `[` in `{line}`")))?;
    parse_compact_cards(&after[..close]).map_err(|e| HandHistoryError::new(format!("bad board cards in `{line}`: {e}")))
}

fn extract_ps_new_street_card_from_header(line: &str, expected_total: usize) -> Result<Vec<Card>, HandHistoryError> {
    // PokerStars writes `*** TURN *** [Qs Jh 2h] [8c]`, or occasionally `*** TURN *** [Qs Jh 2h 8c]`.
    let mut brackets: Vec<&str> = Vec::new();
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let Some(close) = after.find(']') else {
            return Err(HandHistoryError::new(format!("unclosed `[` in `{line}`")));
        };
        brackets.push(&after[..close]);
        rest = &after[close + 1..];
    }
    if brackets.is_empty() {
        return Err(HandHistoryError::new(format!("missing `[...]` board cards in `{line}`")));
    }
    if brackets.len() >= 2 {
        let last = brackets[brackets.len() - 1];
        let cards = parse_compact_cards(last)
            .map_err(|e| HandHistoryError::new(format!("bad street card in `{line}`: {e}")))?;
        if cards.len() != 1 {
            return Err(HandHistoryError::new(format!("expected 1 new street card in `{line}`, got {}", cards.len())));
        }
        Ok(cards)
    } else {
        let all = parse_compact_cards(brackets[0])
            .map_err(|e| HandHistoryError::new(format!("bad street cards in `{line}`: {e}")))?;
        if all.len() == expected_total {
            Ok(vec![all[expected_total - 1]])
        } else if all.len() == 1 {
            Ok(all)
        } else {
            Err(HandHistoryError::new(format!("unexpected board card count ({}) in `{line}`", all.len())))
        }
    }
}

fn parse_money_amount(s: &str) -> Option<f64> {
    let trimmed = s.trim();
    let stripped = trimmed.trim_start_matches(['$', '€', '£', '¥', '+']).trim();
    if stripped.is_empty() {
        return None;
    }
    let cleaned: String = stripped.chars().filter(|&c| c != ',').collect();
    let val: f64 = cleaned.parse().ok()?;
    if val.is_finite() && val >= 0.0 {
        Some(val)
    } else {
        None
    }
}

fn parse_leading_money(s: &str) -> Option<f64> {
    let trimmed = s.trim_start();
    let stripped = trimmed.trim_start_matches(['$', '€', '£', '¥', '+']);
    let mut num = String::new();
    let mut saw_dot = false;
    for ch in stripped.chars() {
        if ch.is_ascii_digit() {
            num.push(ch);
        } else if ch == ',' {
            continue;
        } else if ch == '.' && !saw_dot {
            saw_dot = true;
            num.push(ch);
        } else {
            break;
        }
    }
    if num.is_empty() || num == "." {
        return None;
    }
    let val: f64 = num.parse().ok()?;
    if val.is_finite() && val >= 0.0 {
        Some(val)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::range::Range;

    #[test]
    fn every_suggested_range_parses_cleanly() {
        let positions = ["BB", "SB", "UTG", "HJ", "CO", "BTN", "BTN/SB"];
        let pot_types = [PotType::Limped, PotType::SingleRaised, PotType::ThreeBet, PotType::FourBetPlus];
        let aggs = [PreflopAggressor::Oop, PreflopAggressor::Ip, PreflopAggressor::None];
        let streets = [Street::Flop, Street::Turn, Street::River];

        for &hu in &[true, false] {
            for &mtt in &[true, false] {
                for &oop in &positions {
                    for &ip in &positions {
                        for &pt in &pot_types {
                            for &agg in &aggs {
                                for &st in &streets {
                                    let s = suggest_ranges(hu, mtt, oop, ip, pt, agg, st);
                                    assert!(s.is_suggestion);
                                    assert!(!s.note.is_empty());
                                    let r_oop = Range::parse(&s.oop_range)
                                        .unwrap_or_else(|e| panic!("bad oop range `{}`: {e}", s.oop_range));
                                    let r_ip = Range::parse(&s.ip_range)
                                        .unwrap_or_else(|e| panic!("bad ip range `{}`: {e}", s.ip_range));
                                    assert!(r_oop.weights().iter().sum::<f32>() > 0.0);
                                    assert!(r_ip.weights().iter().sum::<f32>() > 0.0);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn clockwise_order_matches_all_table_sizes() {
        // 6-max, button at seat 4 -> SB=5, BB=6, UTG=1, HJ=2, CO=3, BTN=4
        let mut seats = vec![1u8, 2, 3, 4, 5, 6];
        seats.sort_by_key(|&s| clockwise_order_after_button(s, 4, 6));
        assert_eq!(seats, vec![5, 6, 1, 2, 3, 4]);

        // Heads-up, button at seat 2 -> BB=1 (index 0, OOP), BTN/SB=2 (index 1, IP)
        let mut hu = vec![1u8, 2];
        hu.sort_by_key(|&s| clockwise_order_after_button(s, 2, 2));
        assert_eq!(hu, vec![1, 2]);

        // Heads-up, button at seat 1 -> BB=2 (index 0, OOP), BTN/SB=1 (index 1, IP)
        let mut hu2 = vec![1u8, 2];
        hu2.sort_by_key(|&s| clockwise_order_after_button(s, 1, 2));
        assert_eq!(hu2, vec![2, 1]);
    }
}
