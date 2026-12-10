//! Shared authoritative query and analytics layer over a solved [`Solution`].
//!
//! Lifted out of `wasm/src/lib.rs` and `cli/src/show.rs` so the native HTTP API server
//! all callers execute identical,
//! battle-tested poker math:
//!
//! - Exact memory and tree preflight ([`tree_stats`]) for both `f32` and `i16` storage.
//! - Node metadata, action `% pot` formatting, and `--line` navigation.
//! - Per-combo reach vectors, zero-sum EVs ([`SolutionView::combo_evs`]), per-action EVs
//!   ([`SolutionView::combo_action_evs`]), and [`SolutionView::combo_ev_weights`]
//!   (`reach * compatible_mass`).
//! - Exact card-removal showdown equity ([`SolutionView::combo_equity`]) and equity
//!   realization ([`SolutionView::combo_eqr`]).
//! - Made-hand and draw classification ([`classify_hand`],
//!   [`SolutionView::node_hand_categories`]).
//! - Blocker impact scores ([`SolutionView::blocker_scores`]).
//! - 52-card runout hotness matrix ([`SolutionView::runout_matrix`]).
//! - Instant Max-Exploit Best Response against a locked or overridden profile
//!   ([`SolutionView::max_exploit`]).

use std::collections::HashMap;
use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};

use crate::br::{self, StrategyProfile};
use crate::cards::{self, Card, Hand, NUM_CARDS};
use crate::cfr::{DcfrParams, StorageMode};
use crate::config::SolveConfig;
use crate::evaluator::{eval5, eval7};
pub use crate::fit::LockSpreadMode;
use crate::fit::{self, QUICK_TAU_POT};
use crate::game::Game;
use crate::icm;
use crate::nlhe::NlheGame;
use crate::range::{self, Range, NUM_COMBOS};
use crate::rnr::{self, RnrConvergence, RnrReadout, RnrSolver};
use crate::solution::{NodeStrategy, RootEvs, Solution};
use crate::tree::{Action, ActionLabel, GameTree, NodeKind, Street, Terminal, NO_CHILD};

// =====================================================================================
// Preflight & range utilities
// =====================================================================================

/// Node counts broken down by node kind, serializable for preflight responses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeCountsView {
    /// Total player decision nodes.
    pub decision: usize,
    /// Total chance (card-deal) nodes.
    pub chance: usize,
    /// Total fold terminal nodes.
    pub fold: usize,
    /// Total showdown terminal nodes.
    pub showdown: usize,
    /// Sum of all node kinds.
    pub total: usize,
}

/// Exact tree-geometry and memory preflight for a [`SolveConfig`], built without
/// allocating the solver's regret or strategy arrays.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TreeStats {
    /// Breakdown of tree nodes by kind.
    pub nodes: NodeCountsView,
    /// Number of distinct board states represented in the game.
    pub boards: usize,
    /// Number of decision nodes pinned by `SolveConfig::locks`.
    pub locks: usize,
    /// Live root combo counts `[OOP, IP]` on the starting board.
    pub root_combos: [usize; 2],
    /// Total canonical action-combo strategy entries allocated by the solver.
    pub strategy_entries: usize,
    /// Bytes held by regret + cumulative-strategy arrays in `f32` mode (`entries * 8`).
    pub f32_storage_bytes: usize,
    /// Bytes held by regret + cumulative-strategy arrays + scale tables in `i16` mode.
    pub i16_storage_bytes: usize,
    /// Bytes of the final average-strategy payload (`entries * 4`).
    pub solution_strategy_bytes: usize,
    /// Bytes held by the shared per-board chance maps.
    pub chance_map_bytes: usize,
    /// Total solver working-set estimate in `f32` mode (`f32_storage_bytes + chance_map_bytes`).
    pub f32_total_bytes: usize,
    /// Total solver working-set estimate in `i16` mode (`i16_storage_bytes + chance_map_bytes`).
    pub i16_total_bytes: usize,
}

/// Computes exact node counts and `f32` / `i16` memory requirements for `cfg` without
/// allocating solver arrays.
pub fn tree_stats(cfg: &SolveConfig) -> Result<TreeStats, String> {
    let game = NlheGame::new(cfg)?;
    let tree = game.tree();
    let counts = tree.counts();

    let mut storage_entries = 0usize;
    let mut full_entries = 0usize;
    for idx in 0..tree.len() as u32 {
        if let NodeKind::Decision { player, actions } = &tree.node(idx).kind {
            let n = actions.len() * game.live_combos(idx, *player).len();
            full_entries += n;
            if game.is_canonical_node(idx) {
                storage_entries += n;
            }
        }
    }

    let f32_storage_bytes = storage_entries * 2 * std::mem::size_of::<f32>();
    // Matches `cfr::Array::I16::bytes()` for both `regrets` and `strat_sum`:
    // each holds `storage_entries * 2` payload bytes plus `tree.len() * 4` scale-table bytes.
    let i16_storage_bytes =
        2 * (storage_entries * std::mem::size_of::<i16>() + tree.len() * std::mem::size_of::<f32>());
    let solution_strategy_bytes = full_entries * std::mem::size_of::<f32>();
    let chance_map_bytes = game.chance_map_bytes();
    let root = game.root();

    Ok(TreeStats {
        nodes: NodeCountsView {
            decision: counts.decision,
            chance: counts.chance,
            fold: counts.fold,
            showdown: counts.showdown,
            total: counts.total,
        },
        boards: game.num_boards(),
        locks: game.locked_nodes().len(),
        root_combos: [game.live_combos(root, 0).len(), game.live_combos(root, 1).len()],
        strategy_entries: storage_entries,
        f32_storage_bytes,
        i16_storage_bytes,
        solution_strategy_bytes,
        chance_map_bytes,
        f32_total_bytes: f32_storage_bytes + chance_map_bytes,
        i16_total_bytes: i16_storage_bytes + chance_map_bytes,
    })
}

/// Parsed range summary in canonical 1,326-combo order.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RangeSummary {
    /// Total combo slots (always `1326`).
    pub num_combos: usize,
    /// Number of combos with strictly positive weight.
    pub nonzero: usize,
    /// Sum of all combo weights in the parsed range.
    pub total_weight: f32,
    /// Weight per canonical combo index (`0..1326`).
    pub weights: Vec<f32>,
}

/// Parses a PioSOLVER/Equilab range string (or `"random"`) into a [`RangeSummary`].
pub fn parse_range_summary(range: &str) -> Result<RangeSummary, String> {
    let parsed = if range.trim().eq_ignore_ascii_case("random") { Range::uniform_full() } else { Range::parse(range)? };
    let weights = parsed.weights().to_vec();
    let nonzero = weights.iter().filter(|&&w| w > 0.0).count();
    let total_weight = weights.iter().sum::<f32>();
    Ok(RangeSummary { num_combos: NUM_COMBOS, nonzero, total_weight, weights })
}

/// All 1,326 canonical combo strings (`"AhKh"`, ...) in canonical combo-index order.
pub fn all_combo_labels() -> Vec<String> {
    (0..NUM_COMBOS)
        .map(|i| {
            let (a, b) = range::combo_cards(i);
            format!("{}{}", cards::card_to_string(a), cards::card_to_string(b))
        })
        .collect()
}

/// Canonical 13×13 matrix index (`row * 13 + col` in `0..169`) for a concrete combo `(a, b)`.
///
/// Rows and columns run `A..2` (`0..13`); pairs sit on the diagonal, suited combos above
/// (`row < col`), and offsuit combos below (`row > col`).
pub fn grid_cell_index(a: Card, b: Card) -> usize {
    let (ra, rb) = (cards::rank(a), cards::rank(b));
    let (hi, lo) = if ra >= rb { (ra, rb) } else { (rb, ra) };
    let (row, col) = if hi == lo {
        ((12 - hi) as usize, (12 - hi) as usize)
    } else if cards::suit(a) == cards::suit(b) {
        ((12 - hi) as usize, (12 - lo) as usize)
    } else {
        ((12 - lo) as usize, (12 - hi) as usize)
    };
    row * 13 + col
}

/// Canonical 13×13 hand-class label (`"AA"`, `"AKs"`, `"AKo"`, ..., `"22"`) for `(row, col)`.
pub fn grid_cell_label(row: u8, col: u8) -> String {
    let r_row = cards::RANK_CHARS[(12 - row) as usize];
    let r_col = cards::RANK_CHARS[(12 - col) as usize];
    if row == col {
        format!("{r_row}{r_col}")
    } else if row < col {
        format!("{r_row}{r_col}s")
    } else {
        format!("{r_col}{r_row}o")
    }
}

fn finite(v: f32) -> Option<f32> {
    v.is_finite().then_some(v)
}

// =====================================================================================
// Action presentation & line navigation
// =====================================================================================

/// Canonical action kind string (`"fold"`, `"check"`, `"call"`, `"bet"`, `"raise"`, `"allin"`).
pub fn action_kind_str(label: ActionLabel) -> &'static str {
    match label {
        ActionLabel::Fold => "fold",
        ActionLabel::Check => "check",
        ActionLabel::Call => "call",
        ActionLabel::Bet(_) => "bet",
        ActionLabel::Raise(_) => "raise",
        ActionLabel::AllIn => "allin",
    }
}

/// Human-readable action text (`"fold"`, `"check"`, `"call"`, `"all-in"`, `"bet to 5.00"`, ...).
pub fn action_label_text(label: ActionLabel) -> String {
    match label {
        ActionLabel::Fold => "fold".to_string(),
        ActionLabel::Check => "check".to_string(),
        ActionLabel::Call => "call".to_string(),
        ActionLabel::AllIn => "all-in".to_string(),
        ActionLabel::Bet(x) => format!("bet to {x:.2}"),
        ActionLabel::Raise(x) => format!("raise to {x:.2}"),
    }
}

/// Percent-of-pot for a bet or raise action, matching [`SolveConfig`]'s sizing tables:
/// a bet's percent is against the pot at `node`; a raise's percent is against the
/// post-call pot. `None` for fold/check/call/all-in.
pub fn action_percent(tree: &GameTree, node: u32, player: u8, actions: &[Action], action: &Action) -> Option<f64> {
    let n = tree.node(node);
    match action.label {
        ActionLabel::Bet(amount) => Some(100.0 * amount / n.pot),
        ActionLabel::Raise(_) => {
            let call = actions.iter().find(|a| matches!(a.label, ActionLabel::Call))?;
            let post_call_pot = tree.node(call.child).pot;
            let to_call = post_call_pot - n.pot;
            let added = n.stacks[player as usize] - tree.node(action.child).stacks[player as usize];
            Some(100.0 * (added - to_call) / post_call_pot)
        }
        _ => None,
    }
}

/// Short grid/legend code: `"F"`, `"X"`, `"C"`, `"A"`, `"B<pct>"`, or `"R<pct>"`.
pub fn action_short_code(tree: &GameTree, node: u32, player: u8, actions: &[Action], action: &Action) -> String {
    match action.label {
        ActionLabel::Fold => "F".to_string(),
        ActionLabel::Check => "X".to_string(),
        ActionLabel::Call => "C".to_string(),
        ActionLabel::AllIn => "A".to_string(),
        ActionLabel::Bet(_) => {
            let pct = action_percent(tree, node, player, actions, action).unwrap_or(f64::NAN);
            format!("B{}", pct.round() as i64)
        }
        ActionLabel::Raise(_) => {
            let pct = action_percent(tree, node, player, actions, action).unwrap_or(f64::NAN);
            format!("R{}", pct.round() as i64)
        }
    }
}

/// Descriptive token used in error messages and CLI headers (e.g. `"bet:75 (bet to 4.12)"`).
pub fn describe_action(tree: &GameTree, node: u32, player: u8, actions: &[Action], action: &Action) -> String {
    match action.label {
        ActionLabel::Bet(x) => match action_percent(tree, node, player, actions, action) {
            Some(p) => format!("bet:{} ({x:.2})", p.round() as i64),
            None => format!("bet ({x:.2})"),
        },
        ActionLabel::Raise(x) => match action_percent(tree, node, player, actions, action) {
            Some(p) => format!("raise:{} ({x:.2})", p.round() as i64),
            None => format!("raise ({x:.2})"),
        },
        other => action_label_text(other),
    }
}

/// Matches a single line token (`fold`, `check`, `call`, `allin`, `bet:75`, `raise:60`)
/// against the actions at a decision node.
pub fn match_action(tree: &GameTree, node: u32, player: u8, actions: &[Action], token: &str) -> Option<usize> {
    let low = token.to_ascii_lowercase();
    if let Some(pct_str) = low.strip_prefix("bet:") {
        let want: i64 = pct_str.trim().parse().ok()?;
        return actions.iter().position(|a| {
            matches!(a.label, ActionLabel::Bet(_))
                && action_percent(tree, node, player, actions, a).map(|p| p.round() as i64) == Some(want)
        });
    }
    if let Some(pct_str) = low.strip_prefix("raise:") {
        let want: i64 = pct_str.trim().parse().ok()?;
        return actions.iter().position(|a| {
            matches!(a.label, ActionLabel::Raise(_))
                && action_percent(tree, node, player, actions, a).map(|p| p.round() as i64) == Some(want)
        });
    }
    let want_label = match low.as_str() {
        "fold" => ActionLabel::Fold,
        "check" => ActionLabel::Check,
        "call" => ActionLabel::Call,
        "allin" => ActionLabel::AllIn,
        _ => return None,
    };
    actions.iter().position(|a| a.label == want_label)
}

/// Walks a comma-separated action line (e.g. `"check,bet:75,call"`) from the root and
/// returns the landing node ID. Empty or `None` returns the root.
pub fn resolve_line(tree: &GameTree, line: Option<&str>) -> Result<u32, String> {
    let mut node = tree.root();
    let Some(line) = line else { return Ok(node) };
    for (step, token) in line.split(',').map(str::trim).filter(|s| !s.is_empty()).enumerate() {
        let NodeKind::Decision { player, actions } = &tree.node(node).kind else {
            return Err(format!(
                "line step {step} (\"{token}\"): node {node} is not a decision node ({:?})",
                tree.node(node).kind
            ));
        };
        let idx = match_action(tree, node, *player, actions, token).ok_or_else(|| {
            let have: Vec<String> = actions.iter().map(|a| describe_action(tree, node, *player, actions, a)).collect();
            format!("line step {step}: no action matches \"{token}\" at node {node}; have [{}]", have.join(", "))
        })?;
        node = actions[idx].child;
    }
    Ok(node)
}

// =====================================================================================
// Hand-category classification (made hands & draws)
// =====================================================================================

/// Detailed made-hand category relative to the current board (3, 4, or 5 cards).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MadeHandCategory {
    /// Straight flush (including royal flush).
    StraightFlush,
    /// Four of a kind.
    Quads,
    /// Full house.
    FullHouse,
    /// Five-card flush.
    Flush,
    /// Five-card straight.
    Straight,
    /// Pocket pair that hit a matching rank on the board.
    Set,
    /// Three of a kind using a paired board plus one hole card (or trips on board).
    Trips,
    /// Two pair.
    TwoPair,
    /// Pocket pair strictly higher than the highest board card.
    Overpair,
    /// Pairs the highest board card.
    TopPair,
    /// Pairs the second-highest distinct board rank (or pocket pair between top and 2nd).
    SecondPair,
    /// Third/bottom pair, pocket pair below second board card, or board pair only.
    WeakPair,
    /// Unpaired hand with an Ace high card.
    AceHigh,
    /// Unpaired hand with King high or lower.
    HighCard,
}

impl MadeHandCategory {
    /// All 14 made-hand categories ordered strongest to weakest.
    pub const ALL: [MadeHandCategory; 14] = [
        MadeHandCategory::StraightFlush,
        MadeHandCategory::Quads,
        MadeHandCategory::FullHouse,
        MadeHandCategory::Flush,
        MadeHandCategory::Straight,
        MadeHandCategory::Set,
        MadeHandCategory::Trips,
        MadeHandCategory::TwoPair,
        MadeHandCategory::Overpair,
        MadeHandCategory::TopPair,
        MadeHandCategory::SecondPair,
        MadeHandCategory::WeakPair,
        MadeHandCategory::AceHigh,
        MadeHandCategory::HighCard,
    ];

    /// Stable snake_case identifier for this made-hand category.
    pub fn key(self) -> &'static str {
        match self {
            MadeHandCategory::StraightFlush => "straight_flush",
            MadeHandCategory::Quads => "quads",
            MadeHandCategory::FullHouse => "full_house",
            MadeHandCategory::Flush => "flush",
            MadeHandCategory::Straight => "straight",
            MadeHandCategory::Set => "set",
            MadeHandCategory::Trips => "trips",
            MadeHandCategory::TwoPair => "two_pair",
            MadeHandCategory::Overpair => "overpair",
            MadeHandCategory::TopPair => "top_pair",
            MadeHandCategory::SecondPair => "second_pair",
            MadeHandCategory::WeakPair => "weak_pair",
            MadeHandCategory::AceHigh => "ace_high",
            MadeHandCategory::HighCard => "high_card",
        }
    }

    /// Human-readable display name for this made-hand category.
    pub fn label(self) -> &'static str {
        match self {
            MadeHandCategory::StraightFlush => "Straight Flush",
            MadeHandCategory::Quads => "Quads",
            MadeHandCategory::FullHouse => "Full House",
            MadeHandCategory::Flush => "Flush",
            MadeHandCategory::Straight => "Straight",
            MadeHandCategory::Set => "Set",
            MadeHandCategory::Trips => "Trips",
            MadeHandCategory::TwoPair => "Two Pair",
            MadeHandCategory::Overpair => "Overpair",
            MadeHandCategory::TopPair => "Top Pair",
            MadeHandCategory::SecondPair => "Second Pair",
            MadeHandCategory::WeakPair => "Weak Pair",
            MadeHandCategory::AceHigh => "Ace High",
            MadeHandCategory::HighCard => "High Card",
        }
    }
}

/// Draw flags relative to a 3-card flop or 4-card turn board (all false on 5-card river).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct DrawFlags {
    /// Four cards of one suit using at least one hole card (not already a made flush).
    pub flush_draw: bool,
    /// Flop only: three cards of one suit using at least one hole card.
    pub backdoor_flush_draw: bool,
    /// Open-ended straight draw (8+ distinct ranks complete a straight using a hole card).
    pub oesd: bool,
    /// Gutshot straight draw (4–7 distinct ranks complete a straight using a hole card).
    pub gutshot: bool,
    /// Both a flush draw and a straight draw (`flush_draw && (oesd || gutshot)`).
    pub combo_draw: bool,
}

/// Complete hand classification for one combo on a 3-, 4-, or 5-card board.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandClassification {
    /// Strongest made-hand category on the current board.
    pub made: MadeHandCategory,
    /// Active flush/straight draw flags on flop and turn boards.
    pub draws: DrawFlags,
}

fn eval_best_5_to_7(cards_all: &[Card]) -> u32 {
    match cards_all.len() {
        5 => eval5(&[cards_all[0], cards_all[1], cards_all[2], cards_all[3], cards_all[4]]),
        6 => {
            let mut best = 0u32;
            for skip in 0..6 {
                let mut five = [0u8; 5];
                let mut k = 0;
                for (i, &c) in cards_all.iter().enumerate() {
                    if i != skip {
                        five[k] = c;
                        k += 1;
                    }
                }
                best = best.max(eval5(&five));
            }
            best
        }
        7 => eval7(&[cards_all[0], cards_all[1], cards_all[2], cards_all[3], cards_all[4], cards_all[5], cards_all[6]]),
        n => panic!("classify_hand expects 3..=5 board cards (5..=7 total cards), got {n}"),
    }
}

fn has_straight_in_rank_mask(mask: u16) -> bool {
    let x = mask & (mask >> 1) & (mask >> 2) & (mask >> 3) & (mask >> 4);
    if x != 0 {
        return true;
    }
    const WHEEL: u16 = (1 << 12) | 0b1111;
    mask & WHEEL == WHEEL
}

/// Classifies `hole` on `board` (3, 4, or 5 cards) into its made-hand category and draw
/// flags.
pub fn classify_hand(hole: Hand, board: &[Card]) -> HandClassification {
    assert!((3..=5).contains(&board.len()), "board must have 3, 4, or 5 cards, got {}", board.len());
    let mut all = Vec::with_capacity(board.len() + 2);
    all.extend_from_slice(board);
    all.push(hole.0);
    all.push(hole.1);

    let rank_val = eval_best_5_to_7(&all);
    let cat = rank_val >> 20;

    let h0_rank = cards::rank(hole.0);
    let h1_rank = cards::rank(hole.1);
    let is_pocket_pair = h0_rank == h1_rank;

    let mut board_ranks: Vec<u8> = board.iter().map(|&c| cards::rank(c)).collect();
    board_ranks.sort_unstable_by(|a, b| b.cmp(a));
    let mut distinct_board_ranks = board_ranks.clone();
    distinct_board_ranks.dedup();
    let top_board_rank = distinct_board_ranks[0];
    let second_board_rank = distinct_board_ranks.get(1).copied();

    let made = match cat {
        8 => MadeHandCategory::StraightFlush,
        7 => MadeHandCategory::Quads,
        6 => MadeHandCategory::FullHouse,
        5 => MadeHandCategory::Flush,
        4 => MadeHandCategory::Straight,
        3 => {
            if is_pocket_pair && board_ranks.contains(&h0_rank) {
                MadeHandCategory::Set
            } else {
                MadeHandCategory::Trips
            }
        }
        2 => MadeHandCategory::TwoPair,
        1 => {
            if is_pocket_pair {
                if h0_rank > top_board_rank {
                    MadeHandCategory::Overpair
                } else if second_board_rank.is_some_and(|r2| h0_rank > r2) {
                    MadeHandCategory::SecondPair
                } else {
                    MadeHandCategory::WeakPair
                }
            } else if h0_rank == top_board_rank || h1_rank == top_board_rank {
                MadeHandCategory::TopPair
            } else if second_board_rank.is_some_and(|r2| h0_rank == r2 || h1_rank == r2) {
                MadeHandCategory::SecondPair
            } else {
                MadeHandCategory::WeakPair
            }
        }
        _ => {
            if h0_rank == 12 || h1_rank == 12 {
                MadeHandCategory::AceHigh
            } else {
                MadeHandCategory::HighCard
            }
        }
    };

    let mut draws = DrawFlags::default();
    if board.len() < 5 {
        let mut board_suits = [0u8; 4];
        for &c in board {
            board_suits[cards::suit(c) as usize] += 1;
        }
        let mut hole_suits = [0u8; 4];
        hole_suits[cards::suit(hole.0) as usize] += 1;
        hole_suits[cards::suit(hole.1) as usize] += 1;

        // Flush / backdoor flush draws require at least one hole card of that suit and
        // not already having a made flush or better flush.
        if cat < 5 {
            for s in 0..4 {
                let total = board_suits[s] + hole_suits[s];
                if hole_suits[s] > 0 && total == 4 {
                    draws.flush_draw = true;
                } else if board.len() == 3 && hole_suits[s] > 0 && total == 3 {
                    draws.backdoor_flush_draw = true;
                }
            }
        }

        // Straight draws: count distinct ranks (0..13) that complete a straight when
        // added to `all`, where the board alone + that rank does NOT already form the
        // same straight without using at least one hole card.
        if cat < 4 {
            let mut board_mask = 0u16;
            for &c in board {
                board_mask |= 1u16 << cards::rank(c);
            }
            let all_mask = board_mask | (1u16 << h0_rank) | (1u16 << h1_rank);
            let mut completing_ranks = 0u32;
            for r in 0..13u8 {
                let bit = 1u16 << r;
                if all_mask & bit != 0 {
                    continue;
                }
                if has_straight_in_rank_mask(all_mask | bit) && !has_straight_in_rank_mask(board_mask | bit) {
                    completing_ranks += 1;
                }
            }
            if completing_ranks >= 2 {
                draws.oesd = true;
            } else if completing_ranks == 1 {
                draws.gutshot = true;
            }
        }

        draws.combo_draw = draws.flush_draw && (draws.oesd || draws.gutshot);
    }

    HandClassification { made, draws }
}

// =====================================================================================
// View DTOs returned by SolutionView
// =====================================================================================

/// Summary of one node lock active in a loaded solution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LockSummaryView {
    /// Locked decision node index.
    pub node: u32,
    /// Acting player (`0` = OOP, `1` = IP) at the locked node.
    pub player: u8,
    /// Canonical action line string locating this node.
    pub line: String,
}

/// Tournament ICM context attached to a solution's metadata view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TournamentMetaView {
    /// Starting stack sizes for every table seat.
    pub stacks: Vec<f64>,
    /// Prize-pool payout ladder from 1st place downward.
    pub payouts: Vec<f64>,
    /// Table seat indices `[OOP, IP]` contesting the hand.
    pub seats: [usize; 2],
    /// Exact Malmuth-Harville root tournament equity (`$`) per seat.
    pub seat_equities: Vec<f64>,
    /// Pairwise bubble-factor matrix `m[hero][villain]`, with `None` where non-finite.
    pub bubble_factors: Vec<Vec<Option<f64>>>,
}

/// Result of resolving a canonical comma-separated line against a solution's game tree,
/// falling back gracefully to the deepest common prefix when two trees diverge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolvedLineView {
    /// Original line string supplied by the caller.
    pub requested_line: String,
    /// Canonical line string of the deepest node that matched.
    pub resolved_line: String,
    /// Node index corresponding to `resolved_line`.
    pub node: u32,
    /// `true` when every step in `requested_line` matched exactly.
    pub matched: bool,
    /// Number of leading line tokens that resolved cleanly.
    pub matched_steps: usize,
    /// Total tokens in `requested_line`.
    pub total_steps: usize,
    /// Zero-based index of the first unmatched token, if any.
    pub mismatch_step: Option<usize>,
    /// Raw token text that failed to match, if any.
    pub mismatch_token: Option<String>,
    /// Human-readable reason explaining the mismatch, if any.
    pub mismatch_reason: Option<String>,
}

/// High-level metadata summary returned for a loaded [`SolutionView`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SolutionMetaView {
    /// Solution schema version.
    pub format_version: u32,
    /// Version of `rivermind-solver` that created this solution.
    pub engine_version: String,
    /// Completed CFR iterations.
    pub iterations: u64,
    /// Solve wall-clock duration in seconds.
    pub wall_seconds: f64,
    /// Measured exploitability (ChipEV) or NashConv (ICM) in `payoff_unit`.
    pub exploitability_chips: f32,
    /// Measured exploitability or NashConv as a percentage of starting pot.
    pub exploitability_pct_of_pot: f32,
    /// Payoff unit (`"chips"` or `"cste"`).
    pub payoff_unit: String,
    /// Per-player unilateral best-response gain `[OOP, IP]`.
    pub gain: [f32; 2],
    /// Tournament ICM metadata when solved under ICM (`None` for ChipEV).
    pub tournament: Option<TournamentMetaView>,
    /// Root EVs under both zero-sum and pot-share conventions.
    pub root_evs: RootEvs,
    /// Total node count in the game tree.
    pub node_count: u32,
    /// Starting board string.
    pub board: String,
    /// Starting street of the solve.
    pub street: Street,
    /// Starting pot size.
    pub starting_pot: f64,
    /// Effective stack behind at the root.
    pub effective_stack: f64,
    /// OOP starting range string.
    pub oop_range: String,
    /// IP starting range string.
    pub ip_range: String,
    /// Live root combo counts `[OOP, IP]`.
    pub root_combos: [usize; 2],
    /// Active node locks recorded in the solution config.
    pub locks: Vec<LockSummaryView>,
}

