//! Deeper-stack 2–9 player preflop solver, blocker conditioning, side pots, ICM,
//! and flop continuation value models (`P7.2`).
//!
//! # Transparency & model boundaries (`D-1`)
//!
//! Unlike [`super::solve_push_fold`] (which is algebraically exact because every non-fold
//! terminal is all-in), a deeper-stack preflop tree terminates at the flop with chips still
//! behind (`SPR > 0`). Every terminal with remaining stacks therefore prices postflop play
//! through an explicit [`ContinuationModel`]:
//!
//! - [`ContinuationModel::Raw`] — pure 5-card all-in showdown equity (`EQR = 1.0`).
//! - [`ContinuationModel::StaticPositional`] — SPR-scaled positional EQR adjustment
//!   (IP over-realizes, OOP under-realizes) normalized to conserve the post-rake pot.
//! - [`ContinuationModel::PlayabilityBalanced`] — SPR-scaled positional EQR combined with
//!   deterministic per-class playability weights (suitedness, connectedness, pocket pairs),
//!   normalized to conserve the post-rake pot.
//!
//! Every [`PreflopTreeSolution`] attaches a [`ModelAssumptions`] struct documenting the active
//! continuation model, card-removal scope, multiway showdown approximation (when `n >= 3`),
//! and whether the best-response audit is zero-sum exploitability or general-sum NashConv.
//! A small best-response gap proves equilibrium **with respect to the configured continuation
//! model**, never exact full-game postflop accuracy.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::cards::{Card, NUM_CARDS};
use crate::config::{Rake, Tournament, MAX_SEATS};
use crate::evaluator::eval7;
use crate::icm;
use crate::preflop::{allin_equity, class_combos, compatible_combos, format_class_range, NUM_HAND_CLASSES};
use crate::query::grid_cell_index;

/// Maximum supported seats in a preflop table tree (`2..=9`).
pub const MAX_PREFLOP_SEATS: usize = MAX_SEATS;

/// Exact full-deck-to-50-card ratio `C(52, 2) / C(50, 2) = 1326 / 1225`.
const DECK_SCALE: f64 = 1_326.0 / 1_225.0;

/// Number of deterministic board shuffles in the 3+ player coupled-deck showdown table.
const COUPLED_DECK_SAMPLES: usize = 1024;

// 1- to 5-point Gauss-Legendre quadrature nodes and weights on `[0, 1]` for exact
// multiway split-pot integration (`\int_0^1 \prod_k (L_k + t E_k) dt`).
const QUAD_T1: [f64; 1] = [0.5];
const QUAD_W1: [f64; 1] = [1.0];
const QUAD_T2: [f64; 2] = [0.211_324_865_405_187, 0.788_675_134_594_813];
const QUAD_W2: [f64; 2] = [0.5, 0.5];
const QUAD_T3: [f64; 3] = [0.112_701_665_379_258, 0.5, 0.887_298_334_620_742];
const QUAD_W3: [f64; 3] = [0.277_777_777_777_778, 0.444_444_444_444_444, 0.277_777_777_777_778];
const QUAD_T4: [f64; 4] = [0.069_431_844_202_974, 0.330_009_478_207_572, 0.669_990_521_792_428, 0.930_568_155_797_026];
const QUAD_W4: [f64; 4] = [0.173_927_422_568_727, 0.326_072_577_431_273, 0.326_072_577_431_273, 0.173_927_422_568_727];
const QUAD_T5: [f64; 5] =
    [0.046_910_077_030_668, 0.230_765_344_947_158, 0.5, 0.769_234_655_052_842, 0.953_089_922_969_332];
const QUAD_W5: [f64; 5] =
    [0.118_463_442_528_095, 0.239_314_335_249_683, 0.284_444_444_444_444, 0.239_314_335_249_683, 0.118_463_442_528_095];

/// Flop continuation value model used at non-all-in heads-up preflop terminals (`SPR > 0`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ContinuationModel {
    /// Raw 5-card all-in showdown equity (`EQR = 1.0`, zero positional or playability adjustment).
    Raw,
    /// SPR-scaled positional EQR adjustment: IP gains `ip_advantage * min(spr, spr_cap) / spr_cap`
    /// relative weight and OOP loses the symmetric amount, normalized to conserve the post-rake pot.
    StaticPositional {
        /// Positional weight half-spread at `spr >= spr_cap` (default `0.08`, i.e., `0.92` vs `1.08`).
        ip_advantage: f64,
        /// SPR level at which positional realization saturates (default `8.0`).
        spr_cap: f64,
    },
    /// SPR-scaled positional EQR combined with deterministic per-class playability multipliers
    /// (suitedness, connectedness, pocket pairs, high-card robustness), normalized to conserve the
    /// post-rake pot.
    PlayabilityBalanced {
        /// Positional weight half-spread at `spr >= spr_cap` (default `0.08`).
        ip_advantage: f64,
        /// SPR level at which positional & playability realization saturates (default `8.0`).
        spr_cap: f64,
    },
}

impl Default for ContinuationModel {
    fn default() -> Self {
        Self::PlayabilityBalanced { ip_advantage: 0.08, spr_cap: 8.0 }
    }
}

impl ContinuationModel {
    /// Short human-readable label for reports and UI badges.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Raw => "raw_equity",
            Self::StaticPositional { .. } => "static_positional",
            Self::PlayabilityBalanced { .. } => "playability_balanced",
        }
    }
}

/// Tournament ICM payout context for a 2–9 seat preflop table.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreflopTournament {
    /// Prize-pool payouts in descending finish order (`payouts[0]` = 1st place).
    pub payouts: Vec<f64>,
    /// Optional frozen stacks of other tournament tables/seats outside this table.
    #[serde(default)]
    pub field_stacks: Vec<f64>,
}

/// Configuration for a 2–9 seat deeper-stack preflop tree solve.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreflopTreeConfig {
    /// Seat labels clockwise from the standard first preflop seat (`["SB", "BB"]` for HU;
    /// `["UTG", ..., "BTN", "SB", "BB"]` for 3–9 max).
    pub positions: Vec<String>,
    /// Starting stack per seat in big blinds, before dead antes (`len == positions.len()`).
    pub stacks: Vec<f64>,
    /// Live blinds and straddles posted per seat (count toward calling; e.g. `[0.5, 1.0]` for HU,
    /// `[2.0, 0.0, 0.0, 0.0, 0.5, 1.0]` for 6-max UTG straddle).
    pub posts: Vec<f64>,
    /// Dead per-seat ante in big blinds (goes straight to the main pot; does not count toward calls).
    #[serde(default)]
    pub ante: f64,
    /// Dead big-blind ante paid only by the last seat (BB), on top of `ante`.
    #[serde(default)]
    pub bb_ante: f64,
    /// Optional seat index acting first preflop (defaults to `0`; set to `1` for an UTG straddle
    /// at seat `0`, or the seat after any live straddle).
    #[serde(default)]
    pub first_to_act: Option<usize>,
    /// Allow open-limping and limping behind when no raise has occurred yet.
    #[serde(default)]
    pub limp: bool,
    /// First-raise TO-amounts in big blinds (e.g. `[2.5]`).
    pub open_raises: Vec<f64>,
    /// Re-raise TO-amount multipliers of the current bet (e.g. `[3.0]`).
    pub raise_mults: Vec<f64>,
    /// Maximum total raises allowed in the preflop round (opening raise counts as 1).
    pub max_raises: u8,
    /// Always offer an all-in raise/shove option when chips remain above `to_call`.
    #[serde(default)]
    pub add_allin: bool,
    /// Raise threshold in **percent** of remaining stack (matching `SolveConfig`, e.g.
    /// `67.0`): a raise committing `>= allin_threshold%` of a player's remaining stack snaps to all-in.
    pub allin_threshold: f64,
    /// Cash-game rake parameters (`percent`, `cap` in bb). Must be zero when `tournament` is `Some`.
    #[serde(default)]
    pub rake: Rake,
    /// When `true` (standard cash rule), preflop fold-outs pay zero rake; only flop/showdown pots
    /// are raked.
    #[serde(default = "default_true")]
    pub no_flop_no_drop: bool,
    /// Optional Malmuth-Harville tournament ICM payouts.
    #[serde(default)]
    pub tournament: Option<PreflopTournament>,
    /// Enable exact 169-class blocker conditioning (exact for 2-player games; hero-conditioned
    /// pairwise approximation for 3+ seats).
    #[serde(default = "default_true")]
    pub card_removal: bool,
    /// Flop continuation value model for non-all-in heads-up leaves (`SPR > 0`).
    #[serde(default)]
    pub continuation: ContinuationModel,
    /// Safety cap on total preflop tree nodes before refusing allocation.
    #[serde(default = "default_max_nodes")]
    pub max_nodes: usize,
}

fn default_true() -> bool {
    true
}

fn default_max_nodes() -> usize {
    50_000
}

impl PreflopTreeConfig {
    /// Convenience constructor for a standard heads-up (`SB` vs `BB`) preflop spot.
    pub fn heads_up(stack_bb: f64, open_raises: Vec<f64>, raise_mults: Vec<f64>) -> Self {
        Self {
            positions: vec!["SB".to_string(), "BB".to_string()],
            stacks: vec![stack_bb, stack_bb],
            posts: vec![0.5, 1.0],
            ante: 0.0,
            bb_ante: 0.0,
            first_to_act: None,
            limp: false,
            open_raises,
            raise_mults,
            max_raises: 3,
            add_allin: true,
            allin_threshold: 67.0,
            rake: Rake::default(),
            no_flop_no_drop: true,
            tournament: None,
            card_removal: true,
            continuation: ContinuationModel::default(),
            max_nodes: default_max_nodes(),
        }
    }

    /// Convenience constructor for a standard `n`-player table (`3..=9`) with equal stacks.
    pub fn table(n: usize, stack_bb: f64, open_raises: Vec<f64>, raise_mults: Vec<f64>) -> Self {
        let positions: Vec<String> = match n {
            2 => vec!["SB", "BB"],
            3 => vec!["BTN", "SB", "BB"],
            4 => vec!["CO", "BTN", "SB", "BB"],
            5 => vec!["HJ", "CO", "BTN", "SB", "BB"],
            6 => vec!["UTG", "HJ", "CO", "BTN", "SB", "BB"],
            7 => vec!["UTG", "LJ", "HJ", "CO", "BTN", "SB", "BB"],
            8 => vec!["UTG", "UTG+1", "LJ", "HJ", "CO", "BTN", "SB", "BB"],
            _ => vec!["UTG", "UTG+1", "UTG+2", "LJ", "HJ", "CO", "BTN", "SB", "BB"],
        }
        .into_iter()
        .take(n)
        .map(str::to_string)
        .collect();
        let mut posts = vec![0.0; positions.len()];
        let len = posts.len();
        if len >= 2 {
            posts[len - 2] = 0.5;
            posts[len - 1] = 1.0;
        }
        Self {
            positions,
            stacks: vec![stack_bb; n],
            posts,
            ante: 0.0,
            bb_ante: 0.0,
            first_to_act: None,
            limp: false,
            open_raises,
            raise_mults,
            max_raises: 3,
            add_allin: true,
            allin_threshold: 67.0,
            rake: Rake::default(),
            no_flop_no_drop: true,
            tournament: None,
            card_removal: true,
            continuation: ContinuationModel::default(),
            max_nodes: default_max_nodes(),
        }
    }

    /// Postflop acting order (earliest OOP seat first, BTN/SB IP last).
    ///
    /// For heads-up (`[SB, BB]`), BB (`1`) acts first postflop and SB (`0`) acts last (IP).
    /// For 3–9 max (`[UTG, ..., BTN, SB, BB]`), SB (`n-2`) acts first, then BB (`n-1`), then `0..n-2`.
    pub fn postflop_order(&self) -> Vec<usize> {
        let n = self.positions.len();
        if n == 2 {
            vec![1, 0]
        } else {
            let mut order = Vec::with_capacity(n);
            order.push(n - 2);
            order.push(n - 1);
            for seat in 0..(n - 2) {
                order.push(seat);
            }
            order
        }
    }

