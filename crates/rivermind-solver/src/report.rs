//! Per-flop metric extraction and weighted multi-flop aggregation for Aggregate Flop Reports.
//!
//! Every flop in a report is solved independently within the single-solve memory budget,
//! then reduced immediately to a compact [`FlopReportMetrics`] summary covering root (`""`)
//! and configured shared flop-street decision lines (`"check"`, `"check,bet:33"`, …).
//!
//! # Weighting invariants
//! - Within each flop node, EV, equity, and EQR averages weight every live combo strictly by
//!   `combo_ev_weights` (`reach * compatible_opponent_mass`), never bare reach (`AGENTS.md` §8).
//! - Undefined values (zero compatible opponent mass, or EQR under Tournament ICM) serialize
//!   as `None` (`null`), never `0.0`.
//! - Across flops, each flop's contribution at line `L` is weighted by
//!   `flop.weight * reach_fraction(L | flop)`, where `reach_fraction = pair_mass(L) / pair_mass(root)`.
//!   At root (`""`), `reach_fraction == 1.0`, reproducing the exact canonical subset weights;
//!   at deeper shared lines (`"check"`, `"check,bet:33"`), flops are Bayes-weighted by how
//!   often the line actually occurs on each board.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::cards::RANK_CHARS;
use crate::query::{
    action_kind_str, action_label_text, action_percent, action_short_code, grid_cell_index, grid_cell_label,
    resolve_line, SolutionView,
};
use crate::subsets::{Connectedness, FlopTexture, PairingTexture, SuitTexture};
use crate::tree::{Action, ActionLabel, GameTree, NodeKind, Street};

/// Default maximum number of shared flop-street decision nodes captured per flop when the
/// caller does not supply an explicit `lines` list.
pub const DEFAULT_MAX_REPORT_LINES: usize = 24;

/// Formats one action into the percent-based canonical line token understood by
/// [`crate::query::resolve_line`] (`"check"`, `"bet:33"`, `"raise:75"`, `"call"`, `"fold"`, `"allin"`).
pub fn action_line_token(tree: &GameTree, node: u32, player: u8, actions: &[Action], action: &Action) -> String {
    match action.label {
        ActionLabel::Fold => "fold".to_string(),
        ActionLabel::Check => "check".to_string(),
        ActionLabel::Call => "call".to_string(),
        ActionLabel::AllIn => "allin".to_string(),
        ActionLabel::Bet(_) => {
            let pct = action_percent(tree, node, player, actions, action).unwrap_or(0.0).round() as i64;
            format!("bet:{pct}")
        }
        ActionLabel::Raise(_) => {
            let pct = action_percent(tree, node, player, actions, action).unwrap_or(0.0).round() as i64;
            format!("raise:{pct}")
        }
    }
}

/// Discovers shared flop-street decision lines in BFS order starting from root (`""`),
/// never crossing a turn chance node, capped at `max_nodes` entries.
pub fn discover_flop_lines(tree: &GameTree, max_nodes: usize) -> Vec<String> {
    if max_nodes == 0 {
        return Vec::new();
    }
    let root = tree.root();
    if tree.node(root).street != Street::Flop {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut queue = VecDeque::new();
    queue.push_back((root, String::new()));

    while let Some((node_id, line)) = queue.pop_front() {
        let node = tree.node(node_id);
        if node.street != Street::Flop {
            continue;
        }
        let NodeKind::Decision { player, actions } = &node.kind else {
            continue;
        };
        lines.push(line.clone());
        if lines.len() >= max_nodes {
            break;
        }
        for act in actions {
            let child = tree.node(act.child);
            if child.street == Street::Flop && matches!(child.kind, NodeKind::Decision { .. }) {
                let tok = action_line_token(tree, node_id, *player, actions, act);
                let next_line = if line.is_empty() { tok } else { format!("{line},{tok}") };
                queue.push_back((act.child, next_line));
            }
        }
    }
    lines
}

/// One action's summary at a flop decision node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlopActionMetric {
    /// Stable short action code (e.g. `"check"`, `"bet:33"`, `"allin"`).
    pub code: String,
    /// Human-readable action label (e.g. `"Bet 33%"`, `"Check"`).
    pub label: String,
    /// Action category string (`"fold"`, `"check"`, `"call"`, `"bet"`, `"raise"`, `"allin"`).
    pub kind: String,
    /// Bet/raise size as a percentage of pot, when applicable.
    pub percent: Option<f64>,
    /// Reach-weighted action frequency in `[0, 1]`.
    pub frequency: f32,
}

/// Per-169-hand-class summary for the acting player at a flop decision node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlopHandClassMetric {
    /// Canonical 13×13 index (`row * 13 + col` in `0..169`, `0 = AA`, `168 = 22`).
    pub cell: u8,
    /// Total live reach weight of combos in this hand class.
    pub reach: f32,
    /// Sum of `combo_ev_weights` (`reach * compatible_mass`) over live combos in this cell.
    pub ev_weight: f32,
    /// Weighted average EV (`None` when compatible opponent mass is zero).
    pub ev: Option<f32>,
    /// Weighted average showdown equity in `[0, 1]` (`None` when compatible mass is zero).
    pub equity: Option<f32>,
    /// Weighted average equity realization (`None` for ICM or zero equity).
    pub eqr: Option<f32>,
    /// Reach-weighted frequency per action in node action order.
    pub action_freqs: Vec<f32>,
}