/// Serializable presentation of one action edge at a decision node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActionView {
    /// Canonical action kind string (`"fold"`, `"check"`, `"call"`, `"bet"`, `"raise"`, `"allin"`).
    pub label: String,
    /// Human-readable display label (e.g. `"Bet 75%"`, `"Check"`).
    pub text: String,
    /// Compact line token (e.g. `"bet:75"`, `"check"`, `"allin"`).
    pub short_code: String,
    /// Street total chips invested after this bet or raise, when applicable.
    pub amount_to: Option<f64>,
    /// Bet or raise size expressed as a percentage of pot, when applicable.
    pub percent_of_pot: Option<f64>,
    /// Resulting child node index in the game tree.
    pub child: u32,
}

/// One legal dealt card edge out of a chance node.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChanceCardView {
    /// Two-character card string (e.g. `"Ah"`).
    pub card: String,
    /// Child node index reached when this card is dealt.
    pub child: u32,
}

/// Serializable summary of a terminal node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TerminalView {
    /// Fold terminal where `folder` forfeited `pot`.
    Fold {
        /// Acting player (`0` = OOP, `1` = IP) who folded.
        folder: u8,
        /// Matched pot awarded to the non-folder (before rake).
        pot: f64,
    },
    /// Showdown terminal contesting `pot`.
    Showdown {
        /// Total matched pot contested at showdown (before rake).
        pot: f64,
    },
}

/// Serializable description of a single node in a [`SolutionView`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeView {
    /// Node index in the game tree.
    pub id: u32,
    /// Canonical `GameTree::resolve_line` path from root (`""` for root).
    #[serde(default)]
    pub line: String,
    /// Node kind string (`"decision"`, `"chance"`, or `"terminal"`).
    pub kind: String,
    /// Street at this node.
    pub street: Street,
    /// Board cards visible at this node (3, 4, or 5 card strings).
    pub board: Vec<String>,
    /// Pot size at this node.
    pub pot: f64,
    /// Remaining stacks `[OOP, IP]` at this node.
    pub stacks: [f64; 2],
    /// Acting player (`0` = OOP, `1` = IP) for decision nodes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player: Option<u8>,
    /// Whether this decision node is node-locked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
    /// Available actions for decision nodes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Option<Vec<ActionView>>,
    /// Legal next cards for chance nodes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub valid_cards: Option<Vec<ChanceCardView>>,
    /// Terminal payload for terminal nodes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub terminal: Option<TerminalView>,
}

/// One live combo with its canonical index, card label, and reach weight at a node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComboEntry {
    /// Canonical 1326-combo index.
    pub index: u32,
    /// Four-character combo string (e.g. `"AhKh"`).
    pub cards: String,
    /// Live reach weight of this combo at the queried node.
    pub weight: f32,
}

/// Blocker impact summary for one live hero combo against villain's current reach range.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockerScore {
    /// Canonical 1326-combo index.
    pub index: u32,
    /// Four-character combo string (e.g. `"AhKh"`).
    pub cards: String,
    /// Fraction of villain's total reaching mass removed by holding this combo (`0..=1`).
    pub blocked_range_pct: f32,
    /// Fraction of villain's top-25% strongest reaching combos removed (`0..=1`).
    pub blocked_value_pct: f32,
    /// Fraction of villain's bottom-25% weakest reaching combos removed (`0..=1`).
    pub blocked_bluff_pct: f32,
    /// Net blocker impact (`blocked_value_pct - blocked_bluff_pct`): positive means this
    /// combo disproportionately blocks villain's strongest hands.
    pub blocker_score: f32,
}

/// Selectable opponent decision node against which blocker action-frequency shifts are computed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockerTargetOption {
    /// Opponent decision node index.
    pub node: u32,
    /// Canonical action line leading to `node`.
    pub line: String,
    /// Human-readable description of the target node.
    pub label: String,
    /// Opponent player index (`0` = OOP, `1` = IP).
    pub player: u8,
    /// Opponent's available actions at `node`.
    pub actions: Vec<ActionView>,
}

/// Blocker impact of holding a single deck card against opponent's range and action frequencies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CardBlockerImpact {
    /// Two-character card string (e.g. `"As"`).
    pub card: String,
    /// `true` if the card is not already on the board.
    pub live: bool,
    /// Fraction of opponent's reaching range blocked by this card.
    pub blocked_range_pct: f32,
    /// Fraction of opponent's top-25% strongest reaching combos blocked by this card.
    pub blocked_value_pct: f32,
    /// Fraction of opponent's bottom-25% weakest reaching combos blocked by this card.
    pub blocked_bluff_pct: f32,
    /// Net blocker score (`blocked_value_pct - blocked_bluff_pct`).
    pub blocker_score: f32,
    /// Opponent's aggregate action frequencies conditioned on hero holding this card.
    /// `None` when dead on board, no opponent decision target exists, or zero compatible mass remains.
    pub action_freqs: Option<Vec<f32>>,
    /// Per-action shift (`conditioned - baseline`) vs opponent's unconditioned aggregate frequencies.
    pub action_freq_deltas: Option<Vec<f32>>,
}

/// Blocker impact of holding one live hero combo against opponent's range and action frequencies.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComboBlockerImpact {
    /// Canonical 1326-combo index.
    pub index: u32,
    /// Four-character combo string (e.g. `"AhKh"`).
    pub cards: String,
    /// Hero's live reach weight for this combo.
    pub reach: f32,
    /// Fraction of opponent's reaching range blocked by this combo.
    pub blocked_range_pct: f32,
    /// Fraction of opponent's top-25% strongest reaching combos blocked by this combo.
    pub blocked_value_pct: f32,
    /// Fraction of opponent's bottom-25% weakest reaching combos blocked by this combo.
    pub blocked_bluff_pct: f32,
    /// Net blocker score (`blocked_value_pct - blocked_bluff_pct`).
    pub blocker_score: f32,
    /// Opponent's aggregate action frequencies conditioned on hero holding this combo.
    /// `None` when no opponent decision target exists or zero compatible opponent mass remains.
    pub action_freqs: Option<Vec<f32>>,
    /// Per-action shift (`conditioned - baseline`) vs opponent's unconditioned aggregate frequencies.
    pub action_freq_deltas: Option<Vec<f32>>,
}

/// Full single-card and per-combo blocker impact report for `GET /api/v1/solutions/:id/nodes/:node/blockers`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockerImpactView {
    /// Inspected node index.
    pub node: u32,
    /// Hero player index (`0` = OOP, `1` = IP).
    pub hero: u8,
    /// Opponent player index (`1 - hero`).
    pub opponent: u8,
    /// Available opponent decision nodes where action-frequency shifts can be measured.
    pub target_options: Vec<BlockerTargetOption>,
    /// Selected opponent target node, if any.
    pub target_node: Option<u32>,
    /// Canonical action line of `target_node`, if any.
    pub target_line: Option<String>,
    /// Opponent actions at `target_node`.
    pub target_actions: Vec<ActionView>,
    /// Unconditioned aggregate opponent action frequencies at `target_node`.
    pub baseline_action_freqs: Option<Vec<f32>>,
    /// Single-card blocker impact across all 52 cards.
    pub cards: Vec<CardBlockerImpact>,
    /// Per-combo blocker impact across hero's live combos.
    pub combos: Vec<ComboBlockerImpact>,
}

/// One card slot in a 52-card runout hotness matrix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunoutCardCell {
    /// Two-character card string (e.g. `"Kd"`).
    pub card: String,
    /// `true` if this card can legally be dealt at the chance node.
    pub live: bool,
    /// Child node index reached if this card is dealt (`None` if dead).
    pub child: Option<u32>,
    /// Zero-sum EV for the queried range (weighted by `combo_ev_weights`) or combo (`None` if dead/NaN).
    pub ev: Option<f32>,
    /// Difference from the mean EV across all live runouts (`ev - mean_ev`).
    pub ev_delta: Option<f32>,
    /// Aggregate action frequencies at `child` when `child` is a decision node.
    pub action_freqs: Option<Vec<f32>>,
}

/// 52-card runout matrix for a chance node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunoutMatrix {
    /// Chance node index being analyzed.
    pub chance_node: u32,
    /// Player perspective (`0` = OOP, `1` = IP).
    pub player: u8,
    /// Optional canonical combo index when inspecting a single combo (`None` for full range).
    pub combo_index: Option<u32>,
    /// Mean EV across all live runouts (`None` if zero compatible mass).
    pub mean_ev: Option<f32>,
    /// Per-card cells across all 52 deck cards.
    pub cards: Vec<RunoutCardCell>,
}

/// Result of an instant Max-Exploit Best Response calculation against the solution's
/// strategy profile (with optional temporary per-node strategy overrides).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaxExploitResult {
    /// Exploiting hero player index (`0` = OOP, `1` = IP).
    pub hero: u8,
    /// Payoff unit (`"chips"` or `"cste"`).
    pub payoff_unit: String,
    /// Hero's expected value following the base (solution + override) profile.
    pub base_ev: f32,
    /// Hero's expected value playing the exact pure best response against the profile.
    pub br_ev: f32,
    /// Unilateral gain (`br_ev - base_ev`), in chips / CSTE chips per hand.
    pub exploit_gain: f32,
    /// `exploit_gain` as a percentage of the starting pot.
    pub exploit_gain_pct_of_pot: f32,
    /// Hero's pure best-response strategy at each unlocked hero decision node `(node_id, strategy)`.
    pub strategies: HashMap<u32, Vec<f32>>,
}

/// Summary of how `hero`'s Max-Exploit Best Response shifts aggregate frequencies at one node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExploitNodeShift {
    /// Hero decision node index.
    pub node: u32,
    /// Canonical action line leading to `node`.
    pub line: String,
    /// Street at `node`.
    pub street: Street,
    /// Board cards at `node`.
    pub board: Vec<String>,
    /// Pot size at `node`.
    pub pot: f64,
    /// Acting hero player index (`0` = OOP, `1` = IP).
    pub player: u8,
    /// Legal actions at `node`.
    pub actions: Vec<ActionView>,
    /// Reach mass arriving at `node` under the overridden profile.
    pub reach_mass: f32,
    /// Stored equilibrium aggregate action frequencies.
    pub base_freqs: Vec<f32>,
    /// Max-Exploit Best Response aggregate action frequencies.
    pub br_freqs: Vec<f32>,
    /// Maximum absolute per-action frequency shift (`max |br - base|`).
    pub max_freq_delta: f32,
}

/// One live combo's base vs Max-Exploit Best Response strategy at an inspected hero node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExploitComboEntry {
    /// Canonical 1326-combo index.
    pub index: u32,
    /// Four-character combo string.
    pub cards: String,
    /// Live reach weight for this combo.
    pub reach: f32,
    /// Action frequencies in the stored equilibrium profile.
    pub base_strategy: Vec<f32>,
    /// Action frequencies in the pure Max-Exploit Best Response.
    pub br_strategy: Vec<f32>,
}

/// Full 13×13 and per-combo Max-Exploit Best Response view at a single hero decision node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExploitNodeDetail {
    /// Hero decision node index.
    pub node: u32,
    /// Canonical action line leading to `node`.
    pub line: String,
    /// Street at `node`.
    pub street: Street,
    /// Board cards at `node`.
    pub board: Vec<String>,
    /// Pot size at `node`.
    pub pot: f64,
    /// Remaining stacks `[OOP, IP]`.
    pub stacks: [f64; 2],
    /// Acting hero player index.
    pub player: u8,
    /// Legal actions at `node`.
    pub actions: Vec<ActionView>,
    /// Stored equilibrium aggregate action frequencies.
    pub base_freqs: Vec<f32>,
    /// Max-Exploit Best Response aggregate action frequencies.
    pub br_freqs: Vec<f32>,
    /// Maximum absolute per-action frequency shift.
    pub max_freq_delta: f32,
    /// Per-combo equilibrium vs Max-Exploit strategies.
    pub combos: Vec<ExploitComboEntry>,
    /// 13×13 aggregated Max-Exploit strategy grid.
    pub grid: Vec<GridCellStrategy>,
    /// 13×13 aggregated base equilibrium strategy grid.
    pub base_grid: Vec<GridCellStrategy>,
}

/// High-level API-ready Max-Exploit Best Response report against pending node lock(s).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MaxExploitReport {
    /// Exploiting hero player index (`0` = OOP, `1` = IP).
    pub hero: u8,
    /// Payoff unit (`"chips"` or `"cste"`).
    pub payoff_unit: String,
    /// Convergence metric label (`"exploitability"` or `"nash_conv"`).
    pub metric: String,
    /// Hero's root EV in the stored (unmodified) solution.
    pub equilibrium_ev: f32,
    /// Hero's root EV playing the stored strategy against the overridden opponent.
    pub base_ev: f32,
    /// Hero's root EV switching to the exact Max-Exploit Best Response against the overrides.
    pub br_ev: f32,
    /// Extra EV from exploiting (`br_ev - base_ev`), in chips / CSTE chips per hand.
    pub exploit_gain: f32,
    /// `exploit_gain` as a percentage of the starting pot.
    pub exploit_gain_pct_of_pot: f32,
    /// Total EV change vs the original stored equilibrium (`br_ev - equilibrium_ev`).
    pub total_gain_vs_eq: f32,
    /// `total_gain_vs_eq` as a percentage of the starting pot.
    pub total_gain_vs_eq_pct_of_pot: f32,
    /// Resolved node IDs overridden for this preview.
    pub locked_nodes: Vec<u32>,
    /// Highest-impact hero decision nodes where Max-Exploit diverges from the base profile.
    pub top_shifts: Vec<ExploitNodeShift>,
    /// Full 13×13 Max-Exploit strategy grid & combos for the requested (or highest-impact) node.
    pub inspected: Option<ExploitNodeDetail>,
}

/// High-level API-ready Restricted Nash Response ("Trust the Read") report for one
/// trust level `trust ∈ [0.0, 1.0]` against a profiled villain's node locks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RnrReport {
    /// Measured readout for this trust level (EV vs read, EV gain, worst-case cost,
    /// RNR convergence gap — all measured strictly by `engine::br`).
    pub readout: RnrReadout,
    /// Convergence metric label (`"exploitability"` for cash, `"nashconv"` for ICM).
    pub metric: String,
    /// Resolved villain node IDs included in the read profile.
    pub locked_nodes: Vec<u32>,
    /// Highest-impact hero decision nodes where the RNR strategy diverges from the base profile.
    pub top_shifts: Vec<ExploitNodeShift>,
    /// Full 13×13 RNR strategy grid & combos for the requested (or highest-impact) hero node.
    pub inspected: Option<ExploitNodeDetail>,
}

/// Complete multi-trust RNR sweep (Pareto frontier of EV gain vs worst-case cost).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RnrSweepResult {
    /// Exploiting hero (`0` = OOP, `1` = IP).
    pub hero: u8,
    /// Profiled villain (`1 - hero`).
    pub villain: u8,
    /// Payoff unit (`"chips"` or `"cste"`).
    pub payoff_unit: String,
    /// Convergence metric label (`"exploitability"` or `"nashconv"`).
    pub metric: String,
    /// True for zero-sum cash games; false for raked cash or Tournament ICM.
    pub zero_sum: bool,
    /// Resolved villain node IDs included in the read profile.
    pub locked_nodes: Vec<u32>,
    /// Measured readouts in requested trust order.
    pub points: Vec<RnrReadout>,
    /// Total wall-clock milliseconds spent running the sweep.
    pub elapsed_ms: u64,
}

/// Output of range-level frequency fitting (`SolutionView::fit_lock`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LockFitResult {
    /// Decision node index that was fitted.
    pub node: u32,
    /// Canonical action line of `node`.
    pub line: String,
    /// Acting player (`0` = OOP, `1` = IP).
    pub player: u8,
    /// Spread mode used to distribute target frequencies across combos.
    pub mode: LockSpreadMode,
    /// Normalized target action frequencies requested by the caller.
    pub target_freqs: Vec<f32>,
    /// Reach-weighted action frequencies achieved over the selected combo subset.
    pub achieved_freqs: Vec<f32>,
    /// Resulting reach-weighted aggregate action frequencies over the full node range.
    pub range_action_freqs: Vec<f32>,
    /// Full action-major per-combo strategy array ready to lock.
    pub strategy: Vec<f32>,
    /// 13×13 aggregated strategy matrix for the fitted strategy.
    pub grid: Vec<GridCellStrategy>,
    /// Immediate EV change of this node vs the original strategy (weighted by `combo_ev_weights`),
    /// `None` if no combos have positive compatible opponent mass.
    pub immediate_ev_delta: Option<f32>,
    /// Measured opponent Max-Exploit gain (`br_ev - base_ev`) for `LeastExploitable` fits.
    pub opp_exploit_gain_chips: Option<f32>,
}

/// One step along the path from the tree root to a queried node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BreadcrumbStep {
    /// Parent node index where this edge originated.
    pub node: u32,
    /// Street of the parent node.
    pub street: Street,
    /// Edge kind (`"action"` or `"chance"`).
    pub kind: String,
    /// Acting player when `kind == "action"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub player: Option<u8>,
    /// Action taken when `kind == "action"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub action: Option<ActionView>,
    /// Card dealt when `kind == "chance"`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    /// Destination child node index.
    pub child: u32,
}

/// One cell in the 13×13 aggregated strategy matrix (row-major `A..2`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GridCellStrategy {
    /// Zero-based grid row (`0` = Ace .. `12` = Deuce).
    pub row: u8,
    /// Zero-based grid column (`0` = Ace .. `12` = Deuce).
    pub col: u8,
    /// Canonical hand-class label (`"AA"`, `"AKs"`, `"AKo"`, ...).
    pub label: String,
    /// Number of live combos in this hand class at the node.
    pub combo_count: usize,
    /// Sum of live combo reach weights in this cell.
    pub reach: f32,
    /// Reach-weighted action frequencies at a decision node when viewing the acting
    /// player and `reach > 0`; `None` for zero-reach cells or non-acting views.
    pub action_freqs: Option<Vec<f32>>,
}

/// Full node inspection snapshot: geometry, breadcrumb path, combos, strategy, and
/// 13×13 aggregated cell matrix.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeSnapshot {
    /// Geometry and edges of the inspected node.
    pub node: NodeView,
    /// Path of action/chance edges from root to `node`.
    pub path: Vec<BreadcrumbStep>,
    /// Player perspective (`0` = OOP, `1` = IP) for `combos` and `grid`.
    pub player: u8,
    /// Live combos and reach weights for `player`.
    pub combos: Vec<ComboEntry>,
    /// Action-major strategy array when `node` is a decision node for `player`.
    pub strategy: Option<Vec<f32>>,
    /// Reach-weighted aggregate action frequencies when `node` is a decision node for `player`.
    pub range_action_freqs: Option<Vec<f32>>,
    /// 13×13 aggregated strategy matrix for `player`.
    pub grid: Vec<GridCellStrategy>,
}

/// Per-combo EV, regret, equity, EQR, category, and blocker analytics at a node.
///
/// Undefined floating-point values (e.g., zero compatible opponent mass) are `None`
/// (serialized as `null`), never `0.0`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ComboAnalysisEntry {
    /// Canonical 1326-combo index.
    pub index: u32,
    /// Four-character combo string.
    pub cards: String,
    /// Live reach weight for this combo.
    pub reach: f32,
    /// EV aggregation weight (`reach * compatible_opponent_mass`).
    pub ev_weight: f32,
    /// Expected value for this combo (`None` when compatible opponent mass is zero).
    pub ev: Option<f32>,
    /// Per-action EVs at a decision node for the acting player (`None` per action if undefined).
    pub action_evs: Option<Vec<Option<f32>>>,
    /// Immediate EV loss relative to the highest-EV action (`best_action_ev - ev`).
    pub ev_regret: Option<f32>,
    /// Exact card-removal showdown equity in `[0, 1]`.
    pub equity: Option<f32>,
    /// Equity realization (`None` for ICM or zero equity).
    pub eqr: Option<f32>,
    /// Made-hand and draw classification on the current board.
    pub category: HandClassification,
    /// Blocker impact score against opponent's reaching range.
    pub blocker: BlockerScore,
}

/// One cell in the 13×13 aggregated analytics matrix, weighted strictly by
/// `combo_ev_weights` (`reach * compatible_opponent_mass`), never bare reach.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GridCellAnalysis {
    /// Zero-based grid row (`0` = Ace .. `12` = Deuce).
    pub row: u8,
    /// Zero-based grid column (`0` = Ace .. `12` = Deuce).
    pub col: u8,
    /// Canonical hand-class label (`"AA"`, `"AKs"`, `"AKo"`, ...).
    pub label: String,
    /// Number of live combos in this hand class.
    pub combo_count: usize,
    /// Sum of live combo reach weights.
    pub reach: f32,
    /// Sum of `combo_ev_weights` (`reach * compatible_mass`).
    pub ev_weight: f32,
    /// `combo_ev_weights`-averaged EV (`None` if zero compatible mass).
    pub ev: Option<f32>,
    /// `combo_ev_weights`-averaged EV regret.
    pub ev_regret: Option<f32>,
    /// `combo_ev_weights`-averaged showdown equity.
    pub equity: Option<f32>,
    /// `combo_ev_weights`-averaged EQR (`None` for ICM or zero equity).
    pub eqr: Option<f32>,
}

/// Range-wide summary weighted strictly by `combo_ev_weights`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RangeAnalysisSummary {
    /// Sum of live reach weights across the range.
    pub total_reach: f32,
    /// Sum of `combo_ev_weights` across the range.
    pub total_ev_weight: f32,
    /// Range-wide average EV (`None` if zero compatible pair mass).
    pub ev: Option<f32>,
    /// Range-wide average EV regret.
    pub ev_regret: Option<f32>,
    /// Range-wide average showdown equity.
    pub equity: Option<f32>,
    /// Range-wide equity realization (`None` for ICM).
    pub eqr: Option<f32>,
}

/// One made-hand or draw bucket in the node's hand-category breakdown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CategoryBucketView {
    /// Stable machine identifier for this hand or draw category.
    pub key: String,
    /// Human-readable display label.
    pub label: String,
    /// Number of live combos in this bucket.
    pub combo_count: usize,
    /// Total live reach weight in this bucket.
    pub reach: f32,
    /// Share of the player's total range reach (`0..=100`).
    pub range_pct: f32,
    /// `combo_ev_weights`-averaged EV for this bucket.
    pub ev: Option<f32>,
    /// `combo_ev_weights`-averaged showdown equity for this bucket.
    pub equity: Option<f32>,
    /// `combo_ev_weights`-averaged EQR for this bucket (`None` for ICM).
    #[serde(default)]
    pub eqr: Option<f32>,
    /// Reach-weighted action frequencies for this bucket at acting decision nodes.
    pub action_freqs: Option<Vec<f32>>,
}

/// Made-hand and draw breakdown for `player` at a node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HandCategoryBreakdown {
    /// Made-hand buckets ordered strongest to weakest.
    pub made: Vec<CategoryBucketView>,
    /// Draw buckets (flush draw, straight draws, combo draw, backdoor flush draw).
    pub draws: Vec<CategoryBucketView>,
}

/// Unified analytics response for `GET /api/v1/solutions/:id/nodes/:node/analysis`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NodeAnalysisView {
    /// Inspected node index.
    pub node: u32,
    /// Player perspective (`0` = OOP, `1` = IP).
    pub player: u8,
    /// Payoff unit (`"chips"` or `"cste"`).
    pub payoff_unit: String,
    /// Convergence metric label (`"exploitability"` or `"nash_conv"`).
    pub metric: String,
    /// Range-wide EV/equity/EQR summary.
    pub range_summary: RangeAnalysisSummary,
    /// 13×13 aggregated analytics grid.
    pub grid: Vec<GridCellAnalysis>,
    /// Made-hand and draw breakdown.
    pub hand_categories: HandCategoryBreakdown,
    /// Per-combo analytics entries.
    pub combos: Vec<ComboAnalysisEntry>,
}

/// Decision-quality tier graded strictly by EV loss as a percentage of the current pot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrillGrade {
    /// Within `0.25%` pot of the highest-EV action.
    Best,
    /// Within `1.0%` pot of the highest-EV action.
    Good,
    /// Within `2.5%` pot of the highest-EV action.
    Inaccuracy,
    /// Within `5.0%` pot of the highest-EV action.
    Mistake,
    /// Greater than `5.0%` pot EV loss.
    Blunder,
}

/// Maximum EV gap (% of pot) between the top two actions to classify a decision as close.
pub const DRILL_CLOSE_EV_GAP_PCT_POT: f32 = 3.0;

/// Maximum equilibrium frequency of the dominant action to classify a mixed decision as close.
pub const DRILL_CLOSE_MAX_FREQ: f32 = 0.85;

/// Grades a decision against the engine's exact action EVs by EV loss as `% of pot`:
/// - `Best`: `<= 0.25%` pot
/// - `Good`: `<= 1.0%` pot
/// - `Inaccuracy`: `<= 2.5%` pot
/// - `Mistake`: `<= 5.0%` pot
/// - `Blunder`: `> 5.0%` pot
pub fn grade_ev_loss_pct_of_pot(ev_loss_pct_of_pot: f32) -> DrillGrade {
    if ev_loss_pct_of_pot <= 0.25 {
        DrillGrade::Best
    } else if ev_loss_pct_of_pot <= 1.0 {
        DrillGrade::Good
    } else if ev_loss_pct_of_pot <= 2.5 {
        DrillGrade::Inaccuracy
    } else if ev_loss_pct_of_pot <= 5.0 {
        DrillGrade::Mistake
    } else {
        DrillGrade::Blunder
    }
}

/// Filters for dealing a real reach-weighted practice drill spot from a solved tree.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DrillFilter {
    /// `None` = either OOP or IP; `Some(0)` = OOP; `Some(1)` = IP.
    #[serde(default)]
    pub hero: Option<u8>,
    /// Optional street filter (`"flop"`, `"turn"`, or `"river"`). Ignored when `node` is set.
    #[serde(default)]
    pub street: Option<String>,
    /// Optional specific decision node ID to drill at.
    #[serde(default)]
    pub node: Option<u32>,
    /// When true, restrict deals to close / mixed spots (`ev_gap <= 3% pot` or `max_freq <= 85%`).
    #[serde(default)]
    pub close_only: bool,
    /// Optional pinned exact combo, e.g. `"AhKd"` (case-insensitive, either card order).
    #[serde(default)]
    pub combo: Option<String>,
    /// Optional list of recently dealt `(node, combo_index)` pairs to avoid immediate repeats
    /// when other eligible spots exist.
    #[serde(default)]
    pub exclude: Vec<(u32, u32)>,
}

