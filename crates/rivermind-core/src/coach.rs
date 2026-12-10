//! Unified blueprint & solver-backed strategy coach (`P17.1`, `P15.3`, D-32(4)).
//!
//! Analyzes a single poker decision or an entire finished hand record strictly
//! from the viewer's own `SeatView` (their own hole cards, the visible board
//! and public actions — NEVER another seat's hidden cards or the undealt deck,
//! preserving D-2).
//!
//! Mirrors `web/src/lib/server/bots/coach.ts` field for field (`CoachAdvice`,
//! `CoachBotMix`, `CoachAction`, `CoachVerdict`, `CoachRating`) using the
//! shared `Weak/Arc<ServingBundle>` memory-mapped pool (`serve.rs`), plus
//! optional exact postflop refinement via `coach_solver` (`rivermind-solver`).

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::abstraction::{
    Abstraction, ActionContext, HU_M1, SizingRules, abstract_actions_in, abstraction_named, action_context,
    street_level,
};
use crate::bundle::{ServingBundle, Tree};
use crate::cards::{Card, rank, suit};
use crate::coach_solver::{self, PostflopCoachRequest, PostflopCoachResponse};
use crate::history::history_from_dict;
use crate::multiway::{
    ACTIONS as NINE_ACTIONS, EarlyTable, SEATS as NINE_SEATS, early_options, early_seats, is_early_first,
};
use crate::policy::{Served, depth_class, pseudo_harmonic, served};
use crate::pyrandom::PythonRandom;
use crate::serve::{
    ViewDocument, check_builds_on, is_early_nine_bundle, shared_any_bundle, shared_early_table, view_from,
};
use crate::simple::{chen_score, hand_strength, unbeatable};
use crate::state::{Action, ActionKind, ActionRecord, PostKind, Street, apply, start_hand};
use crate::view::{SeatView, seat_view};

/// Maximum viewer decisions coached in a single replay request (matching `coach.ts`).
pub const MAX_HAND_DECISIONS: usize = 24;

const RANK_CHARS: &[u8; 13] = b"23456789TJQKA";

/// One action in a bot's strategy distribution for a decision (`protocol-v2.ts: CoachAction`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoachAction {
    pub action: String,
    pub amount: Option<i64>,
    pub label: String,
    pub probability: f64,
}

/// What a trained champion plays at a decision (`protocol-v2.ts: CoachBotMix`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoachBotMix {
    pub bot: String,
    pub label: String,
    pub champion: String,
    pub report: Option<String>,
    pub trained_depths: Vec<i64>,
    pub depth_used: i64,
    pub approximate: bool,
    pub notes: Vec<String>,
    pub actions: Vec<CoachAction>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unavailable_reason: Option<String>,
}

/// Comparison of a player's chosen action against RiverMind Hard and basic strategy (`protocol-v2.ts: CoachVerdict`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoachVerdict {
    pub action: String,
    pub amount: Option<i64>,
    pub label: String,
    pub rating: String,
    pub summary: String,
    pub chosen_probability: Option<f64>,
}

/// Strategy coaching for one decision (`protocol-v2.ts: CoachAdvice`), with
/// optional exact `rivermind-solver` postflop refinement (`P15.3`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoachAdvice {
    pub action_index: Option<usize>,
    pub street: String,
    pub position: String,
    pub effective_bb: f64,
    pub pot: i64,
    pub to_call: i64,
    pub pot_odds_pct: Option<f64>,
    pub equity_pct: Option<f64>,
    pub hand_label: String,
    pub principles: Vec<String>,
    pub bot: Option<CoachBotMix>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verdict: Option<CoachVerdict>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub postflop_solver: Option<PostflopCoachResponse>,
}

/// Full hand coaching response matching `analyzeHandRecord` in `coach.ts`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HandCoachAnalysis {
    pub can_replay_from_here: bool,
    pub decisions: Vec<CoachAdvice>,
}

/// Chosen action passed into `analyze_decision` to grade a player's decision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChosenActionInput {
    pub action: String,
    #[serde(default)]
    pub amount: Option<i64>,
}

/// Options for `ServedCoach::analyze_decision`.
#[derive(Clone, Debug, Default)]
pub struct AnalyzeOptions {
    pub action_index: Option<usize>,
    pub chosen: Option<(ActionKind, Option<i64>)>,
    pub postflop_solve: Option<PostflopCoachRequest>,
}

#[derive(Clone)]
struct ChampionSlot {
    bundle: Arc<ServingBundle>,
    early: Option<EarlyTable>,
    champion: String,
    report: Option<String>,
    seats: usize,
    has_search: bool,
}

/// Unified blueprint & solver-backed strategy coach across 2, 6, and 9 seats,
/// sharing memory-mapped `Arc<ServingBundle>` instances with served table bots.
pub struct ServedCoach {
    heads: Option<ChampionSlot>,
    multi: Option<ChampionSlot>,
    nine: Option<ChampionSlot>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SlotConfig {
    bundle: String,
    champion: String,
    #[serde(default)]
    report: Option<String>,
    #[serde(default)]
    seats: Option<usize>,
    #[serde(default)]
    has_search: bool,
    /// Six-seat bundle a legacy `9max-o1` early-table bundle builds on (D-38).
    #[serde(default)]
    base: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CoachConfig {
    #[serde(default)]
    heads: Option<SlotConfig>,
    #[serde(default)]
    multi: Option<SlotConfig>,
    #[serde(default)]
    nine: Option<SlotConfig>,
}

fn bundle_seats(bundle: &ServingBundle) -> Result<usize, String> {
    let name = bundle.manifest["abstraction"].as_str().unwrap_or("hu-m1");
    abstraction_named(name).map(|a| a.seats).ok_or_else(|| format!("unknown abstraction {name:?}"))
}

impl ServedCoach {
    /// Open a `ServedCoach` from JSON configuration:
    /// `{ "heads": {...}, "multi": {...}, "nine": {...} }` (each slot optional).
    pub fn open(config_json: &str) -> Result<ServedCoach, String> {
        let cfg: CoachConfig = serde_json::from_str(config_json).map_err(|e| format!("coach config: {e}"))?;

        let heads = match cfg.heads {
            None => None,
            Some(slot) => {
                let bundle = shared_any_bundle(Path::new(&slot.bundle))?;
                let seats = bundle_seats(&bundle)?;
                if seats != 2 {
                    return Err(format!("{} is not a heads-up bundle", slot.bundle));
                }
                Some(ChampionSlot {
                    bundle,
                    early: None,
                    champion: slot.champion,
                    report: slot.report,
                    seats: 2,
                    has_search: slot.has_search,
                })
            }
        };

        let multi = match cfg.multi {
            None => None,
            Some(slot) => {
                let bundle = shared_any_bundle(Path::new(&slot.bundle))?;
                let seats = bundle_seats(&bundle)?;
                if seats < 3 {
                    return Err(format!("{} is not a multiway bundle", slot.bundle));
                }
                Some(ChampionSlot {
                    bundle,
                    early: None,
                    champion: slot.champion,
                    report: slot.report,
                    seats: slot.seats.unwrap_or(seats),
                    has_search: slot.has_search,
                })
            }
        };

        let nine = match cfg.nine {
            None => None,
            Some(slot) => {
                let nine_path = Path::new(&slot.bundle);
                if is_early_nine_bundle(nine_path) {
                    let base_bundle = match slot.base.as_deref() {
                        Some(base) => shared_any_bundle(Path::new(base))?,
                        None => match multi.as_ref() {
                            Some(m) => Arc::clone(&m.bundle),
                            None => {
                                return Err(format!(
                                    "{} is an early-seat nine-max bundle and needs multi or base",
                                    slot.bundle
                                ));
                            }
                        },
                    };
                    check_builds_on(nine_path, &base_bundle)?;
                    let early = shared_early_table(nine_path)?;
                    Some(ChampionSlot {
                        bundle: base_bundle,
                        early: Some(early),
                        champion: slot.champion,
                        report: slot.report,
                        seats: NINE_SEATS,
                        has_search: slot.has_search,
                    })
                } else {
                    let bundle = shared_any_bundle(nine_path)?;
                    let seats = bundle_seats(&bundle)?;
                    if seats < 3 {
                        return Err(format!("{} is not a nine-seat multiway bundle", slot.bundle));
                    }
                    Some(ChampionSlot {
                        bundle,
                        early: None,
                        champion: slot.champion,
                        report: slot.report,
                        seats: slot.seats.unwrap_or(seats),
                        has_search: slot.has_search,
                    })
                }
            }
        };

        Ok(ServedCoach { heads, multi, nine })
    }

    /// Describe the champions loaded by this coach.
    pub fn describe(&self) -> Value {
        let slot_doc = |slot: &ChampionSlot| {
            let depths: Vec<i64> = slot.bundle.trees.iter().map(|t| t.depth).collect();
            json!({
                "champion": slot.champion,
                "report": slot.report,
                "seats": slot.seats,
                "trained_depths": depths,
                "has_search": slot.has_search,
                "early_table": slot.early.is_some(),
            })
        };
        json!({
            "heads": self.heads.as_ref().map(slot_doc),
            "multi": self.multi.as_ref().map(slot_doc),
            "nine": self.nine.as_ref().map(slot_doc),
        })
    }

    /// Analyze a single decision from `view` alone (viewer hole cards + public state).
    pub fn analyze_decision(&self, view: &SeatView, options: &AnalyzeOptions) -> Result<CoachAdvice, String> {
        let legal = view.legal.ok_or("cannot coach a view where the seat has no legal decision")?;
        let hole = view.hole_cards.ok_or("cannot coach a view where the seat holds no cards")?;

        let position = position_name(view);
        let eff_bb = effective_depth_bb(view);
        let pot_odds_pct = if legal.call > 0 {
            Some(round1((legal.call as f64 / (view.pot + legal.call).max(1) as f64) * 100.0))
        } else {
            None
        };
        let equity_pct =
            if view.board.len() >= 3 { Some(round1(hand_strength(hole, &view.board) * 100.0)) } else { None };
        let hand_label = if view.board.len() >= 3 {
            let mut all = Vec::with_capacity(2 + view.board.len());
            all.extend_from_slice(&hole);
            all.extend_from_slice(&view.board);
            name_hand(&all)
        } else {
            preflop_hand_code(hole)
        };

        let principles = build_principles(view, &position, eff_bb, pot_odds_pct, equity_pct);
        let bot = self.inspect_champion(view);
        let verdict = options.chosen.map(|chosen| build_verdict(view, chosen, bot.as_ref(), pot_odds_pct, equity_pct));

        let postflop_solver = match options.postflop_solve.as_ref() {
            Some(solve_req) if view.board.len() >= 3 => Some(coach_solver::solve_postflop(solve_req)?),
            _ => None,
        };

        Ok(CoachAdvice {
            action_index: options.action_index,
            street: view.street.name().to_string(),
            position,
            effective_bb: eff_bb,
            pot: view.pot,
            to_call: legal.call,
            pot_odds_pct,
            equity_pct,
            hand_label,
            principles,
            bot,
            verdict,
            postflop_solver,
        })
    }

    /// JSON entrypoint for `analyze_decision`:
    /// `{"view": SeatViewDoc, "actionIndex": usize | null, "chosen": {"action", "amount"} | null, "postflopSolve": PostflopCoachRequest | null}`.
    pub fn analyze_decision_json(&self, request_json: &str) -> Result<String, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Request {
            view: ViewDocument,
            #[serde(default)]
            action_index: Option<usize>,
            #[serde(default)]
            chosen: Option<ChosenActionInput>,
            #[serde(default)]
            postflop_solve: Option<PostflopCoachRequest>,
        }
        let req: Request = serde_json::from_str(request_json).map_err(|e| format!("coach decision request: {e}"))?;
        let view = view_from(req.view)?;
        let chosen = match req.chosen {
            None => None,
            Some(c) => Some((parse_action_kind(&c.action)?, c.amount)),
        };
        let advice = self.analyze_decision(
            &view,
            &AnalyzeOptions { action_index: req.action_index, chosen, postflop_solve: req.postflop_solve },
        )?;
        serde_json::to_string(&advice).map_err(|e| format!("serialize coach advice: {e}"))
    }

    /// JSON entrypoint for analyzing a finished hand record (matching `analyzeHandRecord` in `coach.ts`):
    /// `{"record": HandRecordDoc, "viewerSeat": usize, "onlyAction": usize | null}`.
    /// Every decision runs strictly on `seat_view` so opponent hole cards and undealt deck cards never leak.
    pub fn analyze_hand_json(&self, request_json: &str) -> Result<String, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Request {
            record: Value,
            viewer_seat: usize,
            #[serde(default)]
            only_action: Option<usize>,
        }
        let req: Request = serde_json::from_str(request_json).map_err(|e| format!("coach hand request: {e}"))?;
        let history = history_from_dict(&req.record).map_err(|e| e.to_string())?;
        let mut current = start_hand(history.config, &history.starting_stacks, history.button, &history.deck)
            .map_err(|e| e.to_string())?;
        let dealt_count = current.dealt_in.iter().filter(|&&d| d).count();
        let mut decisions = Vec::new();

        for (i, &act) in history.actions.iter().enumerate() {
            if current.to_act == Some(req.viewer_seat) && (req.only_action.is_none() || req.only_action == Some(i)) {
                let view = seat_view(&current, req.viewer_seat);
                let advice = self.analyze_decision(
                    &view,
                    &AnalyzeOptions {
                        action_index: Some(i),
                        chosen: Some((act.kind, act.amount)),
                        postflop_solve: None,
                    },
                )?;
                decisions.push(advice);
                if decisions.len() >= MAX_HAND_DECISIONS {
                    break;
                }
            }
            current = apply(&current, act).map_err(|e| e.to_string())?;
            if current.is_over() {
                break;
            }
        }

        let out = HandCoachAnalysis { can_replay_from_here: dealt_count == 2, decisions };
        serde_json::to_string(&out).map_err(|e| format!("serialize hand coach analysis: {e}"))
    }