    /// Total dead antes posted into the starting pot (`n * ante + bb_ante`).
    pub fn total_dead_antes(&self) -> f64 {
        self.ante * self.positions.len() as f64 + self.bb_ante
    }

    /// Total starting pot before the first preflop decision.
    pub fn starting_pot(&self) -> f64 {
        self.posts.iter().sum::<f64>() + self.total_dead_antes()
    }

    /// Validates all table, stack, blind, rake, ICM, and continuation parameters.
    pub fn validate(&self) -> Result<(), String> {
        let n = self.positions.len();
        if !(2..=MAX_PREFLOP_SEATS).contains(&n) {
            return Err(format!("positions length must be in 2..={MAX_PREFLOP_SEATS}, got {n}"));
        }
        if self.stacks.len() != n {
            return Err(format!("stacks length ({}) must match positions ({n})", self.stacks.len()));
        }
        if self.posts.len() != n {
            return Err(format!("posts length ({}) must match positions ({n})", self.posts.len()));
        }
        if !self.ante.is_finite() || self.ante < 0.0 {
            return Err(format!("ante must be finite and >= 0, got {}", self.ante));
        }
        if !self.bb_ante.is_finite() || self.bb_ante < 0.0 {
            return Err(format!("bb_ante must be finite and >= 0, got {}", self.bb_ante));
        }
        for i in 0..n {
            if !self.stacks[i].is_finite() || self.stacks[i] <= 0.0 {
                return Err(format!("stack[{i}] must be finite and > 0, got {}", self.stacks[i]));
            }
            if !self.posts[i].is_finite() || self.posts[i] < 0.0 {
                return Err(format!("posts[{i}] must be finite and >= 0, got {}", self.posts[i]));
            }
            if self.posts[i] > self.stacks[i] + 1e-9 {
                return Err(format!("posts[{i}] ({}) cannot exceed stack[{i}] ({})", self.posts[i], self.stacks[i]));
            }
        }
        if self.starting_pot() <= 0.0 {
            return Err("starting pot (posts + antes) must be positive".to_string());
        }
        if let Some(first) = self.first_to_act {
            if first >= n {
                return Err(format!("first_to_act ({first}) out of range 0..{n}"));
            }
        }
        if !self.allin_threshold.is_finite() || self.allin_threshold <= 0.0 || self.allin_threshold > 100.0 {
            return Err(format!("allin_threshold must be in (0, 100], got {}", self.allin_threshold));
        }
        if self.open_raises.iter().any(|&x| !x.is_finite() || x <= 0.0) {
            return Err("open_raises must all be finite and > 0".to_string());
        }
        if self.raise_mults.iter().any(|&x| !x.is_finite() || x <= 1.0) {
            return Err("raise_mults must all be finite and > 1.0".to_string());
        }
        if !self.rake.percent.is_finite()
            || self.rake.percent < 0.0
            || self.rake.percent >= 100.0
            || !self.rake.cap.is_finite()
            || self.rake.cap < 0.0
        {
            return Err("invalid rake parameters".to_string());
        }
        if let Some(t) = &self.tournament {
            if self.rake.percent > 0.0 {
                return Err("rake cannot be combined with tournament ICM".to_string());
            }
            if t.payouts.is_empty()
                || t.payouts.iter().any(|&p| !p.is_finite() || p < 0.0)
                || t.payouts.iter().sum::<f64>() <= 0.0
            {
                return Err("tournament payouts must be non-empty with positive sum".to_string());
            }
            if t.field_stacks.iter().any(|&s| !s.is_finite() || s < 0.0) {
                return Err("tournament field_stacks must be finite and >= 0".to_string());
            }
            if n + t.field_stacks.len() > MAX_SEATS {
                return Err(format!(
                    "total tournament seats ({}) exceeds MAX_SEATS ({MAX_SEATS})",
                    n + t.field_stacks.len()
                ));
            }
        }
        if self.max_nodes == 0 {
            return Err("max_nodes must be positive".to_string());
        }
        Ok(())
    }
}

/// Discrete preflop action in a [`PreflopTree`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PreflopAction {
    /// Fold and forfeit any chips already committed.
    Fold,
    /// Check (zero additional chips when facing no raise).
    Check,
    /// Call the current bet (or call all-in for less if short-stacked).
    Call {
        /// Total live investment of the actor after calling (in bb, excluding dead antes).
        to_bb: f64,
    },
    /// Open-raise or re-raise to a target total live investment `to_bb`.
    Raise {
        /// Total live investment of the actor after raising (in bb, excluding dead antes).
        to_bb: f64,
    },
    /// Move all-in for the actor's full starting stack.
    AllIn {
        /// Total live investment of the actor after moving all-in (in bb).
        to_bb: f64,
    },
}

impl PreflopAction {
    /// Human-readable short label for UI breadcrumbs and reports.
    pub fn label(&self) -> String {
        match *self {
            Self::Fold => "Fold".to_string(),
            Self::Check => "Check".to_string(),
            Self::Call { to_bb } => format!("Call {to_bb:.1}"),
            Self::Raise { to_bb } => format!("Raise {to_bb:.1}"),
            Self::AllIn { to_bb } => format!("All-In {to_bb:.1}"),
        }
    }
}

/// One main or side pot tier at a contested terminal node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SidePot {
    /// Gross chips in this pot tier before rake (dead antes are included in tier 0).
    pub gross_bb: f64,
    /// Net chips awarded to the winner(s) of this pot tier after prorated rake.
    pub net_bb: f64,
    /// Bitmask of live seats eligible to win this pot tier.
    pub eligible_mask: u16,
}

/// Kind of node in a [`PreflopTree`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PreflopNodeKind {
    /// Decision node for `actor`.
    Action {
        /// Acting seat index (`0..n`).
        actor: usize,
        /// Legal actions from this node.
        actions: Vec<PreflopAction>,
        /// Child node indices aligned with `actions`.
        children: Vec<usize>,
    },
    /// Fold-out terminal where all other seats folded and `winner` takes the pot.
    FoldWin {
        /// Winning seat index.
        winner: usize,
        /// Total gross pot won (bb).
        gross_pot_bb: f64,
        /// Net pot awarded after rake (if `no_flop_no_drop == false`).
        net_pot_bb: f64,
    },
    /// Contested flop or all-in showdown terminal with `>= 2` live seats.
    PotShare {
        /// Bitmask of live seats reaching the flop / showdown.
        live_mask: u16,
        /// Main and side pots (after returning any uncalled excess).
        side_pots: Vec<SidePot>,
        /// Effective stack behind among live seats (bb); `0.0` when everyone is all-in.
        effective_stack_behind_bb: f64,
        /// Stack-to-pot ratio (`effective_stack_behind_bb / gross_pot_bb`).
        spr: f64,
        /// True when all live players (or all but one) are all-in so no postflop play occurs.
        is_all_in: bool,
    },
}

/// One node in a deterministic [`PreflopTree`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreflopNode {
    /// Node index in [`PreflopTree::nodes`].
    pub id: usize,
    /// Parent node index (`None` for the root).
    pub parent: Option<usize>,
    /// Action taken from `parent` to reach this node (`None` for the root).
    pub incoming_action: Option<PreflopAction>,
    /// Live chips invested per seat at this node (bb, after returning uncalled excess at leaves).
    pub invested: Vec<f64>,
    /// Dead ante paid by each seat (bb).
    pub dead_ante: Vec<f64>,
    /// Gross pot at this node (bb, including dead antes, after uncalled excess returns at leaves).
    pub pot_bb: f64,
    /// Node type and transitions / terminal data.
    pub kind: PreflopNodeKind,
}

/// Complete deterministic 2–9 player preflop game tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreflopTree {
    /// Validated configuration that built this tree.
    pub config: PreflopTreeConfig,
    /// All nodes in pre-order (node `0` is always the root).
    pub nodes: Vec<PreflopNode>,
    /// Indices of all `Action` nodes in `nodes`.
    pub action_nodes: Vec<usize>,
    /// Indices of all non-all-in heads-up flop leaves (eligible for postflop handoff).
    pub heads_up_flop_leaves: Vec<usize>,
}

/// Explicit documentation of every modeling assumption active in a preflop solve (`D-1`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModelAssumptions {
    /// Active continuation model label (`"raw_equity"`, `"static_positional"`, `"playability_balanced"`).
    pub continuation_model: String,
    /// True if all non-fold leaves are all-in (zero continuation-model approximation).
    pub all_in_only: bool,
    /// True if exact 2-player card removal is active without multiway factorization error.
    pub exact_card_removal: bool,
    /// True if the game is strictly zero-sum (2-player rake-free ChipEV).
    pub zero_sum: bool,
    /// Human-readable bullet list of every modeling assumption and accuracy limit.
    pub notes: Vec<String>,
}

/// Independent best-response audit of a solved [`PreflopTree`] profile against the model payoffs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreflopTreeReport {
    /// True for 2-player rake-free ChipEV (`exploitability_bb` is average-player zero-sum exploitability).
    pub zero_sum: bool,
    /// Expected net value per seat relative to start-of-hand stacks (bb or CSTE bb).
    pub ev_by_seat: Vec<f64>,
    /// Unilateral best-response gain per seat over the current profile (bb or CSTE bb).
    pub gain_by_seat: Vec<f64>,
    /// Sum of unilateral gains across all seats (`NashConv`, bb or CSTE bb).
    pub nash_conv_bb: f64,
    /// Zero-sum exploitability (`nash_conv_bb / 2` when `n == 2 && zero_sum`), else `None`.
    pub exploitability_bb: Option<f64>,
    /// `nash_conv_bb` (or `exploitability_bb` when zero-sum) as `%` of starting pot.
    pub gap_pct_of_pot: f64,
}

/// Solved strategy profile for a 2–9 seat [`PreflopTree`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PreflopTreeSolution {
    /// Built game tree and config.
    pub tree: PreflopTree,
    /// Average strategy per action node: `strategies[action_node_idx][action * 169 + class]`.
    pub strategies: Vec<Vec<f64>>,
    /// DCFR iterations completed.
    pub iterations: u64,
    /// Independent best-response audit against the configured model payoffs.
    pub report: PreflopTreeReport,
    /// Transparent disclosure of every active modeling assumption and accuracy boundary.
    pub assumptions: ModelAssumptions,
}

/// Exact spot handoff extracted from a heads-up flop leaf of a solved preflop tree,
/// ready to send directly into the postflop solver.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlopLeafHandoff {
    /// Leaf node id in the preflop tree.
    pub node_id: usize,
    /// Action path labels leading to this flop leaf.
    pub action_line: Vec<String>,
    /// Seat index acting OOP on the flop.
    pub oop_seat: usize,
    /// Seat index acting IP on the flop.
    pub ip_seat: usize,
    /// Position label of OOP seat (e.g. `"BB"`).
    pub oop_position: String,
    /// Position label of IP seat (e.g. `"BTN"` or `"SB"`).
    pub ip_position: String,
    /// OOP reaching frequencies per 169 hand class (`0.0..=1.0`, normalized to max 1.0).
    pub oop_class_weights: Vec<f64>,
    /// IP reaching frequencies per 169 hand class (`0.0..=1.0`, normalized to max 1.0).
    pub ip_class_weights: Vec<f64>,
    /// Weighted PioSOLVER range string for OOP.
    pub oop_range: String,
    /// Weighted PioSOLVER range string for IP.
    pub ip_range: String,
    /// Starting pot on the flop (bb).
    pub starting_pot_bb: f64,
    /// Effective stack behind on the flop (bb).
    pub effective_stack_bb: f64,
    /// Stack-to-pot ratio on the flop.
    pub spr: f64,
    /// Cash-game rake (zero if tournament).
    pub rake: Rake,
    /// Optional tournament ICM block with post-preflop remaining stacks and payouts.
    pub tournament: Option<Tournament>,
    /// Modeled continuation EV (gross share of flop pot, in bb) for OOP and IP.
    pub modeled_pot_share_bb: [f64; 2],
}