/// One legal action for a dealt drill hand, paired with exact equilibrium frequency, EV,
/// EV loss vs the highest-EV action, and pre-computed grade tier.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrillActionOption {
    /// Zero-based index of this action at the decision node.
    pub index: usize,
    /// Action label, sizing, and child node metadata.
    pub action: ActionView,
    /// Equilibrium frequency of this action for the dealt combo.
    pub frequency: f32,
    /// Expected value of taking this action with the dealt combo.
    pub ev: f32,
    /// EV loss relative to the best action (`best_ev - ev`).
    pub ev_loss: f32,
    /// EV loss expressed as a percentage of the node's pot.
    pub ev_loss_pct_of_pot: f32,
    /// Pre-computed decision quality tier.
    pub grade: DrillGrade,
}

/// Complete reach-weighted practice hand dealt by `GET /api/v1/solutions/:id/drill`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrillSpotView {
    /// Decision node where the user must act.
    pub node: NodeView,
    /// Action and chance history leading to `node`.
    pub path: Vec<BreadcrumbStep>,
    /// Acting hero player index (`0` = OOP, `1` = IP).
    pub hero: u8,
    /// Payoff unit (`"chips"` or `"cste"`).
    pub payoff_unit: String,
    /// Convergence metric label (`"exploitability"` or `"nash_conv"`).
    pub metric: String,
    /// Canonical 1326-combo index of hero's dealt hand.
    pub combo_index: u32,
    /// Four-character string of hero's dealt hand (e.g. `"AhKd"`).
    pub cards: String,
    /// 13×13 hand-class label (e.g. `"AKo"`).
    pub hand_class: String,
    /// Hero's live reach weight for this combo at `node`.
    pub reach: f32,
    /// EV weight (`reach * compatible_opponent_mass`) for this combo.
    pub ev_weight: f32,
    /// Equilibrium EV of hero's hand at `node`.
    pub ev: f32,
    /// Highest EV among all legal actions for hero's hand.
    pub best_ev: f32,
    /// Index of the highest-EV action.
    pub best_action_index: usize,
    /// EV gap (`% of pot`) between the top two actions.
    pub ev_gap_pct_of_pot: f32,
    /// `true` when this spot qualifies as close / mixed.
    pub is_close: bool,
    /// Exact card-removal showdown equity for hero's hand.
    pub equity: Option<f32>,
    /// Equity realization (`None` for ICM).
    pub eqr: Option<f32>,
    /// Made-hand and draw classification of hero's hand on the board.
    pub category: HandClassification,
    /// Blocker score of hero's hand against villain's range.
    pub blocker: BlockerScore,
    /// Range-wide equilibrium action frequencies at `node`.
    pub range_action_freqs: Vec<f32>,
    /// Legal actions graded by EV loss.
    pub actions: Vec<DrillActionOption>,
    /// Total number of eligible `(node, combo)` spots matching the filter.
    pub eligible_combos: usize,
    /// Deterministic PRNG seed used to draw this drill spot.
    pub seed: u64,
}

// =====================================================================================
// SolutionView
// =====================================================================================

#[derive(Clone, Copy)]
enum Edge {
    Action(u32),
    Chance { outcome: u32, card: Card },
}

/// Authoritative in-memory inspection view over a validated [`Solution`].
///
/// Rebuilds deterministic tree/board tables once on construction and validates that every
/// decision node in the tree has a matching strategy array of exact live-combo width.
pub struct SolutionView {
    sol: Solution,
    game: NlheGame,
    by_node: HashMap<u32, usize>,
    parents: Vec<Option<(u32, Edge)>>,
    seat_equities: Option<Vec<f64>>,
    bubble_factors: Option<Vec<Vec<f64>>>,
}

impl SolutionView {
    /// Builds a [`SolutionView`], validating `sol` against the deterministically rebuilt
    /// [`NlheGame`] and verifying complete decision-node coverage.
    pub fn new(sol: Solution) -> Result<Self, String> {
        sol.validate_structure()?;
        let game = NlheGame::new(&sol.config)?;
        let tree = game.tree();
        let by_node: HashMap<u32, usize> = sol.nodes.iter().enumerate().map(|(i, n)| (n.node, i)).collect();

        for idx in 0..tree.len() as u32 {
            let NodeKind::Decision { player, actions } = &tree.node(idx).kind else {
                continue;
            };
            let &i = by_node.get(&idx).ok_or_else(|| format!("solution has no strategy for decision node {idx}"))?;
            let ns = &sol.nodes[i];
            let live = game.live_combos(idx, *player).len();
            if ns.combo_count as usize != live {
                return Err(format!(
                    "node {idx}: solution stores {} combos for player {player}, but this \
                     board has {live} live",
                    ns.combo_count
                ));
            }
            if ns.strategy.len() != actions.len() * live {
                return Err(format!(
                    "node {idx}: strategy has {} entries, expected {} actions * {live} combos",
                    ns.strategy.len(),
                    actions.len()
                ));
            }
        }

        let mut parents = vec![None; tree.len()];
        for idx in 0..tree.len() as u32 {
            match &tree.node(idx).kind {
                NodeKind::Decision { actions, .. } => {
                    for (a, act) in actions.iter().enumerate() {
                        parents[act.child as usize] = Some((idx, Edge::Action(a as u32)));
                    }
                }
                NodeKind::Chance { child_for_card, .. } => {
                    let mut k = 0u32;
                    for (c, &child) in child_for_card.iter().enumerate() {
                        if child != NO_CHILD {
                            parents[child as usize] = Some((idx, Edge::Chance { outcome: k, card: c as Card }));
                            k += 1;
                        }
                    }
                }
                NodeKind::Terminal(_) => {}
            }
        }

        let (seat_equities, bubble_factors) = match game.icm_base_stacks() {
            Some(base) => {
                let payouts = &sol.config.tournament.as_ref().expect("icm").payouts;
                (Some(icm::equity(base, payouts)), Some(icm::bubble_factors(base, payouts)))
            }
            None => (None, None),
        };

        Ok(SolutionView { sol, game, by_node, parents, seat_equities, bubble_factors })
    }

    /// Borrows the underlying validated [`Solution`].
    pub fn solution(&self) -> &Solution {
        &self.sol
    }

    /// Borrows the deterministically rebuilt [`NlheGame`].
    pub fn game(&self) -> &NlheGame {
        &self.game
    }

    /// Borrows the deterministically rebuilt [`GameTree`].
    pub fn tree(&self) -> &GameTree {
        self.game.tree()
    }

    /// Total number of nodes in the solution's game tree.
    pub fn node_count(&self) -> u32 {
        self.sol.node_count
    }

    /// Approximate heap memory footprint of this loaded view in bytes, used to enforce
    /// a memory-bounded LRU cache in the caller.
    pub fn estimated_memory_bytes(&self) -> usize {
        let strategy_bytes: usize = self
            .sol
            .nodes
            .iter()
            .map(|n| n.strategy.len() * std::mem::size_of::<f32>() + std::mem::size_of::<NodeStrategy>())
            .sum();
        let tree_bytes = self.game.tree().len() * 128;
        let board_bytes = self.game.num_boards() * 2048;
        let chance_bytes = self.game.chance_map_bytes();
        let index_bytes = self.by_node.len() * 24 + self.parents.len() * std::mem::size_of::<Option<(u32, Edge)>>();
        4096 + strategy_bytes + tree_bytes + board_bytes + chance_bytes + index_bytes
    }

    fn check_node(&self, id: u32) -> Result<(), String> {
        if id as usize >= self.game.tree().len() {
            return Err(format!("node {id} is out of range (tree has {} nodes)", self.game.tree().len()));
        }
        Ok(())
    }

    fn check_player(&self, player: u8) -> Result<(), String> {
        if player > 1 {
            return Err(format!("player must be 0 (OOP) or 1 (IP), got {player}"));
        }
        Ok(())
    }