/// Extracted metrics for one shared flop-street decision node on one solved flop.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlopNodeMetrics {
    /// Canonical action line string leading to this decision node (`""` for root).
    pub line: String,
    /// Node index inside this flop's game tree.
    pub node_id: u32,
    /// Acting player (`0` = OOP, `1` = IP).
    pub player: u8,
    /// Pot size at this decision node.
    pub pot: f64,
    /// Chips already invested by `[OOP, IP]` on the path to this node.
    pub stake_in: [f32; 2],
    /// Compatible pair mass (`sum(reach[i] * compatible_mass[i])`) at this node.
    pub pair_mass: f64,
    /// Acting player's total reach at this node.
    pub acting_reach: f64,
    /// Reach-weighted per-action summary for the acting player.
    pub actions: Vec<FlopActionMetric>,
    /// OOP range EV at this node (`None` if zero compatible pair mass).
    pub oop_ev: Option<f32>,
    /// IP range EV at this node (`None` if zero compatible pair mass).
    pub ip_ev: Option<f32>,
    /// OOP range showdown equity at this node.
    pub oop_equity: Option<f32>,
    /// IP range showdown equity at this node.
    pub ip_equity: Option<f32>,
    /// OOP range equity realization at this node (`None` for ICM).
    pub oop_eqr: Option<f32>,
    /// IP range equity realization at this node (`None` for ICM).
    pub ip_eqr: Option<f32>,
    /// Live 169-grid hand-class aggregates for the acting player (`reach > 0`).
    pub hand_classes: Vec<FlopHandClassMetric>,
}

/// Compact per-flop summary persisted in PostgreSQL (`report_flops.metrics`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FlopReportMetrics {
    /// Space-separated canonical flop board string (e.g. `"Ac Kd 7h"`).
    pub board: String,
    /// Payoff unit (`"chips"` for ChipEV, `"cste"` for Tournament ICM).
    pub payoff_unit: String,
    /// Starting pot size.
    pub starting_pot: f64,
    /// Effective stack size behind at the start of the flop.
    pub effective_stack: f64,
    /// Total CFR iterations completed for this flop.
    pub iterations: u64,
    /// Measured exploitability (ChipEV) or NashConv (ICM) in `payoff_unit`.
    pub exploitability_chips: f32,
    /// Measured exploitability or NashConv as a percentage of starting pot.
    pub exploitability_pct_of_pot: f32,
    /// Per-player unilateral best-response gain `[OOP, IP]`.
    pub gain: [f32; 2],
    /// Root zero-sum EVs `[OOP, IP]`.
    pub root_evs: [f32; 2],
    /// Extracted metrics for every tracked shared flop-street decision node.
    pub nodes: Vec<FlopNodeMetrics>,
}

fn finite_opt(v: f32) -> Option<f32> {
    v.is_finite().then_some(v)
}

fn compute_eqr(ev: Option<f32>, eq: Option<f32>, stake_in: f32, pot: f64, is_icm: bool) -> Option<f32> {
    if is_icm || pot <= 0.0 {
        return None;
    }
    let (ev, eq) = (ev?, eq?);
    if !ev.is_finite() || !eq.is_finite() || eq <= 1e-6 {
        return None;
    }
    finite_opt((ev + stake_in) / (eq * pot as f32))
}

struct PlayerNodeEval {
    reach: Vec<f32>,
    ev_weights: Vec<f32>,
    combo_evs: Vec<f32>,
    equities: Vec<f32>,
    total_ev_weight: f64,
    range_ev: Option<f32>,
    range_equity: Option<f32>,
    range_eqr: Option<f32>,
    stake_in: f32,
}

fn eval_player_at_node(view: &SolutionView, node_id: u32, player: u8) -> Result<PlayerNodeEval, String> {
    let game = view.game();
    let cfg = &view.solution().config;
    let is_icm = cfg.tournament.is_some();
    let node = game.tree().node(node_id);
    let pot = node.pot;
    let stake_in = (cfg.starting_pot * 0.5 + (cfg.effective_stack - node.stacks[player as usize])) as f32;

    let hero_reach = view.reach(node_id, player, false)?;
    let ev_weights = view.combo_ev_weights(node_id, player)?;
    let combo_evs = view.combo_evs(node_id, player)?;
    let equities = view.combo_equity(node_id, player)?;
    let n_combos = hero_reach.len();

    let mut ev_num = 0.0f64;
    let mut ev_den = 0.0f64;
    let mut eq_num = 0.0f64;
    let mut eq_den = 0.0f64;
    let mut total_w = 0.0f64;
    for i in 0..n_combos {
        let w = ev_weights[i] as f64;
        if w > 0.0 {
            total_w += w;
            if combo_evs[i].is_finite() {
                ev_num += w * combo_evs[i] as f64;
                ev_den += w;
            }
            if equities[i].is_finite() {
                eq_num += w * equities[i] as f64;
                eq_den += w;
            }
        }
    }
    let range_ev = (ev_den > 0.0).then_some((ev_num / ev_den) as f32);
    let range_equity = (eq_den > 0.0).then_some((eq_num / eq_den) as f32);
    let range_eqr = compute_eqr(range_ev, range_equity, stake_in, pot, is_icm);

    Ok(PlayerNodeEval {
        reach: hero_reach,
        ev_weights,
        combo_evs,
        equities,
        total_ev_weight: total_w,
        range_ev,
        range_equity,
        range_eqr,
        stake_in,
    })
}