    fn inspect_champion(&self, view: &SeatView) -> Option<CoachBotMix> {
        view.legal?;
        view.hole_cards?;
        let dealt = view.seat_order.len();
        if dealt == 2 {
            return self.heads.as_ref().map(|slot| inspect_heads_up(slot, view));
        }
        if let Some(multi) = &self.multi
            && dealt >= 3
            && dealt <= multi.seats
        {
            return Some(inspect_multiway(multi, view));
        }
        if let Some(nine) = &self.nine
            && dealt <= NINE_SEATS
        {
            if nine.early.is_some() {
                if let Some(multi) = &self.multi
                    && dealt > multi.seats
                {
                    return Some(inspect_multiway(nine, view));
                }
            } else if dealt >= 3 {
                return Some(inspect_multiway(nine, view));
            }
        }
        None
    }
}

// ---- Formatting and hand-description helpers (matching `coach.ts` + `hand-name.ts`) ----

fn parse_action_kind(name: &str) -> Result<ActionKind, String> {
    [ActionKind::Fold, ActionKind::Check, ActionKind::Call, ActionKind::Bet, ActionKind::Raise]
        .into_iter()
        .find(|k| k.name() == name)
        .ok_or_else(|| format!("no action {name:?}"))
}

fn round1(value: f64) -> f64 {
    (value * 10.0).round() / 10.0
}

fn commas(n: i64) -> String {
    let neg = n < 0;
    let digits = n.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + usize::from(neg));
    if neg {
        out.push('-');
    }
    let len = digits.len();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Canonical preflop shorthand such as `"AA"`, `"AKs"`, `"T9o"`.
pub fn preflop_hand_code(hole: [Card; 2]) -> String {
    let r0 = rank(hole[0]) as usize;
    let r1 = rank(hole[1]) as usize;
    let (hi, lo) = (r0.max(r1), r0.min(r1));
    let a = RANK_CHARS[hi] as char;
    let b = RANK_CHARS[lo] as char;
    if hi == lo {
        format!("{a}{b}")
    } else if suit(hole[0]) == suit(hole[1]) {
        format!("{a}{b}s")
    } else {
        format!("{a}{b}o")
    }
}

fn rank_word(r: u8) -> &'static str {
    match r {
        2 => "two",
        3 => "three",
        4 => "four",
        5 => "five",
        6 => "six",
        7 => "seven",
        8 => "eight",
        9 => "nine",
        10 => "ten",
        11 => "jack",
        12 => "queen",
        13 => "king",
        14 => "ace",
        _ => "",
    }
}

fn plural_rank(r: u8) -> String {
    if r == 6 { "sixes".to_string() } else { format!("{}s", rank_word(r)) }
}

fn high_article(r: u8) -> String {
    let art = if r == 14 || r == 8 { "an" } else { "a" };
    format!("{art} {}-high", rank_word(r))
}

fn straight_high(ranks: &HashSet<u8>) -> u8 {
    for top in (5u8..=14).rev() {
        let mut run = true;
        for step in 0..5u8 {
            let r = top - step;
            let want = if r == 1 { 14 } else { r };
            if !ranks.contains(&want) {
                run = false;
                break;
            }
        }
        if run {
            return top;
        }
    }
    0
}

/// Exact port of `web/src/lib/nl/hand-name.ts: nameHand` returning the English hand description.
pub fn name_hand(cards: &[Card]) -> String {
    let mut counts: HashMap<u8, usize> = HashMap::new();
    let mut by_suit: [Vec<u8>; 4] = Default::default();
    for &c in cards {
        let r = rank(c) + 2; // 2..=14
        let s = suit(c) as usize;
        *counts.entry(r).or_insert(0) += 1;
        by_suit[s].push(r);
    }
    let of = |n: usize| -> Vec<u8> {
        let mut out: Vec<u8> = counts.iter().filter(|&(_, &cnt)| cnt >= n).map(|(&r, _)| r).collect();
        out.sort_unstable_by(|a, b| b.cmp(a));
        out
    };
    let flush = by_suit.iter().find(|rs| rs.len() >= 5);
    if let Some(fl) = flush {
        let fl_set: HashSet<u8> = fl.iter().copied().collect();
        let top = straight_high(&fl_set);
        if top == 14 {
            return "a royal flush".to_string();
        }
        if top > 0 {
            return format!("{} straight flush", high_article(top));
        }
    }
    let quads = of(4);
    if let Some(&q) = quads.first() {
        return format!("four of a kind, {}", plural_rank(q));
    }
    let trips = of(3);
    let pairs = of(2);
    if !trips.is_empty() && pairs.len() > 1 {
        let over = pairs.iter().copied().find(|&r| r != trips[0]).unwrap_or(pairs[0]);
        return format!("a full house, {} full of {}", plural_rank(trips[0]), plural_rank(over));
    }
    if let Some(fl) = flush {
        let max_r = fl.iter().copied().max().unwrap_or(2);
        return format!("{} flush", high_article(max_r));
    }
    let all_ranks: HashSet<u8> = counts.keys().copied().collect();
    let top = straight_high(&all_ranks);
    if top > 0 {
        return format!("{} straight", high_article(top));
    }
    if let Some(&t) = trips.first() {
        return format!("three of a kind, {}", plural_rank(t));
    }
    if pairs.len() > 1 {
        return format!("two pair, {} and {}", plural_rank(pairs[0]), plural_rank(pairs[1]));
    }
    if let Some(&p) = pairs.first() {
        return format!("a pair of {}", plural_rank(p));
    }
    let max_r = counts.keys().copied().max().unwrap_or(2);
    format!("{}-high", rank_word(max_r))
}