/// Direct evaluation of a heads-up flop leaf under a [`ContinuationModel`], used to benchmark
/// continuation-model error against full postflop solves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LeafContinuationEval {
    /// Continuation model evaluated.
    pub model: ContinuationModel,
    /// Gross starting pot on the flop (bb).
    pub pot_bb: f64,
    /// Rake deducted on starting pot (bb).
    pub starting_pot_rake_bb: f64,
    /// Range-average OOP gross EV (bb, out of `pot_bb`).
    pub oop_ev_bb: f64,
    /// Range-average IP gross EV (bb, out of `pot_bb`).
    pub ip_ev_bb: f64,
    /// Conditional per-class OOP gross EV (bb, `NaN` when zero compatible opponent mass).
    pub oop_class_ev_bb: Vec<f64>,
    /// Conditional per-class IP gross EV (bb, `NaN` when zero compatible opponent mass).
    pub ip_class_ev_bb: Vec<f64>,
    /// Exact card-removed weight of each OOP class (`sum == 1.0`).
    pub oop_class_prob: Vec<f64>,
    /// Exact card-removed weight of each IP class (`sum == 1.0`).
    pub ip_class_prob: Vec<f64>,
}

// ---------------------------------------------------------------------------
// Precomputed tables: class parts, blocker weights, playability, coupled deck
// ---------------------------------------------------------------------------

/// Decomposes a canonical 13×13 grid class index `0..169` into `(hi_rank, lo_rank, suited)`
/// where ranks are `0 = 2 .. 12 = A` and `hi_rank >= lo_rank`.
#[inline]
pub fn class_parts(class: usize) -> (u8, u8, bool) {
    let row = (class / 13) as u8;
    let col = (class % 13) as u8;
    let r_row = 12 - row;
    let r_col = 12 - col;
    if row == col {
        (r_row, r_row, false)
    } else if row < col {
        (r_row, r_col, true)
    } else {
        (r_col, r_row, false)
    }
}

struct BlockerTables {
    /// Class prior `combos[h] / 1326.0`.
    prior: [f64; NUM_HAND_CLASSES],
    /// Symmetric exact blocker multiplier `W[h * 169 + j] = (1326/1225) * compat(h, j) / combos(j)`.
    weight: Vec<f64>,
    /// Per-class playability multipliers normalized to combo-weighted mean `1.0`.
    playability: [f64; NUM_HAND_CLASSES],
}

fn blocker_tables() -> &'static BlockerTables {
    static TABLES: OnceLock<BlockerTables> = OnceLock::new();
    TABLES.get_or_init(|| {
        let mut prior = [0.0f64; NUM_HAND_CLASSES];
        let mut weight = vec![0.0f64; NUM_HAND_CLASSES * NUM_HAND_CLASSES];
        let mut playability = [1.0f64; NUM_HAND_CLASSES];

        for h in 0..NUM_HAND_CLASSES {
            let ch = class_combos(h) as f64;
            prior[h] = ch / 1_326.0;
            for j in 0..NUM_HAND_CLASSES {
                let cj = class_combos(j) as f64;
                let compat = compatible_combos(h, j) as f64;
                weight[h * NUM_HAND_CLASSES + j] = DECK_SCALE * (compat / cj);
            }
            let (hi, lo, suited) = class_parts(h);
            let gap = hi.saturating_sub(lo);
            let mut score = 1.0f64;
            if hi == lo {
                // Pocket pairs realize well via set value + showdown robustness.
                score += 0.06 + 0.004 * hi as f64;
            } else {
                if suited {
                    score += 0.09;
                } else {
                    score -= 0.04;
                }
                if gap == 1 {
                    score += 0.06;
                } else if gap == 2 {
                    score += 0.035;
                } else if gap == 3 {
                    score += 0.01;
                } else if gap >= 5 {
                    score -= 0.025;
                }
                // High cards realize more cleanly when pairing top pair with kicker.
                score += 0.004 * (hi as f64 - 6.0) + 0.002 * (lo as f64 - 5.0);
                // Wheel aces (A5s–A2s) gain straight/nut-flush playability.
                if hi == 12 && lo <= 3 {
                    score += if suited { 0.05 } else { 0.01 };
                }
            }
            playability[h] = score.clamp(0.75, 1.30);
        }

        // Normalize playability so the combo-weighted average across all 1,326 combos is 1.0.
        let mean: f64 = (0..NUM_HAND_CLASSES).map(|h| prior[h] * playability[h]).sum();
        for p in &mut playability {
            *p /= mean;
        }

        BlockerTables { prior, weight, playability }
    })
}

/// Computes `out[h] = sum_j reach[j] * W[h][j]` in `O(169)` via exact rank inclusion-exclusion.
///
/// For a full random range (`reach[j] == prior[j]`), every entry equals `1.0` to machine precision.
pub fn conditioned_mass(reach: &[f64; NUM_HAND_CLASSES], out: &mut [f64; NUM_HAND_CLASSES]) {
    let mut total = 0.0f64;
    let mut per_card = [0.0f64; 13];
    for (j, &r) in reach.iter().enumerate() {
        if r == 0.0 {
            continue;
        }
        total += r;
        let per_combo = r / class_combos(j) as f64;
        let (hi, lo, suited) = class_parts(j);
        if hi == lo {
            per_card[hi as usize] += per_combo * 3.0;
        } else {
            let mult = if suited { 1.0 } else { 3.0 };
            per_card[hi as usize] += per_combo * mult;
            per_card[lo as usize] += per_combo * mult;
        }
    }
    for (h, o) in out.iter_mut().enumerate() {
        let (hi, lo, _) = class_parts(h);
        let own = reach[h] / class_combos(h) as f64;
        let compatible = total - per_card[hi as usize] - per_card[lo as usize] + own;
        *o = (DECK_SCALE * compatible).max(0.0);
    }
}

/// Modeled gross pot share for `hero` against `villain` at a heads-up flop leaf (`oop` indicates
/// whether `hero` acts out of position on the flop).
///
/// Strictly pot-conserving: `continuation_share(h, v, true, spr, m) + continuation_share(v, h, false, spr, m) == 1.0`.
#[inline]
pub fn continuation_share(hero: usize, villain: usize, oop: bool, spr: f64, model: ContinuationModel) -> f64 {
    let eq = if hero == villain { 0.5 } else { allin_equity(hero, villain).equity() };
    if spr <= 1e-9 {
        return eq;
    }
    match model {
        ContinuationModel::Raw => eq,
        ContinuationModel::StaticPositional { ip_advantage, spr_cap } => {
            if !oop {
                return 1.0 - continuation_share(villain, hero, true, spr, model);
            }
            let cap = spr_cap.max(1e-6);
            let scale = (spr.min(cap) / cap).clamp(0.0, 1.0);
            let adv = (ip_advantage * scale).clamp(-0.45, 0.45);
            let w_oop = (1.0 - adv).max(0.1);
            let w_ip = (1.0 + adv).max(0.1);
            let a = eq * w_oop;
            let b = (1.0 - eq) * w_ip;
            a / (a + b).max(1e-15)
        }
        ContinuationModel::PlayabilityBalanced { ip_advantage, spr_cap } => {
            if !oop {
                return 1.0 - continuation_share(villain, hero, true, spr, model);
            }
            let bt = blocker_tables();
            let cap = spr_cap.max(1e-6);
            let scale = (spr.min(cap) / cap).clamp(0.0, 1.0);
            let adv = (ip_advantage * scale).clamp(-0.45, 0.45);
            let p_oop = 1.0 + scale * (bt.playability[hero] - 1.0);
            let p_ip = 1.0 + scale * (bt.playability[villain] - 1.0);
            let w_oop = ((1.0 - adv) * p_oop).max(0.1);
            let w_ip = ((1.0 + adv) * p_ip).max(0.1);
            let a = eq * w_oop;
            let b = (1.0 - eq) * w_ip;
            a / (a + b).max(1e-15)
        }
    }
}

/// Deterministic pot-conserving coupled-deck showdown table for 3+ live seats.
///
/// Each of the `1,024` samples shuffles a full 52-card deck via a fixed SplitMix64 seed,
/// evaluates one concrete combo of every hand class on the first 5 non-overlapping deck cards
/// using [`crate::evaluator::eval7`], and stores exact strict/inclusive rank bounds.
/// Multiway split pots are integrated exactly via Gauss-Legendre quadrature so equities sum
/// to `1.0` across all eligible seats.
struct CoupledDeck {
    order: Vec<u16>,
    lower: Vec<u16>,
    upper: Vec<u16>,
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

impl CoupledDeck {
    fn shared() -> &'static Self {
        static DECK: OnceLock<CoupledDeck> = OnceLock::new();
        DECK.get_or_init(Self::build)
    }

    fn build() -> Self {
        let mut combos: Vec<Vec<[Card; 2]>> = vec![Vec::new(); NUM_HAND_CLASSES];
        for c0 in 0..NUM_CARDS as u8 {
            for c1 in (c0 + 1)..NUM_CARDS as u8 {
                combos[grid_cell_index(c0, c1)].push([c0, c1]);
            }
        }
        let mut rng = SplitMix64(0x4650_5052_4546_4c50); // "FPPREFLP"
        let mut order = Vec::with_capacity(COUPLED_DECK_SAMPLES * NUM_HAND_CLASSES);
        let mut lower = vec![0u16; COUPLED_DECK_SAMPLES * NUM_HAND_CLASSES];
        let mut upper = vec![0u16; COUPLED_DECK_SAMPLES * NUM_HAND_CLASSES];

        let mut deck = [0u8; NUM_CARDS];
        for (i, slot) in deck.iter_mut().enumerate() {
            *slot = i as u8;
        }
        let mut ranks = [0u32; NUM_HAND_CLASSES];
        let mut perm = [0usize; NUM_HAND_CLASSES];

        for sample in 0..COUPLED_DECK_SAMPLES {
            for i in (1..NUM_CARDS).rev() {
                let j = (rng.next() as usize) % (i + 1);
                deck.swap(i, j);
            }
            for h in 0..NUM_HAND_CLASSES {
                let list = &combos[h];
                let hole = list[(rng.next() as usize) % list.len()];
                let mut cards = [hole[0], hole[1], 0, 0, 0, 0, 0];
                let mut k = 2usize;
                for &card in &deck {
                    if card != hole[0] && card != hole[1] {
                        cards[k] = card;
                        k += 1;
                        if k == 7 {
                            break;
                        }
                    }
                }
                ranks[h] = eval7(&cards);
            }
            for (i, slot) in perm.iter_mut().enumerate() {
                *slot = i;
            }
            perm.sort_by_key(|&h| (ranks[h], h));
            let base = sample * NUM_HAND_CLASSES;
            let mut lo = 0usize;
            while lo < NUM_HAND_CLASSES {
                let mut hi = lo + 1;
                while hi < NUM_HAND_CLASSES && ranks[perm[hi]] == ranks[perm[lo]] {
                    hi += 1;
                }
                for &h in &perm[lo..hi] {
                    lower[base + h] = lo as u16;
                    upper[base + h] = hi as u16;
                }
                lo = hi;
            }
            order.extend(perm.iter().map(|&h| h as u16));
        }

        Self { order, lower, upper }
    }

    /// Computes pot-conserving multiway showdown equity for every hero hand class against
    /// `opponents` (each slice is a normalized 169-class distribution summing to `1.0`).
    fn equities(&self, opponents: &[[f64; NUM_HAND_CLASSES]]) -> [f64; NUM_HAND_CLASSES] {
        match opponents.len() {
            0 => [1.0; NUM_HAND_CLASSES],
            1 => self.equities_quad(opponents, &QUAD_T1, &QUAD_W1),
            2..=3 => self.equities_quad(opponents, &QUAD_T2, &QUAD_W2),
            4..=5 => self.equities_quad(opponents, &QUAD_T3, &QUAD_W3),
            6..=7 => self.equities_quad(opponents, &QUAD_T4, &QUAD_W4),
            _ => self.equities_quad(opponents, &QUAD_T5, &QUAD_W5),
        }
    }