    fn profile(&self) -> FileProfile<'_> {
        FileProfile { nodes: &self.sol.nodes, by_node: &self.by_node, overrides: None }
    }

    fn path_to(&self, node: u32) -> Vec<(u32, Edge)> {
        let mut path = Vec::new();
        let mut cur = node;
        while let Some((parent, edge)) = self.parents[cur as usize] {
            path.push((parent, edge));
            cur = parent;
        }
        path.reverse();
        path
    }

    /// Returns headline solve metadata, root EVs, tournament bubble factors, and lock summaries.
    pub fn meta(&self) -> SolutionMetaView {
        let m = &self.sol.meta;
        let cfg = &self.sol.config;
        let root = self.game.root();

        let tournament = cfg.tournament.as_ref().map(|t| {
            let bf = self
                .bubble_factors
                .as_ref()
                .expect("an ICM solve has precomputed bubble factors")
                .iter()
                .map(|row| row.iter().map(|&f| f.is_finite().then_some(f)).collect())
                .collect();
            TournamentMetaView {
                stacks: t.stacks.clone(),
                payouts: t.payouts.clone(),
                seats: t.seats,
                seat_equities: self.seat_equities.clone().expect("an ICM solve has precomputed seat equities"),
                bubble_factors: bf,
            }
        });

        let locks = self
            .game
            .locked_nodes()
            .into_iter()
            .zip(&cfg.locks)
            .map(|(node, lock)| LockSummaryView { node, player: lock.player, line: lock.line.clone() })
            .collect();

        SolutionMetaView {
            format_version: self.sol.format_version,
            engine_version: m.engine_version.clone(),
            iterations: m.iterations,
            wall_seconds: m.wall_seconds,
            exploitability_chips: m.exploitability_chips,
            exploitability_pct_of_pot: m.exploitability_pct_of_pot,
            payoff_unit: m.payoff_unit.clone(),
            gain: m.gain,
            tournament,
            root_evs: m.root_evs,
            node_count: self.sol.node_count,
            board: cards::cards_to_string(self.game.tree().board()),
            street: self.game.tree().starting_street(),
            starting_pot: cfg.starting_pot,
            effective_stack: cfg.effective_stack,
            oop_range: cfg.oop_range.clone(),
            ip_range: cfg.ip_range.clone(),
            root_combos: [self.game.live_combos(root, 0).len(), self.game.live_combos(root, 1).len()],
            locks,
        }
    }

    /// Returns the canonical `GameTree::resolve_line` string from root to `id` (`""` for root).
    pub fn node_line(&self, id: u32) -> Result<String, String> {
        self.check_node(id)?;
        let tree = self.game.tree();
        let mut tokens = Vec::new();
        for (parent, edge) in self.path_to(id) {
            match edge {
                Edge::Action(a) => {
                    if let NodeKind::Decision { actions, .. } = &tree.node(parent).kind {
                        tokens.push(actions[a as usize].label.token());
                    }
                }
                Edge::Chance { card, .. } => {
                    tokens.push(cards::card_to_string(card));
                }
            }
        }
        Ok(tokens.join(","))
    }

    /// Resolves a canonical comma-separated line against this tree, stopping at the deepest
    /// common ancestor when a step does not exist (for example when comparing two trees with
    /// different bet sizings).
    pub fn resolve_line_best(&self, line: &str) -> ResolvedLineView {
        let trimmed = line.trim();
        let tree = self.game.tree();
        if trimmed.is_empty() {
            return ResolvedLineView {
                requested_line: String::new(),
                resolved_line: String::new(),
                node: tree.root(),
                matched: true,
                matched_steps: 0,
                total_steps: 0,
                mismatch_step: None,
                mismatch_token: None,
                mismatch_reason: None,
            };
        }

        let tokens: Vec<&str> = trimmed.split(',').map(str::trim).collect();
        let total_steps = tokens.len();
        let mut cur = tree.root();
        for (idx, &tok) in tokens.iter().enumerate() {
            if tok.is_empty() {
                let resolved_line = self.node_line(cur).unwrap_or_default();
                return ResolvedLineView {
                    requested_line: trimmed.to_string(),
                    resolved_line,
                    node: cur,
                    matched: false,
                    matched_steps: idx,
                    total_steps,
                    mismatch_step: Some(idx),
                    mismatch_token: Some(String::new()),
                    mismatch_reason: Some(format!("step {} is empty", idx + 1)),
                };
            }
            match tree.step_token(cur, tok) {
                Ok(child) => cur = child,
                Err(reason) => {
                    let resolved_line = self.node_line(cur).unwrap_or_default();
                    return ResolvedLineView {
                        requested_line: trimmed.to_string(),
                        resolved_line,
                        node: cur,
                        matched: false,
                        matched_steps: idx,
                        total_steps,
                        mismatch_step: Some(idx),
                        mismatch_token: Some(tok.to_string()),
                        mismatch_reason: Some(reason),
                    };
                }
            }
        }

        let resolved_line = self.node_line(cur).unwrap_or_default();
        ResolvedLineView {
            requested_line: trimmed.to_string(),
            resolved_line,
            node: cur,
            matched: true,
            matched_steps: total_steps,
            total_steps,
            mismatch_step: None,
            mismatch_token: None,
            mismatch_reason: None,
        }
    }

    /// Returns full metadata for node `id`.
    pub fn node(&self, id: u32) -> Result<NodeView, String> {
        self.check_node(id)?;
        let tree = self.game.tree();
        let n = tree.node(id);
        let line = self.node_line(id)?;
        let board: Vec<String> = self.game.board_at(id).iter().map(|&c| cards::card_to_string(c)).collect();

        match &n.kind {
            NodeKind::Decision { player, actions } => {
                let list = actions
                    .iter()
                    .map(|a| ActionView {
                        label: action_kind_str(a.label).to_string(),
                        text: action_label_text(a.label),
                        short_code: action_short_code(tree, id, *player, actions, a),
                        amount_to: match a.label {
                            ActionLabel::Bet(x) | ActionLabel::Raise(x) => Some(x),
                            _ => None,
                        },
                        percent_of_pot: action_percent(tree, id, *player, actions, a),
                        child: a.child,
                    })
                    .collect();
                Ok(NodeView {
                    id,
                    line,
                    kind: "decision".to_string(),
                    street: n.street,
                    board,
                    pot: n.pot,
                    stacks: n.stacks,
                    player: Some(*player),
                    locked: Some(self.game.locked_strategy(id).is_some()),
                    actions: Some(list),
                    valid_cards: None,
                    terminal: None,
                })
            }
            NodeKind::Chance { child_for_card, .. } => {
                let list = (0..NUM_CARDS)
                    .filter(|&c| child_for_card[c] != NO_CHILD)
                    .map(|c| ChanceCardView { card: cards::card_to_string(c as u8), child: child_for_card[c] })
                    .collect();
                Ok(NodeView {
                    id,
                    line,
                    kind: "chance".to_string(),
                    street: n.street,
                    board,
                    pot: n.pot,
                    stacks: n.stacks,
                    player: None,
                    locked: None,
                    actions: None,
                    valid_cards: Some(list),
                    terminal: None,
                })
            }
            NodeKind::Terminal(t) => Ok(NodeView {
                id,
                line,
                kind: "terminal".to_string(),
                street: n.street,
                board,
                pot: n.pot,
                stacks: n.stacks,
                player: None,
                locked: None,
                actions: None,
                valid_cards: None,
                terminal: Some(match *t {
                    Terminal::Fold { folder, pot } => TerminalView::Fold { folder, pot },
                    Terminal::Showdown { pot } => TerminalView::Showdown { pot },
                }),
            }),
        }
    }

    /// Number of legal actions at node `id` (`0` for chance and terminal nodes).
    pub fn num_actions(&self, id: u32) -> Result<usize, String> {
        self.check_node(id)?;
        Ok(match &self.game.tree().node(id).kind {
            NodeKind::Decision { actions, .. } => actions.len(),
            _ => 0,
        })
    }

    /// Number of live combos held by `player` (`0` = OOP, `1` = IP) at node `id`.
    pub fn combo_count(&self, id: u32, player: u8) -> Result<usize, String> {
        self.check_node(id)?;
        self.check_player(player)?;
        Ok(self.game.live_combos(id, player).len())
    }

    /// Action-major average strategy slice at decision node `id`.
    pub fn strategy(&self, id: u32) -> Result<&[f32], String> {
        self.check_node(id)?;
        let &i =
            self.by_node.get(&id).ok_or_else(|| format!("node {id} is not a decision node; it has no strategy"))?;
        Ok(&self.sol.nodes[i].strategy)
    }

    /// `player`'s reach vector at `id`, optionally folding in conditional chance weights.
    pub fn reach(&self, id: u32, player: u8, with_chance_weight: bool) -> Result<Vec<f32>, String> {
        self.check_node(id)?;
        self.check_player(player)?;
        let mut cur = self.game.root_weights(player).to_vec();
        for (n, edge) in self.path_to(id) {
            match edge {
                Edge::Action(a) => {
                    let NodeKind::Decision { player: mover, .. } = &self.game.tree().node(n).kind else {
                        continue;
                    };
                    if *mover != player {
                        continue;
                    }
                    let Some(&i) = self.by_node.get(&n) else { continue };
                    let strategy = &self.sol.nodes[i].strategy;
                    let width = cur.len();
                    let base = a as usize * width;
                    for (slot, w) in cur.iter_mut().enumerate() {
                        *w *= strategy[base + slot];
                    }
                }
                Edge::Chance { outcome: k, .. } => {
                    let edge = self.game.chance_outcome(n, k as usize);
                    let map = edge.parent_of_child[player as usize];
                    let weight = if with_chance_weight { edge.weight } else { 1.0 };
                    cur = map.iter().map(|&p| cur[p as usize] * weight).collect();
                }
            }
        }
        Ok(cur)
    }

    /// Live combos for `player` at `id` with canonical 1,326-index, card string, and reach weight.
    pub fn combos(&self, id: u32, player: u8) -> Result<Vec<ComboEntry>, String> {
        let weights = self.reach(id, player, false)?;
        Ok(self
            .game
            .live_combos(id, player)
            .iter()
            .zip(self.game.combo_indices(id, player))
            .zip(&weights)
            .map(|((&(a, b), &index), &weight)| ComboEntry {
                index,
                cards: format!("{}{}", cards::card_to_string(a), cards::card_to_string(b)),
                weight,
            })
            .collect())
    }

    /// Per-combo zero-sum EV in chips for `player` at `id`.
    ///
    /// Returns `f32::NAN` (never `0.0`) for any combo facing zero compatible opponent mass.
    pub fn combo_evs(&self, id: u32, player: u8) -> Result<Vec<f32>, String> {
        let opp_reach = self.reach(id, 1 - player, true)?;
        let mut values = vec![0.0f32; self.game.live_combos(id, player).len()];
        br::subtree_values(&self.game, id, player, &self.profile(), &opp_reach, false, &mut values);
        let mass = self.game.compatible_mass(id, player, &opp_reach);
        for (v, m) in values.iter_mut().zip(&mass) {
            *v = if *m > 0.0 { *v / *m } else { f32::NAN };
        }
        Ok(values)
    }

    /// Per-action, per-combo zero-sum EVs at decision node `id` for the acting player,
    /// laid out action-major (`out[a * combo_count + i]`).
    ///
    /// Returns `f32::NAN` for combos with zero compatible opponent mass.
    pub fn combo_action_evs(&self, id: u32) -> Result<Vec<f32>, String> {
        self.check_node(id)?;
        let NodeKind::Decision { player, actions } = &self.game.tree().node(id).kind else {
            return Err(format!("node {id} is not a decision node; it has no action EVs"));
        };
        let player = *player;
        let opp_reach = self.reach(id, 1 - player, true)?;
        let mass = self.game.compatible_mass(id, player, &opp_reach);
        let n_combos = self.game.live_combos(id, player).len();
        let mut out = vec![0.0f32; actions.len() * n_combos];
        let profile = self.profile();

        for (a, act) in actions.iter().enumerate() {
            let slice = &mut out[a * n_combos..(a + 1) * n_combos];
            br::subtree_values(&self.game, act.child, player, &profile, &opp_reach, false, slice);
            for (v, m) in slice.iter_mut().zip(&mass) {
                *v = if *m > 0.0 { *v / *m } else { f32::NAN };
            }
        }
        Ok(out)
    }

    /// Aggregation weights (`reach[i] * compatible_opponent_mass[i]`) for averaging
    /// per-combo EVs, regrets, or equities across hand classes or ranges.
    pub fn combo_ev_weights(&self, id: u32, player: u8) -> Result<Vec<f32>, String> {
        let opp_reach = self.reach(id, 1 - player, true)?;
        let mass = self.game.compatible_mass(id, player, &opp_reach);
        let reach = self.reach(id, player, false)?;
        Ok(reach.iter().zip(&mass).map(|(r, m)| r * m).collect())
    }

    /// Exact card-removal showdown equity in `[0.0, 1.0]` for each live combo of `player`
    /// at `id` against the opponent's reaching range. Combos with zero compatible opponent
    /// mass return `f32::NAN`.
    pub fn combo_equity(&self, id: u32, player: u8) -> Result<Vec<f32>, String> {
        let opp_reach = self.reach(id, 1 - player, true)?;
        Ok(self.game.showdown_equity(id, player, &opp_reach))
    }

    /// Equity realization (`EQR = pot_ev / (equity * pot)`) for each live combo of `player`
    /// at `id`, where `pot_ev = ev_zero_sum + starting_pot/2 + (effective_stack - stack[player])`
    /// is the combo's expected share of the current pot at `id`.
    ///
    /// Returns `f32::NAN` when EV or equity is `NaN`, equity is 0, pot is 0, or the spot
    /// is scored in tournament CSTE (where chip pot-ratio EQR is not well-defined).
    pub fn combo_eqr(&self, id: u32, player: u8) -> Result<Vec<f32>, String> {
        self.check_node(id)?;
        self.check_player(player)?;
        if self.sol.config.tournament.is_some() {
            return Ok(vec![f32::NAN; self.game.live_combos(id, player).len()]);
        }
        let evs = self.combo_evs(id, player)?;
        let equities = self.combo_equity(id, player)?;
        let node = self.game.tree().node(id);
        let pot = node.pot as f32;
        let cfg = &self.sol.config;
        let stake_in = (cfg.starting_pot * 0.5 + (cfg.effective_stack - node.stacks[player as usize])) as f32;

        Ok(evs
            .into_iter()
            .zip(equities)
            .map(|(ev, eq)| {
                if !ev.is_finite() || !eq.is_finite() || eq <= 1e-6 || pot <= 0.0 {
                    f32::NAN
                } else {
                    (ev + stake_in) / (eq * pot)
                }
            })
            .collect())
    }

    /// Classifies every live combo of `player` at `id` into made-hand and draw categories.
    pub fn node_hand_categories(&self, id: u32, player: u8) -> Result<Vec<HandClassification>, String> {
        self.check_node(id)?;
        self.check_player(player)?;
        let board = self.game.board_at(id);
        Ok(self.game.live_combos(id, player).iter().map(|&hand| classify_hand(hand, board)).collect())
    }

    /// Computes blocker impact scores for every live combo of `player` at `id` against
    /// the opponent's reaching range.
    ///
    /// Ranks villain's live combos by their showdown equity against `player`'s reaching
    /// range, identifies villain's top-25% (value) and bottom-25% (bluff/weak) reach mass,
    /// and measures how much of each bucket every hero combo removes via card removal.
    pub fn blocker_scores(&self, id: u32, player: u8) -> Result<Vec<BlockerScore>, String> {
        self.check_node(id)?;
        self.check_player(player)?;
        let opp = 1 - player;
        let hero_hands = self.game.live_combos(id, player);
        let hero_indices = self.game.combo_indices(id, player);
        let opp_hands = self.game.live_combos(id, opp);
        let opp_reach = self.reach(id, opp, false)?;
        let opp_equities = self.combo_equity(id, opp)?;

        let total_opp_mass: f64 = opp_reach.iter().map(|&w| w as f64).sum();
        if total_opp_mass <= 0.0 {
            return Ok(hero_hands
                .iter()
                .zip(hero_indices)
                .map(|(&(a, b), &index)| BlockerScore {
                    index,
                    cards: format!("{}{}", cards::card_to_string(a), cards::card_to_string(b)),
                    blocked_range_pct: 0.0,
                    blocked_value_pct: 0.0,
                    blocked_bluff_pct: 0.0,
                    blocker_score: 0.0,
                })
                .collect());
        }

        // Order villain combos with positive reach by descending equity to split top/bottom
        // quartiles by reach mass.
        let mut order: Vec<usize> =
            (0..opp_hands.len()).filter(|&j| opp_reach[j] > 0.0 && opp_equities[j].is_finite()).collect();
        order.sort_by(|&a, &b| opp_equities[b].total_cmp(&opp_equities[a]));

        let mut value_weights = vec![0.0f32; opp_hands.len()];
        let mut bluff_weights = vec![0.0f32; opp_hands.len()];
        let quartile = total_opp_mass * 0.25;

        let mut acc = 0.0f64;
        for &j in &order {
            if acc >= quartile {
                break;
            }
            let take = (opp_reach[j] as f64).min(quartile - acc);
            value_weights[j] = take as f32;
            acc += take;
        }
        let total_value_mass = acc;

        let mut acc_b = 0.0f64;
        for &j in order.iter().rev() {
            if acc_b >= quartile {
                break;
            }
            let take = (opp_reach[j] as f64).min(quartile - acc_b);
            bluff_weights[j] = take as f32;
            acc_b += take;
        }
        let total_bluff_mass = acc_b;

        let compat_all = self.game.compatible_mass(id, player, &opp_reach);
        let compat_val = self.game.compatible_mass(id, player, &value_weights);
        let compat_blf = self.game.compatible_mass(id, player, &bluff_weights);

        Ok(hero_hands
            .iter()
            .zip(hero_indices)
            .enumerate()
            .map(|(i, (&(a, b), &index))| {
                let blocked_range_pct = (1.0 - (compat_all[i] as f64 / total_opp_mass)).clamp(0.0, 1.0) as f32;
                let blocked_value_pct = if total_value_mass > 0.0 {
                    (1.0 - (compat_val[i] as f64 / total_value_mass)).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                let blocked_bluff_pct = if total_bluff_mass > 0.0 {
                    (1.0 - (compat_blf[i] as f64 / total_bluff_mass)).clamp(0.0, 1.0) as f32
                } else {
                    0.0
                };
                BlockerScore {
                    index,
                    cards: format!("{}{}", cards::card_to_string(a), cards::card_to_string(b)),
                    blocked_range_pct,
                    blocked_value_pct,
                    blocked_bluff_pct,
                    blocker_score: blocked_value_pct - blocked_bluff_pct,
                }
            })
            .collect())
    }

    /// Computes exact single-card (all 52 deck cards) and per-hero-combo blocker impact
    /// against the opponent's range and aggregate action frequencies at `id` (when opponent
    /// acts here) or at an immediate child response node (when hero acts at `id`).
    ///
    /// Uses exact `f64` inclusion-exclusion in `O(M * A + N * A)` time; combos or cards
    /// leaving zero compatible opponent mass report `action_freqs = None` (never `0.0`).
    pub fn node_blocker_impact(
        &self,
        id: u32,
        player: Option<u8>,
        target_node: Option<u32>,
    ) -> Result<BlockerImpactView, String> {
        let hero = self.default_player_for(id, player)?;
        let opp = 1 - hero;
        let opp_label = if opp == 0 { "OOP" } else { "IP" };
        let tree = self.game.tree();

        let mut target_options: Vec<BlockerTargetOption> = Vec::new();
        let mut default_target_idx: Option<usize> = None;

        if let NodeKind::Decision { player: mover, actions } = &tree.node(id).kind {
            if *mover == opp {
                target_options.push(BlockerTargetOption {
                    node: id,
                    line: self.node_line(id)?,
                    label: format!("Current node ({opp_label} acts)"),
                    player: opp,
                    actions: self.action_views_for(id),
                });
                default_target_idx = Some(0);
            } else {
                for act in actions {
                    let child = act.child;
                    if let NodeKind::Decision { player: child_mover, .. } = &tree.node(child).kind {
                        if *child_mover == opp {
                            let nice_act = match act.label {
                                ActionLabel::Check => "Check".to_string(),
                                ActionLabel::Call => "Call".to_string(),
                                ActionLabel::AllIn => "All-in".to_string(),
                                ActionLabel::Fold => "Fold".to_string(),
                                ActionLabel::Bet(_) => match action_percent(tree, id, *mover, actions, act) {
                                    Some(p) => format!("Bet {}%", p.round() as i64),
                                    None => "Bet".to_string(),
                                },
                                ActionLabel::Raise(_) => match action_percent(tree, id, *mover, actions, act) {
                                    Some(p) => format!("Raise {}%", p.round() as i64),
                                    None => "Raise".to_string(),
                                },
                            };
                            let idx = target_options.len();
                            let is_aggr =
                                matches!(act.label, ActionLabel::Bet(_) | ActionLabel::Raise(_) | ActionLabel::AllIn);
                            target_options.push(BlockerTargetOption {
                                node: child,
                                line: self.node_line(child)?,
                                label: format!("Facing {nice_act} ({opp_label})"),
                                player: opp,
                                actions: self.action_views_for(child),
                            });
                            if is_aggr && default_target_idx.is_none() {
                                default_target_idx = Some(idx);
                            }
                        }
                    }
                }
                if default_target_idx.is_none() && !target_options.is_empty() {
                    default_target_idx = Some(0);
                }
            }
        }

        let selected_target = match target_node {
            Some(want) => {
                let found = target_options.iter().find(|opt| opt.node == want).ok_or_else(|| {
                    format!("target_node {want} is not a valid opponent response decision for node {id} (hero {hero})")
                })?;
                Some(found.clone())
            }
            None => default_target_idx.map(|i| target_options[i].clone()),
        };

        let ref_node = selected_target.as_ref().map_or(id, |t| t.node);
        let board = self.game.board_at(id);
        let mut on_board = [false; NUM_CARDS];
        for &c in board {
            on_board[c as usize] = true;
        }

        let hero_hands = self.game.live_combos(id, hero);
        let hero_indices = self.game.combo_indices(id, hero);
        let hero_reach = self.reach(id, hero, false)?;

        let opp_hands = self.game.live_combos(ref_node, opp);
        let opp_indices = self.game.combo_indices(ref_node, opp);
        let opp_reach = self.reach(ref_node, opp, false)?;
        let opp_equities = self.combo_equity(ref_node, opp)?;

        let total_opp_mass: f64 = opp_reach.iter().map(|&w| w as f64).sum();

        // Top-25% strongest (value) and bottom-25% weakest (bluff) opponent reach quartiles.
        let mut value_weights = vec![0.0f64; opp_hands.len()];
        let mut bluff_weights = vec![0.0f64; opp_hands.len()];
        let mut total_value_mass = 0.0f64;
        let mut total_bluff_mass = 0.0f64;

        if total_opp_mass > 0.0 {
            let mut order: Vec<usize> =
                (0..opp_hands.len()).filter(|&j| opp_reach[j] > 0.0 && opp_equities[j].is_finite()).collect();
            order.sort_by(|&a, &b| opp_equities[b].total_cmp(&opp_equities[a]));
            let quartile = total_opp_mass * 0.25;

            let mut acc = 0.0f64;
            for &j in &order {
                if acc >= quartile {
                    break;
                }
                let take = (opp_reach[j] as f64).min(quartile - acc);
                value_weights[j] = take;
                acc += take;
            }
            total_value_mass = acc;

            let mut acc_b = 0.0f64;
            for &j in order.iter().rev() {
                if acc_b >= quartile {
                    break;
                }
                let take = (opp_reach[j] as f64).min(quartile - acc_b);
                bluff_weights[j] = take;
                acc_b += take;
            }
            total_bluff_mass = acc_b;
        }

        let opp_strat: Option<&[f32]> = match selected_target {
            Some(ref t) => Some(self.strategy(t.node)?),
            None => None,
        };
        let num_actions = selected_target.as_ref().map_or(0, |t| t.actions.len());
        let n_opp = opp_hands.len();

        let mut card_reach = [0.0f64; NUM_CARDS];
        let mut card_val = [0.0f64; NUM_CARDS];
        let mut card_blf = [0.0f64; NUM_CARDS];
        let mut total_act = vec![0.0f64; num_actions];
        let mut card_act = vec![[0.0f64; NUM_CARDS]; num_actions];
        let mut opp_combo_slot = vec![None::<usize>; NUM_COMBOS];

        for j in 0..n_opp {
            let (c1, c2) = opp_hands[j];
            let r = opp_reach[j] as f64;
            let vw = value_weights[j];
            let bw = bluff_weights[j];
            opp_combo_slot[opp_indices[j] as usize] = Some(j);

            card_reach[c1 as usize] += r;
            card_reach[c2 as usize] += r;
            card_val[c1 as usize] += vw;
            card_val[c2 as usize] += vw;
            card_blf[c1 as usize] += bw;
            card_blf[c2 as usize] += bw;

            if let Some(strat) = opp_strat {
                for a in 0..num_actions {
                    let ra = r * strat[a * n_opp + j] as f64;
                    total_act[a] += ra;
                    card_act[a][c1 as usize] += ra;
                    card_act[a][c2 as usize] += ra;
                }
            }
        }

        let baseline_action_freqs: Option<Vec<f32>> = if num_actions > 0 && total_opp_mass > 1e-12 {
            Some((0..num_actions).map(|a| (total_act[a] / total_opp_mass).clamp(0.0, 1.0) as f32).collect())
        } else {
            None
        };

        // All 52 single-card blocker impacts.
        let mut card_impacts = Vec::with_capacity(NUM_CARDS);
        for c in 0..NUM_CARDS {
            let card_str = cards::card_to_string(c as Card);
            if on_board[c] {
                card_impacts.push(CardBlockerImpact {
                    card: card_str,
                    live: false,
                    blocked_range_pct: 0.0,
                    blocked_value_pct: 0.0,
                    blocked_bluff_pct: 0.0,
                    blocker_score: 0.0,
                    action_freqs: None,
                    action_freq_deltas: None,
                });
                continue;
            }
            let blocked_range_pct =
                if total_opp_mass > 0.0 { (card_reach[c] / total_opp_mass).clamp(0.0, 1.0) as f32 } else { 0.0 };
            let blocked_value_pct =
                if total_value_mass > 0.0 { (card_val[c] / total_value_mass).clamp(0.0, 1.0) as f32 } else { 0.0 };
            let blocked_bluff_pct =
                if total_bluff_mass > 0.0 { (card_blf[c] / total_bluff_mass).clamp(0.0, 1.0) as f32 } else { 0.0 };
            let compat = (total_opp_mass - card_reach[c]).max(0.0);

            let (action_freqs, action_freq_deltas) = match baseline_action_freqs.as_deref() {
                Some(base) if compat > 1e-12 => {
                    let freqs: Vec<f32> = (0..num_actions)
                        .map(|a| ((total_act[a] - card_act[a][c]).max(0.0) / compat).clamp(0.0, 1.0) as f32)
                        .collect();
                    let deltas: Vec<f32> = freqs.iter().zip(base).map(|(f, b)| f - b).collect();
                    (Some(freqs), Some(deltas))
                }
                _ => (None, None),
            };

            card_impacts.push(CardBlockerImpact {
                card: card_str,
                live: true,
                blocked_range_pct,
                blocked_value_pct,
                blocked_bluff_pct,
                blocker_score: blocked_value_pct - blocked_bluff_pct,
                action_freqs,
                action_freq_deltas,
            });
        }

        // Exact inclusion-exclusion blocker impacts for every live hero combo.
        let mut combo_impacts = Vec::with_capacity(hero_hands.len());
        for (i, (&(u, v), &index)) in hero_hands.iter().zip(hero_indices).enumerate() {
            let pair_slot = opp_combo_slot[index as usize];
            let pair_r = pair_slot.map_or(0.0, |j| opp_reach[j] as f64);
            let pair_v = pair_slot.map_or(0.0, |j| value_weights[j]);
            let pair_b = pair_slot.map_or(0.0, |j| bluff_weights[j]);

            let removed_r = (card_reach[u as usize] + card_reach[v as usize] - pair_r).max(0.0);
            let removed_v = (card_val[u as usize] + card_val[v as usize] - pair_v).max(0.0);
            let removed_b = (card_blf[u as usize] + card_blf[v as usize] - pair_b).max(0.0);

            let blocked_range_pct =
                if total_opp_mass > 0.0 { (removed_r / total_opp_mass).clamp(0.0, 1.0) as f32 } else { 0.0 };
            let blocked_value_pct =
                if total_value_mass > 0.0 { (removed_v / total_value_mass).clamp(0.0, 1.0) as f32 } else { 0.0 };
            let blocked_bluff_pct =
                if total_bluff_mass > 0.0 { (removed_b / total_bluff_mass).clamp(0.0, 1.0) as f32 } else { 0.0 };

            let compat = (total_opp_mass - removed_r).max(0.0);
            let (action_freqs, action_freq_deltas) = match (baseline_action_freqs.as_deref(), opp_strat) {
                (Some(base), Some(strat)) if compat > 1e-12 => {
                    let freqs: Vec<f32> = (0..num_actions)
                        .map(|a| {
                            let pair_ra = pair_slot.map_or(0.0, |j| opp_reach[j] as f64 * strat[a * n_opp + j] as f64);
                            let removed_a = (card_act[a][u as usize] + card_act[a][v as usize] - pair_ra).max(0.0);
                            ((total_act[a] - removed_a).max(0.0) / compat).clamp(0.0, 1.0) as f32
                        })
                        .collect();
                    let deltas: Vec<f32> = freqs.iter().zip(base).map(|(f, b)| f - b).collect();
                    (Some(freqs), Some(deltas))
                }
                _ => (None, None),
            };

            combo_impacts.push(ComboBlockerImpact {
                index,
                cards: format!("{}{}", cards::card_to_string(u), cards::card_to_string(v)),
                reach: hero_reach[i],
                blocked_range_pct,
                blocked_value_pct,
                blocked_bluff_pct,
                blocker_score: blocked_value_pct - blocked_bluff_pct,
                action_freqs,
                action_freq_deltas,
            });
        }

        Ok(BlockerImpactView {
            node: id,
            hero,
            opponent: opp,
            target_node: selected_target.as_ref().map(|t| t.node),
            target_line: selected_target.as_ref().map(|t| t.line.clone()),
            target_actions: selected_target.as_ref().map_or_else(Vec::new, |t| t.actions.clone()),
            target_options,
            baseline_action_freqs,
            cards: card_impacts,
            combos: combo_impacts,
        })
    }

    /// Path of action and chance transitions from the tree root to `id`.
    pub fn node_path(&self, id: u32) -> Result<Vec<BreadcrumbStep>, String> {
        self.check_node(id)?;
        let tree = self.game.tree();
        let mut steps = Vec::new();
        for (parent, edge) in self.path_to(id) {
            let n = tree.node(parent);
            match edge {
                Edge::Action(a) => {
                    if let NodeKind::Decision { player, actions } = &n.kind {
                        let act = &actions[a as usize];
                        steps.push(BreadcrumbStep {
                            node: parent,
                            street: n.street,
                            kind: "action".to_string(),
                            player: Some(*player),
                            action: Some(ActionView {
                                label: action_kind_str(act.label).to_string(),
                                text: action_label_text(act.label),
                                short_code: action_short_code(tree, parent, *player, actions, act),
                                amount_to: match act.label {
                                    ActionLabel::Bet(x) | ActionLabel::Raise(x) => Some(x),
                                    _ => None,
                                },
                                percent_of_pot: action_percent(tree, parent, *player, actions, act),
                                child: act.child,
                            }),
                            card: None,
                            child: act.child,
                        });
                    }
                }
                Edge::Chance { card, .. } => {
                    if let NodeKind::Chance { child_for_card, .. } = &n.kind {
                        let child = child_for_card[card as usize];
                        steps.push(BreadcrumbStep {
                            node: parent,
                            street: n.street,
                            kind: "chance".to_string(),
                            player: None,
                            action: None,
                            card: Some(cards::card_to_string(card)),
                            child,
                        });
                    }
                }
            }
        }
        Ok(steps)
    }

    fn default_player_for(&self, id: u32, player: Option<u8>) -> Result<u8, String> {
        self.check_node(id)?;
        let p = match player {
            Some(p) => {
                self.check_player(p)?;
                p
            }
            None => match &self.game.tree().node(id).kind {
                NodeKind::Decision { player, .. } => *player,
                _ => 0,
            },
        };
        Ok(p)
    }

    /// Full node inspection snapshot: geometry, breadcrumb path, live combos + reach,
    /// strategy (when viewing the acting player at a decision node), range aggregate
    /// action frequencies, and the 13×13 reach-weighted strategy matrix.
    pub fn node_snapshot(&self, id: u32, player: Option<u8>) -> Result<NodeSnapshot, String> {
        let p = self.default_player_for(id, player)?;
        let node = self.node(id)?;
        let path = self.node_path(id)?;
        let reach = self.reach(id, p, false)?;
        let live = self.game.live_combos(id, p);
        let indices = self.game.combo_indices(id, p);
        let combos: Vec<ComboEntry> = live
            .iter()
            .zip(indices)
            .zip(&reach)
            .map(|((&(a, b), &index), &weight)| ComboEntry {
                index,
                cards: format!("{}{}", cards::card_to_string(a), cards::card_to_string(b)),
                weight,
            })
            .collect();

        let (acting_player, num_actions) = match &self.game.tree().node(id).kind {
            NodeKind::Decision { player: mover, actions } => (Some(*mover), actions.len()),
            _ => (None, 0),
        };

        let strategy_slice = if acting_player == Some(p) { Some(self.strategy(id)?) } else { None };
        let range_action_freqs = match acting_player {
            Some(mover) => {
                let strat = self.strategy(id)?;
                let mover_reach = if mover == p { reach.clone() } else { self.reach(id, mover, false)? };
                let n_combos = mover_reach.len();
                let total: f64 = mover_reach.iter().map(|&r| r as f64).sum();
                if total > 0.0 {
                    Some(
                        (0..num_actions)
                            .map(|a| {
                                let sum: f64 =
                                    (0..n_combos).map(|i| mover_reach[i] as f64 * strat[a * n_combos + i] as f64).sum();
                                (sum / total) as f32
                            })
                            .collect(),
                    )
                } else {
                    Some(vec![0.0; num_actions])
                }
            }
            None => None,
        };

        let mut cell_slots: Vec<Vec<usize>> = vec![Vec::new(); 169];
        for (slot, &(a, b)) in live.iter().enumerate() {
            cell_slots[grid_cell_index(a, b)].push(slot);
        }

        let n_combos = live.len();
        let mut grid = Vec::with_capacity(169);
        for row in 0..13u8 {
            for col in 0..13u8 {
                let slots = &cell_slots[row as usize * 13 + col as usize];
                let cell_reach: f64 = slots.iter().map(|&s| reach[s] as f64).sum();
                let action_freqs = match strategy_slice {
                    Some(strat) if cell_reach > 0.0 => Some(
                        (0..num_actions)
                            .map(|a| {
                                let sum: f64 =
                                    slots.iter().map(|&s| reach[s] as f64 * strat[a * n_combos + s] as f64).sum();
                                (sum / cell_reach) as f32
                            })
                            .collect(),
                    ),
                    _ => None,
                };
                grid.push(GridCellStrategy {
                    row,
                    col,
                    label: grid_cell_label(row, col),
                    combo_count: slots.len(),
                    reach: cell_reach as f32,
                    action_freqs,
                });
            }
        }

        Ok(NodeSnapshot {
            node,
            path,
            player: p,
            combos,
            strategy: strategy_slice.map(|s| s.to_vec()),
            range_action_freqs,
            grid,
        })
    }

    /// Unified per-combo and 13×13 aggregated node analytics (EVs, per-action EVs, EV
    /// regret, showdown equity, EQR, hand-category summary, and blocker impact scores).
    ///
    /// All cell, category, and range EV / regret / equity / EQR averages are weighted
    /// strictly by `combo_ev_weights` (`reach * compatible_opponent_mass`), never bare
    /// reach. Undefined values (zero compatible opponent mass) serialize as `None` (`null`).
    pub fn node_analysis(&self, id: u32, player: Option<u8>) -> Result<NodeAnalysisView, String> {
        let p = self.default_player_for(id, player)?;
        let opp = 1 - p;
        let live = self.game.live_combos(id, p);
        let indices = self.game.combo_indices(id, p);
        let n_combos = live.len();

        let hero_reach = self.reach(id, p, false)?;
        let opp_reach_chance = self.reach(id, opp, true)?;
        let compat_mass = self.game.compatible_mass(id, p, &opp_reach_chance);
        let ev_weights: Vec<f32> = hero_reach.iter().zip(&compat_mass).map(|(r, m)| r * m).collect();

        let profile = self.profile();
        let (is_acting, num_actions, strat_opt) = match &self.game.tree().node(id).kind {
            NodeKind::Decision { player: mover, actions } if *mover == p => {
                (true, actions.len(), Some(self.strategy(id)?))
            }
            _ => (false, 0, None),
        };

        let (combo_evs, action_evs_flat, ev_regrets) = if is_acting {
            let NodeKind::Decision { actions, .. } = &self.game.tree().node(id).kind else { unreachable!() };
            let strat = strat_opt.expect("acting decision node has strategy");
            let mut raw_actions = vec![0.0f32; num_actions * n_combos];
            for (a, act) in actions.iter().enumerate() {
                let slice = &mut raw_actions[a * n_combos..(a + 1) * n_combos];
                br::subtree_values(&self.game, act.child, p, &profile, &opp_reach_chance, false, slice);
            }
            let mut raw_ev = vec![0.0f32; n_combos];
            for a in 0..num_actions {
                let base = a * n_combos;
                for i in 0..n_combos {
                    raw_ev[i] += strat[base + i] * raw_actions[base + i];
                }
            }
            let mut action_evs = raw_actions;
            for a in 0..num_actions {
                let slice = &mut action_evs[a * n_combos..(a + 1) * n_combos];
                for (v, &m) in slice.iter_mut().zip(&compat_mass) {
                    *v = if m > 0.0 { *v / m } else { f32::NAN };
                }
            }
            let mut evs = vec![f32::NAN; n_combos];
            let mut regrets = vec![f32::NAN; n_combos];
            for i in 0..n_combos {
                if compat_mass[i] > 0.0 {
                    let ev = raw_ev[i] / compat_mass[i];
                    evs[i] = ev;
                    let mut best = f32::NEG_INFINITY;
                    for a in 0..num_actions {
                        let aev = action_evs[a * n_combos + i];
                        if aev.is_finite() && aev > best {
                            best = aev;
                        }
                    }
                    if best.is_finite() && ev.is_finite() {
                        regrets[i] = (best - ev).max(0.0);
                    }
                }
            }
            (evs, Some(action_evs), Some(regrets))
        } else {
            let mut raw_ev = vec![0.0f32; n_combos];
            br::subtree_values(&self.game, id, p, &profile, &opp_reach_chance, false, &mut raw_ev);
            for (v, &m) in raw_ev.iter_mut().zip(&compat_mass) {
                *v = if m > 0.0 { *v / m } else { f32::NAN };
            }
            (raw_ev, None, None)
        };

        let equities = self.game.showdown_equity(id, p, &opp_reach_chance);
        let eqrs: Vec<f32> = if self.sol.config.tournament.is_some() {
            vec![f32::NAN; n_combos]
        } else {
            let node = self.game.tree().node(id);
            let pot = node.pot as f32;
            let cfg = &self.sol.config;
            let stake_in = (cfg.starting_pot * 0.5 + (cfg.effective_stack - node.stacks[p as usize])) as f32;
            combo_evs
                .iter()
                .zip(&equities)
                .map(|(&ev, &eq)| {
                    if !ev.is_finite() || !eq.is_finite() || eq <= 1e-6 || pot <= 0.0 {
                        f32::NAN
                    } else {
                        (ev + stake_in) / (eq * pot)
                    }
                })
                .collect()
        };

        let categories = self.node_hand_categories(id, p)?;
        let blockers = self.blocker_scores(id, p)?;

        let weighted_avg = |slots: &[usize], vals: &[f32]| -> Option<f32> {
            let mut num = 0.0f64;
            let mut den = 0.0f64;
            for &s in slots {
                let v = vals[s];
                let w = ev_weights[s];
                if v.is_finite() && w > 0.0 {
                    num += v as f64 * w as f64;
                    den += w as f64;
                }
            }
            (den > 0.0).then_some((num / den) as f32)
        };

        let all_slots: Vec<usize> = (0..n_combos).collect();
        let total_reach: f64 = hero_reach.iter().map(|&r| r as f64).sum();
        let total_ev_weight: f64 = ev_weights.iter().map(|&w| w as f64).sum();
        let range_summary = RangeAnalysisSummary {
            total_reach: total_reach as f32,
            total_ev_weight: total_ev_weight as f32,
            ev: weighted_avg(&all_slots, &combo_evs),
            ev_regret: ev_regrets.as_deref().and_then(|r| weighted_avg(&all_slots, r)),
            equity: weighted_avg(&all_slots, &equities),
            eqr: weighted_avg(&all_slots, &eqrs),
        };

        let mut cell_slots: Vec<Vec<usize>> = vec![Vec::new(); 169];
        for (slot, &(a, b)) in live.iter().enumerate() {
            cell_slots[grid_cell_index(a, b)].push(slot);
        }
        let mut grid = Vec::with_capacity(169);
        for row in 0..13u8 {
            for col in 0..13u8 {
                let slots = &cell_slots[row as usize * 13 + col as usize];
                let reach: f64 = slots.iter().map(|&s| hero_reach[s] as f64).sum();
                let ev_weight: f64 = slots.iter().map(|&s| ev_weights[s] as f64).sum();
                grid.push(GridCellAnalysis {
                    row,
                    col,
                    label: grid_cell_label(row, col),
                    combo_count: slots.len(),
                    reach: reach as f32,
                    ev_weight: ev_weight as f32,
                    ev: weighted_avg(slots, &combo_evs),
                    ev_regret: ev_regrets.as_deref().and_then(|r| weighted_avg(slots, r)),
                    equity: weighted_avg(slots, &equities),
                    eqr: weighted_avg(slots, &eqrs),
                });
            }
        }

        let build_bucket = |key: &str, label: &str, slots: &[usize]| -> CategoryBucketView {
            let reach: f64 = slots.iter().map(|&s| hero_reach[s] as f64).sum();
            let range_pct = if total_reach > 0.0 { (reach / total_reach) as f32 } else { 0.0 };
            let action_freqs = match strat_opt {
                Some(strat) if reach > 0.0 => Some(
                    (0..num_actions)
                        .map(|a| {
                            let sum: f64 =
                                slots.iter().map(|&s| hero_reach[s] as f64 * strat[a * n_combos + s] as f64).sum();
                            (sum / reach) as f32
                        })
                        .collect(),
                ),
                _ => None,
            };
            CategoryBucketView {
                key: key.to_string(),
                label: label.to_string(),
                combo_count: slots.len(),
                reach: reach as f32,
                range_pct,
                ev: weighted_avg(slots, &combo_evs),
                equity: weighted_avg(slots, &equities),
                eqr: weighted_avg(slots, &eqrs),
                action_freqs,
            }
        };

        let mut made = Vec::new();
        for cat in MadeHandCategory::ALL {
            let slots: Vec<usize> = (0..n_combos).filter(|&i| categories[i].made == cat).collect();
            if !slots.is_empty() {
                made.push(build_bucket(cat.key(), cat.label(), &slots));
            }
        }
        let mut draws = Vec::new();
        type DrawDef = (&'static str, &'static str, fn(&DrawFlags) -> bool);
        let draw_defs: [DrawDef; 5] = [
            ("combo_draw", "Combo Draw", |d| d.combo_draw),
            ("flush_draw", "Flush Draw", |d| d.flush_draw),
            ("oesd", "OESD", |d| d.oesd),
            ("gutshot", "Gutshot", |d| d.gutshot),
            ("backdoor_flush_draw", "Backdoor Flush Draw", |d| d.backdoor_flush_draw),
        ];
        for (key, label, pred) in draw_defs {
            let slots: Vec<usize> = (0..n_combos).filter(|&i| pred(&categories[i].draws)).collect();
            if !slots.is_empty() {
                draws.push(build_bucket(key, label, &slots));
            }
        }

        let combos = (0..n_combos)
            .map(|i| {
                let (a, b) = live[i];
                let action_evs = action_evs_flat
                    .as_deref()
                    .map(|flat| (0..num_actions).map(|a_idx| finite(flat[a_idx * n_combos + i])).collect());
                ComboAnalysisEntry {
                    index: indices[i],
                    cards: format!("{}{}", cards::card_to_string(a), cards::card_to_string(b)),
                    reach: hero_reach[i],
                    ev_weight: ev_weights[i],
                    ev: finite(combo_evs[i]),
                    action_evs,
                    ev_regret: ev_regrets.as_deref().and_then(|r| finite(r[i])),
                    equity: finite(equities[i]),
                    eqr: finite(eqrs[i]),
                    category: categories[i],
                    blocker: blockers[i].clone(),
                }
            })
            .collect();

        let metric = if self.sol.config.tournament.is_some() { "nashconv" } else { "exploitability" };
        Ok(NodeAnalysisView {
            node: id,
            player: p,
            payoff_unit: self.sol.meta.payoff_unit.clone(),
            metric: metric.to_string(),
            range_summary,
            grid,
            hand_categories: HandCategoryBreakdown { made, draws },
            combos,
        })
    }

    /// Computes a 52-card runout hotness matrix for chance node `chance_node`.
    ///
    /// When `combo_index` is `None`, each runout's EV is `player`'s range EV weighted
    /// strictly by [`SolutionView::combo_ev_weights`] (never bare reach). When
    /// `combo_index` is `Some(idx)`, each runout reports that exact combo's EV (marking
    /// cards that conflict with `idx` as dead).
    pub fn runout_matrix(
        &self,
        chance_node: u32,
        player: u8,
        combo_index: Option<u32>,
    ) -> Result<RunoutMatrix, String> {
        self.check_node(chance_node)?;
        self.check_player(player)?;
        if let Some(idx) = combo_index {
            if idx as usize >= NUM_COMBOS {
                return Err(format!("combo_index {idx} is out of range (expected 0..{NUM_COMBOS})"));
            }
        }
        let NodeKind::Chance { child_for_card, .. } = &self.game.tree().node(chance_node).kind else {
            return Err(format!("node {chance_node} is not a chance node"));
        };

        let opp = 1 - player;
        let parent_hero_reach = self.reach(chance_node, player, false)?;
        let parent_opp_reach_chance = self.reach(chance_node, opp, true)?;
        let parent_opp_reach_raw = self.reach(chance_node, opp, false)?;
        let profile = self.profile();

        let combo_cards = combo_index.map(|idx| range::combo_cards(idx as usize));
        let mut cells = Vec::with_capacity(NUM_CARDS);
        let mut ev_sum = 0.0f64;
        let mut ev_count = 0usize;
        let mut outcome_idx = 0usize;

        for c in 0..NUM_CARDS as u8 {
            let child = child_for_card[c as usize];
            let card_str = cards::card_to_string(c);
            if child == NO_CHILD {
                cells.push(RunoutCardCell {
                    card: card_str,
                    live: false,
                    child: None,
                    ev: None,
                    ev_delta: None,
                    action_freqs: None,
                });
                continue;
            }
            let edge = self.game.chance_outcome(chance_node, outcome_idx);
            outcome_idx += 1;

            let blocks_combo = combo_cards.is_some_and(|(a, b)| a == c || b == c);
            if blocks_combo {
                cells.push(RunoutCardCell {
                    card: card_str,
                    live: false,
                    child: None,
                    ev: None,
                    ev_delta: None,
                    action_freqs: None,
                });
                continue;
            }

            let child_opp_reach: Vec<f32> = edge.parent_of_child[opp as usize]
                .iter()
                .map(|&p| parent_opp_reach_chance[p as usize] * edge.weight)
                .collect();
            let child_hero_reach: Vec<f32> =
                edge.parent_of_child[player as usize].iter().map(|&p| parent_hero_reach[p as usize]).collect();

            let n_hero = self.game.live_combos(child, player).len();
            let mut evs = vec![0.0f32; n_hero];
            br::subtree_values(&self.game, child, player, &profile, &child_opp_reach, false, &mut evs);
            let mass = self.game.compatible_mass(child, player, &child_opp_reach);
            for (v, &m) in evs.iter_mut().zip(&mass) {
                *v = if m > 0.0 { *v / m } else { f32::NAN };
            }

            let ev = match combo_index {
                Some(want_idx) => {
                    self.game.combo_indices(child, player).iter().position(|&idx| idx == want_idx).and_then(|slot| {
                        let v = evs[slot];
                        v.is_finite().then_some(v)
                    })
                }
                None => {
                    let mut num = 0.0f64;
                    let mut den = 0.0f64;
                    for ((&v, &r), &m) in evs.iter().zip(&child_hero_reach).zip(&mass) {
                        let w = r * m;
                        if v.is_finite() && w > 0.0 {
                            num += v as f64 * w as f64;
                            den += w as f64;
                        }
                    }
                    (den > 0.0).then_some((num / den) as f32)
                }
            };

            if let Some(v) = ev {
                ev_sum += v as f64;
                ev_count += 1;
            }

            let action_freqs = match &self.game.tree().node(child).kind {
                NodeKind::Decision { player: mover, actions } => {
                    let strat = self.strategy(child)?;
                    let n_combos = self.game.live_combos(child, *mover).len();
                    let n_act = actions.len();
                    match combo_index {
                        Some(want_idx) if *mover == player => self
                            .game
                            .combo_indices(child, *mover)
                            .iter()
                            .position(|&idx| idx == want_idx)
                            .map(|slot| (0..n_act).map(|a| strat[a * n_combos + slot]).collect()),
                        _ => {
                            let mover_reach: Vec<f32> = if *mover == player {
                                child_hero_reach
                            } else {
                                edge.parent_of_child[*mover as usize]
                                    .iter()
                                    .map(|&p| parent_opp_reach_raw[p as usize])
                                    .collect()
                            };
                            let total: f64 = mover_reach.iter().map(|&r| r as f64).sum();
                            if total > 0.0 {
                                Some(
                                    (0..n_act)
                                        .map(|a| {
                                            let s: f64 = (0..n_combos)
                                                .map(|i| mover_reach[i] as f64 * strat[a * n_combos + i] as f64)
                                                .sum();
                                            (s / total) as f32
                                        })
                                        .collect(),
                                )
                            } else {
                                Some(vec![1.0 / n_act as f32; n_act])
                            }
                        }
                    }
                }
                _ => None,
            };

            cells.push(RunoutCardCell {
                card: card_str,
                live: true,
                child: Some(child),
                ev,
                ev_delta: None,
                action_freqs,
            });
        }

        let mean_ev = (ev_count > 0).then_some((ev_sum / ev_count as f64) as f32);
        if let Some(mean) = mean_ev {
            for cell in &mut cells {
                if let Some(v) = cell.ev {
                    cell.ev_delta = Some(v - mean);
                }
            }
        }

        Ok(RunoutMatrix { chance_node, player, combo_index, mean_ev, cards: cells })
    }

    /// Builds a 169-cell 13×13 aggregated strategy matrix for `player` at `id`.
    fn build_strategy_grid(
        &self,
        id: u32,
        player: u8,
        reach: &[f32],
        strategy_slice: Option<&[f32]>,
        num_actions: usize,
    ) -> Vec<GridCellStrategy> {
        let live = self.game.live_combos(id, player);
        let n_combos = live.len();
        let mut cell_slots: Vec<Vec<usize>> = vec![Vec::new(); 169];
        for (slot, &(a, b)) in live.iter().enumerate() {
            cell_slots[grid_cell_index(a, b)].push(slot);
        }

        let mut grid = Vec::with_capacity(169);
        for row in 0..13u8 {
            for col in 0..13u8 {
                let slots = &cell_slots[row as usize * 13 + col as usize];
                let cell_reach: f64 = slots.iter().map(|&s| reach[s] as f64).sum();
                let action_freqs = match strategy_slice {
                    Some(strat) if cell_reach > 0.0 => Some(
                        (0..num_actions)
                            .map(|a| {
                                let sum: f64 =
                                    slots.iter().map(|&s| reach[s] as f64 * strat[a * n_combos + s] as f64).sum();
                                (sum / cell_reach) as f32
                            })
                            .collect(),
                    ),
                    _ => None,
                };
                grid.push(GridCellStrategy {
                    row,
                    col,
                    label: grid_cell_label(row, col),
                    combo_count: slots.len(),
                    reach: cell_reach as f32,
                    action_freqs,
                });
            }
        }
        grid
    }

    fn validate_overrides<'a>(&self, overrides: &'a [(u32, Vec<f32>)]) -> Result<HashMap<u32, &'a [f32]>, String> {
        let tree = self.game.tree();
        let mut override_map: HashMap<u32, &'a [f32]> = HashMap::with_capacity(overrides.len());

        for (node, strat) in overrides {
            self.check_node(*node)?;
            let NodeKind::Decision { player, actions } = &tree.node(*node).kind else {
                return Err(format!("override node {node} is not a decision node"));
            };
            let n_combos = self.game.live_combos(*node, *player).len();
            let expected = actions.len() * n_combos;
            if strat.len() != expected {
                return Err(format!(
                    "override node {node}: strategy length {} does not match {} actions * {n_combos} combos ({expected})",
                    strat.len(),
                    actions.len()
                ));
            }
            for i in 0..n_combos {
                let mut sum = 0.0f32;
                for a in 0..actions.len() {
                    let p = strat[a * n_combos + i];
                    if !p.is_finite() || p < -1e-4 {
                        return Err(format!("override node {node}: invalid probability {p} at action {a}, combo {i}"));
                    }
                    sum += p;
                }
                if (sum - 1.0).abs() > 1e-2 {
                    return Err(format!("override node {node}: combo {i} probabilities sum to {sum}, expected 1.0"));
                }
            }
            override_map.insert(*node, strat.as_slice());
        }
        Ok(override_map)
    }

    fn reach_with_overrides(
        &self,
        id: u32,
        player: u8,
        with_chance_weight: bool,
        overrides: &HashMap<u32, &[f32]>,
    ) -> Result<Vec<f32>, String> {
        self.check_node(id)?;
        self.check_player(player)?;
        let mut cur = self.game.root_weights(player).to_vec();
        for (n, edge) in self.path_to(id) {
            match edge {
                Edge::Action(a) => {
                    let NodeKind::Decision { player: mover, .. } = &self.game.tree().node(n).kind else {
                        continue;
                    };
                    if *mover != player {
                        continue;
                    }
                    let strategy: &[f32] = if let Some(ov) = overrides.get(&n) {
                        ov
                    } else if let Some(&i) = self.by_node.get(&n) {
                        &self.sol.nodes[i].strategy
                    } else {
                        continue;
                    };
                    let width = cur.len();
                    let base = a as usize * width;
                    for (slot, w) in cur.iter_mut().enumerate() {
                        *w *= strategy[base + slot];
                    }
                }
                Edge::Chance { outcome: k, .. } => {
                    let edge = self.game.chance_outcome(n, k as usize);
                    let map = edge.parent_of_child[player as usize];
                    let weight = if with_chance_weight { edge.weight } else { 1.0 };
                    cur = map.iter().map(|&p| cur[p as usize] * weight).collect();
                }
            }
        }
        Ok(cur)
    }

    fn action_views_for(&self, id: u32) -> Vec<ActionView> {
        let tree = self.game.tree();
        match &tree.node(id).kind {
            NodeKind::Decision { player, actions } => actions
                .iter()
                .map(|a| ActionView {
                    label: action_kind_str(a.label).to_string(),
                    text: action_label_text(a.label),
                    short_code: action_short_code(tree, id, *player, actions, a),
                    amount_to: match a.label {
                        ActionLabel::Bet(x) | ActionLabel::Raise(x) => Some(x),
                        _ => None,
                    },
                    percent_of_pot: action_percent(tree, id, *player, actions, a),
                    child: a.child,
                })
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Computes an instant Max-Exploit Best Response for `hero` against this solution's
    /// strategy profile overlaid with `overrides` (`node_id -> action-major strategy`),
    /// without re-solving CFR.
    ///
    /// Validates every override's node ID, length (`num_actions * live_combos`), and
    /// probability distribution before walking the tree.
    pub fn max_exploit(&self, hero: u8, overrides: &[(u32, Vec<f32>)]) -> Result<MaxExploitResult, String> {
        self.check_player(hero)?;
        let override_map = self.validate_overrides(overrides)?;

        let profile = FileProfile { nodes: &self.sol.nodes, by_node: &self.by_node, overrides: Some(&override_map) };
        let base_ev = br::expected_value(&self.game, hero, &profile);
        let (br_ev, policy_vec) = br::best_response_policy(&self.game, hero, &profile);
        let exploit_gain = br_ev - base_ev;
        let exploit_gain_pct_of_pot = 100.0 * exploit_gain / self.game.root_pot();

        Ok(MaxExploitResult {
            hero,
            payoff_unit: self.sol.meta.payoff_unit.clone(),
            base_ev,
            br_ev,
            exploit_gain,
            exploit_gain_pct_of_pot,
            strategies: policy_vec.into_iter().collect(),
        })
    }

    /// Computes a full API-ready Max-Exploit Best Response report for `hero` against
    /// pending node overrides: root EV deltas, highest-impact shifted hero decision nodes,
    /// and a full 13×13 BR grid + per-combo breakdown for `inspect_node` (or the
    /// highest-impact hero node if `inspect_node` is `None`).
    pub fn max_exploit_report(
        &self,
        hero: u8,
        overrides: &[(u32, Vec<f32>)],
        inspect_node: Option<u32>,
    ) -> Result<MaxExploitReport, String> {
        self.check_player(hero)?;
        if let Some(nid) = inspect_node {
            self.check_node(nid)?;
            match &self.game.tree().node(nid).kind {
                NodeKind::Decision { player, .. } if *player == hero => {}
                NodeKind::Decision { player, .. } => {
                    return Err(format!(
                        "inspect_node {nid} is acted on by player {player}, not exploiting hero {hero}"
                    ));
                }
                _ => return Err(format!("inspect_node {nid} is not a decision node")),
            }
        }

        let res = self.max_exploit(hero, overrides)?;
        let override_map = self.validate_overrides(overrides)?;
        let (top_shifts, inspected) =
            self.build_policy_shift_report(hero, &override_map, &res.strategies, inspect_node)?;

        let equilibrium_ev = self.sol.meta.root_evs.zero_sum[hero as usize];
        let total_gain_vs_eq = res.br_ev - equilibrium_ev;
        let total_gain_vs_eq_pct_of_pot = 100.0 * total_gain_vs_eq / self.game.root_pot();
        let metric = if self.sol.config.tournament.is_some() { "nashconv" } else { "exploitability" };
        let mut locked_nodes: Vec<u32> = override_map.keys().copied().collect();
        locked_nodes.sort_unstable();

        Ok(MaxExploitReport {
            hero,
            payoff_unit: res.payoff_unit,
            metric: metric.to_string(),
            equilibrium_ev,
            base_ev: res.base_ev,
            br_ev: res.br_ev,
            exploit_gain: res.exploit_gain,
            exploit_gain_pct_of_pot: res.exploit_gain_pct_of_pot,
            total_gain_vs_eq,
            total_gain_vs_eq_pct_of_pot,
            locked_nodes,
            top_shifts,
            inspected,
        })
    }

    /// Computes a Restricted Nash Response ("Trust the Read") report for `hero` at
    /// `trust ∈ [0.0, 1.0]` against Villain's `overrides` overlaid on this solution.
    ///
    /// Worst-case exploitability is always measured against an **unlocked** copy of
    /// this spot's game tree via [`crate::br`].
    #[allow(clippy::too_many_arguments)]
    pub fn rnr_report(
        &self,
        hero: u8,
        overrides: &[(u32, Vec<f32>)],
        trust: f32,
        max_iterations: u64,
        target_pct: Option<f64>,
        storage: StorageMode,
        inspect_node: Option<u32>,
        cancel: &AtomicBool,
    ) -> Result<RnrReport, String> {
        self.check_player(hero)?;
        if !trust.is_finite() || !(0.0..=1.0).contains(&trust) {
            return Err(format!("trust must be a finite number in [0.0, 1.0], got {trust}"));
        }
        if let Some(nid) = inspect_node {
            self.check_node(nid)?;
            match &self.game.tree().node(nid).kind {
                NodeKind::Decision { player, .. } if *player == hero => {}
                NodeKind::Decision { player, .. } => {
                    return Err(format!(
                        "inspect_node {nid} is acted on by player {player}, not exploiting hero {hero}"
                    ));
                }
                _ => return Err(format!("inspect_node {nid} is not a decision node")),
            }
        }
        let villain = 1 - hero;
        let override_map = self.validate_villain_overrides(villain, overrides)?;
        let unlocked_cfg = SolveConfig { locks: Vec::new(), ..self.sol.config.clone() };
        let unlocked_game = NlheGame::new_with_iso(&unlocked_cfg, false)?;
        let base_profile = FileProfile { nodes: &self.sol.nodes, by_node: &self.by_node, overrides: None };
        let read_profile =
            FileProfile { nodes: &self.sol.nodes, by_node: &self.by_node, overrides: Some(&override_map) };
        let base_is_unlocked_gto = self.sol.config.locks.is_empty();
        let params = DcfrParams::from_config(&unlocked_cfg);
        let stochastic = storage == StorageMode::I16;
        let payoff_unit = self.sol.meta.payoff_unit.as_str();
        let report_every = 25u64.min(max_iterations.max(1));

        let gto_hero_ev = br::expected_value(&unlocked_game, hero, &base_profile);
        let base_vs_read = rnr::SplitProfile::new(&unlocked_game, hero, &base_profile, &read_profile);
        let gto_ev_vs_read = br::expected_value(&unlocked_game, hero, &base_vs_read);

        let (readout, hero_strategies) = if trust <= 0.0 && base_is_unlocked_gto {
            let conv_report = br::exploitability(&unlocked_game, &base_profile);
            let conv = RnrConvergence {
                hero_gap_chips: conv_report.gain[hero as usize].max(0.0),
                free_villain_gap_chips: conv_report.gain[villain as usize].max(0.0),
                chips: conv_report.chips.max(0.0),
                pct_of_pot: conv_report.pct_of_pot.max(0.0),
            };
            let ro = rnr::measure_rnr_readout(
                &unlocked_game,
                villain,
                0.0,
                &base_profile,
                &base_profile,
                &read_profile,
                gto_hero_ev,
                gto_ev_vs_read,
                0,
                conv,
                payoff_unit,
            );
            (ro, HashMap::new())
        } else if trust >= 1.0 {
            let (_br_ev, policy_map) =
                rnr::exact_max_exploit_policy(&unlocked_game, hero, &read_profile, &base_profile);
            let hero_prof = rnr::PolicyOverrideProfile::new(&policy_map, &base_profile);
            let conv = RnrConvergence { hero_gap_chips: 0.0, free_villain_gap_chips: 0.0, chips: 0.0, pct_of_pot: 0.0 };
            let ro = rnr::measure_rnr_readout(
                &unlocked_game,
                villain,
                1.0,
                &hero_prof,
                &base_profile,
                &read_profile,
                gto_hero_ev,
                gto_ev_vs_read,
                0,
                conv,
                payoff_unit,
            );
            (ro, policy_map)
        } else {
            let mut solver = RnrSolver::new_with_storage(unlocked_game, villain, read_profile, trust, storage)?;
            solver.set_stochastic_rounding(stochastic);
            let outcome = solver.run_with_cancel(max_iterations, &params, report_every, target_pct, cancel);
            if outcome.cancelled {
                return Err("RNR solve cancelled".to_string());
            }
            let ro = solver.readout(gto_hero_ev, gto_ev_vs_read, payoff_unit);
            let strats = solver.hero_strategies();
            (ro, strats)
        };

        let (top_shifts, inspected) =
            self.build_policy_shift_report(hero, &override_map, &hero_strategies, inspect_node)?;
        let metric = if self.sol.config.tournament.is_some() { "nashconv" } else { "exploitability" };
        let mut locked_nodes: Vec<u32> = override_map.keys().copied().collect();
        locked_nodes.sort_unstable();

        Ok(RnrReport { readout, metric: metric.to_string(), locked_nodes, top_shifts, inspected })
    }

    /// Computes a multi-trust Restricted Nash Response sweep across `trusts` (for
    /// example [`rnr::DEFAULT_SWEEP_TRUSTS`]) against Villain's `overrides`, returning
    /// the EV-vs-worst-case Pareto curve measured strictly via [`crate::br`].
    #[allow(clippy::too_many_arguments)]
    pub fn rnr_sweep(
        &self,
        hero: u8,
        overrides: &[(u32, Vec<f32>)],
        trusts: &[f32],
        max_iterations: u64,
        target_pct: Option<f64>,
        storage: StorageMode,
        cancel: &AtomicBool,
    ) -> Result<RnrSweepResult, String> {
        self.check_player(hero)?;
        let villain = 1 - hero;
        let override_map = self.validate_villain_overrides(villain, overrides)?;
        let unlocked_cfg = SolveConfig { locks: Vec::new(), ..self.sol.config.clone() };
        let unlocked_game = NlheGame::new_with_iso(&unlocked_cfg, false)?;
        let base_profile = FileProfile { nodes: &self.sol.nodes, by_node: &self.by_node, overrides: None };
        let read_profile =
            FileProfile { nodes: &self.sol.nodes, by_node: &self.by_node, overrides: Some(&override_map) };
        let base_is_unlocked_gto = self.sol.config.locks.is_empty();
        let params = DcfrParams::from_config(&unlocked_cfg);
        let stochastic = storage == StorageMode::I16;
        let report_every = 25u64.min(max_iterations.max(1));

        let (points, elapsed_ms) = rnr::run_rnr_sweep(
            &unlocked_game,
            villain,
            &base_profile,
            &read_profile,
            trusts,
            base_is_unlocked_gto,
            max_iterations,
            &params,
            report_every,
            target_pct,
            storage,
            stochastic,
            &self.sol.meta.payoff_unit,
            cancel,
        )?;

        let metric = if self.sol.config.tournament.is_some() { "nashconv" } else { "exploitability" };
        let mut locked_nodes: Vec<u32> = override_map.keys().copied().collect();
        locked_nodes.sort_unstable();

        Ok(RnrSweepResult {
            hero,
            villain,
            payoff_unit: self.sol.meta.payoff_unit.clone(),
            metric: metric.to_string(),
            zero_sum: unlocked_game.zero_sum(),
            locked_nodes,
            points,
            elapsed_ms,
        })
    }

    fn validate_villain_overrides<'a>(
        &self,
        villain: u8,
        overrides: &'a [(u32, Vec<f32>)],
    ) -> Result<HashMap<u32, &'a [f32]>, String> {
        if overrides.is_empty() {
            return Err("RNR requires at least one locked villain node in the read profile".to_string());
        }
        let map = self.validate_overrides(overrides)?;
        for &node in map.keys() {
            if let NodeKind::Decision { player, .. } = &self.game.tree().node(node).kind {
                if *player != villain {
                    return Err(format!(
                        "RNR profile lock at node {node} belongs to player {player}, expected profiled villain {villain}"
                    ));
                }
            }
        }
        Ok(map)
    }

    fn build_policy_shift_report(
        &self,
        hero: u8,
        override_map: &HashMap<u32, &[f32]>,
        hero_strats: &HashMap<u32, Vec<f32>>,
        inspect_node: Option<u32>,
    ) -> Result<(Vec<ExploitNodeShift>, Option<ExploitNodeDetail>), String> {
        let opp = 1 - hero;
        struct ShiftRow {
            node: u32,
            reach_mass: f32,
            opp_mass: f32,
            base_freqs: Vec<f32>,
            br_freqs: Vec<f32>,
            max_freq_delta: f32,
        }
        let mut shifts: Vec<ShiftRow> = Vec::new();
        let mut br_reaches: HashMap<u32, Vec<f32>> = HashMap::new();

        #[allow(clippy::too_many_arguments)]
        fn walk_shifts(
            view: &SolutionView,
            node: u32,
            hero: u8,
            opp: u8,
            hero_reach_base: &[f32],
            hero_reach_br: &[f32],
            opp_reach: &[f32],
            overrides: &HashMap<u32, &[f32]>,
            br_strats: &HashMap<u32, Vec<f32>>,
            out: &mut Vec<ShiftRow>,
            br_reaches: &mut HashMap<u32, Vec<f32>>,
        ) {
            let opp_mass: f64 = opp_reach.iter().map(|&r| r as f64).sum();
            let base_mass: f64 = hero_reach_base.iter().map(|&r| r as f64).sum();
            let br_mass: f64 = hero_reach_br.iter().map(|&r| r as f64).sum();
            if opp_mass <= 1e-9 || (base_mass <= 1e-9 && br_mass <= 1e-9) {
                return;
            }
            let tree = view.game.tree();
            match &tree.node(node).kind {
                NodeKind::Terminal(_) => {}
                NodeKind::Chance { child_for_card, .. } => {
                    let mut outcome_idx = 0usize;
                    for &child in child_for_card.iter() {
                        if child == NO_CHILD {
                            continue;
                        }
                        let edge = view.game.chance_outcome(node, outcome_idx);
                        outcome_idx += 1;
                        let ch_base: Vec<f32> =
                            edge.parent_of_child[hero as usize].iter().map(|&p| hero_reach_base[p as usize]).collect();
                        let ch_br: Vec<f32> =
                            edge.parent_of_child[hero as usize].iter().map(|&p| hero_reach_br[p as usize]).collect();
                        let ch_opp: Vec<f32> = edge.parent_of_child[opp as usize]
                            .iter()
                            .map(|&p| opp_reach[p as usize] * edge.weight)
                            .collect();
                        walk_shifts(
                            view, child, hero, opp, &ch_base, &ch_br, &ch_opp, overrides, br_strats, out, br_reaches,
                        );
                    }
                }
                NodeKind::Decision { player, actions } => {
                    let na = actions.len();
                    let base_strat: &[f32] = if let Some(ov) = overrides.get(&node) {
                        ov
                    } else if let Some(&i) = view.by_node.get(&node) {
                        &view.sol.nodes[i].strategy
                    } else {
                        return;
                    };
                    if *player == hero {
                        let nh = hero_reach_base.len();
                        let br_strat = br_strats.get(&node).map(Vec::as_slice).unwrap_or(base_strat);
                        let eff_reach = if base_mass > 1e-9 { hero_reach_base } else { hero_reach_br };
                        let eff_mass = if base_mass > 1e-9 { base_mass } else { br_mass };
                        let base_freqs = fit::aggregate_freqs(base_strat, na, nh, eff_reach);
                        let br_freqs = fit::aggregate_freqs(br_strat, na, nh, eff_reach);
                        let max_freq_delta =
                            base_freqs.iter().zip(&br_freqs).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
                        br_reaches.insert(node, eff_reach.to_vec());
                        out.push(ShiftRow {
                            node,
                            reach_mass: eff_mass as f32,
                            opp_mass: opp_mass as f32,
                            base_freqs,
                            br_freqs,
                            max_freq_delta,
                        });
                        for (a, act) in actions.iter().enumerate() {
                            let base_off = a * nh;
                            let next_base: Vec<f32> =
                                (0..nh).map(|i| hero_reach_base[i] * base_strat[base_off + i]).collect();
                            let next_br: Vec<f32> =
                                (0..nh).map(|i| hero_reach_br[i] * br_strat[base_off + i]).collect();
                            walk_shifts(
                                view, act.child, hero, opp, &next_base, &next_br, opp_reach, overrides, br_strats, out,
                                br_reaches,
                            );
                        }
                    } else {
                        let no = opp_reach.len();
                        for (a, act) in actions.iter().enumerate() {
                            let base_off = a * no;
                            let next_opp: Vec<f32> = (0..no).map(|i| opp_reach[i] * base_strat[base_off + i]).collect();
                            walk_shifts(
                                view,
                                act.child,
                                hero,
                                opp,
                                hero_reach_base,
                                hero_reach_br,
                                &next_opp,
                                overrides,
                                br_strats,
                                out,
                                br_reaches,
                            );
                        }
                    }
                }
            }
        }

        let root_hero = self.game.root_weights(hero);
        let root_opp = self.game.root_weights(opp);
        walk_shifts(
            self,
            self.game.root(),
            hero,
            opp,
            root_hero,
            root_hero,
            root_opp,
            override_map,
            hero_strats,
            &mut shifts,
            &mut br_reaches,
        );

        shifts.sort_by(|a, b| {
            let score_a = (a.reach_mass as f64) * (a.opp_mass as f64).min(1000.0) * (a.max_freq_delta as f64);
            let score_b = (b.reach_mass as f64) * (b.opp_mass as f64).min(1000.0) * (b.max_freq_delta as f64);
            score_b
                .total_cmp(&score_a)
                .then_with(|| b.max_freq_delta.total_cmp(&a.max_freq_delta))
                .then_with(|| a.node.cmp(&b.node))
        });

        let top_shifts: Vec<ExploitNodeShift> = shifts
            .iter()
            .take(12)
            .map(|row| {
                let n = self.game.tree().node(row.node);
                ExploitNodeShift {
                    node: row.node,
                    line: self.node_line(row.node).unwrap_or_default(),
                    street: n.street,
                    board: self.game.board_at(row.node).iter().map(|&c| cards::card_to_string(c)).collect(),
                    pot: n.pot,
                    player: hero,
                    actions: self.action_views_for(row.node),
                    reach_mass: row.reach_mass,
                    base_freqs: row.base_freqs.clone(),
                    br_freqs: row.br_freqs.clone(),
                    max_freq_delta: row.max_freq_delta,
                }
            })
            .collect();

        let target_inspect = inspect_node.or_else(|| top_shifts.first().map(|s| s.node));
        let inspected = match target_inspect {
            Some(nid) => {
                let n = self.game.tree().node(nid);
                let actions = self.action_views_for(nid);
                let na = actions.len();
                let live = self.game.live_combos(nid, hero);
                let indices = self.game.combo_indices(nid, hero);
                let nh = live.len();
                let reach = br_reaches.remove(&nid).unwrap_or_else(|| {
                    self.reach_with_overrides(nid, hero, false, override_map).unwrap_or_else(|_| vec![0.0; nh])
                });
                let base_strat: &[f32] = if let Some(ov) = override_map.get(&nid) { ov } else { self.strategy(nid)? };
                let br_strat = hero_strats.get(&nid).map(Vec::as_slice).unwrap_or(base_strat);
                let base_freqs = fit::aggregate_freqs(base_strat, na, nh, &reach);
                let br_freqs = fit::aggregate_freqs(br_strat, na, nh, &reach);
                let max_freq_delta =
                    base_freqs.iter().zip(&br_freqs).map(|(a, b)| (a - b).abs()).fold(0.0f32, f32::max);
                let combos: Vec<ExploitComboEntry> = (0..nh)
                    .map(|i| {
                        let (a, b) = live[i];
                        ExploitComboEntry {
                            index: indices[i],
                            cards: format!("{}{}", cards::card_to_string(a), cards::card_to_string(b)),
                            reach: reach[i],
                            base_strategy: (0..na).map(|act| base_strat[act * nh + i]).collect(),
                            br_strategy: (0..na).map(|act| br_strat[act * nh + i]).collect(),
                        }
                    })
                    .collect();
                let grid = self.build_strategy_grid(nid, hero, &reach, Some(br_strat), na);
                let base_grid = self.build_strategy_grid(nid, hero, &reach, Some(base_strat), na);

                Some(ExploitNodeDetail {
                    node: nid,
                    line: self.node_line(nid)?,
                    street: n.street,
                    board: self.game.board_at(nid).iter().map(|&c| cards::card_to_string(c)).collect(),
                    pot: n.pot,
                    stacks: n.stacks,
                    player: hero,
                    actions,
                    base_freqs,
                    br_freqs,
                    max_freq_delta,
                    combos,
                    grid,
                    base_grid,
                })
            }
            None => None,
        };
        Ok((top_shifts, inspected))
    }

    /// Computes a fitted locked strategy at decision node `node` hitting `target_freqs`
    /// over `combo_indices` (or the entire live range when `None`) under `mode`:
    /// `Direct`, `Proportional`, `LeastEvLoss`, or `LeastExploitable`.
    pub fn fit_lock(
        &self,
        node: u32,
        mode: LockSpreadMode,
        target_freqs: &[f32],
        combo_indices: Option<&[u32]>,
        existing_overrides: &[(u32, Vec<f32>)],
    ) -> Result<LockFitResult, String> {
        self.check_node(node)?;
        let (player, actions_len, pot) = match &self.game.tree().node(node).kind {
            NodeKind::Decision { player, actions } => (*player, actions.len(), self.game.tree().node(node).pot),
            _ => return Err(format!("node {node} is not a decision node; only decision nodes can be locked")),
        };
        let target = fit::normalize_target(target_freqs, actions_len)?;
        let live_indices = self.game.combo_indices(node, player);
        let nh = live_indices.len();

        let selected_slots: Vec<usize> = match combo_indices {
            None => (0..nh).collect(),
            Some(wanted) => {
                if wanted.is_empty() {
                    return Err("combo_indices must select at least one live combo".to_string());
                }
                let mut slots = Vec::with_capacity(wanted.len());
                for &idx in wanted {
                    if let Some(slot) = live_indices.iter().position(|&ci| ci == idx) {
                        slots.push(slot);
                    }
                }
                slots.sort_unstable();
                slots.dedup();
                if slots.is_empty() {
                    return Err("none of the selected combo_indices are live at this node".to_string());
                }
                slots
            }
        };

        let other_vec: Vec<(u32, Vec<f32>)> = existing_overrides.iter().filter(|(n, _)| *n != node).cloned().collect();
        let other_map = self.validate_overrides(&other_vec)?;

        let base_strat = self.strategy(node)?;
        let hero_reach = self.reach_with_overrides(node, player, false, &other_map)?;
        let opp = 1 - player;
        let opp_reach = self.reach_with_overrides(node, opp, true, &other_map)?;
        let compat_mass = self.game.compatible_mass(node, player, &opp_reach);

        // Helper: compute hero's per-action EVs at `node` against any StrategyProfile.
        let compute_action_evs = |profile: &dyn StrategyProfile, cur_opp_reach: &[f32], cur_mass: &[f32]| -> Vec<f64> {
            let NodeKind::Decision { actions, .. } = &self.game.tree().node(node).kind else { unreachable!() };
            let mut raw = vec![0.0f32; actions_len * nh];
            for (a, act) in actions.iter().enumerate() {
                let slice = &mut raw[a * nh..(a + 1) * nh];
                br::subtree_values(&self.game, act.child, player, &DynProfile(profile), cur_opp_reach, false, slice);
            }
            let mut evs = vec![f64::NAN; actions_len * nh];
            for a in 0..actions_len {
                for i in 0..nh {
                    if cur_mass[i] > 0.0 {
                        evs[a * nh + i] = (raw[a * nh + i] / cur_mass[i]) as f64;
                    }
                }
            }
            evs
        };

        let base_profile = FileProfile { nodes: &self.sol.nodes, by_node: &self.by_node, overrides: Some(&other_map) };
        let base_evs = compute_action_evs(&base_profile, &opp_reach, &compat_mass);
        let valid_f64: Vec<f64> = compat_mass.iter().map(|&m| m as f64).collect();
        let tau = (QUICK_TAU_POT * pot).max(1e-6);

        let (strategy, opp_exploit_gain_chips) = match mode {
            LockSpreadMode::Direct | LockSpreadMode::Proportional | LockSpreadMode::LeastEvLoss => {
                let fitted = fit::apply_subset_fit(
                    base_strat,
                    &base_evs,
                    &valid_f64,
                    &hero_reach,
                    &target,
                    &selected_slots,
                    mode,
                    tau,
                    actions_len,
                    nh,
                );
                (fitted, None)
            }
            LockSpreadMode::LeastExploitable => {
                let eval_opp_br = |cand: &[f32]| -> (f32, f32, Vec<(u32, Vec<f32>)>) {
                    let mut ov = other_map.clone();
                    ov.insert(node, cand);
                    let prof = FileProfile { nodes: &self.sol.nodes, by_node: &self.by_node, overrides: Some(&ov) };
                    let b_ev = br::expected_value(&self.game, opp, &prof);
                    let (br_ev, policy) = br::best_response_policy(&self.game, opp, &prof);
                    (br_ev, br_ev - b_ev, policy)
                };
                let score_of = |br_ev: f32, gain: f32| -> f32 {
                    if self.game.zero_sum() {
                        br_ev
                    } else {
                        gain
                    }
                };

                let mut best_sigma = fit::apply_subset_fit(
                    base_strat,
                    &base_evs,
                    &valid_f64,
                    &hero_reach,
                    &target,
                    &selected_slots,
                    LockSpreadMode::LeastEvLoss,
                    tau,
                    actions_len,
                    nh,
                );
                let (mut best_br_ev, mut best_gain, mut last_policy) = eval_opp_br(&best_sigma);
                let mut best_score = score_of(best_br_ev, best_gain);

                // Initialize averaged opponent response map with base strategies + other overrides.
                let mut opp_avg: HashMap<u32, Vec<f32>> = HashMap::new();
                for (nid, _) in &last_policy {
                    let init_s: Vec<f32> = if let Some(ov) = other_map.get(nid) {
                        ov.to_vec()
                    } else if let Some(&i) = self.by_node.get(nid) {
                        self.sol.nodes[i].strategy.clone()
                    } else {
                        continue;
                    };
                    opp_avg.insert(*nid, init_s);
                }

                let steps = if self.game.tree().len() <= 4_000 {
                    8
                } else if self.game.tree().len() <= 30_000 {
                    5
                } else {
                    3
                };

                for step in 1..=steps {
                    let w = 2.0f32 / (step as f32 + 2.0);
                    for (nid, br_s) in &last_policy {
                        if let Some(avg_s) = opp_avg.get_mut(nid) {
                            for (a, &b) in avg_s.iter_mut().zip(br_s) {
                                *a = (1.0 - w) * *a + w * b;
                            }
                        } else {
                            opp_avg.insert(*nid, br_s.clone());
                        }
                    }

                    // Build profile where opponent plays `opp_avg` and hero plays base + other overrides.
                    let mut mixed_map: HashMap<u32, &[f32]> = other_map.clone();
                    for (nid, s) in &opp_avg {
                        mixed_map.insert(*nid, s.as_slice());
                    }
                    let mixed_opp_reach = self.reach_with_overrides(node, opp, true, &mixed_map)?;
                    let mixed_mass = self.game.compatible_mass(node, player, &mixed_opp_reach);
                    let mixed_profile =
                        FileProfile { nodes: &self.sol.nodes, by_node: &self.by_node, overrides: Some(&mixed_map) };
                    let mixed_evs = compute_action_evs(&mixed_profile, &mixed_opp_reach, &mixed_mass);
                    let mixed_valid: Vec<f64> = mixed_mass.iter().map(|&m| m as f64).collect();

                    let cand = fit::apply_subset_fit(
                        &best_sigma,
                        &mixed_evs,
                        &mixed_valid,
                        &hero_reach,
                        &target,
                        &selected_slots,
                        LockSpreadMode::LeastEvLoss,
                        tau * 2.0,
                        actions_len,
                        nh,
                    );
                    let (c_br, c_gain, c_pol) = eval_opp_br(&cand);
                    let c_score = score_of(c_br, c_gain);

                    // Also test the convex midpoint blend (preserves the linear target constraint!).
                    let mut mid = vec![0.0f32; actions_len * nh];
                    for idx in 0..mid.len() {
                        mid[idx] = 0.5 * best_sigma[idx] + 0.5 * cand[idx];
                    }
                    let (m_br, m_gain, m_pol) = eval_opp_br(&mid);
                    let m_score = score_of(m_br, m_gain);

                    if m_score < best_score && m_score <= c_score {
                        best_sigma = mid;
                        best_br_ev = m_br;
                        best_gain = m_gain;
                        best_score = m_score;
                        last_policy = m_pol;
                    } else if c_score < best_score {
                        best_sigma = cand;
                        best_br_ev = c_br;
                        best_gain = c_gain;
                        best_score = c_score;
                        last_policy = c_pol;
                    } else {
                        last_policy = c_pol;
                    }
                }
                let _ = best_br_ev;
                (best_sigma, Some(best_gain))
            }
        };

        // Compute immediate EV delta weighted strictly by `combo_ev_weights` (`hero_reach * compat_mass`).
        let mut ev_num = 0.0f64;
        let mut ev_den = 0.0f64;
        for i in 0..nh {
            let w = (hero_reach[i] as f64) * (compat_mass[i] as f64);
            if w <= 0.0 {
                continue;
            }
            let mut old_ev = 0.0f64;
            let mut new_ev = 0.0f64;
            let mut ok = true;
            for a in 0..actions_len {
                let aev = base_evs[a * nh + i];
                if !aev.is_finite() {
                    ok = false;
                    break;
                }
                old_ev += base_strat[a * nh + i] as f64 * aev;
                new_ev += strategy[a * nh + i] as f64 * aev;
            }
            if ok {
                ev_num += w * (new_ev - old_ev);
                ev_den += w;
            }
        }
        let immediate_ev_delta = (ev_den > 0.0).then_some((ev_num / ev_den) as f32);

        // Achieved aggregate over selected subset + full range aggregate + 13x13 grid.
        let k = selected_slots.len();
        let mut sub_sigma = vec![0.0f32; actions_len * k];
        let mut sub_reach = vec![0.0f32; k];
        for (j, &slot) in selected_slots.iter().enumerate() {
            sub_reach[j] = hero_reach[slot];
            for a in 0..actions_len {
                sub_sigma[a * k + j] = strategy[a * nh + slot];
            }
        }
        let achieved_freqs = fit::aggregate_freqs(&sub_sigma, actions_len, k, &sub_reach);
        let range_action_freqs = fit::aggregate_freqs(&strategy, actions_len, nh, &hero_reach);
        let grid = self.build_strategy_grid(node, player, &hero_reach, Some(&strategy), actions_len);

        Ok(LockFitResult {
            node,
            line: self.node_line(node)?,
            player,
            mode,
            target_freqs: target,
            achieved_freqs,
            range_action_freqs,
            strategy,
            grid,
            immediate_ev_delta,
            opp_exploit_gain_chips,
        })
    }

    /// Deals a real reach-weighted practice decision from the solved tree matching `filter`,
    /// graded against exact engine per-action EVs.
    ///
    /// - When `filter.node` is `Some(id)`, samples directly from live combos at `id` weighted
    ///   by exact `combo_ev_weights` (`reach * compatible_opponent_mass`).
    /// - When `filter.node` is `None`, runs exact equilibrium forward playouts from the root
    ///   (drawing disjoint `(oop, ip)` hands proportional to `oop_weight * ip_weight`, stepping
    ///   by equilibrium strategy and uniform non-colliding chance cards) so every visited
    ///   `(node, combo)` appears with its exact reach-weighted probability.
    pub fn drill_spot(&self, filter: &DrillFilter, seed: u64) -> Result<DrillSpotView, String> {
        if let Some(hero) = filter.hero {
            self.check_player(hero)?;
        }

        let pinned_combo: Option<(Card, Card, u32)> = match filter.combo.as_deref().map(str::trim) {
            Some(s) if !s.is_empty() => {
                let parsed = cards::parse_cards(s)?;
                if parsed.len() != 2 {
                    return Err(format!("pinned combo {s:?} must specify exactly 2 cards like AhKd"));
                }
                let idx = range::combo_index(parsed[0], parsed[1]) as u32;
                Some((parsed[0], parsed[1], idx))
            }
            _ => None,
        };

        let mut rng = DrillRng::new(seed);

        if let Some(node_id) = filter.node {
            self.drill_specific_node(node_id, filter, pinned_combo, seed, &mut rng)
        } else {
            let street_filter = match filter.street.as_deref().map(str::trim) {
                Some(s) if !s.is_empty() => Some(parse_drill_street(s)?),
                _ => None,
            };
            self.drill_tree_walk(filter, street_filter, pinned_combo, seed, &mut rng)
        }
    }

    fn drill_specific_node(
        &self,
        node_id: u32,
        filter: &DrillFilter,
        pinned_combo: Option<(Card, Card, u32)>,
        seed: u64,
        rng: &mut DrillRng,
    ) -> Result<DrillSpotView, String> {
        self.check_node(node_id)?;
        let tree_node = self.game.tree().node(node_id);
        let NodeKind::Decision { player, actions } = &tree_node.kind else {
            return Err(format!("node {node_id} is not a decision node"));
        };
        let player = *player;
        let num_actions = actions.len();
        if let Some(h) = filter.hero {
            if h != player {
                let actual = if player == 0 { "OOP" } else { "IP" };
                let wanted = if h == 0 { "OOP" } else { "IP" };
                return Err(format!("node {node_id} is acted on by {actual}, not {wanted}"));
            }
        }

        let board = self.game.board_at(node_id);
        let board_mask = cards::mask_of(board);
        if let Some((a, b, _)) = pinned_combo {
            if (cards::card_mask(a) | cards::card_mask(b)) & board_mask != 0 {
                return Err(format!(
                    "combo {}{} conflicts with the board at node {node_id}",
                    cards::card_to_string(a),
                    cards::card_to_string(b)
                ));
            }
        }

        let hero_reach = self.reach(node_id, player, false)?;
        let opp_reach_chance = self.reach(node_id, 1 - player, true)?;
        let compat_mass = self.game.compatible_mass(node_id, player, &opp_reach_chance);
        let strat = self.strategy(node_id)?;
        let action_evs = self.combo_action_evs(node_id)?;
        let indices = self.game.combo_indices(node_id, player);
        let n_combos = indices.len();
        let pot = tree_node.pot;

        let mut all_candidates: Vec<(usize, f64)> = Vec::new();
        let mut pinned_found_in_range = false;
        let mut pinned_reached = false;
        let mut pinned_failed_close = false;

        for slot in 0..n_combos {
            let idx = indices[slot];
            if let Some((_, _, target_idx)) = pinned_combo {
                if idx != target_idx {
                    continue;
                }
                pinned_found_in_range = true;
            }
            let w = (hero_reach[slot] as f64) * (compat_mass[slot] as f64);
            if w <= 1e-12 {
                continue;
            }
            pinned_reached = true;
            let mut slot_evs = Vec::with_capacity(num_actions);
            let mut slot_freqs = Vec::with_capacity(num_actions);
            let mut all_finite = true;
            for a in 0..num_actions {
                let ev = action_evs[a * n_combos + slot];
                if !ev.is_finite() {
                    all_finite = false;
                    break;
                }
                slot_evs.push(ev);
                slot_freqs.push(strat[a * n_combos + slot]);
            }
            if !all_finite {
                continue;
            }
            if filter.close_only {
                let (_, is_close) = evaluate_close_decision(&slot_evs, &slot_freqs, pot);
                if !is_close {
                    pinned_failed_close = true;
                    continue;
                }
            }
            all_candidates.push((slot, w));
        }

        if all_candidates.is_empty() {
            if let Some((a, b, _)) = pinned_combo {
                let cname = format!("{}{}", cards::card_to_string(a), cards::card_to_string(b));
                let seat = if player == 0 { "OOP" } else { "IP" };
                if !pinned_found_in_range {
                    return Err(format!("combo {cname} is not in {seat}'s range at node {node_id}"));
                }
                if !pinned_reached {
                    return Err(format!("combo {cname} has zero reaching weight or opponent combos at node {node_id}"));
                }
                if pinned_failed_close {
                    return Err(format!(
                        "combo {cname} is not a close decision at node {node_id}; turn off 'Close decisions only' to drill it"
                    ));
                }
            }
            if filter.close_only {
                return Err(format!(
                    "no close decisions found at node {node_id}; turn off 'Close decisions only' or choose another node"
                ));
            }
            return Err(format!("no reaching combos with finite EVs found at node {node_id}"));
        }

        let eligible_combos = all_candidates.len();
        let non_excluded: Vec<(usize, f64)> = all_candidates
            .iter()
            .copied()
            .filter(|&(slot, _)| !filter.exclude.contains(&(node_id, indices[slot])))
            .collect();
        let pool = if !non_excluded.is_empty() { &non_excluded } else { &all_candidates };
        let chosen_slot = sample_weighted_slot(pool, rng);

        self.build_drill_spot_view(node_id, player, chosen_slot, &action_evs, eligible_combos, seed)
    }

    fn drill_tree_walk(
        &self,
        filter: &DrillFilter,
        street_filter: Option<Street>,
        pinned_combo: Option<(Card, Card, u32)>,
        seed: u64,
        rng: &mut DrillRng,
    ) -> Result<DrillSpotView, String> {
        let root_street = self.game.tree().node(0).street;
        if let Some(target_street) = street_filter {
            if street_rank(target_street) < street_rank(root_street) {
                return Err(format!(
                    "this solution starts on the {}; {} decisions are not in this tree",
                    street_str(root_street),
                    street_str(target_street)
                ));
            }
        }

        let root_board = self.game.board_at(0);
        let root_board_mask = cards::mask_of(root_board);
        if let Some((a, b, _)) = pinned_combo {
            if (cards::card_mask(a) | cards::card_mask(b)) & root_board_mask != 0 {
                return Err(format!(
                    "combo {}{} conflicts with the starting board",
                    cards::card_to_string(a),
                    cards::card_to_string(b)
                ));
            }
        }

        let oop_hands = self.game.live_combos(0, 0);
        let ip_hands = self.game.live_combos(0, 1);
        let oop_indices = self.game.combo_indices(0, 0);
        let ip_indices = self.game.combo_indices(0, 1);
        let oop_weights = self.reach(0, 0, false)?;
        let ip_weights = self.reach(0, 1, false)?;

        let oop_cdf = build_cdf(&oop_weights);
        let ip_cdf = build_cdf(&ip_weights);
        if oop_cdf.is_empty() || ip_cdf.is_empty() {
            return Err("solution has an empty starting range".to_string());
        }

        // Precompute pinned-combo seat options if a specific combo is requested.
        struct PinnedSeatOption {
            seat: u8,
            hero_slot: usize,
            opp_cdf: Vec<(usize, f64)>,
            pair_mass: f64,
        }

        let pinned_options: Vec<PinnedSeatOption> = if let Some((pa, pb, target_idx)) = pinned_combo {
            let mut opts = Vec::new();
            let allowed_seats: &[u8] = match filter.hero {
                Some(0) => &[0],
                Some(1) => &[1],
                _ => &[0, 1],
            };
            for &seat in allowed_seats {
                let (h_indices, h_weights, o_hands, o_weights) = if seat == 0 {
                    (oop_indices, &oop_weights, ip_hands, &ip_weights)
                } else {
                    (ip_indices, &ip_weights, oop_hands, &oop_weights)
                };
                if let Ok(h_slot) = h_indices.binary_search(&target_idx) {
                    let hw = h_weights[h_slot] as f64;
                    if hw > 1e-12 {
                        let hero_mask = cards::card_mask(pa) | cards::card_mask(pb);
                        let mut opp_entries = Vec::new();
                        let mut acc = 0.0f64;
                        for (j, &(oa, ob)) in o_hands.iter().enumerate() {
                            let ow = o_weights[j] as f64;
                            if ow > 1e-12 && (cards::card_mask(oa) | cards::card_mask(ob)) & hero_mask == 0 {
                                acc += ow;
                                opp_entries.push((j, acc));
                            }
                        }
                        if acc > 1e-12 {
                            opts.push(PinnedSeatOption {
                                seat,
                                hero_slot: h_slot,
                                opp_cdf: opp_entries,
                                pair_mass: hw * acc,
                            });
                        }
                    }
                }
            }
            if opts.is_empty() {
                let cname = format!("{}{}", cards::card_to_string(pa), cards::card_to_string(pb));
                let scope = match filter.hero {
                    Some(0) => "OOP's starting range",
                    Some(1) => "IP's starting range",
                    _ => "either player's starting range",
                };
                return Err(format!("combo {cname} is not in {scope} with live opponent combos"));
            }
            opts
        } else {
            Vec::new()
        };

        let max_playouts: usize = if filter.close_only { 256 } else { 128 };
        let max_node_evals: usize = 20;
        let mut ev_cache: HashMap<u32, Vec<f32>> = HashMap::new();
        let mut excluded_fallback: Option<(u32, u8, usize)> = None;
        let mut total_candidates_seen: usize = 0;

        for playout_idx in 0..max_playouts {
            let (oop_idx, ip_idx, oop_hand, ip_hand, pinned_seat) = if !pinned_options.is_empty() {
                let total_mass: f64 = pinned_options.iter().map(|o| o.pair_mass).sum();
                let mut pick = rng.next_f64() * total_mass;
                let mut chosen = &pinned_options[0];
                for opt in &pinned_options {
                    if pick <= opt.pair_mass {
                        chosen = opt;
                        break;
                    }
                    pick -= opt.pair_mass;
                }
                let opp_slot = sample_cdf(&chosen.opp_cdf, rng);
                if chosen.seat == 0 {
                    (
                        oop_indices[chosen.hero_slot],
                        ip_indices[opp_slot],
                        oop_hands[chosen.hero_slot],
                        ip_hands[opp_slot],
                        Some(0u8),
                    )
                } else {
                    (
                        oop_indices[opp_slot],
                        ip_indices[chosen.hero_slot],
                        oop_hands[opp_slot],
                        ip_hands[chosen.hero_slot],
                        Some(1u8),
                    )
                }
            } else {
                // Draw disjoint (oop, ip) pair proportional to oop_weight * ip_weight.
                let mut found = None;
                for _ in 0..64 {
                    let o_slot = sample_cdf(&oop_cdf, rng);
                    let i_slot = sample_cdf(&ip_cdf, rng);
                    let oh = oop_hands[o_slot];
                    let ih = ip_hands[i_slot];
                    if oh.0 != ih.0 && oh.0 != ih.1 && oh.1 != ih.0 && oh.1 != ih.1 {
                        found = Some((oop_indices[o_slot], ip_indices[i_slot], oh, ih, None));
                        break;
                    }
                }
                let Some(pair) = found else {
                    continue;
                };
                pair
            };

            let dealt_mask = cards::card_mask(oop_hand.0)
                | cards::card_mask(oop_hand.1)
                | cards::card_mask(ip_hand.0)
                | cards::card_mask(ip_hand.1);

            let mut cursor = 0u32;
            let mut traj_matches: Vec<(u32, u8, usize, bool)> = Vec::new();

            loop {
                let node = self.game.tree().node(cursor);
                match &node.kind {
                    NodeKind::Decision { player, actions } => {
                        let p = *player;
                        let target_combo_idx = if p == 0 { oop_idx } else { ip_idx };
                        let Ok(slot) = self.game.combo_indices(cursor, p).binary_search(&target_combo_idx) else {
                            break;
                        };
                        let strat = self.strategy(cursor)?;
                        let n_combos = self.game.live_combos(cursor, p).len();
                        let n_actions = actions.len();

                        let seat_ok = filter.hero.is_none_or(|h| h == p) && pinned_seat.is_none_or(|ps| ps == p);
                        let street_ok = street_filter.is_none_or(|st| st == node.street);

                        if seat_ok && street_ok && n_actions >= 2 {
                            let mut max_f = 0.0f32;
                            for a in 0..n_actions {
                                max_f = max_f.max(strat[a * n_combos + slot]);
                            }
                            let is_mixed = max_f <= DRILL_CLOSE_MAX_FREQ;
                            traj_matches.push((cursor, p, slot, is_mixed));
                        }

                        // Step forward by equilibrium strategy for this combo.
                        let u = rng.next_f64();
                        let mut acc = 0.0f64;
                        let mut picked_a = n_actions - 1;
                        for a in 0..n_actions {
                            acc += (strat[a * n_combos + slot] as f64).max(0.0);
                            if u <= acc {
                                picked_a = a;
                                break;
                            }
                        }
                        cursor = actions[picked_a].child;
                    }
                    NodeKind::Chance { child_for_card, .. } => {
                        let mut live_children: [u32; NUM_CARDS] = [0; NUM_CARDS];
                        let mut count = 0usize;
                        for (c, &child) in child_for_card.iter().enumerate() {
                            if child != NO_CHILD && (dealt_mask & cards::card_mask(c as Card)) == 0 {
                                live_children[count] = child;
                                count += 1;
                            }
                        }
                        if count == 0 {
                            break;
                        }
                        let pick = (rng.next_u64() as usize) % count;
                        cursor = live_children[pick];
                    }
                    NodeKind::Terminal(_) => break,
                }
            }

            if traj_matches.is_empty() {
                continue;
            }
            total_candidates_seen += traj_matches.len();

            if !filter.close_only {
                // Shuffle selection across the trajectory's matching decision nodes.
                let start = (rng.next_u64() as usize) % traj_matches.len();
                for offset in 0..traj_matches.len() {
                    let (nid, p, slot, _) = traj_matches[(start + offset) % traj_matches.len()];
                    let cidx = self.game.combo_indices(nid, p)[slot];
                    let is_excluded = filter.exclude.contains(&(nid, cidx));
                    if is_excluded {
                        if excluded_fallback.is_none() {
                            excluded_fallback = Some((nid, p, slot));
                        }
                        continue;
                    }
                    let action_evs = match ev_cache.entry(nid) {
                        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                        std::collections::hash_map::Entry::Vacant(e) => e.insert(self.combo_action_evs(nid)?),
                    };
                    if combo_has_finite_evs(
                        action_evs,
                        self.game.live_combos(nid, p).len(),
                        slot,
                        self.num_actions(nid)?,
                    ) {
                        let view = self.build_drill_spot_view(nid, p, slot, action_evs, total_candidates_seen, seed)?;
                        return Ok(view);
                    }
                }
                if playout_idx >= 24 {
                    if let Some((nid, p, slot)) = excluded_fallback {
                        let action_evs = self.combo_action_evs(nid)?;
                        if combo_has_finite_evs(
                            &action_evs,
                            self.game.live_combos(nid, p).len(),
                            slot,
                            self.num_actions(nid)?,
                        ) {
                            return self.build_drill_spot_view(nid, p, slot, &action_evs, total_candidates_seen, seed);
                        }
                    }
                }
            } else {
                // Close decisions only: check candidates with exact action EVs (cached per node).
                // For the first 10 node evaluations, inspect candidates in unbiased reach-weighted
                // order; once that budget is used, scan trajectories in O(1) for solver-mixed
                // spots (`is_mixed`) before spending another `combo_action_evs` call.
                let start = (rng.next_u64() as usize) % traj_matches.len();
                for offset in 0..traj_matches.len() {
                    let (nid, p, slot, is_mixed) = traj_matches[(start + offset) % traj_matches.len()];
                    let already_cached = ev_cache.contains_key(&nid);
                    if !already_cached && !is_mixed && ev_cache.len() >= 10 {
                        continue;
                    }
                    if !already_cached && ev_cache.len() >= max_node_evals {
                        continue;
                    }
                    let n_combos = self.game.live_combos(nid, p).len();
                    let n_actions = self.num_actions(nid)?;
                    if n_actions < 2 {
                        continue;
                    }
                    let action_evs = match ev_cache.entry(nid) {
                        std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
                        std::collections::hash_map::Entry::Vacant(e) => e.insert(self.combo_action_evs(nid)?),
                    };
                    let strat = self.strategy(nid)?;
                    let pot = self.game.tree().node(nid).pot;
                    let mut slot_evs = Vec::with_capacity(n_actions);
                    let mut slot_freqs = Vec::with_capacity(n_actions);
                    let mut ok = true;
                    for a in 0..n_actions {
                        let ev = action_evs[a * n_combos + slot];
                        if !ev.is_finite() {
                            ok = false;
                            break;
                        }
                        slot_evs.push(ev);
                        slot_freqs.push(strat[a * n_combos + slot]);
                    }
                    if !ok {
                        continue;
                    }
                    let (_, is_close) = evaluate_close_decision(&slot_evs, &slot_freqs, pot);
                    if !is_close {
                        continue;
                    }
                    let cidx = self.game.combo_indices(nid, p)[slot];
                    if filter.exclude.contains(&(nid, cidx)) {
                        if excluded_fallback.is_none() {
                            excluded_fallback = Some((nid, p, slot));
                        }
                        continue;
                    }
                    return self.build_drill_spot_view(nid, p, slot, action_evs, total_candidates_seen, seed);
                }
            }
        }

        // If `close_only` exhausted playouts without hitting a close spot on a sampled pair,
        // scan the already-evaluated decision nodes in `ev_cache` (weighted by `combo_ev_weights`)
        // before reporting that no close spots exist.
        if filter.close_only && excluded_fallback.is_none() && !ev_cache.is_empty() {
            let mut cached_nodes: Vec<u32> = ev_cache.keys().copied().collect();
            cached_nodes.sort_unstable();
            let mut pool: Vec<(u32, u8, usize, f64)> = Vec::new();
            for nid in cached_nodes {
                let tree_node = self.game.tree().node(nid);
                let NodeKind::Decision { player, actions } = &tree_node.kind else {
                    continue;
                };
                let p = *player;
                if filter.hero.is_some_and(|h| h != p) || street_filter.is_some_and(|st| st != tree_node.street) {
                    continue;
                }
                let n_actions = actions.len();
                if n_actions < 2 {
                    continue;
                }
                let Some(action_evs) = ev_cache.get(&nid) else {
                    continue;
                };
                let hero_reach = self.reach(nid, p, false)?;
                let opp_reach_chance = self.reach(nid, 1 - p, true)?;
                let compat_mass = self.game.compatible_mass(nid, p, &opp_reach_chance);
                let strat = self.strategy(nid)?;
                let indices = self.game.combo_indices(nid, p);
                let n_combos = indices.len();
                let pot = tree_node.pot;

                for slot in 0..n_combos {
                    if let Some((_, _, target_idx)) = pinned_combo {
                        if indices[slot] != target_idx {
                            continue;
                        }
                    }
                    let w = (hero_reach[slot] as f64) * (compat_mass[slot] as f64);
                    if w <= 1e-12 {
                        continue;
                    }
                    let mut slot_evs = Vec::with_capacity(n_actions);
                    let mut slot_freqs = Vec::with_capacity(n_actions);
                    let mut ok = true;
                    for a in 0..n_actions {
                        let ev = action_evs[a * n_combos + slot];
                        if !ev.is_finite() {
                            ok = false;
                            break;
                        }
                        slot_evs.push(ev);
                        slot_freqs.push(strat[a * n_combos + slot]);
                    }
                    if !ok {
                        continue;
                    }
                    let (_, is_close) = evaluate_close_decision(&slot_evs, &slot_freqs, pot);
                    if is_close {
                        pool.push((nid, p, slot, w));
                    }
                }
            }
            if !pool.is_empty() {
                let non_excl: Vec<(usize, f64)> = pool
                    .iter()
                    .enumerate()
                    .filter(|(_, &(nid, p, slot, _))| {
                        let cidx = self.game.combo_indices(nid, p)[slot];
                        !filter.exclude.contains(&(nid, cidx))
                    })
                    .map(|(idx, &(_, _, _, w))| (idx, w))
                    .collect();
                let pick_pool: Vec<(usize, f64)> = if !non_excl.is_empty() {
                    non_excl
                } else {
                    pool.iter().enumerate().map(|(idx, &(_, _, _, w))| (idx, w)).collect()
                };
                let chosen = sample_weighted_slot(&pick_pool, rng);
                let (nid, p, slot, _) = pool[chosen];
                let action_evs = ev_cache.get(&nid).expect("cached node");
                return self.build_drill_spot_view(nid, p, slot, action_evs, pool.len(), seed);
            }
        }

        if let Some((nid, p, slot)) = excluded_fallback {
            let action_evs = match ev_cache.remove(&nid) {
                Some(v) => v,
                None => self.combo_action_evs(nid)?,
            };
            return self.build_drill_spot_view(nid, p, slot, &action_evs, total_candidates_seen.max(1), seed);
        }

        if filter.close_only {
            Err("no close decisions found matching your filters; try turning off 'Close decisions only' or broadening your filters".to_string())
        } else {
            Err("no reachable decision spots found matching your filters".to_string())
        }
    }

    fn build_drill_spot_view(
        &self,
        node_id: u32,
        player: u8,
        slot: usize,
        action_evs_flat: &[f32],
        eligible_combos: usize,
        seed: u64,
    ) -> Result<DrillSpotView, String> {
        let node_view = self.node(node_id)?;
        let path = self.node_path(node_id)?;
        let actions_meta = node_view.actions.clone().ok_or_else(|| format!("node {node_id} is not a decision node"))?;
        let num_actions = actions_meta.len();
        let live = self.game.live_combos(node_id, player);
        let n_combos = live.len();
        let (c1, c2) = live[slot];
        let combo_index = self.game.combo_indices(node_id, player)[slot];
        let cards_str = format!("{}{}", cards::card_to_string(c1), cards::card_to_string(c2));
        let cell_idx = grid_cell_index(c1, c2);
        let hand_class = grid_cell_label((cell_idx / 13) as u8, (cell_idx % 13) as u8);

        let hero_reach = self.reach(node_id, player, false)?;
        let opp_reach_chance = self.reach(node_id, 1 - player, true)?;
        let compat_mass = self.game.compatible_mass(node_id, player, &opp_reach_chance);
        let reach = hero_reach[slot];
        let ev_weight = reach * compat_mass[slot];

        let strat = self.strategy(node_id)?;
        let mut freqs = Vec::with_capacity(num_actions);
        let mut evs = Vec::with_capacity(num_actions);
        let mut combo_ev = 0.0f64;
        let mut best_ev = f32::NEG_INFINITY;
        let mut best_action_index = 0usize;

        for a in 0..num_actions {
            let f = strat[a * n_combos + slot];
            let ev = action_evs_flat[a * n_combos + slot];
            if !ev.is_finite() {
                return Err(format!("combo {cards_str} has undefined EV at node {node_id}"));
            }
            freqs.push(f);
            evs.push(ev);
            combo_ev += (f as f64) * (ev as f64);
            if ev > best_ev {
                best_ev = ev;
                best_action_index = a;
            }
        }

        let pot = self.game.tree().node(node_id).pot;
        let (ev_gap_pct_of_pot, is_close) = evaluate_close_decision(&evs, &freqs, pot);

        let drill_actions: Vec<DrillActionOption> = actions_meta
            .into_iter()
            .enumerate()
            .map(|(a, action)| {
                let ev_loss = (best_ev - evs[a]).max(0.0);
                let ev_loss_pct_of_pot = if pot > 0.0 { (100.0 * (ev_loss as f64) / pot) as f32 } else { 0.0 };
                DrillActionOption {
                    index: a,
                    action,
                    frequency: freqs[a],
                    ev: evs[a],
                    ev_loss,
                    ev_loss_pct_of_pot,
                    grade: grade_ev_loss_pct_of_pot(ev_loss_pct_of_pot),
                }
            })
            .collect();

        // Range aggregate frequencies at this node.
        let total_reach: f64 = hero_reach.iter().map(|&r| r as f64).sum();
        let range_action_freqs: Vec<f32> = if total_reach > 0.0 {
            (0..num_actions)
                .map(|a| {
                    let s: f64 = (0..n_combos).map(|i| (hero_reach[i] as f64) * (strat[a * n_combos + i] as f64)).sum();
                    (s / total_reach) as f32
                })
                .collect()
        } else {
            vec![0.0; num_actions]
        };

        let equities = self.game.showdown_equity(node_id, player, &opp_reach_chance);
        let equity = equities[slot].is_finite().then_some(equities[slot]);
        let eqr = if self.sol.config.tournament.is_some() {
            None
        } else {
            let tree_node = self.game.tree().node(node_id);
            let cfg = &self.sol.config;
            let stake_in = (cfg.starting_pot * 0.5 + (cfg.effective_stack - tree_node.stacks[player as usize])) as f32;
            equity.and_then(|eq| {
                if eq > 1e-6 && pot > 0.0 {
                    let val = (combo_ev as f32 + stake_in) / (eq * pot as f32);
                    val.is_finite().then_some(val)
                } else {
                    None
                }
            })
        };

        let category = classify_hand((c1, c2), self.game.board_at(node_id));
        let blocker = self.blocker_scores(node_id, player)?.swap_remove(slot);
        let metric = if self.sol.config.tournament.is_some() { "nashconv" } else { "exploitability" };

        Ok(DrillSpotView {
            node: node_view,
            path,
            hero: player,
            payoff_unit: self.sol.meta.payoff_unit.clone(),
            metric: metric.to_string(),
            combo_index,
            cards: cards_str,
            hand_class,
            reach,
            ev_weight,
            ev: combo_ev as f32,
            best_ev,
            best_action_index,
            ev_gap_pct_of_pot,
            is_close,
            equity,
            eqr,
            category,
            blocker,
            range_action_freqs,
            actions: drill_actions,
            eligible_combos,
            seed,
        })
    }
}