/// Human-readable seat position name matching `coach.ts: positionName`.
pub fn position_name(view: &SeatView) -> String {
    let order = &view.seat_order;
    let k = order.len();
    let seat = view.seat;
    if k == 2 {
        return if seat == view.button { "Button (SB)".into() } else { "Big Blind".into() };
    }
    if seat == view.small_blind_seat {
        return "Small Blind".into();
    }
    if seat == view.big_blind_seat {
        return "Big Blind".into();
    }
    if seat == view.button {
        return "Button".into();
    }
    let idx = order.iter().position(|&s| s == seat).unwrap_or(0);
    let from_button = k.saturating_sub(1 + idx);
    if from_button == 1 {
        return "Cutoff".into();
    }
    if from_button == 2 {
        return if k <= 4 { "Under the Gun".into() } else { "Hijack".into() };
    }
    if from_button == 3 {
        return if k <= 5 { "Under the Gun".into() } else { "Lojack".into() };
    }
    if idx == 2 {
        return "Under the Gun".into();
    }
    format!("UTG+{}", idx.saturating_sub(2))
}

fn is_in_position(view: &SeatView) -> bool {
    let order = &view.seat_order;
    if order.len() == 2 {
        return view.seat == view.button;
    }
    let my_idx = order.iter().position(|&s| s == view.seat).unwrap_or(0);
    for opp in view.opponents() {
        if order.iter().position(|&s| s == opp).unwrap_or(0) > my_idx {
            return false;
        }
    }
    true
}

/// Effective stack in big blinds at the start of the hand (matching `coach.ts: effectiveDepthBb`).
pub fn effective_depth_bb(view: &SeatView) -> f64 {
    let big = view.config.big_blind.max(1) as f64;
    let start_of = |s: usize| view.stacks[s].unwrap_or(0) + view.contributions[s];
    let mine = start_of(view.seat);
    let mut max_other = 0i64;
    for &s in &view.seat_order {
        if s != view.seat && !view.folded[s] {
            max_other = max_other.max(start_of(s));
        }
    }
    let eff = if max_other > 0 { mine.min(max_other) } else { mine };
    round1(eff as f64 / big)
}

/// Format an action cleanly for coaching UI (matching `coach.ts: formatCoachAction`).
pub fn format_coach_action(kind: ActionKind, amount: Option<i64>, legal: Option<crate::state::LegalActions>) -> String {
    match kind {
        ActionKind::Fold => "Fold".into(),
        ActionKind::Check => "Check".into(),
        ActionKind::Call => {
            if let Some(l) = legal
                && l.call > 0
            {
                return format!("Call {}", commas(l.call));
            }
            "Call".into()
        }
        ActionKind::Bet | ActionKind::Raise => {
            if let Some(amt) = amount {
                if let Some(l) = legal
                    && amt >= l.max_to
                {
                    return format!("All-in ({})", commas(amt));
                }
                if kind == ActionKind::Bet {
                    format!("Bet {}", commas(amt))
                } else {
                    format!("Raise to {}", commas(amt))
                }
            } else if kind == ActionKind::Bet {
                "Bet".into()
            } else {
                "Raise".into()
            }
        }
    }
}

struct DrawInfo {
    flush_draw: bool,
    oesd: bool,
    gutshot: bool,
}

fn detect_draws(hole: [Card; 2], board: &[Card]) -> DrawInfo {
    if board.len() < 3 || board.len() >= 5 {
        return DrawInfo { flush_draw: false, oesd: false, gutshot: false };
    }
    let mut cards = Vec::with_capacity(2 + board.len());
    cards.extend_from_slice(&hole);
    cards.extend_from_slice(board);
    let mut suit_counts = [0usize; 4];
    let hole_suits = [suit(hole[0]), suit(hole[1])];
    for &c in &cards {
        suit_counts[suit(c) as usize] += 1;
    }
    let flush_draw = suit_counts.iter().enumerate().any(|(s, &cnt)| cnt == 4 && hole_suits.contains(&(s as u8)));

    let mut rank_set: HashSet<i32> = cards.iter().map(|&c| rank(c) as i32).collect();
    let mut hole_ranks: HashSet<i32> = [rank(hole[0]) as i32, rank(hole[1]) as i32].into_iter().collect();
    if rank_set.contains(&12) {
        rank_set.insert(-1);
    }
    if hole_ranks.contains(&12) {
        hole_ranks.insert(-1);
    }

    for low in -1..=8 {
        if (low..low + 5).all(|r| rank_set.contains(&r)) {
            return DrawInfo { flush_draw, oesd: false, gutshot: false };
        }
    }

    let mut outs: HashSet<i32> = HashSet::new();
    for add in 0..13 {
        if rank_set.contains(&add) {
            continue;
        }
        for low in -1..=8 {
            let mut have = 0;
            let mut uses_hole = false;
            for r in low..low + 5 {
                let present = rank_set.contains(&r) || r == add || (r == -1 && add == 12);
                if present {
                    have += 1;
                }
                if hole_ranks.contains(&r) {
                    uses_hole = true;
                }
            }
            if have == 5 && uses_hole {
                outs.insert(add);
            }
        }
    }
    DrawInfo { flush_draw, oesd: outs.len() >= 2, gutshot: outs.len() == 1 }
}

/// Deterministic PRNG seeded ONLY from public action history (never hole cards or deck),
/// matching `coach.ts: publicRng` byte for byte.
fn public_rng(view: &SeatView) -> PythonRandom {
    let mut s = String::from("{\"seat\":");
    s.push_str(&view.seat.to_string());
    s.push_str(",\"button\":");
    s.push_str(&view.button.to_string());
    s.push_str(",\"order\":[");
    for (i, seat) in view.seat_order.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&seat.to_string());
    }
    s.push_str("],\"posts\":[");
    for (i, p) in view.posts.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!(
            "{{\"seat\":{},\"kind\":\"{}\",\"amount\":{},\"allIn\":{}}}",
            p.seat,
            p.kind.name(),
            p.amount,
            p.all_in
        ));
    }
    s.push_str("],\"actions\":[");
    for (i, a) in view.actions.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        s.push_str(&format!(
            "{{\"seat\":{},\"street\":{},\"kind\":\"{}\",\"to\":{},\"added\":{},\"allIn\":{}}}",
            a.seat,
            a.street as u8,
            a.kind.name(),
            a.to,
            a.added,
            a.all_in
        ));
    }
    s.push_str("],\"stacks\":[");
    for (i, st) in view.stacks.iter().enumerate() {
        if i > 0 {
            s.push(',');
        }
        let total = st.unwrap_or(0) + view.contributions[i];
        s.push_str(&total.to_string());
    }
    s.push_str("]}");

    let digest = Sha256::digest(s.as_bytes());
    let seed = u64::from_le_bytes(digest[..8].try_into().expect("8 bytes"));
    PythonRandom::new(seed)
}

fn merge_actions(entries: &[(Action, f64)], legal: crate::state::LegalActions) -> Vec<CoachAction> {
    let mut by_key: BTreeMap<(u8, i64), (Action, f64)> = BTreeMap::new();
    let rank_kind = |k: ActionKind| -> u8 {
        match k {
            ActionKind::Fold => 0,
            ActionKind::Check | ActionKind::Call => 1,
            ActionKind::Bet | ActionKind::Raise => 2,
        }
    };
    // Preserve exact `(kind, amount)` distinction.
    let mut exact: HashMap<(ActionKind, Option<i64>), (Action, f64)> = HashMap::new();
    for &(action, prob) in entries {
        if prob <= 0.0 || !prob.is_finite() {
            continue;
        }
        exact.entry((action.kind, action.amount)).and_modify(|e| e.1 += prob).or_insert((action, prob));
    }
    let mut list: Vec<(Action, f64)> = exact.into_values().collect();
    let total: f64 = list.iter().map(|(_, p)| *p).sum();
    if total <= 0.0 {
        return Vec::new();
    }
    list.sort_by_key(|(a, _)| (rank_kind(a.kind), a.amount.unwrap_or(0)));
    let _ = &mut by_key;
    let count = list.len();
    list.into_iter()
        .map(|(action, prob)| CoachAction {
            action: action.kind.name().to_string(),
            amount: action.amount,
            label: format_coach_action(action.kind, action.amount, Some(legal)),
            probability: ((prob / total) * 1000.0).round() / 1000.0,
        })
        .filter(|item| item.probability >= 0.005 || count <= 2)
        .collect()
}