/// Extracts compact aggregate-report metrics for `lines` from a solved flop [`SolutionView`].
///
/// Always ensures root `""` is included first so downstream aggregation has exact
/// `pair_mass(root)` for reach-fraction weighting on deeper lines.
pub fn extract_flop_metrics(view: &SolutionView, lines: &[String]) -> Result<FlopReportMetrics, String> {
    let sol = view.solution();
    let tree = view.tree();
    let game = view.game();
    let is_icm = sol.config.tournament.is_some();

    let mut unique_lines: Vec<String> = Vec::with_capacity(lines.len() + 1);
    unique_lines.push(String::new());
    for l in lines {
        let trimmed = l.trim().to_string();
        if !unique_lines.iter().any(|existing| existing == &trimmed) {
            unique_lines.push(trimmed);
        }
    }

    let mut nodes = Vec::with_capacity(unique_lines.len());

    for line in &unique_lines {
        let Ok(node_id) = resolve_line(tree, Some(line.as_str())) else {
            continue;
        };
        let tree_node = tree.node(node_id);
        let NodeKind::Decision { player, actions } = &tree_node.kind else {
            continue;
        };
        let acting = *player;
        let num_actions = actions.len();

        let oop_eval = eval_player_at_node(view, node_id, 0)?;
        let ip_eval = eval_player_at_node(view, node_id, 1)?;
        let acting_eval = if acting == 0 { &oop_eval } else { &ip_eval };

        let strat = view.strategy(node_id)?;
        let live = game.live_combos(node_id, acting);
        let n_combos = live.len();

        let acting_reach: f64 = acting_eval.reach.iter().map(|&r| r as f64).sum();
        let pair_mass = acting_eval.total_ev_weight;

        // Range-level action frequencies weighted by `combo_ev_weights` (falling back to bare reach
        // only when `pair_mass == 0`).
        let use_ev_w = pair_mass > 0.0;
        let denom = if use_ev_w { pair_mass } else { acting_reach };
        let mut action_metrics = Vec::with_capacity(num_actions);
        for (a, act) in actions.iter().enumerate() {
            let freq = if denom > 0.0 {
                let sum: f64 = (0..n_combos)
                    .map(|i| {
                        let w = if use_ev_w { acting_eval.ev_weights[i] } else { acting_eval.reach[i] };
                        w as f64 * strat[a * n_combos + i] as f64
                    })
                    .sum();
                (sum / denom) as f32
            } else {
                0.0
            };
            action_metrics.push(FlopActionMetric {
                code: action_short_code(tree, node_id, acting, actions, act),
                label: action_label_text(act.label),
                kind: action_kind_str(act.label).to_string(),
                percent: action_percent(tree, node_id, acting, actions, act),
                frequency: freq,
            });
        }

        // Per-169 hand-class metrics for the acting player.
        let mut cell_slots: Vec<Vec<usize>> = vec![Vec::new(); 169];
        for (slot, &(a, b)) in live.iter().enumerate() {
            cell_slots[grid_cell_index(a, b)].push(slot);
        }
        let mut hand_classes = Vec::new();
        for (cell_idx, slots) in cell_slots.iter().enumerate() {
            if slots.is_empty() {
                continue;
            }
            let cell_reach: f64 = slots.iter().map(|&s| acting_eval.reach[s] as f64).sum();
            if cell_reach <= 0.0 {
                continue;
            }
            let cell_ev_w: f64 = slots.iter().map(|&s| acting_eval.ev_weights[s] as f64).sum();

            let mut ev_num = 0.0f64;
            let mut ev_den = 0.0f64;
            let mut eq_num = 0.0f64;
            let mut eq_den = 0.0f64;
            for &s in slots {
                let w = acting_eval.ev_weights[s] as f64;
                if w > 0.0 {
                    if acting_eval.combo_evs[s].is_finite() {
                        ev_num += w * acting_eval.combo_evs[s] as f64;
                        ev_den += w;
                    }
                    if acting_eval.equities[s].is_finite() {
                        eq_num += w * acting_eval.equities[s] as f64;
                        eq_den += w;
                    }
                }
            }
            let cell_ev = (ev_den > 0.0).then_some((ev_num / ev_den) as f32);
            let cell_eq = (eq_den > 0.0).then_some((eq_num / eq_den) as f32);
            let cell_eqr = compute_eqr(cell_ev, cell_eq, acting_eval.stake_in, tree_node.pot, is_icm);

            let strat_denom = if cell_ev_w > 0.0 { cell_ev_w } else { cell_reach };
            let mut action_freqs = Vec::with_capacity(num_actions);
            for a in 0..num_actions {
                let s_sum: f64 = slots
                    .iter()
                    .map(|&s| {
                        let w = if cell_ev_w > 0.0 { acting_eval.ev_weights[s] } else { acting_eval.reach[s] };
                        w as f64 * strat[a * n_combos + s] as f64
                    })
                    .sum();
                action_freqs.push((s_sum / strat_denom) as f32);
            }

            hand_classes.push(FlopHandClassMetric {
                cell: cell_idx as u8,
                reach: cell_reach as f32,
                ev_weight: cell_ev_w as f32,
                ev: cell_ev,
                equity: cell_eq,
                eqr: cell_eqr,
                action_freqs,
            });
        }

        nodes.push(FlopNodeMetrics {
            line: line.clone(),
            node_id,
            player: acting,
            pot: tree_node.pot,
            stake_in: [oop_eval.stake_in, ip_eval.stake_in],
            pair_mass,
            acting_reach,
            actions: action_metrics,
            oop_ev: oop_eval.range_ev,
            ip_ev: ip_eval.range_ev,
            oop_equity: oop_eval.range_equity,
            ip_equity: ip_eval.range_equity,
            oop_eqr: oop_eval.range_eqr,
            ip_eqr: ip_eval.range_eqr,
            hand_classes,
        });
    }

    Ok(FlopReportMetrics {
        board: sol.config.board.clone(),
        payoff_unit: sol.meta.payoff_unit.clone(),
        starting_pot: sol.config.starting_pot,
        effective_stack: sol.config.effective_stack,
        iterations: sol.meta.iterations,
        exploitability_chips: sol.meta.exploitability_chips,
        exploitability_pct_of_pot: sol.meta.exploitability_pct_of_pot,
        gain: sol.meta.gain,
        root_evs: sol.meta.root_evs.zero_sum,
        nodes,
    })
}