    fn equities_quad<const Q: usize>(
        &self,
        opponents: &[[f64; NUM_HAND_CLASSES]],
        pts: &[f64; Q],
        wts: &[f64; Q],
    ) -> [f64; NUM_HAND_CLASSES] {
        let mut sums = [0.0f64; NUM_HAND_CLASSES];
        let mut prefix = vec![[0.0f64; NUM_HAND_CLASSES + 1]; opponents.len()];

        for sample in 0..COUPLED_DECK_SAMPLES {
            let base = sample * NUM_HAND_CLASSES;
            let ord = &self.order[base..base + NUM_HAND_CLASSES];
            for (o_idx, opp) in opponents.iter().enumerate() {
                let p = &mut prefix[o_idx];
                p[0] = 0.0;
                for (pos, &cls) in ord.iter().enumerate() {
                    p[pos + 1] = p[pos] + opp[cls as usize];
                }
            }
            for (h, sum_slot) in sums.iter_mut().enumerate() {
                let lo = self.lower[base + h] as usize;
                let hi = self.upper[base + h] as usize;
                let mut integral = 0.0f64;
                for q in 0..Q {
                    let t = pts[q];
                    let mut prod = 1.0f64;
                    for p in &prefix {
                        let less = p[lo];
                        let equal = p[hi] - less;
                        prod *= less + t * equal;
                    }
                    integral += wts[q] * prod;
                }
                *sum_slot += integral;
            }
        }
        let inv = 1.0 / COUPLED_DECK_SAMPLES as f64;
        for s in &mut sums {
            *s *= inv;
        }
        sums
    }
}

// ---------------------------------------------------------------------------
// Direct heads-up continuation evaluation (for benchmarking against postflop)
// ---------------------------------------------------------------------------

/// Evaluates a heads-up flop leaf under `model` using exact 169-class card removal (`P(h, j)`),
/// returning both range-average EVs and per-class conditional EVs for OOP and IP.
///
/// `oop_weights` and `ip_weights` are per-class reaching weights in `[0.0, 1.0]` (they do NOT
/// include `combos[c] / 1326.0` priors — this function multiplies by exact combo counts and
/// compatible-combo card removal internally).
pub fn evaluate_heads_up_leaf(
    oop_weights: &[f64; NUM_HAND_CLASSES],
    ip_weights: &[f64; NUM_HAND_CLASSES],
    pot_bb: f64,
    effective_stack_bb: f64,
    rake: Rake,
    model: ContinuationModel,
) -> Result<LeafContinuationEval, String> {
    if !pot_bb.is_finite() || pot_bb <= 0.0 {
        return Err(format!("pot_bb must be finite and > 0, got {pot_bb}"));
    }
    if !effective_stack_bb.is_finite() || effective_stack_bb < 0.0 {
        return Err(format!("effective_stack_bb must be finite and >= 0, got {effective_stack_bb}"));
    }
    let spr = effective_stack_bb / pot_bb;
    let starting_pot_rake_bb = rake.amount(pot_bb);
    let net_pot = (pot_bb - starting_pot_rake_bb).max(0.0);

    let mut total_mass = 0.0f64;
    let mut oop_mass = [0.0f64; NUM_HAND_CLASSES];
    let mut ip_mass = [0.0f64; NUM_HAND_CLASSES];
    let mut oop_ev_num = [0.0f64; NUM_HAND_CLASSES];
    let mut ip_ev_num = [0.0f64; NUM_HAND_CLASSES];

    for h in 0..NUM_HAND_CLASSES {
        let wh = oop_weights[h];
        if wh <= 0.0 {
            continue;
        }
        let ch = class_combos(h) as f64;
        for j in 0..NUM_HAND_CLASSES {
            let wj = ip_weights[j];
            if wj <= 0.0 {
                continue;
            }
            let compat = compatible_combos(h, j) as f64;
            if compat == 0.0 {
                continue;
            }
            let pair_mass = wh * wj * ch * compat;
            let oop_share = continuation_share(h, j, true, spr, model);
            let ip_share = 1.0 - oop_share;
            total_mass += pair_mass;
            oop_mass[h] += pair_mass;
            ip_mass[j] += pair_mass;
            oop_ev_num[h] += pair_mass * oop_share * net_pot;
            ip_ev_num[j] += pair_mass * ip_share * net_pot;
        }
    }

    if total_mass <= 0.0 {
        return Err("no compatible (OOP, IP) hand pairs have positive weight".to_string());
    }

    let mut oop_class_ev_bb = vec![f64::NAN; NUM_HAND_CLASSES];
    let mut ip_class_ev_bb = vec![f64::NAN; NUM_HAND_CLASSES];
    let mut oop_class_prob = vec![0.0f64; NUM_HAND_CLASSES];
    let mut ip_class_prob = vec![0.0f64; NUM_HAND_CLASSES];
    let mut oop_ev_bb = 0.0f64;
    let mut ip_ev_bb = 0.0f64;

    for c in 0..NUM_HAND_CLASSES {
        if oop_mass[c] > 0.0 {
            let p = oop_mass[c] / total_mass;
            let ev = oop_ev_num[c] / oop_mass[c];
            oop_class_prob[c] = p;
            oop_class_ev_bb[c] = ev;
            oop_ev_bb += p * ev;
        }
        if ip_mass[c] > 0.0 {
            let p = ip_mass[c] / total_mass;
            let ev = ip_ev_num[c] / ip_mass[c];
            ip_class_prob[c] = p;
            ip_class_ev_bb[c] = ev;
            ip_ev_bb += p * ev;
        }
    }

    Ok(LeafContinuationEval {
        model,
        pot_bb,
        starting_pot_rake_bb,
        oop_ev_bb,
        ip_ev_bb,
        oop_class_ev_bb,
        ip_class_ev_bb,
        oop_class_prob,
        ip_class_prob,
    })
}