struct DrillRng(u64);

impl DrillRng {
    fn new(seed: u64) -> Self {
        Self(if seed == 0 { 0x9e37_79b9_7f4a_7c15 } else { seed })
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn next_f64(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) * (1.0 / ((1u64 << 53) as f64))
    }
}

fn evaluate_close_decision(action_evs: &[f32], freqs: &[f32], pot: f64) -> (f32, bool) {
    if action_evs.len() < 2 || pot <= 0.0 {
        return (0.0, false);
    }
    let mut best = f32::NEG_INFINITY;
    let mut second = f32::NEG_INFINITY;
    for &ev in action_evs {
        if ev >= best {
            second = best;
            best = ev;
        } else if ev > second {
            second = ev;
        }
    }
    let ev_gap_pct_of_pot = if best.is_finite() && second.is_finite() {
        (100.0 * (best - second).max(0.0) as f64 / pot) as f32
    } else {
        0.0
    };
    let max_freq = freqs.iter().copied().fold(0.0f32, f32::max);
    let is_close = ev_gap_pct_of_pot <= DRILL_CLOSE_EV_GAP_PCT_POT || max_freq <= DRILL_CLOSE_MAX_FREQ;
    (ev_gap_pct_of_pot, is_close)
}

fn parse_drill_street(s: &str) -> Result<Street, String> {
    match s.to_ascii_lowercase().as_str() {
        "flop" => Ok(Street::Flop),
        "turn" => Ok(Street::Turn),
        "river" => Ok(Street::River),
        other => Err(format!("unknown street filter {other:?}; expected flop, turn, or river")),
    }
}