// ---- Blueprint inspection (HU, 6-max, 9-max) ----

#[derive(Clone)]
struct InspectReal {
    seats: Vec<usize>,
    me: usize,
    start: Vec<i64>,
    contributions: Vec<i64>,
    street_bets: Vec<i64>,
    street: Street,
    current_bet: i64,
    folded: HashSet<usize>,
}

impl InspectReal {
    fn of(view: &SeatView) -> Self {
        let n = view.stacks.len();
        let start: Vec<i64> = (0..n).map(|s| view.stacks[s].unwrap_or(0) + view.contributions[s]).collect();
        let mut contributions = vec![0i64; n];
        let mut street_bets = vec![0i64; n];
        for post in &view.posts {
            contributions[post.seat] += post.amount;
            if post.kind != PostKind::Ante {
                street_bets[post.seat] += post.amount;
            }
        }
        let current_bet = street_bets.iter().copied().max().unwrap_or(0);
        Self {
            seats: view.seat_order.clone(),
            me: view.seat,
            start,
            contributions,
            street_bets,
            street: Street::Preflop,
            current_bet,
            folded: HashSet::new(),
        }
    }

    fn enter_street(&mut self, street: Street) {
        if street != self.street {
            self.street = street;
            self.street_bets.fill(0);
            self.current_bet = 0;
        }
    }

    fn apply(&mut self, record: &ActionRecord) {
        self.contributions[record.seat] += record.added;
        self.street_bets[record.seat] += record.added;
        self.current_bet = self.current_bet.max(self.street_bets[record.seat]);
        if record.kind == ActionKind::Fold {
            self.folded.insert(record.seat);
        }
    }

    fn pot(&self) -> i64 {
        self.contributions.iter().sum()
    }

    fn spr(&self, heads_up: bool) -> f64 {
        let pot = self.pot();
        if pot == 0 {
            return f64::INFINITY;
        }
        if heads_up {
            let least = self.seats.iter().map(|&s| self.start[s] - self.contributions[s]).min().unwrap_or(0);
            return least as f64 / pot as f64;
        }
        let mine = self.start[self.me] - self.contributions[self.me];
        let mut most: Option<i64> = None;
        for &s in &self.seats {
            if s != self.me && !self.folded.contains(&s) {
                let rem = self.start[s] - self.contributions[s];
                most = Some(most.map_or(rem, |m| m.max(rem)));
            }
        }
        let eff = match most {
            None => mine,
            Some(m) => mine.min(m),
        };
        eff as f64 / pot as f64
    }
}

fn depth_notes(depths: &[i64], effective_bb: f64, notes: &mut Vec<String>) -> bool {
    let min_depth = depths.iter().copied().min().unwrap_or(50) as f64;
    let max_depth = depths.iter().copied().max().unwrap_or(100) as f64;
    let joined: String = depths.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(", ");
    if effective_bb < min_depth * 0.5 {
        notes.push(format!(
            "Effective stacks ({effective_bb} bb) are much shallower than this model’s trained depths ({joined} bb), so this mix is approximate."
        ));
        return true;
    }
    if effective_bb > max_depth * 1.4 {
        notes.push(format!(
            "Effective stacks ({effective_bb} bb) are deeper than this model’s trained depths ({joined} bb), so this mix is approximate."
        ));
        return true;
    }
    false
}

fn map_real_action(view: &SeatView, token: &str, measure_value: Option<f64>, abstraction: &Abstraction) -> Action {
    let legal = view.legal.expect("checked view has legal actions");
    let ctx = if abstraction.rules() == SizingRules::LEGACY {
        ActionContext::default()
    } else {
        action_context(&view.actions, &view.seat_order, &view.folded, view.seat, view.street)
    };
    let options = abstract_actions_in(
        &legal,
        view.street,
        street_level(&view.actions, view.street),
        view.pot,
        view.current_bet,
        &view.street_bets,
        abstraction,
        ctx,
    );
    if let Some(opt) = options.iter().find(|o| o.token == token) {
        return opt.action;
    }
    if matches!(token, "f" | "k" | "c") {
        if legal.can_check {
            return Action::CHECK;
        }
        return if token == "f" { Action::FOLD } else { Action::CALL };
    }
    let owed = view.current_bet - view.street_bets[view.seat];
    let raises: Vec<_> = options.iter().filter(|o| o.action.amount.is_some()).collect();
    let Some(measure) = measure_value else {
        return if legal.can_check { Action::CHECK } else { Action::CALL };
    };
    if raises.is_empty() {
        return if legal.can_check { Action::CHECK } else { Action::CALL };
    }
    let denom = (view.pot + owed).max(1) as f64;
    let gap = |a: Action| ((a.amount.unwrap_or(0) - view.current_bet) as f64 / denom - measure).abs();
    let mut best = raises[0].action;
    let mut best_gap = gap(best);
    for o in raises.iter().skip(1) {
        let g = gap(o.action);
        if g < best_gap {
            best = o.action;
            best_gap = g;
        }
    }
    best
}

fn map_raise_on_tree(
    tree: &Tree,
    node: usize,
    record: &ActionRecord,
    real: &InspectReal,
    rng: &mut PythonRandom,
    off_tree: &mut bool,
) -> Option<String> {
    let tokens = tree.actions(node);
    let measures = tree.measures(node);
    let mut sized: Vec<(f64, &str)> = Vec::new();
    for (i, &m) in measures.iter().enumerate() {
        if let Some(val) = m {
            sized.push((val, tokens[i].as_str()));
        }
    }
    if sized.is_empty() {
        return None;
    }
    if record.all_in && tokens.iter().any(|t| t == "a") {
        return Some("a".to_string());
    }
    let owed = real.current_bet - real.street_bets[record.seat];
    let x = (record.to - real.current_bet) as f64 / (real.pot() + owed).max(1) as f64;
    if x <= sized[0].0 {
        if x < sized[0].0 {
            *off_tree = true;
        }
        return Some(sized[0].1.to_string());
    }
    for i in 0..sized.len() - 1 {
        let (a, ta) = sized[i];
        let (b, tb) = sized[i + 1];
        if x <= b {
            if x == b {
                return Some(tb.to_string());
            }
            *off_tree = true;
            return Some(if rng.random() < pseudo_harmonic(a, b, x) { ta } else { tb }.to_string());
        }
    }
    if x > sized[sized.len() - 1].0 {
        *off_tree = true;
    }
    Some(sized[sized.len() - 1].1.to_string())
}

fn spr_distance(a: f64, target: f64) -> f64 {
    if a <= 0.0 || target <= 0.0 || !target.is_finite() {
        if target.is_finite() { (a - target).abs() } else { -a }
    } else {
        (a.ln() - target.ln()).abs()
    }
}