/// Converts a postflop [`crate::range::Range`] (1,326 concrete combos) into average
/// 169-class weights in `[0.0, 1.0]`.
pub fn range_to_class_weights(range: &crate::range::Range) -> [f64; NUM_HAND_CLASSES] {
    let mut sum = [0.0f64; NUM_HAND_CLASSES];
    let mut cnt = [0u32; NUM_HAND_CLASSES];
    for c0 in 0..NUM_CARDS as u8 {
        for c1 in (c0 + 1)..NUM_CARDS as u8 {
            let cls = grid_cell_index(c0, c1);
            sum[cls] += range.weight(crate::range::combo_index(c0, c1)) as f64;
            cnt[cls] += 1;
        }
    }
    let mut out = [0.0f64; NUM_HAND_CLASSES];
    for c in 0..NUM_HAND_CLASSES {
        if cnt[c] > 0 {
            out[c] = (sum[c] / cnt[c] as f64).clamp(0.0, 1.0);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Tree builder
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct BuildState {
    invested: Vec<f64>,
    folded_mask: u16,
    acted_mask: u16,
    current_bet: f64,
    raises: u8,
    to_act: usize,
}

/// Computes exact main and side pots (and returns any uncalled excess from the sole highest
/// live investor).
fn build_side_pots(invested: &mut [f64], dead_ante: &[f64], live_mask: u16, rake: Rake) -> (Vec<SidePot>, f64) {
    let n = invested.len();

    // Return uncalled excess if one live player strictly out-invested every other player.
    let mut max_inv = -1.0f64;
    let mut max_seat = 0usize;
    let mut second_inv = 0.0f64;
    for (seat, &inv) in invested.iter().enumerate() {
        if inv > max_inv {
            if max_inv >= 0.0 {
                second_inv = second_inv.max(max_inv);
            }
            max_inv = inv;
            max_seat = seat;
        } else {
            second_inv = second_inv.max(inv);
        }
    }
    if (live_mask & (1u16 << max_seat)) != 0 && max_inv > second_inv + 1e-9 {
        invested[max_seat] = second_inv;
    }

    // Collect distinct positive investment tiers among live seats.
    let mut levels: Vec<f64> = Vec::with_capacity(n);
    for (seat, &inv) in invested.iter().enumerate() {
        if (live_mask & (1u16 << seat)) != 0 && inv > 1e-9 {
            levels.push(inv);
        }
    }
    levels.sort_by(|a, b| a.total_cmp(b));
    levels.dedup_by(|a, b| (*a - *b).abs() <= 1e-9);

    let total_dead: f64 = dead_ante.iter().sum();
    let mut raw_pots: Vec<(f64, u16)> = Vec::new();
    let mut prev = 0.0f64;

    for &lvl in &levels {
        let mut pot_tier = 0.0f64;
        for &inv in invested.iter() {
            if inv > prev + 1e-9 {
                pot_tier += inv.min(lvl) - prev;
            }
        }
        let mut eligible = 0u16;
        for (seat, &inv) in invested.iter().enumerate() {
            if (live_mask & (1u16 << seat)) != 0 && inv + 1e-9 >= lvl {
                eligible |= 1u16 << seat;
            }
        }
        if raw_pots.is_empty() {
            pot_tier += total_dead;
        }
        if pot_tier > 1e-9 && eligible != 0 {
            if let Some(last) = raw_pots.last_mut() {
                if last.1 == eligible {
                    last.0 += pot_tier;
                } else {
                    raw_pots.push((pot_tier, eligible));
                }
            } else {
                raw_pots.push((pot_tier, eligible));
            }
        }
        prev = lvl;
    }

    // Dead-ante-only pot edge case (should not occur with blinds > 0, handled safely).
    if raw_pots.is_empty() && total_dead > 1e-9 {
        raw_pots.push((total_dead, live_mask));
    }

    let gross_total: f64 = raw_pots.iter().map(|(amt, _)| *amt).sum();
    let total_rake = rake.amount(gross_total);
    let side_pots: Vec<SidePot> = raw_pots
        .into_iter()
        .map(|(gross_bb, eligible_mask)| {
            let tier_rake = if gross_total > 0.0 { total_rake * (gross_bb / gross_total) } else { 0.0 };
            SidePot { gross_bb, net_bb: (gross_bb - tier_rake).max(0.0), eligible_mask }
        })
        .collect();

    (side_pots, gross_total)
}

/// Builds the deterministic 2–9 seat preflop game tree from `cfg`.
pub fn build_preflop_tree(cfg: &PreflopTreeConfig) -> Result<PreflopTree, String> {
    cfg.validate()?;
    let n = cfg.positions.len();
    let mut dead_ante = vec![cfg.ante; n];
    dead_ante[n - 1] += cfg.bb_ante;

    let mut current_bet = 0.0f64;
    for &p in &cfg.posts {
        current_bet = current_bet.max(p);
    }
    let first = cfg.first_to_act.unwrap_or(0);

    let init = BuildState {
        invested: cfg.posts.clone(),
        folded_mask: 0,
        acted_mask: 0,
        current_bet,
        raises: 0,
        to_act: first,
    };

    let mut nodes: Vec<PreflopNode> = Vec::new();
    let mut action_nodes: Vec<usize> = Vec::new();
    let mut heads_up_flop_leaves: Vec<usize> = Vec::new();

    build_node(cfg, &dead_ante, init, None, None, &mut nodes, &mut action_nodes, &mut heads_up_flop_leaves)?;

    Ok(PreflopTree { config: cfg.clone(), nodes, action_nodes, heads_up_flop_leaves })
}

#[allow(clippy::too_many_arguments)]
fn build_node(
    cfg: &PreflopTreeConfig,
    dead_ante: &[f64],
    st: BuildState,
    parent: Option<usize>,
    incoming_action: Option<PreflopAction>,
    nodes: &mut Vec<PreflopNode>,
    action_nodes: &mut Vec<usize>,
    heads_up_flop_leaves: &mut Vec<usize>,
) -> Result<usize, String> {
    if nodes.len() >= cfg.max_nodes {
        return Err(format!("preflop tree exceeded max_nodes limit ({}); reduce raises or sizings", cfg.max_nodes));
    }
    let n = cfg.positions.len();
    let all_mask = (1u16 << n) - 1;
    let live_mask = all_mask & !st.folded_mask;
    let live_count = live_mask.count_ones() as usize;

    // 1. Fold-win terminal.
    if live_count == 1 {
        let winner = live_mask.trailing_zeros() as usize;
        let mut invested = st.invested.clone();
        // Return uncalled excess to the sole winner so invested reflects net chips contested.
        let mut second_inv = 0.0f64;
        for (seat, &inv) in invested.iter().enumerate() {
            if seat != winner {
                second_inv = second_inv.max(inv);
            }
        }
        if invested[winner] > second_inv + 1e-9 {
            invested[winner] = second_inv;
        }
        let gross_pot_bb: f64 = invested.iter().sum::<f64>() + dead_ante.iter().sum::<f64>();
        let rake_amt = if cfg.no_flop_no_drop { 0.0 } else { cfg.rake.amount(gross_pot_bb) };
        let net_pot_bb = (gross_pot_bb - rake_amt).max(0.0);
        let id = nodes.len();
        nodes.push(PreflopNode {
            id,
            parent,
            incoming_action,
            invested,
            dead_ante: dead_ante.to_vec(),
            pot_bb: gross_pot_bb,
            kind: PreflopNodeKind::FoldWin { winner, gross_pot_bb, net_pot_bb },
        });
        return Ok(id);
    }

    // 2. Find the next live non-all-in seat who still needs to act.
    let next_actor = find_next_actor(cfg, &st, live_mask);
    let Some(actor) = next_actor else {
        // Round closed -> contested flop or all-in showdown leaf.
        let mut invested = st.invested.clone();
        let (side_pots, gross_pot_bb) = build_side_pots(&mut invested, dead_ante, live_mask, cfg.rake);
        let mut live_left: Vec<f64> = (0..n)
            .filter(|&s| (live_mask & (1u16 << s)) != 0)
            .map(|s| (cfg.stacks[s] - invested[s]).max(0.0))
            .collect();
        live_left.sort_by(|a, b| b.total_cmp(a));
        // Effective stack behind requires at least 2 live players with chips remaining.
        let effective_stack_behind_bb = if live_left.len() >= 2 { live_left[1] } else { 0.0 };
        let is_all_in = effective_stack_behind_bb <= 1e-9;
        let spr = if gross_pot_bb > 0.0 { effective_stack_behind_bb / gross_pot_bb } else { 0.0 };
        let id = nodes.len();
        nodes.push(PreflopNode {
            id,
            parent,
            incoming_action,
            invested,
            dead_ante: dead_ante.to_vec(),
            pot_bb: gross_pot_bb,
            kind: PreflopNodeKind::PotShare { live_mask, side_pots, effective_stack_behind_bb, spr, is_all_in },
        });
        if live_count == 2 && !is_all_in {
            heads_up_flop_leaves.push(id);
        }
        return Ok(id);
    };

    // 3. Generate legal actions for `actor`.
    let actions = legal_actions(cfg, &st, actor, live_mask);
    let id = nodes.len();
    let pot_bb: f64 = st.invested.iter().sum::<f64>() + dead_ante.iter().sum::<f64>();
    nodes.push(PreflopNode {
        id,
        parent,
        incoming_action,
        invested: st.invested.clone(),
        dead_ante: dead_ante.to_vec(),
        pot_bb,
        kind: PreflopNodeKind::Action { actor, actions: actions.clone(), children: Vec::new() },
    });
    action_nodes.push(id);

    let mut children = Vec::with_capacity(actions.len());
    for act in actions {
        let mut next = st.clone();
        next.to_act = (actor + 1) % n;
        match act {
            PreflopAction::Fold => {
                next.folded_mask |= 1u16 << actor;
                next.acted_mask |= 1u16 << actor;
            }
            PreflopAction::Check => {
                next.acted_mask |= 1u16 << actor;
            }
            PreflopAction::Call { to_bb } => {
                next.invested[actor] = to_bb;
                next.acted_mask |= 1u16 << actor;
            }
            PreflopAction::Raise { to_bb } | PreflopAction::AllIn { to_bb } => {
                next.invested[actor] = to_bb;
                if to_bb > next.current_bet + 1e-9 {
                    next.current_bet = to_bb;
                    next.raises = next.raises.saturating_add(1);
                    next.acted_mask = 1u16 << actor;
                } else {
                    next.acted_mask |= 1u16 << actor;
                }
            }
        }
        let child_id =
            build_node(cfg, dead_ante, next, Some(id), Some(act), nodes, action_nodes, heads_up_flop_leaves)?;
        children.push(child_id);
    }

    if let PreflopNodeKind::Action { children: ref mut c, .. } = nodes[id].kind {
        *c = children;
    }
    Ok(id)
}

fn find_next_actor(cfg: &PreflopTreeConfig, st: &BuildState, live_mask: u16) -> Option<usize> {
    let n = cfg.positions.len();
    // Count live seats with chips remaining behind.
    let mut non_allin_seats = 0usize;
    let mut sole_non_allin = 0usize;
    for seat in 0..n {
        if (live_mask & (1u16 << seat)) != 0 && cfg.stacks[seat] - st.invested[seat] > 1e-9 {
            non_allin_seats += 1;
            sole_non_allin = seat;
        }
    }
    // If zero live seats have chips left, round is closed.
    if non_allin_seats == 0 {
        return None;
    }
    // If only one live seat has chips left and they have already matched current_bet, nobody can
    // call any raise they make — round is closed.
    if non_allin_seats == 1 && st.invested[sole_non_allin] + 1e-9 >= st.current_bet {
        return None;
    }

    for offset in 0..n {
        let seat = (st.to_act + offset) % n;
        if (live_mask & (1u16 << seat)) == 0 {
            continue;
        }
        if cfg.stacks[seat] - st.invested[seat] <= 1e-9 {
            continue;
        }
        let needs_call = st.invested[seat] + 1e-9 < st.current_bet;
        let has_acted = (st.acted_mask & (1u16 << seat)) != 0;
        if needs_call || !has_acted {
            return Some(seat);
        }
    }
    None
}

fn legal_actions(cfg: &PreflopTreeConfig, st: &BuildState, actor: usize, live_mask: u16) -> Vec<PreflopAction> {
    let n = cfg.positions.len();
    let stack = cfg.stacks[actor];
    let inv = st.invested[actor];
    let left = (stack - inv).max(0.0);
    let to_call = (st.current_bet - inv).max(0.0);
    let mut actions = Vec::new();

    if to_call > 1e-9 {
        actions.push(PreflopAction::Fold);
        let call_to = (inv + to_call.min(left)).min(stack);
        // Allow calling if a raise has happened, OR if `limp` is enabled, OR if facing a live
        // straddle / blind where calling is the only non-all-in continuation when `open_raises`
        // is non-empty and `limp` is true.
        if st.raises > 0 || cfg.limp {
            actions.push(PreflopAction::Call { to_bb: call_to });
        }
    } else {
        actions.push(PreflopAction::Check);
    }

    // Can another live seat still put more chips in if we raise?
    let another_can_call = (0..n)
        .any(|seat| seat != actor && (live_mask & (1u16 << seat)) != 0 && cfg.stacks[seat] > st.current_bet + 1e-9);

    if another_can_call && left > to_call + 1e-9 {
        let mut raise_targets: Vec<f64> = Vec::new();
        let mut include_allin = cfg.add_allin;

        if st.raises < cfg.max_raises {
            let candidates: Vec<f64> = if st.raises == 0 {
                cfg.open_raises.clone()
            } else {
                cfg.raise_mults.iter().map(|&m| st.current_bet * m).collect()
            };
            let min_raise_to = (st.current_bet + 1.0).max(st.current_bet * 2.0 - 0.5);
            for target in candidates {
                if target <= st.current_bet + 1e-9 {
                    continue;
                }
                let target = target.max(min_raise_to.min(stack));
                let extra = target - inv;
                if target >= stack - 1e-9 || extra >= (cfg.allin_threshold / 100.0) * left - 1e-9 {
                    include_allin = true;
                } else {
                    raise_targets.push(target);
                }
            }
        }

        raise_targets.sort_by(|a, b| a.total_cmp(b));
        raise_targets.dedup_by(|a, b| (*a - *b).abs() <= 1e-6);
        for to_bb in raise_targets {
            actions.push(PreflopAction::Raise { to_bb });
        }
        if include_allin {
            actions.push(PreflopAction::AllIn { to_bb: stack });
        }
    }

    // Safety fallback: if no non-fold action exists and player can call, allow Call.
    if actions.len() == 1 && matches!(actions[0], PreflopAction::Fold) {
        let call_to = (inv + to_call.min(left)).min(stack);
        actions.push(PreflopAction::Call { to_bb: call_to });
    }

    actions
}

// ---------------------------------------------------------------------------
// Terminal payoff evaluator & DCFR + Best-Response solver
// ---------------------------------------------------------------------------

struct IcmContext {
    base_stacks: Vec<f64>,
    payouts: Vec<f64>,
    root_eq: Vec<f64>,
    scale: f64,
    n_table: usize,
}

impl IcmContext {
    fn from_config(cfg: &PreflopTreeConfig) -> Option<Self> {
        let t = cfg.tournament.as_ref()?;
        let n_table = cfg.positions.len();
        let mut base_stacks = cfg.stacks.clone();
        base_stacks.extend_from_slice(&t.field_stacks);
        let total_chips: f64 = base_stacks.iter().sum();
        let total_pool: f64 = t.payouts.iter().sum();
        let scale = total_chips / total_pool;
        let root_eq = icm::equity(&base_stacks, &t.payouts);
        Some(Self { base_stacks, payouts: t.payouts.clone(), root_eq, scale, n_table })
    }

    /// Net CSTE bb payoff for seat `seat` given final table stacks `final_table_stacks`.
    fn seat_delta(&self, seat: usize, final_table_stacks: &[f64]) -> f64 {
        let mut stacks = self.base_stacks.clone();
        stacks[..self.n_table].copy_from_slice(final_table_stacks);
        let eq = icm::equity(&stacks, &self.payouts);
        (eq[seat] - self.root_eq[seat]) * self.scale
    }
}

struct TreeEvaluator<'a> {
    tree: &'a PreflopTree,
    n: usize,
    postflop_rank: Vec<usize>,
    icm: Option<IcmContext>,
    bt: &'static BlockerTables,
}

impl<'a> TreeEvaluator<'a> {
    fn new(tree: &'a PreflopTree) -> Self {
        let n = tree.config.positions.len();
        let order = tree.config.postflop_order();
        let mut postflop_rank = vec![0usize; n];
        for (rank, &seat) in order.iter().enumerate() {
            postflop_rank[seat] = rank;
        }
        let icm = IcmContext::from_config(&tree.config);
        Self { tree, n, postflop_rank, icm, bt: blocker_tables() }
    }

    /// Computes unnormalized joint-weighted terminal utility vector `out[0..169]` for traverser
    /// seat `p` at terminal `node_id` given all seats' reach vectors (which include class priors).
    ///
    /// Specifically, `out[h]` is `E[payoff_p | hero_class = h, opponents reach node] * P(opponents reach node | hero_class = h) * prior(h)`.
    /// Summing `out[h]` over `h` gives seat `p`'s exact contribution to total expected value!
    fn terminal_values(
        &self,
        node_id: usize,
        p: usize,
        reaches: &[[f64; NUM_HAND_CLASSES]],
        out: &mut [f64; NUM_HAND_CLASSES],
    ) {
        let nd = &self.tree.nodes[node_id];
        let cfg = &self.tree.config;
        let invested_p = nd.invested[p] + nd.dead_ante[p];

        match &nd.kind {
            PreflopNodeKind::FoldWin { winner, net_pot_bb, .. } => {
                let net_payoff = if let Some(icm_ctx) = &self.icm {
                    let mut fin = cfg.stacks.clone();
                    for (s, fin_s) in fin.iter_mut().enumerate() {
                        *fin_s = (*fin_s - nd.invested[s] - nd.dead_ante[s]).max(0.0);
                    }
                    fin[*winner] += *net_pot_bb;
                    icm_ctx.seat_delta(p, &fin)
                } else if *winner == p {
                    *net_pot_bb - invested_p
                } else {
                    -invested_p
                };

                let mut opp_mass = [1.0f64; NUM_HAND_CLASSES];
                let mut tmp = [0.0f64; NUM_HAND_CLASSES];
                for (q, reach_q) in reaches.iter().enumerate() {
                    if q == p {
                        continue;
                    }
                    if cfg.card_removal {
                        conditioned_mass(reach_q, &mut tmp);
                        for h in 0..NUM_HAND_CLASSES {
                            opp_mass[h] *= tmp[h];
                        }
                    } else {
                        let m: f64 = reach_q.iter().sum();
                        for o in &mut opp_mass {
                            *o *= m;
                        }
                    }
                }
                for h in 0..NUM_HAND_CLASSES {
                    out[h] = self.bt.prior[h] * opp_mass[h] * net_payoff;
                }
            }

            PreflopNodeKind::PotShare { live_mask, side_pots, spr, is_all_in, .. } => {
                let is_live_p = (live_mask & (1u16 << p)) != 0;

                // Folded seat in a contested pot: chip payoff is simply `-invested_p` (under ICM,
                // depends on who wins the pot; we approximate with exact chip-loss baseline for
                // folded seats in multiway or exact winner average in heads-up).
                if !is_live_p && self.icm.is_none() {
                    let mut opp_mass = [1.0f64; NUM_HAND_CLASSES];
                    let mut tmp = [0.0f64; NUM_HAND_CLASSES];
                    for (q, reach_q) in reaches.iter().enumerate() {
                        if q == p {
                            continue;
                        }
                        if cfg.card_removal {
                            conditioned_mass(reach_q, &mut tmp);
                            for h in 0..NUM_HAND_CLASSES {
                                opp_mass[h] *= tmp[h];
                            }
                        } else {
                            let m: f64 = reach_q.iter().sum();
                            for o in &mut opp_mass {
                                *o *= m;
                            }
                        }
                    }
                    for h in 0..NUM_HAND_CLASSES {
                        out[h] = self.bt.prior[h] * opp_mass[h] * (-invested_p);
                    }
                    return;
                }

                // Fast exact heads-up path (2 live seats, single pot).
                if live_mask.count_ones() == 2 && side_pots.len() == 1 && is_live_p {
                    let other_mask = live_mask & !(1u16 << p);
                    let opp = other_mask.trailing_zeros() as usize;
                    let pot = &side_pots[0];
                    let oop = self.postflop_rank[p] < self.postflop_rank[opp];

                    // Folded opponents mass (all seats except p and opp).
                    let mut folded_mass = [1.0f64; NUM_HAND_CLASSES];
                    let mut tmp = [0.0f64; NUM_HAND_CLASSES];
                    for (q, reach_q) in reaches.iter().enumerate() {
                        if q == p || q == opp {
                            continue;
                        }
                        if cfg.card_removal {
                            conditioned_mass(reach_q, &mut tmp);
                            for h in 0..NUM_HAND_CLASSES {
                                folded_mass[h] *= tmp[h];
                            }
                        } else {
                            let m: f64 = reach_q.iter().sum();
                            for o in &mut folded_mass {
                                *o *= m;
                            }
                        }
                    }

                    // Precompute terminal outcome payoffs for win / lose / tie.
                    let (pay_win, pay_lose, pay_tie) = if let Some(icm_ctx) = &self.icm {
                        let mut base_fin = cfg.stacks.clone();
                        for (s, fin_s) in base_fin.iter_mut().enumerate() {
                            *fin_s = (*fin_s - nd.invested[s] - nd.dead_ante[s]).max(0.0);
                        }
                        let mut f_win = base_fin.clone();
                        f_win[p] += pot.net_bb;
                        let mut f_lose = base_fin.clone();
                        f_lose[opp] += pot.net_bb;
                        let mut f_tie = base_fin;
                        f_tie[p] += 0.5 * pot.net_bb;
                        f_tie[opp] += 0.5 * pot.net_bb;
                        (icm_ctx.seat_delta(p, &f_win), icm_ctx.seat_delta(p, &f_lose), icm_ctx.seat_delta(p, &f_tie))
                    } else {
                        (pot.net_bb - invested_p, -invested_p, 0.5 * pot.net_bb - invested_p)
                    };

                    let opp_reach = &reaches[opp];
                    for h in 0..NUM_HAND_CLASSES {
                        let row = h * NUM_HAND_CLASSES;
                        let mut sum = 0.0f64;
                        for (j, &rj) in opp_reach.iter().enumerate() {
                            if rj == 0.0 {
                                continue;
                            }
                            let w = if cfg.card_removal { self.bt.weight[row + j] } else { 1.0 };
                            if w == 0.0 {
                                continue;
                            }
                            let payoff = if *is_all_in {
                                let eq = allin_equity(h, j);
                                eq.win * pay_win + eq.lose * pay_lose + eq.tie * pay_tie
                            } else {
                                let share = continuation_share(h, j, oop, *spr, cfg.continuation);
                                share * pay_win + (1.0 - share) * pay_lose
                            };
                            sum += rj * w * payoff;
                        }
                        out[h] = self.bt.prior[h] * folded_mass[h] * sum;
                    }
                    return;
                }

                // General multiway / side-pot / folded-ICM path.
                self.multiway_pot_share(node_id, p, reaches, *live_mask, side_pots, *spr, *is_all_in, out);
            }

            PreflopNodeKind::Action { .. } => {
                unreachable!("terminal_values called on Action node {node_id}");
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn multiway_pot_share(
        &self,
        node_id: usize,
        p: usize,
        reaches: &[[f64; NUM_HAND_CLASSES]],
        live_mask: u16,
        side_pots: &[SidePot],
        spr: f64,
        is_all_in: bool,
        out: &mut [f64; NUM_HAND_CLASSES],
    ) {
        let nd = &self.tree.nodes[node_id];
        let cfg = &self.tree.config;
        let invested_p = nd.invested[p] + nd.dead_ante[p];

        // Compute opponent reach masses and normalized distributions per seat.
        let mut seat_mass = vec![[1.0f64; NUM_HAND_CLASSES]; self.n];
        let mut seat_norm = vec![[0.0f64; NUM_HAND_CLASSES]; self.n];
        let mut total_opp_mass = [1.0f64; NUM_HAND_CLASSES];

        for (q, reach_q) in reaches.iter().enumerate() {
            if q == p {
                continue;
            }
            let raw_mass: f64 = reach_q.iter().sum();
            if raw_mass <= 0.0 {
                out.fill(0.0);
                return;
            }
            for c in 0..NUM_HAND_CLASSES {
                seat_norm[q][c] = reach_q[c] / raw_mass;
            }
            if cfg.card_removal {
                conditioned_mass(reach_q, &mut seat_mass[q]);
                for h in 0..NUM_HAND_CLASSES {
                    total_opp_mass[h] *= seat_mass[q][h];
                }
            } else {
                seat_mass[q].fill(raw_mass);
                for o in &mut total_opp_mass {
                    *o *= raw_mass;
                }
            }
        }

        // Accumulate expected gross chips won by seat `p` across every eligible side pot.
        let mut gross_won = [0.0f64; NUM_HAND_CLASSES];
        let deck = CoupledDeck::shared();

        for pot in side_pots {
            if (pot.eligible_mask & (1u16 << p)) == 0 {
                continue;
            }
            let eligible_opps: Vec<usize> =
                (0..self.n).filter(|&q| q != p && (pot.eligible_mask & (1u16 << q)) != 0).collect();
            if eligible_opps.is_empty() {
                for g in &mut gross_won {
                    *g += pot.net_bb;
                }
            } else if eligible_opps.len() == 1 {
                let opp = eligible_opps[0];
                let oop = self.postflop_rank[p] < self.postflop_rank[opp];
                for (h, gw) in gross_won.iter_mut().enumerate() {
                    let mut eq_sum = 0.0f64;
                    for (j, &rj) in seat_norm[opp].iter().enumerate() {
                        if rj == 0.0 {
                            continue;
                        }
                        let share = if is_all_in {
                            allin_equity(h, j).equity()
                        } else {
                            continuation_share(h, j, oop, spr, cfg.continuation)
                        };
                        eq_sum += rj * share;
                    }
                    *gw += pot.net_bb * eq_sum;
                }
            } else {
                let opp_dists: Vec<[f64; NUM_HAND_CLASSES]> = eligible_opps.iter().map(|&q| seat_norm[q]).collect();
                let eqs = deck.equities(&opp_dists);
                for h in 0..NUM_HAND_CLASSES {
                    gross_won[h] += pot.net_bb * eqs[h];
                }
            }
        }

        if let Some(icm_ctx) = &self.icm {
            // Expected-winner ICM evaluation over live seats.
            let live_seats: Vec<usize> = (0..self.n).filter(|&s| (live_mask & (1u16 << s)) != 0).collect();
            let mut base_fin = cfg.stacks.clone();
            for (s, fin_s) in base_fin.iter_mut().enumerate() {
                *fin_s = (*fin_s - nd.invested[s] - nd.dead_ante[s]).max(0.0);
            }
            let total_net_pot: f64 = side_pots.iter().map(|sp| sp.net_bb).sum();
            let mut delta_if_win = vec![0.0f64; self.n];
            for &w in &live_seats {
                let mut fin = base_fin.clone();
                fin[w] += total_net_pot;
                delta_if_win[w] = icm_ctx.seat_delta(p, &fin);
            }
            let is_live_p = (live_mask & (1u16 << p)) != 0;
            let avg_other_win = {
                let others: Vec<usize> = live_seats.iter().copied().filter(|&s| s != p).collect();
                if others.is_empty() {
                    0.0
                } else {
                    others.iter().map(|&w| delta_if_win[w]).sum::<f64>() / others.len() as f64
                }
            };
            for h in 0..NUM_HAND_CLASSES {
                let win_prob =
                    if is_live_p && total_net_pot > 0.0 { (gross_won[h] / total_net_pot).clamp(0.0, 1.0) } else { 0.0 };
                let ev = win_prob * delta_if_win[p] + (1.0 - win_prob) * avg_other_win;
                out[h] = self.bt.prior[h] * total_opp_mass[h] * ev;
            }
        } else {
            for h in 0..NUM_HAND_CLASSES {
                let net = gross_won[h] - invested_p;
                out[h] = self.bt.prior[h] * total_opp_mass[h] * net;
            }
        }
    }
}

/// Independent exact best-response audit for a [`PreflopTree`] strategy profile.
///
/// Computes each seat's expected value under the profile and exact unilateral best-response
/// gain against the configured model payoffs.
pub fn preflop_tree_best_response(tree: &PreflopTree, strategies: &[Vec<f64>]) -> Result<PreflopTreeReport, String> {
    if strategies.len() != tree.action_nodes.len() {
        return Err(format!(
            "strategies length ({}) must match action_nodes ({})",
            strategies.len(),
            tree.action_nodes.len()
        ));
    }
    let n = tree.config.positions.len();
    let eval = TreeEvaluator::new(tree);
    let mut node_to_action_idx = vec![usize::MAX; tree.nodes.len()];
    for (idx, &node_id) in tree.action_nodes.iter().enumerate() {
        node_to_action_idx[node_id] = idx;
    }

    let init_reaches = vec![eval.bt.prior; n];
    let mut ev_by_seat = vec![0.0f64; n];
    let mut gain_by_seat = vec![0.0f64; n];

    for p in 0..n {
        let mut reaches = init_reaches.clone();
        let ev_vec = eval_profile_rec(&eval, &node_to_action_idx, strategies, 0, p, &mut reaches, false);
        let mut reaches_br = init_reaches.clone();
        let br_vec = eval_profile_rec(&eval, &node_to_action_idx, strategies, 0, p, &mut reaches_br, true);
        let ev_p: f64 = ev_vec.iter().sum();
        let br_p: f64 = br_vec.iter().sum();
        ev_by_seat[p] = ev_p;
        gain_by_seat[p] = (br_p - ev_p).max(0.0);
    }

    let zero_sum = n == 2 && tree.config.tournament.is_none() && tree.config.rake.percent == 0.0;
    let nash_conv_bb: f64 = gain_by_seat.iter().sum();
    let exploitability_bb = if zero_sum { Some(0.5 * nash_conv_bb) } else { None };
    let primary_gap = exploitability_bb.unwrap_or(nash_conv_bb);
    let gap_pct_of_pot = (primary_gap / tree.config.starting_pot()) * 100.0;

    Ok(PreflopTreeReport { zero_sum, ev_by_seat, gain_by_seat, nash_conv_bb, exploitability_bb, gap_pct_of_pot })
}

fn eval_profile_rec(
    eval: &TreeEvaluator<'_>,
    node_to_action_idx: &[usize],
    strategies: &[Vec<f64>],
    node_id: usize,
    p: usize,
    reaches: &mut [[f64; NUM_HAND_CLASSES]],
    best_response: bool,
) -> [f64; NUM_HAND_CLASSES] {
    let nd = &eval.tree.nodes[node_id];
    match &nd.kind {
        PreflopNodeKind::FoldWin { .. } | PreflopNodeKind::PotShare { .. } => {
            let mut out = [0.0f64; NUM_HAND_CLASSES];
            eval.terminal_values(node_id, p, reaches, &mut out);
            out
        }
        PreflopNodeKind::Action { actor, actions, children } => {
            let a_idx = node_to_action_idx[node_id];
            let strat = &strategies[a_idx];
            let num_a = actions.len();

            if *actor == p {
                let mut out =
                    if best_response { [f64::NEG_INFINITY; NUM_HAND_CLASSES] } else { [0.0f64; NUM_HAND_CLASSES] };
                for (a, &child) in children.iter().enumerate() {
                    let child_vals =
                        eval_profile_rec(eval, node_to_action_idx, strategies, child, p, reaches, best_response);
                    if best_response {
                        for h in 0..NUM_HAND_CLASSES {
                            if child_vals[h] > out[h] {
                                out[h] = child_vals[h];
                            }
                        }
                    } else {
                        let base = a * NUM_HAND_CLASSES;
                        for h in 0..NUM_HAND_CLASSES {
                            out[h] += strat[base + h] * child_vals[h];
                        }
                    }
                }
                out
            } else {
                let saved = reaches[*actor];
                let mut out = [0.0f64; NUM_HAND_CLASSES];
                for (a, &child) in children.iter().enumerate() {
                    let base = a * NUM_HAND_CLASSES;
                    let mut has_mass = false;
                    for h in 0..NUM_HAND_CLASSES {
                        let r = saved[h] * strat[base + h];
                        reaches[*actor][h] = r;
                        if r > 0.0 {
                            has_mass = true;
                        }
                    }
                    if !has_mass {
                        continue;
                    }
                    let child_vals =
                        eval_profile_rec(eval, node_to_action_idx, strategies, child, p, reaches, best_response);
                    for h in 0..NUM_HAND_CLASSES {
                        out[h] += child_vals[h];
                    }
                }
                reaches[*actor] = saved;
                let _ = num_a;
                out
            }
        }
    }
}

/// Solves a 2–9 seat preflop tree with deterministic `f64` Discounted CFR (`alpha = 1.5`,
/// `beta = 0.0`, `gamma = 2.0`), alternating across seats, and audits convergence via
/// [`preflop_tree_best_response`].
pub fn solve_preflop_tree(
    cfg: &PreflopTreeConfig,
    max_iterations: u64,
    target_gap_bb: f64,
) -> Result<PreflopTreeSolution, String> {
    let tree = build_preflop_tree(cfg)?;
    let n = cfg.positions.len();
    let num_action_nodes = tree.action_nodes.len();
    let eval = TreeEvaluator::new(&tree);

    let mut node_to_action_idx = vec![usize::MAX; tree.nodes.len()];
    let mut action_counts = Vec::with_capacity(num_action_nodes);
    let mut reg_sum: Vec<Vec<f64>> = Vec::with_capacity(num_action_nodes);
    let mut strat_sum: Vec<Vec<f64>> = Vec::with_capacity(num_action_nodes);
    let mut cur_strat: Vec<Vec<f64>> = Vec::with_capacity(num_action_nodes);

    for (idx, &node_id) in tree.action_nodes.iter().enumerate() {
        node_to_action_idx[node_id] = idx;
        let num_a = match &tree.nodes[node_id].kind {
            PreflopNodeKind::Action { actions, .. } => actions.len(),
            _ => unreachable!(),
        };
        action_counts.push(num_a);
        reg_sum.push(vec![0.0f64; num_a * NUM_HAND_CLASSES]);
        strat_sum.push(vec![0.0f64; num_a * NUM_HAND_CLASSES]);
        cur_strat.push(vec![1.0 / num_a as f64; num_a * NUM_HAND_CLASSES]);
    }

    let init_reaches = vec![eval.bt.prior; n];
    let check_every = 50u64;
    let mut iters_done = 0u64;

    for iter in 1..=max_iterations {
        iters_done = iter;
        let t = iter as f64;
        let d_pos = t.powf(1.5) / (t.powf(1.5) + 1.0);
        let d_avg = (t / (t + 1.0)).powi(2);

        for p in 0..n {
            // Update current strategy from positive regrets for all of seat `p`'s nodes.
            for (idx, &node_id) in tree.action_nodes.iter().enumerate() {
                if let PreflopNodeKind::Action { actor, .. } = tree.nodes[node_id].kind {
                    if actor == p {
                        regret_matching(action_counts[idx], &reg_sum[idx], &mut cur_strat[idx]);
                    }
                }
            }

            let mut reaches = init_reaches.clone();
            dcfr_traverse(&eval, &node_to_action_idx, &cur_strat, &mut reg_sum, &mut strat_sum, 0, p, &mut reaches);

            // Apply DCFR discounting to seat `p`'s regrets and strategy sums.
            for (idx, &node_id) in tree.action_nodes.iter().enumerate() {
                if let PreflopNodeKind::Action { actor, .. } = tree.nodes[node_id].kind {
                    if actor == p {
                        for r in &mut reg_sum[idx] {
                            if *r > 0.0 {
                                *r *= d_pos;
                            } else {
                                *r = 0.0; // beta = 0 (CFR+/DCFR floor)
                            }
                        }
                        for s in &mut strat_sum[idx] {
                            *s *= d_avg;
                        }
                    }
                }
            }
        }

        if target_gap_bb > 0.0 && (iter % check_every == 0 || iter == max_iterations) {
            let avg = normalize_strategies(&action_counts, &strat_sum);
            let rep = preflop_tree_best_response(&tree, &avg)?;
            let gap = rep.exploitability_bb.unwrap_or(rep.nash_conv_bb);
            if gap <= target_gap_bb {
                break;
            }
        }
    }

    let strategies = normalize_strategies(&action_counts, &strat_sum);
    let report = preflop_tree_best_response(&tree, &strategies)?;
    let assumptions = build_assumptions(&tree, &report);

    Ok(PreflopTreeSolution { tree, strategies, iterations: iters_done, report, assumptions })
}

fn regret_matching(num_a: usize, reg: &[f64], out: &mut [f64]) {
    let uniform = 1.0 / num_a as f64;
    for h in 0..NUM_HAND_CLASSES {
        let mut sum = 0.0f64;
        for a in 0..num_a {
            let r = reg[a * NUM_HAND_CLASSES + h];
            if r > 0.0 {
                sum += r;
            }
        }
        if sum > 0.0 {
            let inv = 1.0 / sum;
            for a in 0..num_a {
                let r = reg[a * NUM_HAND_CLASSES + h];
                out[a * NUM_HAND_CLASSES + h] = if r > 0.0 { r * inv } else { 0.0 };
            }
        } else {
            for a in 0..num_a {
                out[a * NUM_HAND_CLASSES + h] = uniform;
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn dcfr_traverse(
    eval: &TreeEvaluator<'_>,
    node_to_action_idx: &[usize],
    cur_strat: &[Vec<f64>],
    reg_sum: &mut [Vec<f64>],
    strat_sum: &mut [Vec<f64>],
    node_id: usize,
    p: usize,
    reaches: &mut [[f64; NUM_HAND_CLASSES]],
) -> [f64; NUM_HAND_CLASSES] {
    let nd = &eval.tree.nodes[node_id];
    match &nd.kind {
        PreflopNodeKind::FoldWin { .. } | PreflopNodeKind::PotShare { .. } => {
            let mut out = [0.0f64; NUM_HAND_CLASSES];
            eval.terminal_values(node_id, p, reaches, &mut out);
            out
        }
        PreflopNodeKind::Action { actor, actions, children } => {
            let a_idx = node_to_action_idx[node_id];
            let num_a = actions.len();

            if *actor == p {
                let mut child_vals: Vec<[f64; NUM_HAND_CLASSES]> = Vec::with_capacity(num_a);
                let mut node_ev = [0.0f64; NUM_HAND_CLASSES];
                let saved_p = reaches[p];

                for (a, &child) in children.iter().enumerate() {
                    let base = a * NUM_HAND_CLASSES;
                    for h in 0..NUM_HAND_CLASSES {
                        reaches[p][h] = saved_p[h] * cur_strat[a_idx][base + h];
                    }
                    let cv = dcfr_traverse(eval, node_to_action_idx, cur_strat, reg_sum, strat_sum, child, p, reaches);
                    for h in 0..NUM_HAND_CLASSES {
                        node_ev[h] += cur_strat[a_idx][base + h] * cv[h];
                    }
                    child_vals.push(cv);
                }
                reaches[p] = saved_p;

                let reg = &mut reg_sum[a_idx];
                let ssum = &mut strat_sum[a_idx];
                let strat = &cur_strat[a_idx];
                for (a, cv) in child_vals.iter().enumerate() {
                    let base = a * NUM_HAND_CLASSES;
                    for h in 0..NUM_HAND_CLASSES {
                        reg[base + h] += cv[h] - node_ev[h];
                        // Weight strategy average by player's own reach probability (excluding prior
                        // constant which cancels on normalization).
                        ssum[base + h] += saved_p[h] * strat[base + h];
                    }
                }
                node_ev
            } else {
                let saved = reaches[*actor];
                let mut out = [0.0f64; NUM_HAND_CLASSES];
                for (a, &child) in children.iter().enumerate() {
                    let base = a * NUM_HAND_CLASSES;
                    let mut has_mass = false;
                    for h in 0..NUM_HAND_CLASSES {
                        let r = saved[h] * cur_strat[a_idx][base + h];
                        reaches[*actor][h] = r;
                        if r > 0.0 {
                            has_mass = true;
                        }
                    }
                    if !has_mass {
                        continue;
                    }
                    let cv = dcfr_traverse(eval, node_to_action_idx, cur_strat, reg_sum, strat_sum, child, p, reaches);
                    for h in 0..NUM_HAND_CLASSES {
                        out[h] += cv[h];
                    }
                }
                reaches[*actor] = saved;
                out
            }
        }
    }
}

fn normalize_strategies(action_counts: &[usize], strat_sum: &[Vec<f64>]) -> Vec<Vec<f64>> {
    action_counts
        .iter()
        .zip(strat_sum.iter())
        .map(|(&num_a, ssum)| {
            let mut avg = vec![0.0f64; num_a * NUM_HAND_CLASSES];
            let uniform = 1.0 / num_a as f64;
            for h in 0..NUM_HAND_CLASSES {
                let mut sum = 0.0f64;
                for a in 0..num_a {
                    sum += ssum[a * NUM_HAND_CLASSES + h];
                }
                if sum > 0.0 {
                    let inv = 1.0 / sum;
                    for a in 0..num_a {
                        avg[a * NUM_HAND_CLASSES + h] = ssum[a * NUM_HAND_CLASSES + h] * inv;
                    }
                } else {
                    for a in 0..num_a {
                        avg[a * NUM_HAND_CLASSES + h] = uniform;
                    }
                }
            }
            avg
        })
        .collect()
}

fn build_assumptions(tree: &PreflopTree, report: &PreflopTreeReport) -> ModelAssumptions {
    let cfg = &tree.config;
    let n = cfg.positions.len();
    let all_in_only = tree.nodes.iter().all(|nd| match &nd.kind {
        PreflopNodeKind::PotShare { is_all_in, .. } => *is_all_in,
        _ => true,
    });
    let exact_card_removal = cfg.card_removal && n == 2;
    let mut notes = Vec::new();
    if all_in_only {
        notes.push(
            "All contested leaves are all-in: terminal payoffs use exact 5-card showdown equity (zero postflop continuation approximation)."
                .to_string(),
        );
    } else {
        notes.push(format!(
            "Non-all-in flop leaves (SPR > 0) are priced with continuation model '{}' (postflop betting is modeled, not solved).",
            cfg.continuation.label()
        ));
    }
    if cfg.card_removal {
        if n == 2 {
            notes.push(
                "Card removal is exact at the 169-class level via exact compatible-combo probabilities.".to_string(),
            );
        } else {
            notes.push(
                "3+ seat card removal conditions each opponent on the traverser's two cards; cross-opponent blocking is ignored."
                    .to_string(),
            );
        }
    } else {
        notes.push("Card removal is disabled (independent 169-class deals).".to_string());
    }
    if n >= 3 {
        notes.push(
            "3+ live-player showdowns use a deterministic 1,024-sample coupled-deck rank approximation (pot-conserving, not exact multiway card removal or multiway postflop play)."
                .to_string(),
        );
    }
    if cfg.rake.percent > 0.0 && !all_in_only {
        notes.push(
            "Cash rake is deducted on the starting flop pot only; additional rake generated by postflop betting is not modeled."
                .to_string(),
        );
    }
    if !report.zero_sum {
        notes.push(
            "Game is general-sum (multiway, raked, or Tournament ICM): convergence is reported as NashConv (sum of per-seat unilateral gains), not zero-sum exploitability."
                .to_string(),
        );
    }
    ModelAssumptions {
        continuation_model: cfg.continuation.label().to_string(),
        all_in_only,
        exact_card_removal,
        zero_sum: report.zero_sum,
        notes,
    }
}

impl PreflopTreeSolution {
    /// Extracts an exact [`FlopLeafHandoff`] for a heads-up non-all-in flop leaf `node_id` so the
    /// user can send exact ranges, pot, effective stack, rake, and ICM payouts straight into
    /// the postflop solver.
    pub fn export_flop_leaf(&self, node_id: usize, min_freq: f64) -> Result<FlopLeafHandoff, String> {
        let nd = self.tree.nodes.get(node_id).ok_or_else(|| format!("node_id {node_id} out of bounds"))?;
        let (live_mask, effective_stack_bb, spr, is_all_in) = match &nd.kind {
            PreflopNodeKind::PotShare { live_mask, effective_stack_behind_bb, spr, is_all_in, .. } => {
                (*live_mask, *effective_stack_behind_bb, *spr, *is_all_in)
            }
            _ => return Err(format!("node {node_id} is not a contested flop leaf")),
        };
        if live_mask.count_ones() != 2 {
            return Err(format!(
                "postflop setup requires a heads-up flop leaf (2 live seats), got {}",
                live_mask.count_ones()
            ));
        }
        if is_all_in || effective_stack_bb <= 1e-9 {
            return Err("selected leaf is all-in with zero effective stack behind".to_string());
        }

        let cfg = &self.tree.config;
        let order = cfg.postflop_order();
        let live_ordered: Vec<usize> = order.into_iter().filter(|&s| (live_mask & (1u16 << s)) != 0).collect();
        let oop_seat = live_ordered[0];
        let ip_seat = live_ordered[1];

        // Trace path from root to `node_id` to accumulate exact per-class action reaches.
        let mut path: Vec<(usize, PreflopAction)> = Vec::new();
        let mut cur = node_id;
        while let Some(parent) = self.tree.nodes[cur].parent {
            let act = self.tree.nodes[cur]
                .incoming_action
                .ok_or_else(|| "missing incoming action on non-root node".to_string())?;
            path.push((parent, act));
            cur = parent;
        }
        path.reverse();

        let mut node_to_action_idx = vec![usize::MAX; self.tree.nodes.len()];
        for (idx, &nid) in self.tree.action_nodes.iter().enumerate() {
            node_to_action_idx[nid] = idx;
        }

        let n = cfg.positions.len();
        let mut seat_weights = vec![[1.0f64; NUM_HAND_CLASSES]; n];
        let mut action_line = Vec::with_capacity(path.len());

        for (parent_id, act) in path {
            let pnode = &self.tree.nodes[parent_id];
            if let PreflopNodeKind::Action { actor, actions, .. } = &pnode.kind {
                let a_pos = actions
                    .iter()
                    .position(|a| a == &act)
                    .ok_or_else(|| "action mismatch while tracing path".to_string())?;
                let strat = &self.strategies[node_to_action_idx[parent_id]];
                let base = a_pos * NUM_HAND_CLASSES;
                for h in 0..NUM_HAND_CLASSES {
                    seat_weights[*actor][h] *= strat[base + h];
                }
                action_line.push(format!("{} {}", cfg.positions[*actor], act.label()));
            }
        }

        // Evaluate modeled continuation pot share using exact leaf weights.
        let leaf_eval = evaluate_heads_up_leaf(
            &seat_weights[oop_seat],
            &seat_weights[ip_seat],
            nd.pot_bb,
            effective_stack_bb,
            cfg.rake,
            cfg.continuation,
        )?;

        let oop_range = format_class_range(&seat_weights[oop_seat], min_freq);
        let ip_range = format_class_range(&seat_weights[ip_seat], min_freq);
        if oop_range.is_empty() || ip_range.is_empty() {
            return Err("one or both seats have zero reaching frequency at this flop leaf".to_string());
        }

        let tournament = cfg.tournament.as_ref().map(|t| {
            let mut stacks: Vec<f64> =
                (0..n).map(|s| (cfg.stacks[s] - nd.invested[s] - nd.dead_ante[s]).max(0.0)).collect();
            stacks.extend_from_slice(&t.field_stacks);
            Tournament { stacks, payouts: t.payouts.clone(), seats: [oop_seat, ip_seat] }
        });

        Ok(FlopLeafHandoff {
            node_id,
            action_line,
            oop_seat,
            ip_seat,
            oop_position: cfg.positions[oop_seat].clone(),
            ip_position: cfg.positions[ip_seat].clone(),
            oop_class_weights: seat_weights[oop_seat].to_vec(),
            ip_class_weights: seat_weights[ip_seat].to_vec(),
            oop_range,
            ip_range,
            starting_pot_bb: nd.pot_bb,
            effective_stack_bb,
            spr,
            rake: cfg.rake,
            tournament,
            modeled_pot_share_bb: [leaf_eval.oop_ev_bb, leaf_eval.ip_ev_bb],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preflop::{solve_push_fold, PushFoldConfig};

    #[test]
    fn conditioned_mass_of_full_range_is_exactly_one() {
        let bt = blocker_tables();
        let mut out = [0.0f64; NUM_HAND_CLASSES];
        conditioned_mass(&bt.prior, &mut out);
        for (h, &v) in out.iter().enumerate() {
            assert!((v - 1.0).abs() < 1e-12, "class {h} conditioned mass was {v}");
        }
    }

    #[test]
    fn continuation_share_is_strictly_pot_conserving() {
        let models = [
            ContinuationModel::Raw,
            ContinuationModel::StaticPositional { ip_advantage: 0.08, spr_cap: 8.0 },
            ContinuationModel::PlayabilityBalanced { ip_advantage: 0.08, spr_cap: 8.0 },
        ];
        for m in models {
            for spr in [0.0, 1.5, 4.0, 12.0] {
                for h in [0, 1, 13, 42, 95, 168] {
                    for j in [0, 2, 14, 70, 168] {
                        let oop = continuation_share(h, j, true, spr, m);
                        let ip = continuation_share(j, h, false, spr, m);
                        assert!(
                            (oop + ip - 1.0).abs() < 1e-12,
                            "model {:?} spr {spr} ({h},{j}): oop {oop} + ip {ip} != 1",
                            m
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn two_player_push_fold_tree_matches_exact_push_fold_solver() {
        let pf_cfg = PushFoldConfig::chip_ev(10.0);
        let exact = solve_push_fold(&pf_cfg, 10_000, 1e-6).unwrap();

        let tree_cfg = PreflopTreeConfig {
            open_raises: vec![],
            raise_mults: vec![],
            max_raises: 1,
            add_allin: true,
            limp: false,
            ..PreflopTreeConfig::heads_up(10.0, vec![], vec![])
        };
        let solved = solve_preflop_tree(&tree_cfg, 3_000, 1e-4).unwrap();
        assert!(solved.assumptions.all_in_only);
        assert!(solved.assumptions.exact_card_removal);
        assert!(solved.report.zero_sum);
        assert!(
            solved.report.exploitability_bb.unwrap() < 0.002,
            "exploitability too high: {:?}",
            solved.report.exploitability_bb
        );
        // Root EV must match exact push/fold EV within 0.005 bb.
        assert!(
            (solved.report.ev_by_seat[0] - exact.report.ev[0]).abs() < 0.005,
            "tree SB EV {} vs exact {}",
            solved.report.ev_by_seat[0],
            exact.report.ev[0]
        );
        assert!(
            (solved.report.ev_by_seat[1] - exact.report.ev[1]).abs() < 0.005,
            "tree BB EV {} vs exact {}",
            solved.report.ev_by_seat[1],
            exact.report.ev[1]
        );
    }

    #[test]
    fn three_player_unequal_stacks_side_pots_and_icm_converge() {
        let mut cfg = PreflopTreeConfig::table(3, 15.0, vec![], vec![]);
        cfg.stacks = vec![20.0, 10.0, 15.0];
        cfg.ante = 0.125;
        cfg.bb_ante = 0.5;
        cfg.add_allin = true;
        cfg.tournament = Some(PreflopTournament { payouts: vec![65.0, 35.0], field_stacks: vec![25.0] });
        let solved = solve_preflop_tree(&cfg, 800, 0.01).unwrap();
        assert!(!solved.report.zero_sum);
        assert!(solved.report.exploitability_bb.is_none());
        assert!(
            solved.report.nash_conv_bb < 0.05,
            "3-way ICM NashConv did not converge: {}",
            solved.report.nash_conv_bb
        );
        // Verify at least one side-pot leaf was generated by the unequal stacks.
        let has_side_pots = solved
            .tree
            .nodes
            .iter()
            .any(|nd| matches!(&nd.kind, PreflopNodeKind::PotShare { side_pots, .. } if side_pots.len() >= 2));
        assert!(has_side_pots, "expected unequal stacks to produce multi-tier side pots");
    }

    #[test]
    fn straddle_and_deeper_stack_flop_leaf_handoff_work() {
        let mut cfg = PreflopTreeConfig::table(3, 50.0, vec![2.5], vec![3.0]);
        cfg.posts = vec![2.0, 0.5, 1.0]; // BTN/seat 0 live straddle
        cfg.first_to_act = Some(1); // SB acts first facing 2bb straddle
        cfg.max_raises = 2;
        cfg.add_allin = false;
        cfg.rake = Rake { percent: 5.0, cap: 3.0 };

        let solved = solve_preflop_tree(&cfg, 400, 0.01).unwrap();
        assert!(!solved.tree.heads_up_flop_leaves.is_empty());
        let leaf_id = solved.tree.heads_up_flop_leaves[0];
        let handoff = solved.export_flop_leaf(leaf_id, 0.01).unwrap();
        assert!(handoff.starting_pot_bb > 0.0);
        assert!(handoff.effective_stack_bb > 0.0);
        assert!(!handoff.oop_range.is_empty());
        assert!(!handoff.ip_range.is_empty());
        assert_eq!(handoff.rake, cfg.rake);
    }

    #[test]
    fn coupled_deck_multiway_equities_conserve_pot() {
        let deck = CoupledDeck::shared();
        let bt = blocker_tables();
        let opps = [bt.prior, bt.prior];
        let eq = deck.equities(&opps);
        let mean: f64 = (0..NUM_HAND_CLASSES).map(|h| bt.prior[h] * eq[h]).sum();
        assert!((mean - 1.0 / 3.0).abs() < 1e-6, "symmetric 3-way random equity must be 1/3, got {mean}");
    }
}