fn street_rank(s: Street) -> u8 {
    match s {
        Street::Flop => 0,
        Street::Turn => 1,
        Street::River => 2,
    }
}

fn street_str(s: Street) -> &'static str {
    match s {
        Street::Flop => "flop",
        Street::Turn => "turn",
        Street::River => "river",
    }
}

fn build_cdf(weights: &[f32]) -> Vec<(usize, f64)> {
    let mut out = Vec::new();
    let mut acc = 0.0f64;
    for (i, &w) in weights.iter().enumerate() {
        let wf = w as f64;
        if wf > 1e-12 {
            acc += wf;
            out.push((i, acc));
        }
    }
    out
}

fn sample_cdf(cdf: &[(usize, f64)], rng: &mut DrillRng) -> usize {
    let total = cdf.last().map_or(0.0, |&(_, t)| t);
    let u = rng.next_f64() * total;
    let pos = cdf.partition_point(|&(_, cum)| cum < u);
    cdf[pos.min(cdf.len() - 1)].0
}

fn sample_weighted_slot(items: &[(usize, f64)], rng: &mut DrillRng) -> usize {
    let total: f64 = items.iter().map(|&(_, w)| w).sum();
    let mut u = rng.next_f64() * total;
    for &(slot, w) in items {
        if u <= w {
            return slot;
        }
        u -= w;
    }
    items.last().expect("non-empty candidate pool").0
}