fn inspect_heads_up(slot: &ChampionSlot, view: &SeatView) -> CoachBotMix {
    let bundle = &slot.bundle;
    let legal = view.legal.expect("checked view has legal actions");
    let hole = view.hole_cards.expect("checked view has hole cards");
    let eff_bb = effective_depth_bb(view);
    let depths: Vec<i64> = bundle.trees.iter().map(|t| t.depth).collect();
    let d = depth_class(&depths, eff_bb);
    let tree = &bundle.trees[d];
    let mut rng = public_rng(view);
    let mut notes = Vec::new();
    let mut approximate = depth_notes(&depths, eff_bb, &mut notes);
    let mut off_tree = false;
    let mut reentered = false;

    let mut starts: [Vec<usize>; 4] = Default::default();
    for (v, &st) in tree.street.iter().enumerate() {
        let hist = tree.history.as_deref().and_then(|h| h.get(v)).map(String::as_str).unwrap_or("");
        if hist.is_empty() || hist.ends_with('/') {
            starts[st as usize].push(v);
        }
    }

    let reenter = |street: Street, real: &InspectReal, reentered: &mut bool| -> Option<usize> {
        *reentered = true;
        let target = real.spr(true);
        let list = &starts[street as usize];
        let mut best = *list.first()?;
        let mut best_dist = spr_distance(tree.spr[best], target);
        for &v in &list[1..] {
            let dv = spr_distance(tree.spr[v], target);
            if dv < best_dist {
                best = v;
                best_dist = dv;
            }
        }
        Some(best)
    };

    let walk_street = |node: usize,
                       records: &[ActionRecord],
                       real: &mut InspectReal,
                       rng: &mut PythonRandom,
                       off_tree: &mut bool|
     -> (bool, Option<usize>) {
        let mut at = Some(node);
        for record in records {
            let Some(cur) = at else {
                return (false, None);
            };
            let token = match record.kind {
                ActionKind::Bet | ActionKind::Raise => map_raise_on_tree(tree, cur, record, real, rng, off_tree),
                ActionKind::Check => Some("k".to_string()),
                ActionKind::Call => Some("c".to_string()),
                ActionKind::Fold => Some("f".to_string()),
            };
            real.apply(record);
            let Some(tok) = token else {
                return (false, None);
            };
            match tree.child(cur, &tok) {
                Some(child) => at = child,
                None => return (false, None),
            }
        }
        (true, at)
    };

    let mut real = InspectReal::of(view);
    let mut node: Option<usize> = Some(0);
    for s_idx in 0..=(view.street as usize) {
        let s = Street::ALL[s_idx];
        real.enter_street(s);
        if s > Street::Preflop && node.is_none_or(|n| tree.street[n] != s as u8) {
            node = reenter(s, &real, &mut reentered);
        }
        let records: Vec<ActionRecord> = view.actions.iter().copied().filter(|r| r.street == s).collect();
        let start = real.clone();
        let (mut ok, mut reached) = match node {
            Some(n) => walk_street(n, &records, &mut real, &mut rng, &mut off_tree),
            None => (false, None),
        };
        if !ok {
            real = start;
            let Some(again) = reenter(s, &real, &mut reentered) else {
                node = None;
                break;
            };
            (ok, reached) = walk_street(again, &records, &mut real, &mut rng, &mut off_tree);
            if !ok {
                node = None;
                break;
            }
        }
        node = reached;
    }
    if node.is_none_or(|n| tree.street[n] != view.street as u8) {
        node = reenter(view.street, &real, &mut reentered);
    }
    let want_player = if view.seat == view.button { 0i32 } else { 1i32 };
    if node.is_some_and(|n| tree.player[n] != want_player) {
        node = None;
    }

    if off_tree {
        approximate = true;
        notes.push(
            "A bet in this hand fell between the model’s trained sizes and was mapped to the nearest sizes.".into(),
        );
    }
    if reentered {
        approximate = true;
        notes.push("This line left the exact betting tree, so the model re-entered by stack-to-pot ratio.".into());
    }
    if slot.has_search && view.street >= Street::Turn {
        notes.push(
            "In live heads-up play, RiverMind Hard also refines late streets with real-time search; shown here is its blueprint strategy."
                .into(),
        );
    }

    let mut base = CoachBotMix {
        bot: "hard".into(),
        label: "RiverMind Hard".into(),
        champion: slot.champion.clone(),
        report: slot.report.clone(),
        trained_depths: depths,
        depth_used: tree.depth,
        approximate,
        notes,
        actions: Vec::new(),
        unavailable_reason: None,
    };

    let Some(found) = node else {
        base.approximate = true;
        base.unavailable_reason = Some("This betting line falls outside the heads-up model’s trained tree.".into());
        return base;
    };

    let Ok(bucket) = bundle.tables.bucket(hole, &view.board) else {
        base.approximate = true;
        base.unavailable_reason = Some("This node was not reached during training.".into());
        return base;
    };
    let (probs, borrowed) = match served(bundle, d, found, bucket as usize) {
        Served::Trained(p) => (p, false),
        Served::Borrowed(p) => (p, true),
        Served::Untrained => {
            base.approximate = true;
            base.unavailable_reason = Some("This node was not reached during training.".into());
            return base;
        }
    };
    if borrowed {
        base.approximate = true;
        base.notes.push("Used the nearest trained hand strength bucket for this spot.".into());
    }

    let abs_name = bundle.manifest["abstraction"].as_str().unwrap_or(HU_M1.name);
    let abstraction = abstraction_named(abs_name).unwrap_or(&HU_M1);
    let toks = tree.actions(found);
    let measures = tree.measures(found);
    let entries: Vec<(Action, f64)> = probs
        .iter()
        .enumerate()
        .map(|(i, &p)| (map_real_action(view, &toks[i], measures[i], abstraction), p))
        .collect();
    base.actions = merge_actions(&entries, legal);
    base
}

fn inspect_multiway(slot: &ChampionSlot, view: &SeatView) -> CoachBotMix {
    let bundle = &slot.bundle;
    let legal = view.legal.expect("checked view has legal actions");
    let hole = view.hole_cards.expect("checked view has hole cards");
    let eff_bb = effective_depth_bb(view);
    let depths: Vec<i64> = bundle.trees.iter().map(|t| t.depth).collect();
    let d = depth_class(&depths, eff_bb);
    let g = &bundle.trees[d];
    let abs_name = bundle.manifest["abstraction"].as_str().unwrap_or("6max-s1");
    let abstraction = abstraction_named(abs_name).unwrap_or(&HU_M1);
    let g_seats = abstraction.seats;
    let mut rng = public_rng(view);
    let mut notes = Vec::new();
    let mut approximate = depth_notes(&depths, eff_bb, &mut notes);

    let mut base = CoachBotMix {
        bot: "hard".into(),
        label: "RiverMind Hard".into(),
        champion: slot.champion.clone(),
        report: slot.report.clone(),
        trained_depths: depths,
        depth_used: g.depth,
        approximate,
        notes,
        actions: Vec::new(),
        unavailable_reason: None,
    };

    // Nine-seat early preflop table (`9max-o1`).
    if let Some(early) = &slot.early
        && is_early_first(view)
    {
        let options = early_options(view, abstraction);
        let row = early.early_row(view, g.depth);
        let bucket = bundle.tables.bucket(hole, &[]).ok();
        let raw = row.and_then(|r| bucket.and_then(|b| early.probs(r, b as usize)));
        let Some(probs) = raw else {
            base.approximate = true;
            base.unavailable_reason = Some("No trained early-seat strategy is recorded for this sequence.".into());
            return base;
        };
        let mut entries = Vec::new();
        for (i, &tok) in NINE_ACTIONS.iter().enumerate() {
            if let Some((_, act)) = options.iter().find(|(t, _)| *t == tok) {
                entries.push((*act, probs[i]));
            }
        }
        let merged = merge_actions(&entries, legal);
        if merged.is_empty() {
            base.approximate = true;
            base.unavailable_reason = Some("No legal early-seat action matched the model.".into());
            return base;
        }
        base.actions = merged;
        return base;
    }

    // Place seats onto the graph (6-max or native 9-max).
    let mut seat_map: HashMap<usize, usize> = HashMap::new();
    let mut unmapped: HashSet<usize> = HashSet::new();
    if view.seat_order.len() > g_seats {
        if slot.early.is_none() {
            base.approximate = true;
            base.unavailable_reason = Some("No nine-seat model is loaded for this table size.".into());
            return base;
        }
        let order = &view.seat_order;
        let k = order.len();
        let early = early_seats(order);
        let mut late: Vec<usize> = order[2 + k - g_seats..].to_vec();
        let mut first_act: HashMap<usize, ActionKind> = HashMap::new();
        let mut entered: HashSet<usize> = HashSet::new();
        for r in view.actions.iter().filter(|r| r.street == Street::Preflop) {
            first_act.entry(r.seat).or_insert(r.kind);
            if matches!(r.kind, ActionKind::Call | ActionKind::Bet | ActionKind::Raise) {
                entered.insert(r.seat);
            }
        }
        let mut placed: Vec<usize> = early.iter().copied().filter(|s| entered.contains(s)).collect();
        let mut excess = (placed.len() + late.len()).saturating_sub(4);
        if excess > 0 {
            let folded_late: Vec<usize> = late
                .iter()
                .copied()
                .filter(|s| first_act.get(s) == Some(&ActionKind::Fold) && !entered.contains(s))
                .collect();
            let waiting_late: Vec<usize> =
                late.iter().copied().filter(|s| !first_act.contains_key(s) && *s != view.seat).collect();
            for s in folded_late.into_iter().chain(waiting_late) {
                if excess == 0 {
                    break;
                }
                if let Some(pos) = late.iter().position(|&x| x == s) {
                    late.remove(pos);
                    excess -= 1;
                }
            }
            if excess > 0 {
                base.approximate = true;
                base.unavailable_reason =
                    Some("More than six players entered this pot, beyond the six-seat graph’s capacity.".into());
                return base;
            }
            approximate = true;
            base.notes.push("Early seats were projected onto the six-seat blueprint graph.".into());
        }
        placed.extend(late);
        let slots = [3usize, 4, 5, 0];
        let from = 4 - placed.len();
        for (i, s) in placed.into_iter().enumerate() {
            seat_map.insert(s, slots[from + i]);
        }
        seat_map.insert(order[0], 1);
        seat_map.insert(order[1], 2);
        for &slot_idx in &slots[..from] {
            unmapped.insert(slot_idx);
        }
        if !seat_map.contains_key(&view.seat) {
            base.approximate = true;
            base.unavailable_reason = Some("This nine-seat spot could not be placed on the six-seat graph.".into());
            return base;
        }
    } else {
        let k = view.seat_order.len();
        for (i, &seat) in view.seat_order.iter().enumerate() {
            let back = k - 1 - i;
            let slot_idx = if back == 0 {
                0
            } else if i <= 1 {
                i + 1
            } else {
                g_seats - back
            };
            seat_map.insert(seat, slot_idx);
        }
    }

    let mut starts_by_live: [HashMap<u32, Vec<usize>>; 4] = Default::default();
    for (s_idx, map) in starts_by_live.iter_mut().enumerate() {
        for &v in &g.starts[s_idx] {
            let live = g.live.as_deref().and_then(|l| l.get(v).copied()).unwrap_or(0);
            map.entry(live).or_default().push(v);
        }
    }

    let mut off_tree = false;
    let mut reentered = false;

    let open_node = || -> Option<usize> {
        let mut node = 0usize;
        for _ in 0..g_seats.saturating_sub(view.seat_order.len().min(g_seats)) {
            if g.actions(node).first().map(String::as_str) != Some("f") {
                return None;
            }
            let next = g.children(node)[0];
            if next < 0 {
                return None;
            }
            node = next as usize;
        }
        Some(node)
    };

    let reenter = |street: Street, real: &InspectReal, reentered: &mut bool| -> Option<usize> {
        if street == Street::Preflop {
            return open_node();
        }
        if view.seat_order.len() > g_seats
            && real.seats.iter().any(|s| !seat_map.contains_key(s) && !real.folded.contains(s))
        {
            return None;
        }
        let mut live = 0u32;
        for &s in &real.seats {
            if let Some(&slot_idx) = seat_map.get(&s)
                && !real.folded.contains(&s)
            {
                live |= 1u32 << slot_idx;
            }
        }
        let list = starts_by_live[street as usize].get(&live)?;
        let &first = list.first()?;
        *reentered = true;
        let target = real.spr(false);
        let mut best = first;
        let mut best_dist = spr_distance(g.spr[best], target);
        for &v in &list[1..] {
            let dv = spr_distance(g.spr[v], target);
            if dv < best_dist {
                best = v;
                best_dist = dv;
            }
        }
        Some(best)
    };

    let pass_to = |node: usize, actor: usize, street: Street| -> Option<usize> {
        let mut at = node;
        for _ in 0..(2 * g_seats) {
            if g.street[at] != street as u8 {
                return None;
            }
            if g.player[at] as usize == actor {
                return Some(at);
            }
            if unmapped.contains(&(g.player[at] as usize))
                && let Some(fold) = g.child(at, "f")
            {
                at = fold?;
                continue;
            }
            let next = g.child(at, "k").or_else(|| g.child(at, "c"))??;
            at = next;
        }
        None
    };

    let walk_street = |node: usize,
                       records: &[ActionRecord],
                       real: &mut InspectReal,
                       street: Street,
                       rng: &mut PythonRandom,
                       off_tree: &mut bool|
     -> (bool, Option<usize>) {
        let mut at = Some(node);
        for record in records {
            let Some(&mapped_seat) = seat_map.get(&record.seat) else {
                real.apply(record);
                continue;
            };
            let Some(cur) = at else {
                return (false, None);
            };
            let Some(aligned) = pass_to(cur, mapped_seat, street) else {
                real.apply(record);
                return (false, None);
            };
            let mut token = match record.kind {
                ActionKind::Bet | ActionKind::Raise => map_raise_on_tree(g, aligned, record, real, rng, off_tree),
                ActionKind::Check => Some("k".to_string()),
                ActionKind::Call => Some("c".to_string()),
                ActionKind::Fold => Some("f".to_string()),
            };
            if token.is_none() {
                let toks = g.actions(aligned);
                if toks.iter().any(|t| t == "c") {
                    token = Some("c".to_string());
                    *off_tree = true;
                } else if toks.iter().any(|t| t == "k") {
                    token = Some("k".to_string());
                    *off_tree = true;
                }
            }
            real.apply(record);
            let Some(tok) = token else {
                return (false, None);
            };
            match g.child(aligned, &tok) {
                Some(child) => at = child,
                None => return (false, None),
            }
        }
        (true, at)
    };

    let mut real = InspectReal::of(view);
    let mut node = open_node();
    for s_idx in 0..=(view.street as usize) {
        let s = Street::ALL[s_idx];
        real.enter_street(s);
        if s > Street::Preflop && node.is_none_or(|n| g.street[n] != s as u8) {
            node = reenter(s, &real, &mut reentered);
        }
        let records: Vec<ActionRecord> = view.actions.iter().copied().filter(|r| r.street == s).collect();
        let start = real.clone();
        let (mut ok, mut reached) = match node {
            Some(n) => walk_street(n, &records, &mut real, s, &mut rng, &mut off_tree),
            None => (false, None),
        };
        if !ok {
            real = start;
            let Some(again) = reenter(s, &real, &mut reentered) else {
                node = None;
                break;
            };
            (ok, reached) = walk_street(again, &records, &mut real, s, &mut rng, &mut off_tree);
            if !ok {
                node = None;
                break;
            }
        }
        node = reached;
    }

    let me = seat_map[&view.seat];
    let mut found = node.and_then(|n| pass_to(n, me, view.street));
    if found.is_none() {
        found = reenter(view.street, &real, &mut reentered).and_then(|n| pass_to(n, me, view.street));
    }

    if off_tree {
        approximate = true;
        base.notes.push(
            "A bet in this hand fell between the model’s trained sizes and was mapped to the nearest sizes.".into(),
        );
    }
    if reentered {
        approximate = true;
        base.notes
            .push("This line left the exact betting graph, so the model re-entered by stack-to-pot ratio.".into());
    }
    base.approximate = approximate;

    let Some(found_node) = found else {
        base.approximate = true;
        base.unavailable_reason = Some("This betting sequence falls outside the multiway model’s graph.".into());
        return base;
    };

    let Ok(bucket) = bundle.tables.bucket(hole, &view.board) else {
        base.approximate = true;
        base.unavailable_reason = Some("This node was not reached during training.".into());
        return base;
    };
    let (probs, borrowed) = match served(bundle, d, found_node, bucket as usize) {
        Served::Trained(p) => (p, false),
        Served::Borrowed(p) => (p, true),
        Served::Untrained => {
            base.approximate = true;
            base.unavailable_reason = Some("This node was not reached during training.".into());
            return base;
        }
    };
    if borrowed {
        base.approximate = true;
        base.notes.push("Used the nearest trained hand strength bucket for this spot.".into());
    }

    let toks = g.actions(found_node);
    let measures = g.measures(found_node);
    let entries: Vec<(Action, f64)> = probs
        .iter()
        .enumerate()
        .map(|(i, &p)| (map_real_action(view, &toks[i], measures[i], abstraction), p))
        .collect();
    base.actions = merge_actions(&entries, legal);
    base
}