// =====================================================================================
// Multi-flop aggregation & grouping (Flop / High Card / Texture / Hand Class)
// =====================================================================================

/// Input record for one completed flop passed into [`aggregate_flop_reports`].
#[derive(Debug, Clone)]
pub struct AggregateFlopInput {
    /// Zero-based index of this flop inside the report's ordered flop list.
    pub flop_index: usize,
    /// Space-separated canonical flop board string.
    pub board: String,
    /// Quadrature weight of this flop in the subset.
    pub weight: f64,
    /// Precomputed board texture tags for grouping.
    pub texture: FlopTexture,
    /// Optional saved solution identifier for drill-down navigation.
    pub solution_id: Option<String>,
    /// Optional solve wall time in seconds.
    pub wall_seconds: Option<f64>,
    /// Extracted per-node metrics from [`extract_flop_metrics`].
    pub metrics: FlopReportMetrics,
}

/// Weighted aggregate frequency for one action across a group of flops.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AggregateActionSummary {
    /// Stable short action code.
    pub code: String,
    /// Human-readable action label.
    pub label: String,
    /// Action category string.
    pub kind: String,
    /// Bet/raise size as a percentage of pot, when applicable.
    pub percent: Option<f64>,
    /// Bayes-weighted aggregate action frequency in `[0, 1]`.
    pub frequency: f32,
}

/// Per-flop row in an [`AggregateReportView`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AggregateFlopRow {
    /// Zero-based index of this flop inside the report's ordered flop list.
    pub flop_index: usize,
    /// Space-separated canonical flop board string.
    pub board: String,
    /// Raw subset weight for this flop.
    pub weight: f64,
    /// Normalized share of completed subset weight (`weight / completed_weight`).
    pub normalized_weight: f64,
    /// Fraction of root compatible pair mass reaching this line on this flop.
    pub reach_fraction: f64,
    /// Effective Bayes weight (`weight * reach_fraction`) used for node aggregation.
    pub effective_weight: f64,
    /// Board-texture classification.
    pub texture: FlopTexture,
    /// Node index for the requested line on this flop.
    pub node_id: u32,
    /// Optional saved solution identifier for Workbench drill-down.
    pub solution_id: Option<String>,
    /// Completed CFR iterations for this flop.
    pub iterations: u64,
    /// Measured exploitability or NashConv as a percentage of starting pot.
    pub exploitability_pct_of_pot: f32,
    /// Optional solve wall time in seconds.
    pub wall_seconds: Option<f64>,
    /// Per-action frequencies at the requested line on this flop.
    pub actions: Vec<AggregateActionSummary>,
    /// OOP EV at this node.
    pub oop_ev: Option<f32>,
    /// IP EV at this node.
    pub ip_ev: Option<f32>,
    /// OOP showdown equity at this node.
    pub oop_equity: Option<f32>,
    /// IP showdown equity at this node.
    pub ip_equity: Option<f32>,
    /// OOP equity realization at this node (`None` for ICM).
    pub oop_eqr: Option<f32>,
    /// IP equity realization at this node (`None` for ICM).
    pub ip_eqr: Option<f32>,
}

/// Texture-bucket aggregate row (by high card, suit texture, pairing, or connectedness).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AggregateGroupRow {
    /// Stable machine key for this bucket (e.g. `"A"`, `"two_tone"`, `"paired"`).
    pub key: String,
    /// Human-readable bucket label (e.g. `"A-high"`, `"Two-Tone"`, `"Paired"`).
    pub label: String,
    /// Number of completed flops in this bucket.
    pub flop_count: usize,
    /// Sum of raw subset weights of flops in this bucket.
    pub total_weight: f64,
    /// Share of completed report weight represented by this bucket.
    pub weight_share: f64,
    /// Bayes-weighted action frequencies across flops in this bucket.
    pub actions: Vec<AggregateActionSummary>,
    /// Bayes-weighted OOP EV across this bucket.
    pub oop_ev: Option<f32>,
    /// Bayes-weighted IP EV across this bucket.
    pub ip_ev: Option<f32>,
    /// Bayes-weighted OOP showdown equity across this bucket.
    pub oop_equity: Option<f32>,
    /// Bayes-weighted IP showdown equity across this bucket.
    pub ip_equity: Option<f32>,
    /// Bayes-weighted OOP EQR across this bucket (`None` for ICM).
    pub oop_eqr: Option<f32>,
    /// Bayes-weighted IP EQR across this bucket (`None` for ICM).
    pub ip_eqr: Option<f32>,
}