fn combo_has_finite_evs(action_evs_flat: &[f32], n_combos: usize, slot: usize, n_actions: usize) -> bool {
    (0..n_actions).all(|a| action_evs_flat[a * n_combos + slot].is_finite())
}

struct DynProfile<'a>(&'a dyn StrategyProfile);

impl StrategyProfile for DynProfile<'_> {
    fn strategy_into(&self, node: u32, out: &mut [f32]) {
        self.0.strategy_into(node, out);
    }
}

struct FileProfile<'a> {
    nodes: &'a [NodeStrategy],
    by_node: &'a HashMap<u32, usize>,
    overrides: Option<&'a HashMap<u32, &'a [f32]>>,
}

impl StrategyProfile for FileProfile<'_> {
    fn strategy_into(&self, node: u32, out: &mut [f32]) {
        if let Some(ov) = self.overrides.and_then(|m| m.get(&node)) {
            out.copy_from_slice(ov);
            return;
        }
        match self.by_node.get(&node) {
            Some(&i) => out.copy_from_slice(&self.nodes[i].strategy),
            None => out.fill(0.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cfr::{DcfrParams, Solver};
    use crate::config::Sizings;

    fn river_cfg() -> SolveConfig {
        let mut cfg = SolveConfig {
            board: "Ks 7d 2c 8h 3d".to_string(),
            oop_range: "KK,A4s,A5s".to_string(),
            ip_range: "TT,JJ".to_string(),
            effective_stack: 10.0,
            starting_pot: 10.0,
            raise_cap: 0,
            ..SolveConfig::default()
        };
        cfg.sizings.oop.river.bet = Sizings::new(&[100.0], false);
        cfg.sizings.ip.river.bet = Sizings::new(&[100.0], false);
        cfg
    }

    fn turn_cfg() -> SolveConfig {
        let mut cfg = SolveConfig {
            board: "Qs Jh 2h 8c".to_string(),
            oop_range: "AA,KK,QQ,AKs,Ah5h,Ac5c".to_string(),
            ip_range: "JJ,TT,AQo,KhTh".to_string(),
            effective_stack: 20.0,
            starting_pot: 10.0,
            raise_cap: 0,
            ..SolveConfig::default()
        };
        cfg.sizings.oop.turn.bet = Sizings::new(&[75.0], false);
        cfg.sizings.ip.turn.bet = Sizings::new(&[75.0], false);
        cfg.sizings.oop.river.bet = Sizings::new(&[75.0], false);
        cfg.sizings.ip.river.bet = Sizings::new(&[75.0], false);
        cfg
    }

    #[test]
    fn tree_stats_matches_actual_f32_and_i16_solver_bytes() {
        let cfg = turn_cfg();
        let stats = tree_stats(&cfg).expect("tree_stats");
        let g_f32 = NlheGame::new(&cfg).unwrap();
        let s_f32 = Solver::new_with_storage(g_f32, crate::cfr::StorageMode::F32);
        let g_i16 = NlheGame::new(&cfg).unwrap();
        let s_i16 = Solver::new_with_storage(g_i16, crate::cfr::StorageMode::I16);

        assert_eq!(stats.f32_storage_bytes, s_f32.storage_bytes());
        assert_eq!(stats.i16_storage_bytes, s_i16.storage_bytes());
        assert_eq!(stats.chance_map_bytes, s_f32.game().chance_map_bytes());
        assert!(stats.i16_storage_bytes < stats.f32_storage_bytes);
    }

    #[test]
    fn ev_aggregation_uses_combo_ev_weights_with_asymmetric_compatible_mass() {
        // Construct a river spot where one 13x13 cell (A5s) has two live combos (`Ac5c` and
        // `As5s`) with DIFFERENT compatible opponent masses: IP holds ONLY `AcKd` + `AdKc`,
        // so `Ac5c` blocks `AcKd` (compatible mass = 1) while `As5s` blocks neither
        // (compatible mass = 2).
        let mut cfg = SolveConfig {
            board: "2h 7d 9c Jd 3s".to_string(),
            oop_range: "Ac5c,As5s".to_string(),
            ip_range: "AcKd,AdKc".to_string(),
            effective_stack: 10.0,
            starting_pot: 10.0,
            raise_cap: 0,
            ..SolveConfig::default()
        };
        cfg.sizings.oop.river.bet = Sizings::new(&[50.0], false);
        cfg.sizings.ip.river.bet = Sizings::new(&[50.0], false);

        let game = NlheGame::new(&cfg).unwrap();
        let mut solver = Solver::new(game);
        solver.run(200, &DcfrParams::default(), 0, |_, _, _| {});
        let view = SolutionView::new(Solution::from_solver(&solver, 0.0)).unwrap();

        let root = view.tree().root();
        let evs = view.combo_evs(root, 0).unwrap();
        let weights = view.combo_ev_weights(root, 0).unwrap();
        let combos = view.combos(root, 0).unwrap();
        assert_eq!(combos.len(), 2);
        // Bare reach is identical (1.0, 1.0), but compatible opponent mass differs (1.0 vs 2.0)!
        assert!((combos[0].weight - combos[1].weight).abs() < 1e-6);
        assert!((weights[0] - weights[1]).abs() > 0.5, "weights must differ due to card removal: {weights:?}");

        let weighted_ev: f32 = evs.iter().zip(&weights).map(|(e, w)| e * w).sum::<f32>() / weights.iter().sum::<f32>();
        let root_ev0 = view.meta().root_evs.zero_sum[0];
        assert!(
            (weighted_ev - root_ev0).abs() < 1e-5,
            "combo_ev_weights average ({weighted_ev}) must equal root EV ({root_ev0})"
        );
    }

    #[test]
    fn zero_compatible_opponent_mass_yields_nan_never_zero() {
        // OOP has AcAd; IP has ONLY AcKd -> AcAd shares Ac with IP's sole combo -> 0 mass!
        let cfg = SolveConfig {
            board: "2h 7d 9c Jd 3s".to_string(),
            oop_range: "AcAd,AsAh".to_string(),
            ip_range: "AcKd".to_string(),
            effective_stack: 10.0,
            starting_pot: 10.0,
            raise_cap: 0,
            ..SolveConfig::default()
        };
        let game = NlheGame::new(&cfg).unwrap();
        let mut solver = Solver::new(game);
        solver.run(10, &DcfrParams::default(), 0, |_, _, _| {});
        let view = SolutionView::new(Solution::from_solver(&solver, 0.0)).unwrap();
        let root = view.tree().root();

        let combos = view.combos(root, 0).unwrap();
        let evs = view.combo_evs(root, 0).unwrap();
        let eqs = view.combo_equity(root, 0).unwrap();
        let eqrs = view.combo_eqr(root, 0).unwrap();

        let acad_slot = combos.iter().position(|c| c.cards == "AcAd" || c.cards == "AdAc").unwrap();
        assert!(evs[acad_slot].is_nan(), "zero compatible mass EV must be NaN, got {}", evs[acad_slot]);
        assert!(eqs[acad_slot].is_nan(), "zero compatible mass equity must be NaN");
        assert!(eqrs[acad_slot].is_nan(), "zero compatible mass EQR must be NaN");

        let other_slot = 1 - acad_slot;
        assert!(evs[other_slot].is_finite());
        assert!((eqs[other_slot] - 1.0).abs() < 1e-5, "AA vs AK on brick river has 100% equity");
        assert!((eqrs[other_slot] - 1.0).abs() < 1e-4, "check-down showdown EQR must be 1.0");
    }

    #[test]
    fn classify_hand_covers_made_hands_and_draws() {
        let flop = cards::parse_cards("Qs Jh 2h").unwrap();
        let c_set = classify_hand((cards::parse_card("Qc").unwrap(), cards::parse_card("Qd").unwrap()), &flop);
        assert_eq!(c_set.made, MadeHandCategory::Set);
        assert!(!c_set.draws.flush_draw);

        let c_overpair = classify_hand((cards::parse_card("As").unwrap(), cards::parse_card("Ad").unwrap()), &flop);
        assert_eq!(c_overpair.made, MadeHandCategory::Overpair);

        let c_top = classify_hand((cards::parse_card("Ah").unwrap(), cards::parse_card("Qh").unwrap()), &flop);
        assert_eq!(c_top.made, MadeHandCategory::TopPair);
        assert!(c_top.draws.flush_draw);

        let c_combo = classify_hand((cards::parse_card("Kh").unwrap(), cards::parse_card("Th").unwrap()), &flop);
        assert_eq!(c_combo.made, MadeHandCategory::HighCard);
        assert!(c_combo.draws.flush_draw);
        assert!(c_combo.draws.oesd);
        assert!(c_combo.draws.combo_draw);

        let c_gutshot = classify_hand((cards::parse_card("Ac").unwrap(), cards::parse_card("Td").unwrap()), &flop);
        assert_eq!(c_gutshot.made, MadeHandCategory::AceHigh);
        assert!(c_gutshot.draws.gutshot);
        assert!(!c_gutshot.draws.oesd);

        let paired = cards::parse_cards("Qs Qh 2d 8c").unwrap();
        let c_trips = classify_hand((cards::parse_card("As").unwrap(), cards::parse_card("Qc").unwrap()), &paired);
        assert_eq!(c_trips.made, MadeHandCategory::Trips);
    }

    #[test]
    fn runout_matrix_blockers_and_max_exploit_work_end_to_end() {
        let cfg = turn_cfg();
        let game = NlheGame::new(&cfg).unwrap();
        let mut solver = Solver::new(game);
        solver.run(100, &DcfrParams::default(), 0, |_, _, _| {});
        let view = SolutionView::new(Solution::from_solver(&solver, 0.05)).unwrap();

        // Blocker scores on root
        let blockers = view.blocker_scores(0, 0).unwrap();
        assert_eq!(blockers.len(), view.combo_count(0, 0).unwrap());
        assert!(blockers.iter().all(|b| b.blocked_range_pct >= 0.0 && b.blocked_range_pct <= 1.0));

        // Find a chance node and inspect its 52-card runout matrix
        let chance_node = (0..view.node_count())
            .find(|&n| matches!(view.tree().node(n).kind, NodeKind::Chance { .. }))
            .expect("turn tree has chance nodes");
        let rm = view.runout_matrix(chance_node, 0, None).unwrap();
        assert_eq!(rm.cards.len(), 52);
        let live_count = rm.cards.iter().filter(|c| c.live).count();
        assert_eq!(live_count, 48);
        assert!(rm.mean_ev.is_some());

        // Instant Max-Exploit against a severely mis-locked OOP root (always check)
        let root_combos = view.combo_count(0, 0).unwrap();
        let root_actions = view.num_actions(0).unwrap();
        assert_eq!(root_actions, 2); // check, bet
        let mut always_check = vec![0.0f32; root_actions * root_combos];
        always_check[..root_combos].fill(1.0); // action 0 = check
        let exploit = view.max_exploit(1, &[(0, always_check)]).unwrap();
        assert!(exploit.br_ev >= exploit.base_ev - 1e-5);
        assert!(exploit.exploit_gain >= -1e-5);
        assert!(!exploit.strategies.is_empty());

        // Verify river combo_action_evs matches strategy-weighted combo_evs
        let rcfg = river_cfg();
        let rgame = NlheGame::new(&rcfg).unwrap();
        let mut rsolver = Solver::new(rgame);
        rsolver.run(200, &DcfrParams::default(), 0, |_, _, _| {});
        let rview = SolutionView::new(Solution::from_solver(&rsolver, 0.01)).unwrap();
        let evs = rview.combo_evs(0, 0).unwrap();
        let aevs = rview.combo_action_evs(0).unwrap();
        let strat = rview.strategy(0).unwrap();
        let nc = rview.combo_count(0, 0).unwrap();
        let na = rview.num_actions(0).unwrap();
        for i in 0..nc {
            let mut mixed = 0.0f32;
            for a in 0..na {
                mixed += strat[a * nc + i] * aevs[a * nc + i];
            }
            assert!((mixed - evs[i]).abs() < 1e-4, "combo {i}: mixed {mixed} != ev {}", evs[i]);
        }
    }

    #[test]
    fn grid_cell_mapping_and_labels_follow_standard_13x13_layout() {
        let ah = cards::parse_card("Ah").unwrap();
        let ad = cards::parse_card("Ad").unwrap();
        let kh = cards::parse_card("Kh").unwrap();
        let kd = cards::parse_card("Kd").unwrap();
        let c2 = cards::parse_card("2c").unwrap();
        let d2 = cards::parse_card("2d").unwrap();

        assert_eq!(grid_cell_index(ah, ad), 0);
        assert_eq!(grid_cell_label(0, 0), "AA");
        assert_eq!(grid_cell_index(ah, kh), 1);
        assert_eq!(grid_cell_label(0, 1), "AKs");
        assert_eq!(grid_cell_index(ah, kd), 13);
        assert_eq!(grid_cell_label(1, 0), "AKo");
        assert_eq!(grid_cell_index(c2, d2), 168);
        assert_eq!(grid_cell_label(12, 12), "22");
    }

    #[test]
    fn node_snapshot_and_analysis_preserve_ev_weight_invariants_and_null_for_zero_mass() {
        // Asymmetric compatible mass inside one 13x13 cell (A5s): Ac5c vs As5s against AcKd,AdKc.
        let mut cfg = SolveConfig {
            board: "2h 7d 9c Jd 3s".to_string(),
            oop_range: "Ac5c,As5s,AcAd".to_string(),
            ip_range: "AcKd,AdKc".to_string(),
            effective_stack: 10.0,
            starting_pot: 10.0,
            raise_cap: 0,
            ..SolveConfig::default()
        };
        cfg.sizings.oop.river.bet = Sizings::new(&[50.0], false);
        cfg.sizings.ip.river.bet = Sizings::new(&[50.0], false);

        let game = NlheGame::new(&cfg).unwrap();
        let mut solver = Solver::new(game);
        solver.run(100, &DcfrParams::default(), 0, |_, _, _| {});
        let view = SolutionView::new(Solution::from_solver(&solver, 0.01)).unwrap();

        let snap = view.node_snapshot(0, None).unwrap();
        assert_eq!(snap.grid.len(), 169);
        assert_eq!(snap.player, 0);
        assert!(snap.path.is_empty());
        assert!(snap.strategy.is_some());
        assert_eq!(snap.range_action_freqs.as_ref().unwrap().len(), 2);

        let analysis = view.node_analysis(0, None).unwrap();
        assert_eq!(analysis.grid.len(), 169);
        assert_eq!(analysis.combos.len(), 3);

        // AcAd shares BOTH cards with IP's combos -> zero compatible opponent mass -> None, never 0.0.
        let aa_combo = analysis.combos.iter().find(|c| c.cards == "AcAd" || c.cards == "AdAc").unwrap();
        assert_eq!(aa_combo.ev_weight, 0.0);
        assert!(aa_combo.ev.is_none());
        assert!(aa_combo.equity.is_none());
        assert!(aa_combo.eqr.is_none());
        let aa_cell = analysis.grid.iter().find(|c| c.label == "AA").unwrap();
        assert!(aa_cell.ev.is_none());
        assert!(aa_cell.equity.is_none());

        // A5s cell has two combos with different ev_weights (1.0 vs 2.0): cell EV must match
        // combo_ev_weights weighted average, NOT bare reach average.
        let a5s_cell = analysis.grid.iter().find(|c| c.label == "A5s").unwrap();
        let c0 = analysis.combos.iter().find(|c| c.cards == "Ac5c" || c.cards == "5cAc").unwrap();
        let c1 = analysis.combos.iter().find(|c| c.cards == "As5s" || c.cards == "5sAs").unwrap();
        assert!((c0.ev_weight - c1.ev_weight).abs() > 0.5);
        let expected_ev =
            (c0.ev.unwrap() * c0.ev_weight + c1.ev.unwrap() * c1.ev_weight) / (c0.ev_weight + c1.ev_weight);
        assert!((a5s_cell.ev.unwrap() - expected_ev).abs() < 1e-5);
        assert!((analysis.range_summary.ev.unwrap() - view.meta().root_evs.zero_sum[0]).abs() < 1e-5);
        assert!(!analysis.hand_categories.made.is_empty());

        // Turn breadcrumb & out-of-range combo_index check.
        let tcfg = turn_cfg();
        let mut tsolver = Solver::new(NlheGame::new(&tcfg).unwrap());
        tsolver.run(20, &DcfrParams::default(), 0, |_, _, _| {});
        let tview = SolutionView::new(Solution::from_solver(&tsolver, 0.01)).unwrap();
        let chance_node =
            (0..tview.node_count()).find(|&n| matches!(tview.tree().node(n).kind, NodeKind::Chance { .. })).unwrap();
        assert!(tview.runout_matrix(chance_node, 0, Some(9999)).is_err());
        let rm = tview.runout_matrix(chance_node, 0, None).unwrap();
        let river_child = rm.cards.iter().find_map(|c| c.child).unwrap();
        let river_snap = tview.node_snapshot(river_child, None).unwrap();
        assert!(river_snap.path.iter().any(|s| s.kind == "chance" && s.card.is_some()));
        assert!(tview.estimated_memory_bytes() > 4096);
    }

    #[test]
    fn node_line_round_trips_through_resolve_line_across_streets() {
        let cfg = turn_cfg();
        let mut solver = Solver::new(NlheGame::new(&cfg).unwrap());
        solver.run(20, &DcfrParams::default(), 0, |_, _, _| {});
        let view = SolutionView::new(Solution::from_solver(&solver, 0.01)).unwrap();

        assert_eq!(view.node_line(0).unwrap(), "");
        assert_eq!(view.node(0).unwrap().line, "");
        for id in 0..view.node_count() {
            let line = view.node_line(id).unwrap();
            let resolved = view.tree().resolve_line(&line).expect("node_line resolves back");
            assert_eq!(resolved, id, "line {line:?} resolved to {resolved}, expected {id}");
        }
    }

    #[test]
    fn max_exploit_report_and_fit_lock_modes_work_end_to_end() {
        let cfg = river_cfg();
        let mut solver = Solver::new(NlheGame::new(&cfg).unwrap());
        solver.run(2_000, &DcfrParams::default(), 0, |_, _, _| {});
        let view = SolutionView::new(Solution::from_solver(&solver, 0.01)).unwrap();

        // Lock OOP to pure value (KK bets, A4s/A5s checks): IP BR must drop call freq and gain EV.
        let combos = view.game().live_combos(0, 0);
        let n = combos.len();
        let mut pure_value = vec![0.0f32; 2 * n];
        for (i, &(a, b)) in combos.iter().enumerate() {
            let is_kk = cards::rank(a) == cards::rank(b) && cards::rank(a) == 11;
            pure_value[i] = if is_kk { 0.0 } else { 1.0 };
            pure_value[n + i] = if is_kk { 1.0 } else { 0.0 };
        }
        let report = view.max_exploit_report(1, &[(0, pure_value)], None).unwrap();
        assert_eq!(report.hero, 1);
        assert!(report.exploit_gain > 0.05, "IP must gain from exploiting pure-value OOP: {}", report.exploit_gain);
        assert!(report.br_ev > report.equilibrium_ev + 0.05);
        assert!(!report.top_shifts.is_empty());
        let facing_bet = view.tree().resolve_line("allin").unwrap();
        let bet_shift = report.top_shifts.iter().find(|s| s.node == facing_bet).expect("facing bet in top_shifts");
        assert!(bet_shift.br_freqs[1] < 0.05, "IP BR must fold bluffcatchers vs pure value: {:?}", bet_shift.br_freqs);
        let detail =
            view.max_exploit_report(1, &[(0, vec![1.0; n].into_iter().chain(vec![0.0; n]).collect())], None).unwrap();
        assert!(detail.inspected.is_some());
        assert_eq!(detail.inspected.as_ref().unwrap().grid.len(), 169);

        // Test all 4 fit_lock spread modes on the turn spot (more combos & rich EV structure).
        let tcfg = turn_cfg();
        let mut tsolver = Solver::new(NlheGame::new(&tcfg).unwrap());
        tsolver.run(150, &DcfrParams::default(), 0, |_, _, _| {});
        let tview = SolutionView::new(Solution::from_solver(&tsolver, 0.02)).unwrap();
        let target = [0.4f32, 0.6f32]; // 40% check, 60% bet

        for mode in [
            LockSpreadMode::Direct,
            LockSpreadMode::Proportional,
            LockSpreadMode::LeastEvLoss,
            LockSpreadMode::LeastExploitable,
        ] {
            let fit = tview.fit_lock(0, mode, &target, None, &[]).unwrap();
            assert_eq!(fit.grid.len(), 169);
            assert!(
                (fit.achieved_freqs[0] - 0.4).abs() < 1e-2 && (fit.achieved_freqs[1] - 0.6).abs() < 1e-2,
                "{mode:?} missed target: {:?}",
                fit.achieved_freqs
            );
            // Verify every combo column sums to 1.0 within LOCK_TOL.
            let nc = tview.combo_count(0, 0).unwrap();
            for i in 0..nc {
                let s = fit.strategy[i] + fit.strategy[nc + i];
                assert!((s - 1.0).abs() < 1e-4, "{mode:?} combo {i} sum {s}");
            }
        }

        // Verify LeastExploitable achieves opponent BR EV <= LeastEvLoss.
        let ev_fit = tview.fit_lock(0, LockSpreadMode::LeastEvLoss, &target, None, &[]).unwrap();
        let le_fit = tview.fit_lock(0, LockSpreadMode::LeastExploitable, &target, None, &[]).unwrap();
        let ev_br = tview.max_exploit(1, &[(0, ev_fit.strategy)]).unwrap();
        let le_br = tview.max_exploit(1, &[(0, le_fit.strategy)]).unwrap();
        assert!(
            le_br.br_ev <= ev_br.br_ev + 1e-5,
            "LeastExploitable BR EV ({}) should be <= LeastEvLoss BR EV ({})",
            le_br.br_ev,
            ev_br.br_ev
        );

        // Verify subset selection leaves unselected combos untouched.
        let indices = tview.game().combo_indices(0, 0);
        let subset = &indices[..2];
        let base = tview.strategy(0).unwrap();
        let sub_fit = tview.fit_lock(0, LockSpreadMode::Direct, &[0.0, 1.0], Some(subset), &[]).unwrap();
        let nc = indices.len();
        assert!((sub_fit.strategy[nc] - 1.0).abs() < 1e-6);
        assert!((sub_fit.strategy[nc + 1] - 1.0).abs() < 1e-6);
        for i in 2..nc {
            assert_eq!(sub_fit.strategy[i], base[i], "unselected combo {i} action 0 mutated");
            assert_eq!(sub_fit.strategy[nc + i], base[nc + i], "unselected combo {i} action 1 mutated");
        }
    }

    #[test]
    fn resolve_line_best_handles_exact_cross_street_and_partial_prefix_divergence() {
        let cfg = turn_cfg();
        let mut solver = Solver::new(NlheGame::new(&cfg).unwrap());
        solver.run(20, &DcfrParams::default(), 0, |_, _, _| {});
        let view = SolutionView::new(Solution::from_solver(&solver, 0.01)).unwrap();

        let root = view.resolve_line_best("");
        assert!(root.matched);
        assert_eq!(root.node, 0);
        assert_eq!(root.matched_steps, 0);
        assert_eq!(root.total_steps, 0);

        // Exact cross-street line including a chance card
        let river_node = view.tree().resolve_line("check,check,2c").unwrap();
        let exact = view.resolve_line_best("check,check,2c");
        assert!(exact.matched);
        assert_eq!(exact.node, river_node);
        assert_eq!(exact.resolved_line, "check,check,2c");
        assert_eq!(exact.matched_steps, 3);
        assert_eq!(exact.total_steps, 3);
        assert!(exact.mismatch_reason.is_none());

        // Divergent sizing after a shared prefix ("check,bet:999,call"): stops cleanly at "check"
        let check_node = view.tree().resolve_line("check").unwrap();
        let partial = view.resolve_line_best("check,bet:999,call");
        assert!(!partial.matched);
        assert_eq!(partial.node, check_node);
        assert_eq!(partial.resolved_line, "check");
        assert_eq!(partial.matched_steps, 1);
        assert_eq!(partial.total_steps, 3);
        assert_eq!(partial.mismatch_step, Some(1));
        assert_eq!(partial.mismatch_token.as_deref(), Some("bet:999"));
        assert!(partial.mismatch_reason.is_some());
    }

    #[test]
    fn tournament_meta_includes_exact_seat_equities_and_asymmetric_bubble_factors() {
        let mut cfg = river_cfg();
        cfg.effective_stack = 15.0;
        cfg.tournament = Some(crate::config::Tournament {
            stacks: vec![45.0, 15.0, 15.0, 15.0],
            payouts: vec![50.0, 30.0, 20.0],
            seats: [0, 1],
        });
        let mut solver = Solver::new(NlheGame::new(&cfg).unwrap());
        solver.run(30, &DcfrParams::default(), 0, |_, _, _| {});
        let view = SolutionView::new(Solution::from_solver(&solver, 0.01)).unwrap();
        let meta = view.meta();
        let t = meta.tournament.expect("tournament meta present");
        assert_eq!(t.seat_equities.len(), 4);
        let sum: f64 = t.seat_equities.iter().sum();
        assert!((sum - 100.0).abs() < 1e-6, "seat equities must sum to prize pool, got {sum}");
        let bf_oop = t.bubble_factors[0][1].unwrap();
        let bf_ip = t.bubble_factors[1][0].unwrap();
        assert!(bf_ip > bf_oop, "covered seat IP ({bf_ip}) must face higher BF than covering OOP ({bf_oop})");
        // Under Tournament ICM, category bucket EQR must be None (chip pot-ratio EQR undefined).
        let anal = view.node_analysis(0, Some(0)).unwrap();
        assert!(anal.hand_categories.made.iter().all(|b| b.eqr.is_none()));
    }

    #[test]
    fn node_blocker_impact_matches_bruteforce_and_handles_zero_compatible_mass() {
        let cfg = turn_cfg();
        let mut solver = Solver::new(NlheGame::new(&cfg).unwrap());
        solver.run(120, &DcfrParams::default(), 0, |_, _, _| {});
        let view = SolutionView::new(Solution::from_solver(&solver, 0.02)).unwrap();

        // Root node 0: OOP acts (check, bet:75). Default target should be IP facing OOP's bet.
        let impact = view.node_blocker_impact(0, Some(0), None).unwrap();
        assert_eq!(impact.hero, 0);
        assert_eq!(impact.opponent, 1);
        assert_eq!(impact.cards.len(), NUM_CARDS);
        assert_eq!(impact.cards.iter().filter(|c| !c.live).count(), 4, "turn board has 4 dead cards");
        assert!(impact.target_options.len() >= 2, "OOP root should offer Facing Check and Facing Bet");
        let target = impact.target_node.expect("default opponent response node");
        let bet_child = view.tree().resolve_line("bet:7.5").unwrap();
        assert_eq!(target, bet_child, "default target prefers aggressive bet response");
        let base = impact.baseline_action_freqs.as_ref().expect("baseline freqs");
        let n_act = impact.target_actions.len();
        assert_eq!(base.len(), n_act);

        // Brute-force verification against O(N*M) exact card-removal sums.
        let opp_hands = view.game().live_combos(target, 1);
        let opp_reach = view.reach(target, 1, false).unwrap();
        let opp_strat = view.strategy(target).unwrap();
        let n_opp = opp_hands.len();

        // Verify every live single deck card
        for (c, card_imp) in impact.cards.iter().enumerate() {
            if !card_imp.live {
                assert!(card_imp.action_freqs.is_none());
                continue;
            }
            let mut tot = 0.0f64;
            let mut compat = 0.0f64;
            let mut act_sum = vec![0.0f64; n_act];
            for j in 0..n_opp {
                let (x, y) = opp_hands[j];
                let r = opp_reach[j] as f64;
                tot += r;
                if x as usize != c && y as usize != c {
                    compat += r;
                    for a in 0..n_act {
                        act_sum[a] += r * opp_strat[a * n_opp + j] as f64;
                    }
                }
            }
            let expected_blocked = ((tot - compat) / tot) as f32;
            assert!(
                (card_imp.blocked_range_pct - expected_blocked).abs() < 1e-5,
                "card {c}: got {}, expected {expected_blocked}",
                card_imp.blocked_range_pct
            );
            let freqs = card_imp.action_freqs.as_ref().expect("live card freqs");
            let deltas = card_imp.action_freq_deltas.as_ref().expect("live card deltas");
            for a in 0..n_act {
                let exp_f = (act_sum[a] / compat) as f32;
                assert!((freqs[a] - exp_f).abs() < 1e-5, "card {c} act {a}: {} vs {exp_f}", freqs[a]);
                assert!((deltas[a] - (exp_f - base[a])).abs() < 1e-5);
            }
        }

        // Verify every live hero combo via brute force
        let hero_hands = view.game().live_combos(0, 0);
        for (i, combo_imp) in impact.combos.iter().enumerate() {
            let (u, v) = hero_hands[i];
            let mut tot = 0.0f64;
            let mut compat = 0.0f64;
            let mut act_sum = vec![0.0f64; n_act];
            for j in 0..n_opp {
                let (x, y) = opp_hands[j];
                let r = opp_reach[j] as f64;
                tot += r;
                if x != u && x != v && y != u && y != v {
                    compat += r;
                    for a in 0..n_act {
                        act_sum[a] += r * opp_strat[a * n_opp + j] as f64;
                    }
                }
            }
            let expected_blocked = ((tot - compat) / tot) as f32;
            assert!(
                (combo_imp.blocked_range_pct - expected_blocked).abs() < 1e-5,
                "combo {}: {} vs {expected_blocked}",
                combo_imp.cards,
                combo_imp.blocked_range_pct
            );
            let freqs = combo_imp.action_freqs.as_ref().expect("combo freqs");
            for a in 0..n_act {
                let exp_f = (act_sum[a] / compat) as f32;
                assert!((freqs[a] - exp_f).abs() < 1e-5, "combo {} act {a}: {} vs {exp_f}", combo_imp.cards, freqs[a]);
            }
        }

        // Non-acting view at root (player = 1, IP viewing OOP's root decision directly)
        let ip_view = view.node_blocker_impact(0, Some(1), None).unwrap();
        assert_eq!(ip_view.target_node, Some(0));
        assert_eq!(ip_view.target_options.len(), 1);
        assert!(ip_view.baseline_action_freqs.is_some());

        // Switching target explicitly to "check" child works; bogus target returns Err.
        let check_child = view.tree().resolve_line("check").unwrap();
        let vs_check = view.node_blocker_impact(0, Some(0), Some(check_child)).unwrap();
        assert_eq!(vs_check.target_node, Some(check_child));
        assert!(view.node_blocker_impact(0, Some(0), Some(99999)).is_err());

        // Zero compatible opponent mass must return action_freqs = None (never 0.0).
        let zcfg = SolveConfig {
            board: "2h 7d 9c Jd 3s".to_string(),
            oop_range: "AcAd,AsAh".to_string(),
            ip_range: "AcKd".to_string(),
            effective_stack: 10.0,
            starting_pot: 10.0,
            raise_cap: 0,
            ..SolveConfig::default()
        };
        let mut zsolver = Solver::new(NlheGame::new(&zcfg).unwrap());
        zsolver.run(10, &DcfrParams::default(), 0, |_, _, _| {});
        let zview = SolutionView::new(Solution::from_solver(&zsolver, 0.0)).unwrap();
        let zimp = zview.node_blocker_impact(0, Some(0), None).unwrap();
        let acad = zimp.combos.iter().find(|c| c.cards == "AcAd" || c.cards == "AdAc").unwrap();
        assert!((acad.blocked_range_pct - 1.0).abs() < 1e-6);
        assert!(acad.action_freqs.is_none());
        assert!(acad.action_freq_deltas.is_none());

        // ChipEV CategoryBucketView includes finite EQR.
        let anal = view.node_analysis(0, Some(0)).unwrap();
        assert!(anal.hand_categories.made.iter().any(|b| b.eqr.is_some()));
    }

    #[test]
    fn drill_grade_tiers_match_pot_pct_thresholds() {
        assert_eq!(grade_ev_loss_pct_of_pot(0.0), DrillGrade::Best);
        assert_eq!(grade_ev_loss_pct_of_pot(0.25), DrillGrade::Best);
        assert_eq!(grade_ev_loss_pct_of_pot(0.26), DrillGrade::Good);
        assert_eq!(grade_ev_loss_pct_of_pot(1.0), DrillGrade::Good);
        assert_eq!(grade_ev_loss_pct_of_pot(1.01), DrillGrade::Inaccuracy);
        assert_eq!(grade_ev_loss_pct_of_pot(2.5), DrillGrade::Inaccuracy);
        assert_eq!(grade_ev_loss_pct_of_pot(2.51), DrillGrade::Mistake);
        assert_eq!(grade_ev_loss_pct_of_pot(5.0), DrillGrade::Mistake);
        assert_eq!(grade_ev_loss_pct_of_pot(5.01), DrillGrade::Blunder);
    }

    #[test]
    fn drill_spot_samples_weighted_combos_filters_and_grades_exact_evs() {
        let mut cfg = turn_cfg();
        cfg.oop_range = "AA,KK,QQ,AKs,AhKd,Ah5h,Ac5c,9s8s,7h6h".to_string();
        cfg.ip_range = "JJ,TT,AQs,AQo,KhTh,8s7s".to_string();
        let mut solver = Solver::new(NlheGame::new(&cfg).unwrap());
        solver.run(120, &DcfrParams::default(), 0, |_, _, _| {});
        let view = SolutionView::new(Solution::from_solver(&solver, 0.0)).unwrap();

        // 1. Specific node deal is deterministic for a fixed seed and matches exact action EVs.
        let root_filter = DrillFilter { node: Some(0), ..DrillFilter::default() };
        let s1 = view.drill_spot(&root_filter, 42).unwrap();
        let s2 = view.drill_spot(&root_filter, 42).unwrap();
        assert_eq!(s1, s2);
        assert_eq!(s1.node.id, 0);
        assert_eq!(s1.hero, 0);
        assert!(s1.ev_weight > 0.0);
        assert!(s1.reach > 0.0);
        assert_eq!(s1.actions[s1.best_action_index].ev_loss, 0.0);
        assert_eq!(s1.actions[s1.best_action_index].grade, DrillGrade::Best);
        let raw_action_evs = view.combo_action_evs(0).unwrap();
        let indices = view.game().combo_indices(0, 0);
        let slot = indices.binary_search(&s1.combo_index).unwrap();
        let n_combos = indices.len();
        for act in &s1.actions {
            let expected = raw_action_evs[act.index * n_combos + slot];
            assert!((act.ev - expected).abs() < 1e-6);
            assert!(act.ev_loss >= 0.0);
        }

        // 2. Pinned exact combo works in either card order and rejects board collisions.
        let pinned_a = view
            .drill_spot(&DrillFilter { node: Some(0), combo: Some("AhKd".into()), ..DrillFilter::default() }, 7)
            .unwrap();
        let pinned_b = view
            .drill_spot(&DrillFilter { node: Some(0), combo: Some("kdah".into()), ..DrillFilter::default() }, 7)
            .unwrap();
        assert_eq!(pinned_a.combo_index, pinned_b.combo_index);
        assert_eq!(pinned_a.hand_class, "AKo");
        assert!(view
            .drill_spot(&DrillFilter { node: Some(0), combo: Some("QsKd".into()), ..DrillFilter::default() }, 1)
            .is_err());

        // 3. Tree walk respects hero seat and street filters, and rejects earlier streets.
        let ip_turn = view
            .drill_spot(&DrillFilter { hero: Some(1), street: Some("turn".into()), ..DrillFilter::default() }, 101)
            .unwrap();
        assert_eq!(ip_turn.hero, 1);
        assert_eq!(ip_turn.node.street, Street::Turn);

        let river_spot =
            view.drill_spot(&DrillFilter { street: Some("river".into()), ..DrillFilter::default() }, 202).unwrap();
        assert_eq!(river_spot.node.street, Street::River);
        assert_eq!(river_spot.node.board.len(), 5);
        assert!(river_spot.actions.len() >= 2, "tree-walk drills must always offer >= 2 legal actions");

        assert!(view.drill_spot(&DrillFilter { street: Some("flop".into()), ..DrillFilter::default() }, 303).is_err());

        // 4. Close decisions only filter verifies every dealt spot satisfies `is_close`.
        let close_spot = view.drill_spot(&DrillFilter { close_only: true, ..DrillFilter::default() }, 404).unwrap();
        assert!(close_spot.is_close);
        assert!(close_spot.actions.len() >= 2);

        // 5. Never deals a zero-compatible-opponent-mass combo (no NaN action EVs).
        let zcfg = SolveConfig {
            board: "2h 7d 9c Jd 3s".to_string(),
            oop_range: "AcAd,AsAh".to_string(),
            ip_range: "AcKd".to_string(),
            effective_stack: 10.0,
            starting_pot: 10.0,
            raise_cap: 0,
            ..SolveConfig::default()
        };
        let mut zsolver = Solver::new(NlheGame::new(&zcfg).unwrap());
        zsolver.run(10, &DcfrParams::default(), 0, |_, _, _| {});
        let zview = SolutionView::new(Solution::from_solver(&zsolver, 0.0)).unwrap();
        for seed in 1..=10u64 {
            let dealt = zview.drill_spot(&DrillFilter { node: Some(0), ..DrillFilter::default() }, seed).unwrap();
            assert_ne!(dealt.cards, "AcAd");
            assert_ne!(dealt.cards, "AdAc");
            assert!(dealt.actions.iter().all(|a| a.ev.is_finite()));
        }
        assert!(zview
            .drill_spot(&DrillFilter { node: Some(0), combo: Some("AcAd".into()), ..DrillFilter::default() }, 1)
            .is_err());
    }
}