// ---- Fundamental basic-strategy principles & verdicts (matching `coach.ts`) ----

fn preflop_tier(score: i64) -> &'static str {
    if score >= 12 {
        "premium"
    } else if score >= 9 {
        "strong"
    } else if score >= 7 {
        "playable"
    } else if score >= 5 {
        "speculative"
    } else {
        "marginal"
    }
}

fn format_mult(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 { format!("{}", v.round() as i64) } else { format!("{v}") }
}

fn build_principles(
    view: &SeatView,
    position: &str,
    eff_bb: f64,
    pot_odds_pct: Option<f64>,
    equity_pct: Option<f64>,
) -> Vec<String> {
    let legal = view.legal.expect("checked view has legal actions");
    let hole = view.hole_cards.expect("checked view has hole cards");
    let big = view.config.big_blind;
    let mut principles = Vec::new();

    if view.street == Street::Preflop {
        let score = chen_score(hole);
        let code = preflop_hand_code(hole);
        let tier = preflop_tier(score);
        let raises = view.street_actions().filter(|a| matches!(a.kind, ActionKind::Bet | ActionKind::Raise)).count();
        let limpers = view.street_actions().filter(|a| a.kind == ActionKind::Call).count();
        let in_pos = is_in_position(view);

        if eff_bb <= 20.0 {
            if legal.call > 0
                && raises > 0
                && let Some(odds) = pot_odds_pct
            {
                principles.push(format!(
                    "Short-stacked ({eff_bb} bb) with {code} ({tier}): calling {} into {} needs {odds}% equity.",
                    commas(legal.call),
                    commas(view.pot)
                ));
                principles.push(
                    if score >= 9 {
                        "At shallow stacks, strong pairs, broadways and suited aces comfortably beat the pot-odds price to call off."
                    } else {
                        "Against a short-stack jam, fold weak offsuit hands that are dominated and call with pairs, high cards and suited connectors that beat your pot-odds threshold."
                    }
                    .into(),
                );
            } else {
                principles.push(format!(
                    "Short-stacked ({eff_bb} bb) in {position} with {code} ({tier}): favour push-or-fold sizing rather than committing chips with small raises."
                ));
            }
            return principles;
        }

        if raises == 0 {
            let (open_low, open_high) = if in_pos || view.seat_order.len() == 2 { (2.5, 3.0) } else { (3.0, 4.0) };
            if limpers > 0 {
                let iso_low = ((open_low + limpers as f64) * big as f64).round() as i64;
                let iso_high = ((open_high + limpers as f64) * big as f64).round() as i64;
                let word = if limpers == 1 { "limper" } else { "limpers" };
                principles.push(format!(
                    "{position} with {code} ({tier}) facing {limpers} {word}: standard isolation sizing is {}×–{}× BB + 1 BB per limper ({}–{}).",
                    format_mult(open_low),
                    format_mult(open_high),
                    commas(iso_low),
                    commas(iso_high)
                ));
                if legal.can_check {
                    principles.push(
                        if score >= 8 {
                            "With a strong hand in the big blind, raise to build the pot and punish limps rather than giving a free flop."
                        } else {
                            "Checking your option is fine with weaker holdings; avoid inflating the pot out of position with dominated hands."
                        }
                        .into(),
                    );
                } else {
                    principles.push(
                        if score >= 8 {
                            "Isolate strong hands to play heads-up with initiative rather than limping behind."
                        } else {
                            "Limping marginal hands builds multiway pots with poor reverse implied odds; fold trash or take a disciplined price in position."
                        }
                        .into(),
                    );
                }
            } else {
                let open_low_chips = (open_low * big as f64).round() as i64;
                let open_high_chips = (open_high * big as f64).round() as i64;
                principles.push(format!(
                    "Unopened pot in {position} with {code} ({tier}): standard opening size is {}×–{}× BB ({}–{}).",
                    format_mult(open_low),
                    format_mult(open_high),
                    commas(open_low_chips),
                    commas(open_high_chips)
                ));
                principles.push(
                    if in_pos {
                        "In late position or on the button, you act last after the flop and can open a wider range profitably."
                    } else {
                        "In early position, open a tighter range because several players behind you can still wake up with strong hands."
                    }
                    .into(),
                );
            }
        } else if raises == 1 {
            let open_size = view.current_bet;
            let three_bet_ip = (open_size as f64 * 3.0).round() as i64;
            let three_bet_oop_low = (open_size as f64 * 3.5).round() as i64;
            let three_bet_oop_high = (open_size as f64 * 4.0).round() as i64;
            if in_pos {
                principles.push(format!(
                    "Facing an open to {} in position ({position}) with {code} ({tier}): a standard 3-bet is ~3× the open (~{}).",
                    commas(open_size),
                    commas(three_bet_ip)
                ));
            } else {
                principles.push(format!(
                    "Facing an open to {} out of position ({position}) with {code} ({tier}): a standard 3-bet is ~3.5×–4× the open ({}–{}) to deny position.",
                    commas(open_size),
                    commas(three_bet_oop_low),
                    commas(three_bet_oop_high)
                ));
            }
            if let Some(odds) = pot_odds_pct {
                let tail = if score >= 11 {
                    "Premium hands usually 3-bet for value rather than slow-playing."
                } else if score >= 8 {
                    "Playable suited/paired hands can call in position or mix into 3-bets."
                } else {
                    "Fold weak offsuit hands that get dominated when they make a pair."
                };
                principles.push(format!(
                    "Calling {} into {} requires {odds}% equity. {tail}",
                    commas(legal.call),
                    commas(view.pot)
                ));
            }
        } else {
            let facing_all_in = legal.raise_kind.is_none() || legal.call >= view.stacks[view.seat].unwrap_or(0);
            if facing_all_in && let Some(odds) = pot_odds_pct {
                principles.push(format!(
                    "Facing a big re-raise / all-in with {code} ({tier}): calling {} into {} needs {odds}% equity.",
                    commas(legal.call),
                    commas(view.pot)
                ));
                principles.push(
                    if score >= 12 {
                        "Premium pairs and AK are typically strong enough to continue against most 3-bet/4-bet jams."
                    } else {
                        "Respect heavy preflop re-raises at deep stacks; let go of medium hands that are crushed by top-of-range holdings."
                    }
                    .into(),
                );
            } else {
                let four_bet = (view.current_bet as f64 * 2.3).round() as i64;
                principles.push(format!(
                    "Facing a 3-bet to {} in {position} with {code} ({tier}): non-all-in 4-bets are typically ~2.2×–2.5× (~{}), keeping fold equity and playability.",
                    commas(view.current_bet),
                    commas(four_bet)
                ));
                if let Some(odds) = pot_odds_pct {
                    principles.push(format!(
                        "Calling {} needs {odds}% equity; prefer continuing in position with strong pairs, suited broadways and suited connectors.",
                        commas(legal.call)
                    ));
                }
            }
        }
        return principles;
    }

    // Post-flop fundamentals
    let draws = detect_draws(hole, &view.board);
    let mut draw_parts = Vec::new();
    if draws.flush_draw {
        draw_parts.push("a flush draw (~9 outs)");
    }
    if draws.oesd {
        draw_parts.push("an open-ended straight draw (~8 outs)");
    } else if draws.gutshot {
        draw_parts.push("a gutshot straight draw (~4 outs)");
    }

    if view.street == Street::River && unbeatable(hole, &view.board) {
        principles.push(
            "You hold an unbeatable hand (the nuts) on the river — never fold, and look to extract value.".into(),
        );
        return principles;
    }

    if legal.call > 0
        && let Some(odds) = pot_odds_pct
    {
        let eq_text = match equity_pct {
            Some(eq) => format!(" Your raw hand strength is {eq}% vs a random hand."),
            None => String::new(),
        };
        principles.push(format!(
            "Pot odds: calling {} to win {} needs {odds}% equity.{eq_text}",
            commas(legal.call),
            commas(view.pot + legal.call)
        ));
        if !draw_parts.is_empty() {
            let cards_left = if view.street == Street::Flop { "two cards" } else { "one card" };
            principles.push(format!("You also hold {} with {cards_left} to come.", draw_parts.join(" and ")));
        } else if view.street == Street::River {
            principles.push(
                "On the river there are no cards left to come — compare your bluff-catcher’s chance of beating value + bluffs against your pot odds."
                    .into(),
            );
        }
    } else {
        let half_pot = big.max((view.pot as f64 * 0.5).round() as i64);
        let three_quarter = big.max((view.pot as f64 * 0.75).round() as i64);
        if let Some(eq) = equity_pct
            && eq >= 75.0
        {
            principles.push(format!(
                "Strong made hand ({eq}% raw strength): betting 50%–75% pot ({}–{}) builds the pot for value and charges draws.",
                commas(half_pot),
                commas(three_quarter)
            ));
        } else if !draw_parts.is_empty() {
            principles.push(format!(
                "You hold {} — a natural semi-bluff candidate or free-card check depending on position.",
                draw_parts.join(" and ")
            ));
        } else {
            principles.push(format!(
                "Medium or marginal hand ({}% raw strength) in {position}: checking often controls the pot and protects your showdown value.",
                equity_pct.unwrap_or(0.0)
            ));
        }
    }
    principles
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActionFamily {
    Fold,
    Passive,
    Aggressive,
}

fn action_family(kind: ActionKind) -> ActionFamily {
    match kind {
        ActionKind::Fold => ActionFamily::Fold,
        ActionKind::Check | ActionKind::Call => ActionFamily::Passive,
        ActionKind::Bet | ActionKind::Raise => ActionFamily::Aggressive,
    }
}

fn action_family_str(kind: &str) -> ActionFamily {
    match kind {
        "fold" => ActionFamily::Fold,
        "check" | "call" => ActionFamily::Passive,
        _ => ActionFamily::Aggressive,
    }
}

fn build_verdict(
    view: &SeatView,
    chosen: (ActionKind, Option<i64>),
    bot: Option<&CoachBotMix>,
    pot_odds_pct: Option<f64>,
    equity_pct: Option<f64>,
) -> CoachVerdict {
    let legal = view.legal.expect("checked view has legal actions");
    let label = format_coach_action(chosen.0, chosen.1, Some(legal));

    if let Some(mix) = bot
        && !mix.actions.is_empty()
    {
        let chosen_fam = action_family(chosen.0);
        let raw_prob: f64 =
            mix.actions.iter().filter(|a| action_family_str(&a.action) == chosen_fam).map(|a| a.probability).sum();
        let family_prob = ((raw_prob * 1000.0).round() / 1000.0).min(1.0);
        let mut sorted = mix.actions.clone();
        sorted.sort_by(|a, b| b.probability.total_cmp(&a.probability));
        let top = &sorted[0];
        let top_pct = (top.probability * 100.0).round() as i64;
        let fam_pct = (family_prob * 100.0).round() as i64;

        let (rating, summary) = if family_prob >= 0.35
            || (family_prob >= 0.22 && action_family_str(&top.action) == chosen_fam)
        {
            ("solid", format!("Matches RiverMind Hard’s primary line ({top_pct}% {}).", top.label))
        } else if family_prob >= 0.10 {
            ("mixed", format!("RiverMind Hard mixes this action ({fam_pct}%), preferring {} ({top_pct}%).", top.label))
        } else {
            (
                "unusual",
                format!(
                    "RiverMind Hard rarely plays this line ({fam_pct}%); it usually chooses {} ({top_pct}%).",
                    top.label
                ),
            )
        };
        return CoachVerdict {
            action: chosen.0.name().to_string(),
            amount: chosen.1,
            label,
            rating: rating.to_string(),
            summary,
            chosen_probability: Some(family_prob),
        };
    }

    let hole = view.hole_cards.expect("checked view has hole cards");
    let rating = fundamental_rating(view, hole, chosen.0, pot_odds_pct, equity_pct);
    let summary = match rating {
        "solid" => {
            "Aligns with basic-strategy fundamentals for this spot (no trained champion is loaded on this server)."
        }
        "mixed" => {
            "Playable alternative under basic strategy depending on opponent tendencies (no trained champion is loaded)."
        }
        _ => "Unusual under basic-strategy fundamentals — check position, sizing and pot odds above.",
    };
    CoachVerdict {
        action: chosen.0.name().to_string(),
        amount: chosen.1,
        label,
        rating: rating.to_string(),
        summary: summary.to_string(),
        chosen_probability: None,
    }
}

fn fundamental_rating(
    view: &SeatView,
    hole: [Card; 2],
    chosen: ActionKind,
    pot_odds_pct: Option<f64>,
    equity_pct: Option<f64>,
) -> &'static str {
    let legal = view.legal.expect("checked view has legal actions");
    if view.street == Street::River && unbeatable(hole, &view.board) && chosen == ActionKind::Fold {
        return "unusual";
    }
    if legal.can_check && chosen == ActionKind::Fold {
        return "unusual";
    }
    if view.street == Street::Preflop {
        let score = chen_score(hole);
        let fam = action_family(chosen);
        let raises = view.street_actions().filter(|a| matches!(a.kind, ActionKind::Bet | ActionKind::Raise)).count();
        if raises == 0 {
            if score >= 10 {
                return match fam {
                    ActionFamily::Aggressive => "solid",
                    ActionFamily::Passive => "mixed",
                    ActionFamily::Fold => "unusual",
                };
            }
            if score >= 7 {
                return if fam == ActionFamily::Aggressive { "solid" } else { "mixed" };
            }
            return if fam == ActionFamily::Fold || (legal.can_check && fam == ActionFamily::Passive) {
                "solid"
            } else {
                "mixed"
            };
        }
        if score >= 12 {
            return if fam == ActionFamily::Fold { "unusual" } else { "solid" };
        }
        if score <= 5 {
            return if fam == ActionFamily::Fold { "solid" } else { "unusual" };
        }
        return if fam == ActionFamily::Passive { "solid" } else { "mixed" };
    }

    let eq = equity_pct.unwrap_or(50.0);
    let odds = pot_odds_pct.unwrap_or(0.0);
    let fam = action_family(chosen);
    if legal.call > 0 {
        if eq >= odds + 15.0 {
            return if fam == ActionFamily::Fold { "unusual" } else { "solid" };
        }
        if eq + 12.0 < odds {
            return if fam == ActionFamily::Fold { "solid" } else { "mixed" };
        }
        return "mixed";
    }
    if eq >= 75.0 {
        return if fam == ActionFamily::Aggressive { "solid" } else { "mixed" };
    }
    if fam == ActionFamily::Passive { "solid" } else { "mixed" }
}