/// Cross-flop 169-hand-class aggregate row for the acting player.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AggregateHandClassRow {
    /// Canonical 13×13 index (`row * 13 + col` in `0..169`).
    pub cell: u8,
    /// Zero-based grid row (`0` = Ace .. `12` = Deuce).
    pub row: u8,
    /// Zero-based grid column (`0` = Ace .. `12` = Deuce).
    pub col: u8,
    /// Hand class label (e.g. `"AA"`, `"AKs"`, `"QJo"`).
    pub label: String,
    /// Number of flops where this hand class had positive live reach.
    pub flop_count: usize,
    /// Cumulative Bayes-weighted reach mass across completed flops.
    pub weight_mass: f64,
    /// Aggregate weighted EV across flops.
    pub ev: Option<f32>,
    /// Aggregate weighted showdown equity across flops.
    pub equity: Option<f32>,
    /// Aggregate weighted EQR across flops (`None` for ICM).
    pub eqr: Option<f32>,
    /// Aggregate action frequencies across flops.
    pub action_freqs: Vec<f32>,
}

/// Complete weighted aggregate view of a multi-flop report at one shared line node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AggregateReportView {
    /// Canonical flop-street action line represented by this view.
    pub line: String,
    /// Acting player (`0` = OOP, `1` = IP) at `line`.
    pub player: u8,
    /// Payoff unit (`"chips"` or `"cste"`).
    pub payoff_unit: String,
    /// Pot size at `line`.
    pub pot: f64,
    /// Number of completed flops included in this aggregate.
    pub completed_flops: usize,
    /// Sum of raw subset weights of completed flops.
    pub completed_weight: f64,
    /// Total subset weight configured for the report.
    pub total_subset_weight: f64,
    /// Completion percentage by weight (`completed_weight / total_subset_weight * 100`).
    pub coverage_pct: f64,
    /// Weight-averaged measured exploitability or NashConv (`% of pot`).
    pub avg_exploitability_pct_of_pot: f32,
    /// Overall Bayes-weighted action frequencies across all completed flops.
    pub actions: Vec<AggregateActionSummary>,
    /// Overall Bayes-weighted OOP EV.
    pub oop_ev: Option<f32>,
    /// Overall Bayes-weighted IP EV.
    pub ip_ev: Option<f32>,
    /// Overall Bayes-weighted OOP showdown equity.
    pub oop_equity: Option<f32>,
    /// Overall Bayes-weighted IP showdown equity.
    pub ip_equity: Option<f32>,
    /// Overall Bayes-weighted OOP EQR (`None` for ICM).
    pub oop_eqr: Option<f32>,
    /// Overall Bayes-weighted IP EQR (`None` for ICM).
    pub ip_eqr: Option<f32>,
    /// Individual flop rows contributing to this aggregate.
    pub flops: Vec<AggregateFlopRow>,
    /// Aggregates grouped by flop high card (`A-high`..`2-high`).
    pub by_high_card: Vec<AggregateGroupRow>,
    /// Aggregates grouped by suit texture (`Monotone`, `Two-Tone`, `Rainbow`).
    pub by_suit_texture: Vec<AggregateGroupRow>,
    /// Aggregates grouped by pairing (`Unpaired`, `Paired`, `Trips`).
    pub by_pairing: Vec<AggregateGroupRow>,
    /// Aggregates grouped by straight-window connectedness (`Connected`, `Disconnected`).
    pub by_connectedness: Vec<AggregateGroupRow>,
    /// Per-169-hand-class aggregate rows for the acting player.
    pub by_hand_class: Vec<AggregateHandClassRow>,
}

#[derive(Default)]
struct GroupAccum {
    flop_count: usize,
    raw_weight: f64,
    eff_weight: f64,
    action_w: Vec<f64>,
    oop_ev_num: f64,
    oop_ev_den: f64,
    ip_ev_num: f64,
    ip_ev_den: f64,
    oop_eq_num: f64,
    oop_eq_den: f64,
    ip_eq_num: f64,
    ip_eq_den: f64,
}

impl GroupAccum {
    fn new(n_actions: usize) -> Self {
        Self { action_w: vec![0.0; n_actions], ..Default::default() }
    }