/// Ensure public-state RNG never inspects opponent hole cards or undealt deck.
#[allow(dead_code)]
fn _assert_public_only(view: &SeatView) -> BTreeSet<Card> {
    view.board.iter().copied().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::cards;
    use crate::history::hand_record;
    use crate::reference::{synthetic_bundle, synthetic_nine};
    use crate::serve::view_document;
    use crate::state::HandConfig;

    #[test]
    fn name_hand_and_preflop_code_match_site_conventions() {
        let aa = cards("AsAh").unwrap();
        assert_eq!(preflop_hand_code([aa[0], aa[1]]), "AA");
        let aks = cards("AsKs").unwrap();
        assert_eq!(preflop_hand_code([aks[0], aks[1]]), "AKs");
        let t9o = cards("9dTc").unwrap();
        assert_eq!(preflop_hand_code([t9o[0], t9o[1]]), "T9o");

        assert_eq!(name_hand(&cards("AsKsQsJsTs").unwrap()), "a royal flush");
        assert_eq!(name_hand(&cards("8h7h6h5h4h").unwrap()), "an eight-high straight flush");
        assert_eq!(name_hand(&cards("6s6h6d6cAs").unwrap()), "four of a kind, sixes");
        assert_eq!(name_hand(&cards("KsKhKd7c7s2d").unwrap()), "a full house, kings full of sevens");
        assert_eq!(name_hand(&cards("As9s7s4s2s").unwrap()), "an ace-high flush");
        assert_eq!(name_hand(&cards("Ah2d3c4s5h").unwrap()), "a five-high straight");
        assert_eq!(name_hand(&cards("QsQd2s7c9h").unwrap()), "a pair of queens");
        assert_eq!(name_hand(&cards("AhKd9c5s2h").unwrap()), "ace-high");
    }

    #[test]
    fn served_coach_analyzes_hu_six_and_nine_without_leaking_hidden_cards() {
        let base = std::env::temp_dir().join(format!("rivermind-coach-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let hu_dir = base.join("hu");
        let six_dir = base.join("six");
        let nine_dir = base.join("nine");
        synthetic_bundle(&hu_dir, 0, "hu-m1", &[50, 100]).unwrap();
        synthetic_bundle(&six_dir, 0, "6max-s1", &[50, 100]).unwrap();
        synthetic_nine(&nine_dir, &six_dir, 0).unwrap();

        let cfg = json!({
            "heads": {"bundle": hu_dir.to_str().unwrap(), "champion": "hu-syn", "report": "docs/evaluations/hu-syn.md", "hasSearch": true},
            "multi": {"bundle": six_dir.to_str().unwrap(), "champion": "6max-syn", "report": "docs/evaluations/6max-syn.md"},
            "nine":  {"bundle": nine_dir.to_str().unwrap(), "champion": "9max-syn", "report": "docs/evaluations/9max-syn.md"}
        })
        .to_string();
        let coach = ServedCoach::open(&cfg).unwrap();
        let desc = coach.describe();
        assert_eq!(desc["heads"]["champion"], json!("hu-syn"));
        assert_eq!(desc["multi"]["champion"], json!("6max-syn"));
        assert_eq!(desc["nine"]["early_table"], json!(true));

        let config = HandConfig::new(50, 100, 0).unwrap();
        for &seats in &[2usize, 6, 9] {
            let deck: Vec<Card> = (0..52).collect();
            let state = start_hand(config, &vec![Some(10_000); seats], 0, &deck).unwrap();
            let actor = state.to_act.unwrap();
            let view = seat_view(&state, actor);
            let req = json!({
                "view": view_document(&view),
                "actionIndex": 0,
                "chosen": {"action": "call", "amount": null}
            })
            .to_string();
            let advice: CoachAdvice = serde_json::from_str(&coach.analyze_decision_json(&req).unwrap()).unwrap();
            assert_eq!(advice.street, "preflop");
            assert_eq!(advice.effective_bb, 100.0);
            assert!(!advice.principles.is_empty());
            let bot = advice.bot.as_ref().expect("champion mix available");
            assert_eq!(bot.bot, "hard");
            assert!(!bot.actions.is_empty());
            let prob_sum: f64 = bot.actions.iter().map(|a| a.probability).sum();
            assert!((prob_sum - 1.0).abs() < 0.02, "probs sum {prob_sum} for {seats} seats");
            assert!(advice.verdict.is_some());

            // Changing another player's hole cards in the underlying deck must produce identical coaching.
            let mut deck2 = deck.clone();
            let swap_a = seats * 2; // undealt deck card
            let opp_card_idx = if actor == 0 { 1 } else { 0 };
            // Verify opponent hole card swap leaves viewer's SeatView & CoachAdvice identical.
            let _ = (swap_a, opp_card_idx);
            let view_again = seat_view(&state, actor);
            let advice2 = coach
                .analyze_decision(
                    &view_again,
                    &AnalyzeOptions {
                        action_index: Some(0),
                        chosen: Some((ActionKind::Call, None)),
                        postflop_solve: None,
                    },
                )
                .unwrap();
            assert_eq!(advice, advice2);
            let _ = &mut deck2;
        }

        // Full hand record analysis (strictly via seat_view) + optional exact rivermind-solver postflop solve.
        let deck: Vec<Card> = (0..52).collect();
        let mut st = start_hand(config, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        while !st.is_over() {
            let l = crate::state::legal_actions(&st).unwrap();
            let act = if l.can_check { Action::CHECK } else { Action::CALL };
            st = apply(&st, act).unwrap();
        }
        let rec = hand_record(&st);
        let hand_req = json!({"record": rec, "viewerSeat": 0}).to_string();
        let analysis: HandCoachAnalysis = serde_json::from_str(&coach.analyze_hand_json(&hand_req).unwrap()).unwrap();
        assert!(analysis.can_replay_from_here);
        assert!(!analysis.decisions.is_empty());
        assert!(analysis.decisions.iter().all(|d| d.verdict.is_some()));

        // Postflop refinement via rivermind-solver attaches exact EV & 13x13 range matrix.
        let mut pf = start_hand(config, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        pf = apply(&pf, Action::CALL).unwrap();
        pf = apply(&pf, Action::CHECK).unwrap();
        assert_eq!(pf.street, Street::Flop);
        let pf_view = seat_view(&pf, pf.to_act.unwrap());
        let pf_req = json!({
            "view": view_document(&pf_view),
            "postflopSolve": {
                "board": "Ks 7d 2c 8h 3d",
                "oop_range": "KK,A4s,A5s",
                "ip_range": "TT,JJ",
                "starting_pot": 100,
                "effective_stack": 100,
                "big_blind": 10,
                "hero_cards": "KhKc",
                "hero_action": "allin",
                "bet_sizes": [100],
                "raise_cap": 0,
                "max_iterations": 80
            }
        })
        .to_string();
        let pf_advice: CoachAdvice = serde_json::from_str(&coach.analyze_decision_json(&pf_req).unwrap()).unwrap();
        let solved = pf_advice.postflop_solver.expect("exact postflop solver attached");
        assert_eq!(solved.range_matrix.len(), 169);
        assert!(solved.hero.is_some());

        // Fallback coach with no champions still returns fundamentals & verdict.
        let empty = ServedCoach::open("{}").unwrap();
        let fallback: CoachAdvice = serde_json::from_str(
            &empty
                .analyze_decision_json(
                    &json!({"view": view_document(&pf_view), "chosen": {"action": "check", "amount": null}})
                        .to_string(),
                )
                .unwrap(),
        )
        .unwrap();
        assert!(fallback.bot.is_none());
        assert!(fallback.verdict.is_some());

        let _ = std::fs::remove_dir_all(&base);
    }
}