    fn push(&mut self, raw_w: f64, eff_w: f64, node: &FlopNodeMetrics) {
        self.flop_count += 1;
        self.raw_weight += raw_w;
        self.eff_weight += eff_w;
        for (i, a) in node.actions.iter().enumerate() {
            if i < self.action_w.len() {
                self.action_w[i] += eff_w * a.frequency as f64;
            }
        }
        if let Some(v) = node.oop_ev {
            self.oop_ev_num += eff_w * v as f64;
            self.oop_ev_den += eff_w;
        }
        if let Some(v) = node.ip_ev {
            self.ip_ev_num += eff_w * v as f64;
            self.ip_ev_den += eff_w;
        }
        if let Some(v) = node.oop_equity {
            self.oop_eq_num += eff_w * v as f64;
            self.oop_eq_den += eff_w;
        }
        if let Some(v) = node.ip_equity {
            self.ip_eq_num += eff_w * v as f64;
            self.ip_eq_den += eff_w;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn finish(
        &self,
        key: String,
        label: String,
        total_raw_weight: f64,
        action_templates: &[FlopActionMetric],
        stake_in: [f32; 2],
        pot: f64,
        is_icm: bool,
    ) -> AggregateGroupRow {
        let actions = action_templates
            .iter()
            .enumerate()
            .map(|(i, tmpl)| AggregateActionSummary {
                code: tmpl.code.clone(),
                label: tmpl.label.clone(),
                kind: tmpl.kind.clone(),
                percent: tmpl.percent,
                frequency: if self.eff_weight > 0.0 { (self.action_w[i] / self.eff_weight) as f32 } else { 0.0 },
            })
            .collect();
        let oop_ev = (self.oop_ev_den > 0.0).then_some((self.oop_ev_num / self.oop_ev_den) as f32);
        let ip_ev = (self.ip_ev_den > 0.0).then_some((self.ip_ev_num / self.ip_ev_den) as f32);
        let oop_equity = (self.oop_eq_den > 0.0).then_some((self.oop_eq_num / self.oop_eq_den) as f32);
        let ip_equity = (self.ip_eq_den > 0.0).then_some((self.ip_eq_num / self.ip_eq_den) as f32);
        let oop_eqr = compute_eqr(oop_ev, oop_equity, stake_in[0], pot, is_icm);
        let ip_eqr = compute_eqr(ip_ev, ip_equity, stake_in[1], pot, is_icm);
        AggregateGroupRow {
            key,
            label,
            flop_count: self.flop_count,
            total_weight: self.raw_weight,
            weight_share: if total_raw_weight > 0.0 { self.raw_weight / total_raw_weight } else { 0.0 },
            actions,
            oop_ev,
            ip_ev,
            oop_equity,
            ip_equity,
            oop_eqr,
            ip_eqr,
        }
    }
}

/// Aggregates completed flops at `line` (`""` for root) across flop rows, high-card groups,
/// board texture axes, and all 169 canonical hand classes.
pub fn aggregate_flop_reports(
    flops: &[AggregateFlopInput],
    line: &str,
    total_subset_weight: f64,
) -> Result<AggregateReportView, String> {
    let target_line = line.trim();

    let mut matched: Vec<(&AggregateFlopInput, &FlopNodeMetrics, f64)> = Vec::new();
    for f in flops {
        let root_mass = f.metrics.nodes.iter().find(|n| n.line.is_empty()).map(|n| n.pair_mass).unwrap_or(0.0);
        let Some(node) = f.metrics.nodes.iter().find(|n| n.line == target_line) else {
            continue;
        };
        let reach_fraction = if target_line.is_empty() {
            1.0
        } else if root_mass > 0.0 {
            (node.pair_mass / root_mass).clamp(0.0, 1.0)
        } else {
            0.0
        };
        matched.push((f, node, reach_fraction));
    }

    if matched.is_empty() {
        return Err(format!("no completed flops contain line \"{target_line}\""));
    }

    let first_node = matched[0].1;
    let player = first_node.player;
    let pot = first_node.pot;
    let stake_in = first_node.stake_in;
    let payoff_unit = matched[0].0.metrics.payoff_unit.clone();
    let is_icm = payoff_unit == "cste";
    let action_templates = &first_node.actions;
    let n_actions = action_templates.len();

    let completed_weight: f64 = matched.iter().map(|(f, _, _)| f.weight).sum();
    let mut overall = GroupAccum::new(n_actions);
    let mut expl_num = 0.0f64;

    let mut high_map: BTreeMap<u8, GroupAccum> = BTreeMap::new();
    let mut suit_map: BTreeMap<u8, GroupAccum> = BTreeMap::new();
    let mut pair_map: BTreeMap<u8, GroupAccum> = BTreeMap::new();
    let mut conn_map: BTreeMap<u8, GroupAccum> = BTreeMap::new();

    #[derive(Default)]
    struct CellAccum {
        flop_count: usize,
        weight_mass: f64,
        ev_num: f64,
        ev_den: f64,
        eq_num: f64,
        eq_den: f64,
        strat_num: Vec<f64>,
        strat_den: f64,
    }
    let mut cell_acc: Vec<CellAccum> =
        (0..169).map(|_| CellAccum { strat_num: vec![0.0; n_actions], ..Default::default() }).collect();

    let mut flop_rows = Vec::with_capacity(matched.len());
    for &(f, node, reach_fraction) in &matched {
        let eff_w = f.weight * reach_fraction;
        overall.push(f.weight, eff_w, node);
        expl_num += f.weight * f.metrics.exploitability_pct_of_pot as f64;

        high_map
            .entry(f.texture.high_card_rank)
            .or_insert_with(|| GroupAccum::new(n_actions))
            .push(f.weight, eff_w, node);
        let suit_k = match f.texture.suit_texture {
            SuitTexture::Monotone => 0,
            SuitTexture::TwoTone => 1,
            SuitTexture::Rainbow => 2,
        };
        suit_map.entry(suit_k).or_insert_with(|| GroupAccum::new(n_actions)).push(f.weight, eff_w, node);
        let pair_k = match f.texture.pairing {
            PairingTexture::Unpaired => 0,
            PairingTexture::Paired => 1,
            PairingTexture::Trips => 2,
        };
        pair_map.entry(pair_k).or_insert_with(|| GroupAccum::new(n_actions)).push(f.weight, eff_w, node);
        let conn_k = match f.texture.connectedness {
            Connectedness::Connected => 0,
            Connectedness::Disconnected => 1,
        };
        conn_map.entry(conn_k).or_insert_with(|| GroupAccum::new(n_actions)).push(f.weight, eff_w, node);

        // Normalize cell EV weights by root pair_mass so each flop contributes proportionally to `flop.weight`!
        let root_mass =
            f.metrics.nodes.iter().find(|n| n.line.is_empty()).map(|n| n.pair_mass).unwrap_or(1.0).max(1e-12);
        for hc in &node.hand_classes {
            let ci = hc.cell as usize;
            if ci >= 169 {
                continue;
            }
            let c = &mut cell_acc[ci];
            let w_ev = f.weight * (hc.ev_weight as f64 / root_mass);
            let w_strat = if hc.ev_weight > 0.0 { w_ev } else { f.weight * (hc.reach as f64 / 100.0) };
            c.flop_count += 1;
            c.weight_mass += w_ev;
            if let Some(ev) = hc.ev {
                if w_ev > 0.0 {
                    c.ev_num += w_ev * ev as f64;
                    c.ev_den += w_ev;
                }
            }
            if let Some(eq) = hc.equity {
                if w_ev > 0.0 {
                    c.eq_num += w_ev * eq as f64;
                    c.eq_den += w_ev;
                }
            }
            if w_strat > 0.0 {
                c.strat_den += w_strat;
                for (a, &freq) in hc.action_freqs.iter().enumerate() {
                    if a < c.strat_num.len() {
                        c.strat_num[a] += w_strat * freq as f64;
                    }
                }
            }
        }

        flop_rows.push(AggregateFlopRow {
            flop_index: f.flop_index,
            board: f.board.clone(),
            weight: f.weight,
            normalized_weight: if completed_weight > 0.0 { f.weight / completed_weight } else { 0.0 },
            reach_fraction,
            effective_weight: eff_w,
            texture: f.texture.clone(),
            node_id: node.node_id,
            solution_id: f.solution_id.clone(),
            iterations: f.metrics.iterations,
            exploitability_pct_of_pot: f.metrics.exploitability_pct_of_pot,
            wall_seconds: f.wall_seconds,
            actions: node
                .actions
                .iter()
                .map(|a| AggregateActionSummary {
                    code: a.code.clone(),
                    label: a.label.clone(),
                    kind: a.kind.clone(),
                    percent: a.percent,
                    frequency: a.frequency,
                })
                .collect(),
            oop_ev: node.oop_ev,
            ip_ev: node.ip_ev,
            oop_equity: node.oop_equity,
            ip_equity: node.ip_equity,
            oop_eqr: node.oop_eqr,
            ip_eqr: node.ip_eqr,
        });
    }

    let top = overall.finish(
        "all".to_string(),
        "All Flops".to_string(),
        completed_weight,
        action_templates,
        stake_in,
        pot,
        is_icm,
    );

    let mut by_high_card = Vec::new();
    for (&r, acc) in high_map.iter().rev() {
        let ch = RANK_CHARS[r as usize];
        let label = format!("{ch}-high");
        by_high_card.push(acc.finish(ch.to_string(), label, completed_weight, action_templates, stake_in, pot, is_icm));
    }

    let suit_meta = [(0u8, "monotone", "Monotone"), (1, "two_tone", "Two-Tone"), (2, "rainbow", "Rainbow")];
    let by_suit_texture: Vec<AggregateGroupRow> = suit_meta
        .iter()
        .filter_map(|&(k, key, label)| {
            suit_map.get(&k).map(|acc| {
                acc.finish(
                    key.to_string(),
                    label.to_string(),
                    completed_weight,
                    action_templates,
                    stake_in,
                    pot,
                    is_icm,
                )
            })
        })
        .collect();

    let pair_meta = [(0u8, "unpaired", "Unpaired"), (1, "paired", "Paired"), (2, "trips", "Trips")];
    let by_pairing: Vec<AggregateGroupRow> = pair_meta
        .iter()
        .filter_map(|&(k, key, label)| {
            pair_map.get(&k).map(|acc| {
                acc.finish(
                    key.to_string(),
                    label.to_string(),
                    completed_weight,
                    action_templates,
                    stake_in,
                    pot,
                    is_icm,
                )
            })
        })
        .collect();

    let conn_meta = [(0u8, "connected", "Connected"), (1, "disconnected", "Disconnected")];
    let by_connectedness: Vec<AggregateGroupRow> = conn_meta
        .iter()
        .filter_map(|&(k, key, label)| {
            conn_map.get(&k).map(|acc| {
                acc.finish(
                    key.to_string(),
                    label.to_string(),
                    completed_weight,
                    action_templates,
                    stake_in,
                    pot,
                    is_icm,
                )
            })
        })
        .collect();

    let acting_stake = stake_in[player as usize];
    let mut by_hand_class = Vec::with_capacity(169);
    for (ci, acc) in cell_acc.iter().enumerate() {
        let row = (ci / 13) as u8;
        let col = (ci % 13) as u8;
        let ev = (acc.ev_den > 0.0).then_some((acc.ev_num / acc.ev_den) as f32);
        let equity = (acc.eq_den > 0.0).then_some((acc.eq_num / acc.eq_den) as f32);
        let eqr = compute_eqr(ev, equity, acting_stake, pot, is_icm);
        let action_freqs = if acc.strat_den > 0.0 {
            acc.strat_num.iter().map(|&s| (s / acc.strat_den) as f32).collect()
        } else {
            vec![0.0; n_actions]
        };
        by_hand_class.push(AggregateHandClassRow {
            cell: ci as u8,
            row,
            col,
            label: grid_cell_label(row, col),
            flop_count: acc.flop_count,
            weight_mass: acc.weight_mass,
            ev,
            equity,
            eqr,
            action_freqs,
        });
    }

    let coverage_pct = if total_subset_weight > 0.0 { (completed_weight / total_subset_weight) * 100.0 } else { 0.0 };

    Ok(AggregateReportView {
        line: target_line.to_string(),
        player,
        payoff_unit,
        pot,
        completed_flops: matched.len(),
        completed_weight,
        total_subset_weight,
        coverage_pct,
        avg_exploitability_pct_of_pot: if completed_weight > 0.0 { (expl_num / completed_weight) as f32 } else { 0.0 },
        actions: top.actions,
        oop_ev: top.oop_ev,
        ip_ev: top.ip_ev,
        oop_equity: top.oop_equity,
        ip_equity: top.ip_equity,
        oop_eqr: top.oop_eqr,
        ip_eqr: top.ip_eqr,
        flops: flop_rows,
        by_high_card,
        by_suit_texture,
        by_pairing,
        by_connectedness,
        by_hand_class,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::parse_cards;
    use crate::cfr::{DcfrParams, Solver, StorageMode};
    use crate::config::{PlayerSizings, Sizings, SolveConfig, StreetSizings};
    use crate::nlhe::NlheGame;
    use crate::solution::Solution;
    use crate::subsets::classify_flop_texture;

    fn solve_small_flop(board: &str) -> SolutionView {
        let flop_sz = StreetSizings {
            bet: Sizings { percents: vec![50.0], allin: true },
            raise: Sizings { percents: vec![], allin: true },
            donk: Sizings::default(),
        };
        let empty = StreetSizings::default();
        let cfg = SolveConfig {
            board: board.to_string(),
            oop_range: "AA,KK,QQ,AKs".to_string(),
            ip_range: "QQ,JJ,AQs,KQs".to_string(),
            starting_pot: 10.0,
            effective_stack: 15.0,
            raise_cap: 1,
            allin_threshold: 67.0,
            max_iterations: 25,
            target_exploitability: 0.2,
            sizings: crate::config::BetSizings {
                oop: PlayerSizings { flop: flop_sz.clone(), turn: empty.clone(), river: empty.clone() },
                ip: PlayerSizings { flop: flop_sz, turn: empty.clone(), river: empty },
            },
            ..Default::default()
        };
        let game = NlheGame::new(&cfg).unwrap();
        let mut solver = Solver::new_with_storage(game, StorageMode::F32);
        let params = DcfrParams::from_config(&cfg);
        solver.run(25, &params, 0, |_, _, _| {});
        let sol = Solution::from_solver(&solver, 0.1);
        SolutionView::new(sol).unwrap()
    }

    #[test]
    fn extract_and_aggregate_flop_metrics_respects_weights_and_invariants() {
        let boards = [("Ac Kc 2c", 400.0), ("Qs Qd 7s", 1200.0), ("9c 8d 7h", 2400.0)];
        let mut inputs = Vec::new();
        for (idx, &(b, w)) in boards.iter().enumerate() {
            let view = solve_small_flop(b);
            let lines = discover_flop_lines(view.tree(), 12);
            assert!(lines.contains(&String::new()), "root must be discovered");
            assert!(lines.contains(&"check".to_string()), "check line must be discovered");
            let metrics = extract_flop_metrics(&view, &lines).unwrap();
            let root = metrics.nodes.iter().find(|n| n.line.is_empty()).unwrap();
            let freq_sum: f32 = root.actions.iter().map(|a| a.frequency).sum();
            assert!((freq_sum - 1.0).abs() < 1e-4, "action freqs must sum to 1, got {freq_sum}");
            let oop_ev = root.oop_ev.unwrap();
            let ip_ev = root.ip_ev.unwrap();
            assert!((oop_ev + ip_ev).abs() < 0.05, "zero-sum root EVs on {b}: {oop_ev} + {ip_ev}");
            let oop_eq = root.oop_equity.unwrap();
            let ip_eq = root.ip_equity.unwrap();
            assert!((oop_eq + ip_eq - 1.0).abs() < 1e-4, "equities must sum to 1 on {b}: {oop_eq} + {ip_eq}");
            assert!(root.oop_eqr.unwrap() > 0.0);

            let cards = parse_cards(b).unwrap();
            inputs.push(AggregateFlopInput {
                flop_index: idx,
                board: b.to_string(),
                weight: w,
                texture: classify_flop_texture([cards[0], cards[1], cards[2]]),
                solution_id: None,
                wall_seconds: Some(0.1),
                metrics,
            });
        }

        let total_w = 4000.0;
        let agg = aggregate_flop_reports(&inputs, "", total_w).unwrap();
        assert_eq!(agg.completed_flops, 3);
        assert!((agg.coverage_pct - 100.0).abs() < 1e-6);
        assert_eq!(agg.by_suit_texture.len(), 3);
        assert_eq!(agg.by_pairing.len(), 2);
        assert_eq!(agg.by_connectedness.len(), 2);
        assert_eq!(agg.by_hand_class.len(), 169);

        // Verify exact weighted EV matches manual weighted average of per-flop root EVs.
        let expected_oop_ev: f64 =
            inputs.iter().map(|f| (f.weight / total_w) * f.metrics.nodes[0].oop_ev.unwrap() as f64).sum();
        assert!(
            (agg.oop_ev.unwrap() as f64 - expected_oop_ev).abs() < 1e-4,
            "aggregate root EV must match exact subset-weighted average"
        );

        // Verify check line (IP to act) aggregates cleanly with reach-fraction weighting.
        let agg_check = aggregate_flop_reports(&inputs, "check", total_w).unwrap();
        assert_eq!(agg_check.player, 1);
        let check_sum: f32 = agg_check.actions.iter().map(|a| a.frequency).sum();
        assert!((check_sum - 1.0).abs() < 1e-4);
    }
}
