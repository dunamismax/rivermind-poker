//! Post-hand postflop coaching solver and PHH/PokerStars hand history adapter
//! built over the MIT-licensed `feltprep-engine` crate (P15.3).
//!
//! Strictly unidirectional license boundary (`licenses/FeltPrep-MIT.txt`):
//! RiverMind Poker (GPL-3.0-or-later) consumes `feltprep-engine` (MIT) for:
//! 1. Bounded exact post-hand postflop solving (`solve_postflop` / `solve_postflop_json`),
//!    returning per-action EV (chips and big blinds), EV-loss in bb, solver frequencies,
//!    range-vs-range equity, hero combo classification, and a 13×13 range matrix within
//!    strict memory, iteration, and wall-clock limits.
//! 2. PHH and PokerStars hand history parsing (`parse_hand_history` / `parse_hand_history_json`),
//!    returning a clean JSON-serializable summary, seat list, chronological action log,
//!    and extracted postflop study spots.
//!
//! Intended strictly for post-hand Replay and Practice Coach (never live competitive tables).

use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use feltprep_engine::cards as fp_cards;
use feltprep_engine::cfr::{DcfrParams, Solver, StorageMode};
use feltprep_engine::config::{BetSizings, PlayerSizings, Sizings, SolveConfig, Street, StreetSizings, Tournament};
use feltprep_engine::hh::{
    self, AmountUnit, HandHistoryFormat, ImportedSpot, ParsedHand, PotType, PreflopAggressor, SuggestedRanges,
};
use feltprep_engine::nlhe::NlheGame;
use feltprep_engine::query::{
    self, DrillGrade, HandClassification, SolutionView, grid_cell_label, match_action, tree_stats,
};
use feltprep_engine::solution::Solution;
use serde::{Deserialize, Serialize};

/// Maximum CFR iterations permitted for one coaching solve request.
pub const MAX_COACH_ITERATIONS: u64 = 1_000;
/// Default wall-clock time limit per post-hand coaching solve (milliseconds).
pub const DEFAULT_COACH_TIME_LIMIT_MS: u64 = 2_500;
/// Hard upper bound on wall-clock time per post-hand coaching solve (milliseconds).
pub const MAX_COACH_TIME_LIMIT_MS: u64 = 15_000;
/// Threshold above which the solver automatically switches to `i16` compressed storage.
pub const I16_THRESHOLD_BYTES: usize = 32 * 1024 * 1024;
/// Hard memory cap for one post-hand coaching solve working set (128 MiB).
pub const MAX_SOLVER_BYTES: usize = 128 * 1024 * 1024;
/// Hard node count cap for one post-hand coaching solve tree.
pub const MAX_SOLVER_NODES: usize = 250_000;

/// Optional tournament ICM context for an ICM-aware postflop coaching solve.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoachTournamentInput {
    /// Prize ladder from 1st place downward.
    pub payouts: Vec<f64>,
    /// Remaining stacks behind at the root of this postflop street.
    pub stacks: Vec<f64>,
    /// Table seat indices `[OOP, IP]` contesting the hand.
    pub seats: [usize; 2],
}

/// Request payload for exact post-hand postflop coaching (`coachSolvePostflop`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PostflopCoachRequest {
    /// Board cards as text: 3 (flop), 4 (turn), or 5 (river) cards, e.g. `"Ks 7d 2c 8h 3d"`.
    pub board: String,
    /// Out-of-position starting range in PioSOLVER/Equilab syntax (or `"random"`).
    pub oop_range: String,
    /// In-position starting range in PioSOLVER/Equilab syntax (or `"random"`).
    pub ip_range: String,
    /// Pot size entering this postflop street (in chips).
    pub starting_pot: f64,
    /// Effective stack behind entering this postflop street (in chips).
    pub effective_stack: f64,
    /// Big blind size in chips, used to convert EV and EV-loss into big blinds (default `1.0`).
    #[serde(default = "default_big_blind")]
    pub big_blind: f64,
    /// Optional comma-separated action/card line from root (e.g. `""`, `"check"`, `"bet:50"`).
    #[serde(default)]
    pub line: Option<String>,
    /// Optional concrete hero hole cards (e.g. `"AhKd"` or `"Ah Kd"`).
    #[serde(default)]
    pub hero_cards: Option<String>,
    /// Optional hero action to grade at the resolved decision node (e.g. `"check"`, `"call"`, `"bet:50"`, `"allin"`).
    #[serde(default)]
    pub hero_action: Option<String>,
    /// Optional bet sizings as % of pot (applied to both players on the starting and subsequent streets).
    #[serde(default)]
    pub bet_sizes: Option<Vec<f64>>,
    /// Optional raise sizings as % of post-call pot.
    #[serde(default)]
    pub raise_sizes: Option<Vec<f64>>,
    /// Optional raise cap per street (clamped to `0..=3`, default `2`).
    #[serde(default)]
    pub raise_cap: Option<u32>,
    /// Optional all-in threshold in % of remaining stack (default `67.0`).
    #[serde(default)]
    pub allin_threshold: Option<f64>,
    /// Optional iteration ceiling (clamped to `1..=MAX_COACH_ITERATIONS`).
    #[serde(default)]
    pub max_iterations: Option<u64>,
    /// Optional target exploitability in % of starting pot (default `0.5`).
    #[serde(default)]
    pub target_exploitability: Option<f64>,
    /// Optional wall-clock limit in milliseconds (default `2500`, clamped to `50..=15000`).
    #[serde(default)]
    pub time_limit_ms: Option<u64>,
    /// Optional tournament ICM context.
    #[serde(default)]
    pub tournament: Option<CoachTournamentInput>,
}

fn default_big_blind() -> f64 {
    1.0
}

/// One legal action at the solved decision node with range frequencies and optional hero EVs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CoachActionSummary {
    /// Zero-based action index at this node.
    pub index: usize,
    /// Canonical action kind (`"fold"`, `"check"`, `"call"`, `"bet"`, `"raise"`, `"allin"`).
    pub label: String,
    /// Human-readable text (e.g. `"check"`, `"bet to 5.00"`, `"all-in"`).
    pub text: String,
    /// Compact token (`"F"`, `"X"`, `"C"`, `"A"`, `"B50"`, `"R60"`, ...).
    pub short_code: String,
    /// Street total chips invested after this bet/raise, when applicable.
    pub amount_to: Option<f64>,
    /// Sizing expressed as % of pot, when applicable.
    pub percent_of_pot: Option<f64>,
    /// Reach-weighted solver frequency across the acting player's range (`0..=1`).
    pub range_frequency: f32,
    /// Solver equilibrium frequency for `hero_cards`, if provided and live.
    pub hero_frequency: Option<f32>,
    /// Expected value in chips (or CSTE) for taking this action with `hero_cards`.
    pub hero_ev_chips: Option<f32>,
    /// Expected value in big blinds for taking this action with `hero_cards`.
    pub hero_ev_bb: Option<f32>,
    /// EV loss in big blinds relative to the highest-EV action (`>= 0.0`).
    pub hero_ev_loss_bb: Option<f32>,
    /// EV loss as a percentage of the node's pot (`>= 0.0`).
    pub hero_ev_loss_pct_of_pot: Option<f32>,
    /// Grade tier (`"best"`, `"good"`, `"inaccuracy"`, `"mistake"`, `"blunder"`).
    pub grade: Option<String>,
}

/// Evaluation of the concrete action `hero_action` chosen by the player.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChosenActionEval {
    /// Matched action index at the decision node.
    pub action_index: usize,
    /// Canonical action kind.
    pub label: String,
    /// Compact token.
    pub short_code: String,
    /// Solver frequency for hero's combo (`0..=1`).
    pub frequency: f32,
    /// Expected value of hero's chosen action in chips.
    pub ev_chips: f32,
    /// Expected value of hero's chosen action in big blinds.
    pub ev_bb: f32,
    /// EV loss in big blinds relative to the best action (`>= 0.0`).
    pub ev_loss_bb: f32,
    /// EV loss as a percentage of the current pot (`>= 0.0`).
    pub ev_loss_pct_of_pot: f32,
    /// Grade tier (`"best"`, `"good"`, `"inaccuracy"`, `"mistake"`, `"blunder"`).
    pub grade: String,
}

/// Detailed hero-combo coaching readout at the solved decision node.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HeroComboCoach {
    /// Canonical 4-character combo string (e.g. `"AhKd"`).
    pub cards: String,
    /// 13×13 hand-class label (e.g. `"AKo"`).
    pub hand_class: String,
    /// Hero's reaching weight at this node.
    pub reach: f32,
    /// Exact card-removal showdown equity in `[0, 1]` against opponent's reaching range.
    pub equity: Option<f32>,
    /// Equity realization (`None` for ICM or zero equity).
    pub eqr: Option<f32>,
    /// Equilibrium EV of hero's combo in chips.
    pub ev_chips: Option<f32>,
    /// Equilibrium EV of hero's combo in big blinds.
    pub ev_bb: Option<f32>,
    /// Highest EV among legal actions in chips.
    pub best_ev_chips: Option<f32>,
    /// Highest EV among legal actions in big blinds.
    pub best_ev_bb: Option<f32>,
    /// Index of the highest-EV action.
    pub best_action_index: Option<usize>,
    /// Made-hand category label (e.g. `"Top Pair"`, `"Flush"`).
    pub made_hand: String,
    /// Active draw labels (e.g. `["flush_draw", "oesd", "combo_draw"]`).
    pub draws: Vec<String>,
    /// Evaluation of `hero_action`, if provided and matched.
    pub chosen_action: Option<ChosenActionEval>,
}

/// One cell of the 13×13 strategy and analytics matrix (row-major `AA..22`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RangeMatrixCell {
    /// Zero-based row (`0` = Ace .. `12` = Deuce).
    pub row: u8,
    /// Zero-based column (`0` = Ace .. `12` = Deuce).
    pub col: u8,
    /// Canonical hand-class label (`"AA"`, `"AKs"`, `"AKo"`, ..., `"22"`).
    pub label: String,
    /// Number of live combos in this cell on the current board.
    pub combo_count: usize,
    /// Sum of reaching weights across live combos in this cell.
    pub reach: f32,
    /// Reach-weighted solver action frequencies aligned with `actions` (`None` if zero reach).
    pub action_freqs: Option<Vec<f32>>,
    /// EV-weighted cell EV in chips (`None` if zero compatible mass).
    pub ev_chips: Option<f32>,
    /// EV-weighted cell EV in big blinds (`None` if zero compatible mass).
    pub ev_bb: Option<f32>,
    /// EV-weighted showdown equity in `[0, 1]` (`None` if zero compatible mass).
    pub equity: Option<f32>,
}

/// Complete response from exact post-hand postflop coaching (`coachSolvePostflop`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PostflopCoachResponse {
    /// Street at the inspected node (`"flop"`, `"turn"`, or `"river"`).
    pub street: String,
    /// Visible board cards at the inspected node.
    pub board: Vec<String>,
    /// Resolved node index in the postflop game tree.
    pub node_id: u32,
    /// Canonical line from postflop root to `node_id`.
    pub line: String,
    /// Whether every token in the requested `line` matched cleanly.
    pub line_matched: bool,
    /// Acting player at `node_id` (`0` = OOP, `1` = IP).
    pub acting_player: u8,
    /// Human-readable position (`"OOP"` or `"IP"`).
    pub acting_position: String,
    /// Pot size at `node_id` (chips).
    pub pot: f64,
    /// Root effective stack (chips).
    pub effective_stack: f64,
    /// Remaining stacks `[OOP, IP]` at `node_id`.
    pub stacks: [f64; 2],
    /// Big blind size used for `bb` conversions.
    pub big_blind: f64,
    /// Payoff unit (`"chips"` or `"cste"`).
    pub payoff_unit: String,
    /// Completed CFR iterations.
    pub iterations: u64,
    /// Measured exploitability (or NashConv) as `% of starting pot`.
    pub exploitability_pct_of_pot: f32,
    /// True when the solver reached `target_exploitability`.
    pub reached_target: bool,
    /// True when the solver stopped early at `time_limit_ms`.
    pub timed_out: bool,
    /// Wall-clock duration of the solve and analysis in milliseconds.
    pub elapsed_ms: u64,
    /// Acting player's exact range-vs-range showdown equity in `[0, 1]`.
    pub range_equity: Option<f32>,
    /// Opponent's exact range-vs-range showdown equity in `[0, 1]`.
    pub opponent_range_equity: Option<f32>,
    /// Acting player's range-wide EV in chips.
    pub range_ev_chips: Option<f32>,
    /// Acting player's range-wide EV in big blinds.
    pub range_ev_bb: Option<f32>,
    /// Acting player's range-wide equity realization (`None` for ICM).
    pub range_eqr: Option<f32>,
    /// Legal actions at `node_id` with frequencies and (when `hero_cards` given) exact EVs.
    pub actions: Vec<CoachActionSummary>,
    /// Detailed hero-combo coaching readout when `hero_cards` is provided and live.
    pub hero: Option<HeroComboCoach>,
    /// Full 13×13 (169-cell) range matrix for the acting player.
    pub range_matrix: Vec<RangeMatrixCell>,
}

fn grade_str(grade: DrillGrade) -> &'static str {
    match grade {
        DrillGrade::Best => "best",
        DrillGrade::Good => "good",
        DrillGrade::Inaccuracy => "inaccuracy",
        DrillGrade::Mistake => "mistake",
        DrillGrade::Blunder => "blunder",
    }
}

fn street_str(street: Street) -> &'static str {
    match street {
        Street::Flop => "flop",
        Street::Turn => "turn",
        Street::River => "river",
    }
}

fn draw_labels(class: &HandClassification) -> Vec<String> {
    let mut out = Vec::new();
    if class.draws.flush_draw {
        out.push("flush_draw".to_string());
    }
    if class.draws.oesd {
        out.push("oesd".to_string());
    }
    if class.draws.gutshot {
        out.push("gutshot".to_string());
    }
    if class.draws.combo_draw {
        out.push("combo_draw".to_string());
    }
    if class.draws.backdoor_flush_draw {
        out.push("backdoor_flush_draw".to_string());
    }
    out
}

fn default_bet_sizes_for_street(street: Street) -> Vec<f64> {
    match street {
        Street::Flop => vec![33.0, 75.0],
        Street::Turn => vec![50.0, 100.0],
        Street::River => vec![50.0, 100.0],
    }
}

fn default_iterations_for_street(street: Street) -> u64 {
    match street {
        Street::Flop => 100,
        Street::Turn => 150,
        Street::River => 200,
    }
}

fn build_solve_config(req: &PostflopCoachRequest) -> Result<(SolveConfig, Street), String> {
    if !req.big_blind.is_finite() || req.big_blind <= 0.0 {
        return Err(format!("big_blind must be finite and positive, got {}", req.big_blind));
    }
    if !req.starting_pot.is_finite() || req.starting_pot <= 0.0 {
        return Err(format!("starting_pot must be finite and positive, got {}", req.starting_pot));
    }
    if !req.effective_stack.is_finite() || req.effective_stack <= 0.0 {
        return Err(format!("effective_stack must be finite and positive, got {}", req.effective_stack));
    }

    let board_cards = fp_cards::parse_cards(&req.board)?;
    let street = Street::from_board_len(board_cards.len())?;

    let bet_pcts = match &req.bet_sizes {
        Some(v) => v.clone(),
        None => default_bet_sizes_for_street(street),
    };
    let raise_pcts = match &req.raise_sizes {
        Some(v) => v.clone(),
        None => vec![60.0],
    };
    for &p in bet_pcts.iter().chain(&raise_pcts) {
        if !p.is_finite() || p <= 0.0 || p > 500.0 {
            return Err(format!("sizing percent must be in (0, 500], got {p}"));
        }
    }

    let make_street = |bets: &[f64], raises: &[f64], include_donk: bool| StreetSizings {
        bet: Sizings::new(bets, true),
        raise: Sizings::new(raises, true),
        donk: if include_donk { Sizings::new(bets, false) } else { Sizings::default() },
    };

    // Keep multi-street flop/turn trees compact so post-hand coaching stays fast and within RAM budget.
    let later_bets: Vec<f64> = if bet_pcts.len() > 1 && street == Street::Flop {
        vec![*bet_pcts.last().unwrap_or(&75.0)]
    } else {
        bet_pcts.clone()
    };

    let oop = PlayerSizings {
        flop: make_street(&bet_pcts, &raise_pcts, false),
        turn: make_street(
            if street == Street::Flop { &later_bets } else { &bet_pcts },
            &raise_pcts,
            street == Street::Flop,
        ),
        river: make_street(
            if street == Street::River { &bet_pcts } else { &later_bets },
            &raise_pcts,
            street != Street::River,
        ),
    };
    let ip = PlayerSizings {
        flop: make_street(&bet_pcts, &raise_pcts, false),
        turn: make_street(if street == Street::Flop { &later_bets } else { &bet_pcts }, &raise_pcts, false),
        river: make_street(if street == Street::River { &bet_pcts } else { &later_bets }, &raise_pcts, false),
    };

    let raise_cap = req.raise_cap.unwrap_or(2).min(3);
    let max_iterations =
        req.max_iterations.unwrap_or_else(|| default_iterations_for_street(street)).clamp(1, MAX_COACH_ITERATIONS);
    let target_exploitability = req.target_exploitability.unwrap_or(0.5).clamp(0.05, 25.0);
    let allin_threshold = req.allin_threshold.unwrap_or(67.0).clamp(10.0, 100.0);

    let tournament = req.tournament.as_ref().map(|t| Tournament {
        payouts: t.payouts.clone(),
        stacks: t.stacks.clone(),
        seats: t.seats,
    });

    let cfg = SolveConfig {
        board: req.board.clone(),
        oop_range: req.oop_range.clone(),
        ip_range: req.ip_range.clone(),
        effective_stack: req.effective_stack,
        starting_pot: req.starting_pot,
        allin_threshold,
        raise_cap,
        target_exploitability,
        max_iterations,
        sizings: BetSizings { oop, ip },
        tournament,
        ..SolveConfig::default()
    };
    cfg.validate()?;
    Ok((cfg, street))
}

fn parse_hero_combo(text: &str) -> Result<(fp_cards::Card, fp_cards::Card), String> {
    let cards = fp_cards::parse_cards(text)?;
    if cards.len() != 2 {
        return Err(format!("hero_cards must contain exactly 2 cards, got {}", cards.len()));
    }
    if cards[0] == cards[1] {
        return Err("hero_cards contains duplicate card".to_string());
    }
    let (a, b) = if cards[0] < cards[1] { (cards[0], cards[1]) } else { (cards[1], cards[0]) };
    Ok((a, b))
}

fn match_hero_action(
    view: &SolutionView,
    node_id: u32,
    actions_view: &[query::ActionView],
    token: &str,
) -> Option<usize> {
    let tree = view.tree();
    let feltprep_engine::tree::NodeKind::Decision { player, actions } = &tree.node(node_id).kind else {
        return None;
    };
    if let Some(idx) = match_action(tree, node_id, *player, actions, token) {
        return Some(idx);
    }
    // Also accept short_code (e.g. "B50", "X", "C", "F", "A") or bare "bet"/"raise" (nearest/first).
    let trimmed = token.trim();
    if let Some(idx) = actions_view.iter().position(|a| a.short_code.eq_ignore_ascii_case(trimmed)) {
        return Some(idx);
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(idx) = actions_view.iter().position(|a| a.label == lower) {
        return Some(idx);
    }
    None
}

/// Runs a bounded exact postflop solve via `feltprep-engine` and returns full coaching analytics.
pub fn solve_postflop(req: &PostflopCoachRequest) -> Result<PostflopCoachResponse, String> {
    let started = Instant::now();
    let (cfg, street) = build_solve_config(req)?;

    // Preflight tree size and RAM budget before allocating regret/strategy arrays.
    let stats = tree_stats(&cfg)?;
    if stats.nodes.total > MAX_SOLVER_NODES {
        return Err(format!(
            "postflop coaching tree has {} nodes (limit {MAX_SOLVER_NODES}); narrow ranges or sizings",
            stats.nodes.total
        ));
    }
    let storage = if stats.f32_total_bytes <= I16_THRESHOLD_BYTES {
        StorageMode::F32
    } else if stats.i16_total_bytes <= MAX_SOLVER_BYTES {
        StorageMode::I16
    } else {
        return Err(format!(
            "postflop coaching tree requires {} bytes in i16 mode (limit {MAX_SOLVER_BYTES}); narrow ranges or sizings",
            stats.i16_total_bytes
        ));
    };

    let game = NlheGame::new(&cfg)?;
    let mut solver = Solver::new_with_storage(game, storage);
    let params = DcfrParams::from_config(&cfg);
    let cancel = AtomicBool::new(false);

    let max_iters = cfg.max_iterations;
    let time_limit = Duration::from_millis(
        req.time_limit_ms.unwrap_or(DEFAULT_COACH_TIME_LIMIT_MS).clamp(50, MAX_COACH_TIME_LIMIT_MS),
    );
    let chunk_iters: u64 = match street {
        Street::Flop => 5,
        Street::Turn => 10,
        Street::River => 25,
    };
    let check_every: u64 = match street {
        Street::Flop => 25,
        Street::Turn => 50,
        Street::River => 50,
    };

    let mut total_iters = 0u64;
    let mut reached_target = false;
    let mut timed_out = false;
    let mut last_exploit_pct: Option<f32> = None;

    while total_iters < max_iters {
        let step = (max_iters - total_iters).min(chunk_iters);
        let outcome = solver.continue_solve(step, &params, 0, None, &cancel, |_| {});
        total_iters = outcome.total_iterations;

        let should_check = total_iters >= max_iters || total_iters.is_multiple_of(check_every);
        if should_check {
            let expl = solver.exploitability();
            last_exploit_pct = Some(expl.pct_of_pot);
            if (expl.pct_of_pot as f64) <= cfg.target_exploitability {
                reached_target = true;
                break;
            }
        }
        if started.elapsed() >= time_limit {
            timed_out = true;
            break;
        }
    }

    let final_exploit_pct = match last_exploit_pct {
        Some(v) => v,
        None => solver.exploitability().pct_of_pot,
    };

    let wall_secs = started.elapsed().as_secs_f64();
    let sol = Solution::from_solver(&solver, wall_secs);
    let view = SolutionView::new(sol)?;

    // Resolve requested line (default root).
    let resolved = match req.line.as_deref() {
        Some(line) if !line.trim().is_empty() => view.resolve_line_best(line),
        _ => view.resolve_line_best(""),
    };
    let node_id = resolved.node;
    let node_view = view.node(node_id)?;
    let acting_player = node_view.player.ok_or_else(|| {
        format!("resolved node {node_id} (line \"{}\") is not a decision node", resolved.resolved_line)
    })?;
    let actions_view = node_view.actions.as_ref().ok_or_else(|| format!("resolved node {node_id} has no actions"))?;

    let snapshot = view.node_snapshot(node_id, Some(acting_player))?;
    let analysis = view.node_analysis(node_id, Some(acting_player))?;
    let opp_analysis = view.node_analysis(node_id, Some(1 - acting_player))?;

    let range_action_freqs = snapshot.range_action_freqs.unwrap_or_else(|| vec![0.0; actions_view.len()]);
    let big_blind = req.big_blind as f32;
    let node_pot = node_view.pot as f32;

    // Optional concrete hero combo lookup.
    let hero_combo_slot: Option<(usize, fp_cards::Card, fp_cards::Card)> = match req.hero_cards.as_deref() {
        Some(raw) if !raw.trim().is_empty() => {
            let (c0, c1) = parse_hero_combo(raw)?;
            let board_here = view.game().board_at(node_id);
            if board_here.contains(&c0) || board_here.contains(&c1) {
                return Err(format!("hero_cards ({raw}) conflicts with board"));
            }
            let live = view.game().live_combos(node_id, acting_player);
            live.iter().position(|&(a, b)| (a == c0 && b == c1) || (a == c1 && b == c0)).map(|slot| (slot, c0, c1))
        }
        _ => None,
    };

    let strat_slice = view.strategy(node_id)?;
    let n_combos = analysis.combos.len();
    let mut hero_action_evs: Option<Vec<Option<f32>>> = None;
    let mut hero_action_freqs: Option<Vec<f32>> = None;
    let mut hero_best_ev: Option<f32> = None;
    let mut hero_best_idx: Option<usize> = None;

    if let Some((slot, _, _)) = hero_combo_slot {
        let entry = &analysis.combos[slot];
        let freqs: Vec<f32> = (0..actions_view.len()).map(|a| strat_slice[a * n_combos + slot]).collect();
        hero_action_freqs = Some(freqs);
        if let Some(aevs) = &entry.action_evs {
            let mut best = f32::NEG_INFINITY;
            let mut best_i = None;
            for (idx, &ev_opt) in aevs.iter().enumerate() {
                if let Some(ev) = ev_opt
                    && ev.is_finite()
                    && ev > best
                {
                    best = ev;
                    best_i = Some(idx);
                }
            }
            if best.is_finite() {
                hero_best_ev = Some(best);
                hero_best_idx = best_i;
            }
            hero_action_evs = Some(aevs.clone());
        }
    }

    let mut action_summaries = Vec::with_capacity(actions_view.len());
    for (idx, act) in actions_view.iter().enumerate() {
        let rfreq = range_action_freqs.get(idx).copied().unwrap_or(0.0);
        let hfreq = hero_action_freqs.as_ref().and_then(|v| v.get(idx).copied());
        let hev = hero_action_evs.as_ref().and_then(|v| v.get(idx).copied().flatten());
        let hev_bb = hev.map(|v| v / big_blind);
        let (loss_bb, loss_pct, grade) = match (hev, hero_best_ev) {
            (Some(ev), Some(best)) => {
                let loss_chips = (best - ev).max(0.0);
                let l_bb = loss_chips / big_blind;
                let l_pct = if node_pot > 0.0 { loss_chips / node_pot * 100.0 } else { 0.0 };
                (Some(l_bb), Some(l_pct), Some(grade_str(query::grade_ev_loss_pct_of_pot(l_pct)).to_string()))
            }
            _ => (None, None, None),
        };
        action_summaries.push(CoachActionSummary {
            index: idx,
            label: act.label.clone(),
            text: act.text.clone(),
            short_code: act.short_code.clone(),
            amount_to: act.amount_to,
            percent_of_pot: act.percent_of_pot,
            range_frequency: rfreq,
            hero_frequency: hfreq,
            hero_ev_chips: hev,
            hero_ev_bb: hev_bb,
            hero_ev_loss_bb: loss_bb,
            hero_ev_loss_pct_of_pot: loss_pct,
            grade,
        });
    }

    let hero = hero_combo_slot.map(|(slot, c0, c1)| {
        let entry = &analysis.combos[slot];
        let cell_idx = query::grid_cell_index(c0, c1);
        let hand_class = grid_cell_label((cell_idx / 13) as u8, (cell_idx % 13) as u8);
        let chosen_action =
            req.hero_action.as_deref().and_then(|tok| match_hero_action(&view, node_id, actions_view, tok)).and_then(
                |act_idx| {
                    let summary = action_summaries.get(act_idx)?;
                    let ev_chips = summary.hero_ev_chips?;
                    let ev_bb = summary.hero_ev_bb?;
                    let ev_loss_bb = summary.hero_ev_loss_bb?;
                    let ev_loss_pct_of_pot = summary.hero_ev_loss_pct_of_pot?;
                    let grade = summary.grade.clone()?;
                    Some(ChosenActionEval {
                        action_index: act_idx,
                        label: summary.label.clone(),
                        short_code: summary.short_code.clone(),
                        frequency: summary.hero_frequency.unwrap_or(0.0),
                        ev_chips,
                        ev_bb,
                        ev_loss_bb,
                        ev_loss_pct_of_pot,
                        grade,
                    })
                },
            );
        HeroComboCoach {
            cards: entry.cards.clone(),
            hand_class,
            reach: entry.reach,
            equity: entry.equity,
            eqr: entry.eqr,
            ev_chips: entry.ev,
            ev_bb: entry.ev.map(|v| v / big_blind),
            best_ev_chips: hero_best_ev,
            best_ev_bb: hero_best_ev.map(|v| v / big_blind),
            best_action_index: hero_best_idx,
            made_hand: entry.category.made.label().to_string(),
            draws: draw_labels(&entry.category),
            chosen_action,
        }
    });

    // Combine strategy 13×13 grid and EV/equity 13×13 grid into one unified 169-cell matrix.
    let mut range_matrix = Vec::with_capacity(169);
    for (strat_cell, anal_cell) in snapshot.grid.into_iter().zip(analysis.grid) {
        range_matrix.push(RangeMatrixCell {
            row: strat_cell.row,
            col: strat_cell.col,
            label: strat_cell.label,
            combo_count: strat_cell.combo_count,
            reach: strat_cell.reach,
            action_freqs: strat_cell.action_freqs,
            ev_chips: anal_cell.ev,
            ev_bb: anal_cell.ev.map(|v| v / big_blind),
            equity: anal_cell.equity,
        });
    }

    let elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(PostflopCoachResponse {
        street: street_str(node_view.street).to_string(),
        board: node_view.board,
        node_id,
        line: resolved.resolved_line,
        line_matched: resolved.matched,
        acting_player,
        acting_position: if acting_player == 0 { "OOP".to_string() } else { "IP".to_string() },
        pot: node_view.pot,
        effective_stack: cfg.effective_stack,
        stacks: node_view.stacks,
        big_blind: req.big_blind,
        payoff_unit: analysis.payoff_unit,
        iterations: total_iters,
        exploitability_pct_of_pot: final_exploit_pct,
        reached_target,
        timed_out,
        elapsed_ms,
        range_equity: analysis.range_summary.equity,
        opponent_range_equity: opp_analysis.range_summary.equity,
        range_ev_chips: analysis.range_summary.ev,
        range_ev_bb: analysis.range_summary.ev.map(|v| v / big_blind),
        range_eqr: analysis.range_summary.eqr,
        actions: action_summaries,
        hero,
        range_matrix,
    })
}

/// JSON entrypoint for [`solve_postflop`], called by `rivermind-node::coachSolvePostflop`.
pub fn solve_postflop_json(request_json: &str) -> Result<String, String> {
    let req: PostflopCoachRequest =
        serde_json::from_str(request_json).map_err(|e| format!("invalid postflop coach request: {e}"))?;
    let resp = solve_postflop(&req)?;
    serde_json::to_string(&resp).map_err(|e| format!("cannot serialize postflop coach response: {e}"))
}

// =====================================================================================
// PHH & PokerStars hand history parsing adapter
// =====================================================================================

/// Clean serializable representation of one chronological action in a parsed hand history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParsedActionEntry {
    /// Street name (`"preflop"`, `"flop"`, `"turn"`, `"river"`, or `"showdown"`).
    pub street: String,
    /// Player name (or `"p1"` etc. when anonymous in PHH).
    pub player: String,
    /// Action kind (`"post_ante"`, `"post_sb"`, `"post_bb"`, `"fold"`, `"check"`, `"call"`, `"bet"`, `"raise"`, `"show"`, `"muck"`).
    pub kind: String,
    /// Chip/currency amount associated with the action, when applicable.
    pub amount: Option<f64>,
    /// True when the action is explicitly marked all-in.
    pub all_in: bool,
}

/// Clean serializable seat summary in a parsed hand history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParsedSeatSummary {
    /// Table seat number (`1..=10`).
    pub seat_number: u8,
    /// Player display name.
    pub name: String,
    /// Standard position label (`"BTN/SB"`, `"SB"`, `"BB"`, `"UTG"`, `"HJ"`, `"CO"`, `"BTN"`, ...).
    pub position: String,
    /// Starting stack before blinds and antes.
    pub starting_stack: f64,
    /// Formatted hole cards (e.g. `"Ah Kh"`), if known.
    pub hole_cards: Option<String>,
    /// True when identified as Hero.
    pub is_hero: bool,
}

/// Clean serializable postflop study spot extracted from a parsed hand history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ImportedSpotSummary {
    /// Postflop street (`"flop"`, `"turn"`, or `"river"`).
    pub street: String,
    /// Space-separated board string (e.g. `"Qs Jh 2h"`).
    pub board: String,
    /// Individual canonical card strings.
    pub board_cards: Vec<String>,
    /// Active non-folded players entering this street.
    pub active_players: usize,
    /// True when heads-up with positive effective stack.
    pub solvable_heads_up: bool,
    /// Explanation when `solvable_heads_up` is `false`.
    pub unsolvable_reason: Option<String>,
    /// Out-of-position seat label, if heads-up.
    pub oop_position: Option<String>,
    /// In-position seat label, if heads-up.
    pub ip_position: Option<String>,
    /// Out-of-position player name, if heads-up.
    pub oop_player: Option<String>,
    /// In-position player name, if heads-up.
    pub ip_player: Option<String>,
    /// Exact pot entering this street in raw units.
    pub starting_pot_raw: f64,
    /// Effective stack entering this street in raw units.
    pub effective_stack_raw: f64,
    /// Exact pot entering this street in big blinds.
    pub starting_pot_bb: Option<f64>,
    /// Effective stack entering this street in big blinds.
    pub effective_stack_bb: Option<f64>,
    /// Preflop pot classification (`"limped"`, `"single_raised"`, `"three_bet"`, `"four_bet_plus"`).
    pub pot_type: String,
    /// Last preflop aggressor (`"oop"`, `"ip"`, or `"none"`).
    pub preflop_aggressor: String,
    /// Heuristic starting ranges for this spot, if solvable heads-up.
    pub suggested_ranges: Option<SuggestedRanges>,
    /// Human-readable street summary.
    pub street_summary: String,
}

/// Complete JSON-serializable summary and action log parsed from a PHH or PokerStars hand history.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ParsedHandSummary {
    /// Detected format (`"phh"` or `"pokerstars"`).
    pub format: String,
    /// Hand identifier, if present.
    pub hand_id: Option<String>,
    /// Table or event name, if present.
    pub table_name: Option<String>,
    /// True for tournament hands, false for cash games.
    pub is_tournament: bool,
    /// Amount unit kind (`"chips"` or `"currency"`).
    pub unit_kind: String,
    /// Currency symbol/code when `unit_kind == "currency"`.
    pub currency: Option<String>,
    /// Small blind size, if detected.
    pub small_blind: Option<f64>,
    /// Big blind size, if detected.
    pub big_blind: Option<f64>,
    /// Ante size, if detected.
    pub ante: Option<f64>,
    /// Number of dealt-in players.
    pub player_count: usize,
    /// Hero player name, if present.
    pub hero_name: Option<String>,
    /// Hero hole cards (`"Ah Kh"`), if present.
    pub hero_cards: Option<String>,
    /// Preflop pot classification.
    pub pot_type: String,
    /// Board cards dealt during the hand (0, 3, 4, or 5).
    pub board: Vec<String>,
    /// Seated players in postflop acting order.
    pub seats: Vec<ParsedSeatSummary>,
    /// Chronological per-street action log.
    pub actions: Vec<ParsedActionEntry>,
    /// Extracted postflop study spots ready for `solve_postflop`.
    pub spots: Vec<ImportedSpotSummary>,
    /// Non-fatal parser warnings.
    pub warnings: Vec<String>,
}

fn pot_type_str(pt: PotType) -> &'static str {
    match pt {
        PotType::Limped => "limped",
        PotType::SingleRaised => "single_raised",
        PotType::ThreeBet => "three_bet",
        PotType::FourBetPlus => "four_bet_plus",
    }
}

fn aggressor_str(agg: PreflopAggressor) -> &'static str {
    match agg {
        PreflopAggressor::Oop => "oop",
        PreflopAggressor::Ip => "ip",
        PreflopAggressor::None => "none",
    }
}

fn map_spot(spot: ImportedSpot) -> ImportedSpotSummary {
    ImportedSpotSummary {
        street: street_str(spot.street).to_string(),
        board: spot.board,
        board_cards: spot.board_cards,
        active_players: spot.active_players,
        solvable_heads_up: spot.solvable_heads_up,
        unsolvable_reason: spot.unsolvable_reason,
        oop_position: spot.oop_position,
        ip_position: spot.ip_position,
        oop_player: spot.oop_player,
        ip_player: spot.ip_player,
        starting_pot_raw: spot.starting_pot_raw,
        effective_stack_raw: spot.effective_stack_raw,
        starting_pot_bb: spot.starting_pot_bb,
        effective_stack_bb: spot.effective_stack_bb,
        pot_type: pot_type_str(spot.pot_type).to_string(),
        preflop_aggressor: aggressor_str(spot.preflop_aggressor).to_string(),
        suggested_ranges: spot.suggested_ranges,
        street_summary: spot.street_summary,
    }
}

#[derive(Deserialize)]
struct PhhActionExtract {
    #[serde(default)]
    players: Vec<String>,
    #[serde(default)]
    actions: Vec<String>,
}

fn extract_phh_actions(input: &str, parsed: &ParsedHand) -> Vec<ParsedActionEntry> {
    let trimmed = input.strip_prefix('\u{feff}').unwrap_or(input).trim();
    let Ok(doc) = toml::from_str::<PhhActionExtract>(trimmed) else {
        return Vec::new();
    };
    let name_for = |token: &str| -> Option<String> {
        let idx = token.strip_prefix('p')?.parse::<usize>().ok()?.checked_sub(1)?;
        if let Some(name) = doc.players.get(idx) {
            return Some(name.clone());
        }
        parsed.seats.get(idx).map(|s| s.name.clone()).or_else(|| Some(token.to_string()))
    };

    let mut out = Vec::new();
    let mut street = "preflop";
    let mut board_count = 0usize;
    let mut street_has_bet = true; // blinds count as an initial bet preflop

    for raw in &doc.actions {
        let parts: Vec<&str> = raw.split_whitespace().collect();
        if parts.len() < 2 {
            continue;
        }
        if parts[0] == "d" && parts[1] == "db" && parts.len() >= 3 {
            let dealt_len = parts[2].len() / 2;
            board_count += dealt_len;
            street = match board_count {
                0..=2 => "preflop",
                3 => "flop",
                4 => "turn",
                _ => "river",
            };
            street_has_bet = false;
            continue;
        }
        if parts[0] == "d" {
            continue;
        }
        let Some(player) = name_for(parts[0]) else {
            continue;
        };
        match parts[1] {
            "f" => out.push(ParsedActionEntry {
                street: street.to_string(),
                player,
                kind: "fold".to_string(),
                amount: None,
                all_in: false,
            }),
            "cc" => out.push(ParsedActionEntry {
                street: street.to_string(),
                player,
                kind: if street_has_bet { "call" } else { "check" }.to_string(),
                amount: None,
                all_in: false,
            }),
            "cbr" => {
                let amount = parts.get(2).and_then(|s| s.parse::<f64>().ok());
                let kind = if street_has_bet { "raise" } else { "bet" };
                street_has_bet = true;
                out.push(ParsedActionEntry {
                    street: street.to_string(),
                    player,
                    kind: kind.to_string(),
                    amount,
                    all_in: false,
                });
            }
            "sm" => {
                let is_show = parts.get(2).is_some_and(|c| *c != "????" && !c.is_empty());
                out.push(ParsedActionEntry {
                    street: "showdown".to_string(),
                    player,
                    kind: if is_show { "show" } else { "muck" }.to_string(),
                    amount: None,
                    all_in: false,
                });
            }
            _ => {}
        }
    }
    out
}

fn parse_first_amount(text: &str) -> Option<f64> {
    let mut started = false;
    let mut buf = String::new();
    for ch in text.chars() {
        if ch.is_ascii_digit() || (started && (ch == '.' || ch == ',')) {
            started = true;
            if ch != ',' {
                buf.push(ch);
            }
        } else if started {
            break;
        }
    }
    buf.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn extract_pokerstars_actions(input: &str) -> Vec<ParsedActionEntry> {
    let mut out = Vec::new();
    let mut street = "preflop";

    for raw in input.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with("*** HOLE CARDS ***") {
            street = "preflop";
            continue;
        }
        if line.starts_with("*** FLOP ***") {
            street = "flop";
            continue;
        }
        if line.starts_with("*** TURN ***") {
            street = "turn";
            continue;
        }
        if line.starts_with("*** RIVER ***") {
            street = "river";
            continue;
        }
        if line.starts_with("*** SHOW DOWN ***") {
            street = "showdown";
            continue;
        }
        if line.starts_with("*** SUMMARY ***") {
            break;
        }
        if line.starts_with("Seat ") || line.starts_with("Dealt to ") || line.starts_with("PokerStars ") {
            continue;
        }
        let Some((player, rest)) = line.split_once(": ") else {
            continue;
        };
        let rest = rest.trim();
        let all_in = rest.contains("all-in");

        let parsed_entry = if let Some(after) = rest.strip_prefix("posts the ante ") {
            Some(("post_ante", parse_first_amount(after)))
        } else if let Some(after) = rest.strip_prefix("posts small blind ") {
            Some(("post_sb", parse_first_amount(after)))
        } else if let Some(after) = rest.strip_prefix("posts big blind ") {
            Some(("post_bb", parse_first_amount(after)))
        } else if rest.starts_with("folds") {
            Some(("fold", None))
        } else if rest.starts_with("checks") {
            Some(("check", None))
        } else if let Some(after) = rest.strip_prefix("calls ") {
            Some(("call", parse_first_amount(after)))
        } else if let Some(after) = rest.strip_prefix("bets ") {
            Some(("bet", parse_first_amount(after)))
        } else if let Some(after) = rest.strip_prefix("raises ") {
            let target = after.split(" to ").nth(1).unwrap_or(after);
            Some(("raise", parse_first_amount(target)))
        } else if rest.starts_with("shows ") {
            Some(("show", None))
        } else if rest.starts_with("mucks") {
            Some(("muck", None))
        } else {
            None
        };

        if let Some((kind, amount)) = parsed_entry {
            out.push(ParsedActionEntry {
                street: street.to_string(),
                player: player.to_string(),
                kind: kind.to_string(),
                amount,
                all_in,
            });
        }
    }
    out
}

/// Parses a PHH or PokerStars hand history via `feltprep-engine` into a clean summary structure.
pub fn parse_hand_history(input: &str) -> Result<ParsedHandSummary, String> {
    let parsed = hh::parse_hand_history(input).map_err(|e| e.to_string())?;
    let actions = match parsed.format {
        HandHistoryFormat::Phh => extract_phh_actions(input, &parsed),
        HandHistoryFormat::PokerStars => extract_pokerstars_actions(input),
    };
    let (unit_kind, currency) = match parsed.unit {
        AmountUnit::Chips => ("chips".to_string(), None),
        AmountUnit::Currency(sym) => ("currency".to_string(), Some(sym)),
    };
    let seats = parsed
        .seats
        .into_iter()
        .map(|s| ParsedSeatSummary {
            seat_number: s.seat_number,
            name: s.name,
            position: s.position,
            starting_stack: s.starting_stack,
            hole_cards: s.hole_cards_text,
            is_hero: s.is_hero,
        })
        .collect();
    let spots = parsed.spots.into_iter().map(map_spot).collect();

    Ok(ParsedHandSummary {
        format: match parsed.format {
            HandHistoryFormat::Phh => "phh".to_string(),
            HandHistoryFormat::PokerStars => "pokerstars".to_string(),
        },
        hand_id: parsed.hand_id,
        table_name: parsed.table_name,
        is_tournament: parsed.is_tournament,
        unit_kind,
        currency,
        small_blind: parsed.small_blind,
        big_blind: parsed.big_blind,
        ante: parsed.ante,
        player_count: parsed.player_count,
        hero_name: parsed.hero_name,
        hero_cards: parsed.hero_cards,
        pot_type: pot_type_str(parsed.pot_type).to_string(),
        board: parsed.board,
        seats,
        actions,
        spots,
        warnings: parsed.warnings,
    })
}

/// JSON entrypoint for [`parse_hand_history`], called by `rivermind-node::parseHandHistory`.
pub fn parse_hand_history_json(input: &str) -> Result<String, String> {
    let summary = parse_hand_history(input)?;
    serde_json::to_string(&summary).map_err(|e| format!("cannot serialize parsed hand history: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn river_postflop_solve_returns_exact_evs_frequencies_equity_and_13x13_grid() {
        let req = PostflopCoachRequest {
            board: "Ks 7d 2c 8h 3d".into(),
            oop_range: "KK,A4s,A5s".into(),
            ip_range: "TT,JJ".into(),
            starting_pot: 100.0,
            effective_stack: 100.0,
            big_blind: 10.0,
            line: None,
            hero_cards: Some("KhKc".into()),
            hero_action: Some("allin".into()),
            bet_sizes: Some(vec![100.0]),
            raise_sizes: Some(vec![60.0]),
            raise_cap: Some(0),
            allin_threshold: Some(67.0),
            max_iterations: Some(200),
            target_exploitability: Some(0.5),
            time_limit_ms: Some(5_000),
            tournament: None,
        };
        let resp = solve_postflop(&req).unwrap();
        assert_eq!(resp.street, "river");
        assert_eq!(resp.board, vec!["Ks", "7d", "2c", "8h", "3d"]);
        assert_eq!(resp.acting_player, 0);
        assert_eq!(resp.acting_position, "OOP");
        assert!(resp.line_matched);
        assert!(resp.exploitability_pct_of_pot < 1.0, "exploitability={}", resp.exploitability_pct_of_pot);
        assert!(!resp.timed_out);

        // Range-vs-range equities are valid and complement to ~1.0.
        let oop_eq = resp.range_equity.unwrap();
        let ip_eq = resp.opponent_range_equity.unwrap();
        assert!((oop_eq + ip_eq - 1.0).abs() < 1e-3, "oop={oop_eq} ip={ip_eq}");

        // 13×13 range matrix has all 169 cells; KK cell (row 1, col 1) has positive reach.
        assert_eq!(resp.range_matrix.len(), 169);
        let kk_cell = resp.range_matrix.iter().find(|c| c.label == "KK").unwrap();
        assert_eq!((kk_cell.row, kk_cell.col), (1, 1));
        assert!(kk_cell.combo_count > 0);
        assert!(kk_cell.reach > 0.0);
        assert!(kk_cell.action_freqs.is_some());

        // Hero holding top set KK on a dry river should prefer betting/jamming over checking.
        let hero = resp.hero.as_ref().unwrap();
        assert_eq!(hero.hand_class, "KK");
        assert_eq!(hero.made_hand, "Set");
        assert!((hero.equity.unwrap() - 1.0).abs() < 1e-4);
        assert!(resp.actions.len() >= 2);
        let chosen = hero.chosen_action.as_ref().unwrap();
        assert_eq!(chosen.label, "allin");
        assert!(chosen.ev_loss_bb < 0.05, "jamming top set should have ~0 EV loss, got {}", chosen.ev_loss_bb);
        assert_eq!(chosen.grade, "best");

        // JSON entrypoint round-trips cleanly.
        let req_json = serde_json::to_string(&req).unwrap();
        let resp_json = solve_postflop_json(&req_json).unwrap();
        let decoded: PostflopCoachResponse = serde_json::from_str(&resp_json).unwrap();
        assert_eq!(decoded.actions.len(), resp.actions.len());
        assert_eq!(decoded.range_matrix.len(), 169);
    }

    #[test]
    fn postflop_solve_respects_line_navigation_and_rejects_bad_inputs() {
        let req = PostflopCoachRequest {
            board: "Ks 7d 2c 8h 3d".into(),
            oop_range: "KK,A4s,A5s".into(),
            ip_range: "TT,JJ".into(),
            starting_pot: 100.0,
            effective_stack: 100.0,
            big_blind: 10.0,
            line: Some("allin".into()),
            hero_cards: Some("JdJc".into()),
            hero_action: Some("call".into()),
            bet_sizes: Some(vec![100.0]),
            raise_sizes: Some(vec![60.0]),
            raise_cap: Some(0),
            allin_threshold: Some(67.0),
            max_iterations: Some(200),
            target_exploitability: Some(0.5),
            time_limit_ms: Some(5_000),
            tournament: None,
        };
        let resp = solve_postflop(&req).unwrap();
        assert_eq!(resp.acting_player, 1);
        assert_eq!(resp.acting_position, "IP");
        assert!(resp.line_matched);
        assert_eq!(resp.actions.len(), 2); // fold / call
        assert_eq!(resp.hero.as_ref().unwrap().hand_class, "JJ");

        // Conflicting hero card on board is rejected cleanly.
        let mut bad = req.clone();
        bad.hero_cards = Some("KsKd".into());
        assert!(solve_postflop(&bad).unwrap_err().contains("conflicts with board"));

        // Invalid JSON is rejected cleanly.
        assert!(solve_postflop_json("not json").unwrap_err().contains("invalid postflop coach request"));
    }

    #[test]
    fn parse_phh_and_pokerstars_hand_histories() {
        let phh = r#"
variant = "NT"
ante_trimming_status = true
antes = [0, 0, 0, 0, 0, 0]
blinds_or_straddles = [0.5, 1.0, 0, 0, 0, 0]
min_bet = 1.0
starting_stacks = [100.0, 100.0, 100.0, 100.0, 100.0, 100.0]
players = ["Alice", "Bob", "Carol", "Dave", "Eve", "Frank"]
currency = "USD"
table = "Study 6-Max"
hand = 42
actions = [
  "d dh p1 ????",
  "d dh p2 AcKc",
  "d dh p3 ????",
  "d dh p4 ????",
  "d dh p5 ????",
  "d dh p6 QhJd",
  "p3 f",
  "p4 f",
  "p5 f",
  "p6 cbr 2.5",
  "p1 f",
  "p2 cc",
  "d db QsJh2h",
  "p2 cc",
  "p6 cbr 2.0",
  "p2 cc",
  "d db 8c",
  "p2 cc",
  "p6 cc",
]
"#;
        let parsed_phh = parse_hand_history(phh).unwrap();
        assert_eq!(parsed_phh.format, "phh");
        assert_eq!(parsed_phh.player_count, 6);
        assert_eq!(parsed_phh.pot_type, "single_raised");
        assert_eq!(parsed_phh.board, vec!["Qs", "Jh", "2h", "8c"]);
        assert_eq!(parsed_phh.spots.len(), 2);
        assert!(parsed_phh.spots[0].solvable_heads_up);
        assert_eq!(parsed_phh.spots[0].street, "flop");
        assert!(parsed_phh.actions.iter().any(|a| a.street == "flop" && a.player == "Frank" && a.kind == "bet"));
        assert!(parsed_phh.actions.iter().any(|a| a.street == "turn" && a.player == "Bob" && a.kind == "check"));

        let ps = r#"PokerStars Hand #245819204123:  Hold'em No Limit ($0.50/$1.00 USD) - 2026/05/12 18:42:10 ET
Table 'Aetolia II' 6-max Seat #4 is the button
Seat 1: UTGPlayer ($100 in chips)
Seat 2: HJPlayer ($100 in chips)
Seat 3: COPlayer ($100 in chips)
Seat 4: Hero ($120.50 in chips)
Seat 5: SBPlayer ($98 in chips)
Seat 6: VillainBB ($100 in chips)
SBPlayer: posts small blind $0.50
VillainBB: posts big blind $1.00
*** HOLE CARDS ***
Dealt to Hero [Ah Kh]
UTGPlayer: folds
HJPlayer: folds
COPlayer: folds
Hero: raises $1.50 to $2.50
SBPlayer: folds
VillainBB: calls $1.50
*** FLOP *** [Qs Jh 2h]
VillainBB: checks
Hero: bets $2.00
VillainBB: calls $2.00
*** TURN *** [Qs Jh 2h] [8c]
VillainBB: checks
Hero: bets $6.50
VillainBB: calls $6.50
*** RIVER *** [Qs Jh 2h 8c] [4d]
VillainBB: checks
Hero: checks
*** SHOW DOWN ***
VillainBB: shows [Qd Td] (a pair of Queens)
Hero: mucks hand
VillainBB collected $21.50 from pot
*** SUMMARY ***
Total pot $22.50 | Rake $1.00
Board [Qs Jh 2h 8c 4d]
"#;
        let parsed_ps = parse_hand_history(ps).unwrap();
        assert_eq!(parsed_ps.format, "pokerstars");
        assert_eq!(parsed_ps.hero_name.as_deref(), Some("Hero"));
        assert_eq!(parsed_ps.hero_cards.as_deref(), Some("Ah Kh"));
        assert_eq!(parsed_ps.spots.len(), 3);
        assert!(parsed_ps.spots[2].solvable_heads_up);
        assert!(
            parsed_ps
                .actions
                .iter()
                .any(|a| a.street == "preflop" && a.player == "Hero" && a.kind == "raise" && a.amount == Some(2.5))
        );
        assert!(
            parsed_ps.actions.iter().any(|a| a.street == "showdown" && a.player == "VillainBB" && a.kind == "show")
        );

        // JSON entrypoint round-trip.
        let json = parse_hand_history_json(ps).unwrap();
        let decoded: ParsedHandSummary = serde_json::from_str(&json).unwrap();
        assert_eq!(decoded.hand_id, parsed_ps.hand_id);

        // Malformed / empty inputs fail cleanly.
        assert!(parse_hand_history("").is_err());
        assert!(parse_hand_history("not a poker hand").is_err());
    }

    #[test]
    fn turn_postflop_solve_and_icm_context_work_within_bounds() {
        let req = PostflopCoachRequest {
            board: "Ks 7d 2c 8h".into(),
            oop_range: "KK,AA,A4s".into(),
            ip_range: "TT,JJ,QQ".into(),
            starting_pot: 100.0,
            effective_stack: 150.0,
            big_blind: 10.0,
            line: None,
            hero_cards: Some("AhAd".into()),
            hero_action: Some("bet:50".into()),
            bet_sizes: Some(vec![50.0]),
            raise_sizes: Some(vec![60.0]),
            raise_cap: Some(1),
            allin_threshold: Some(67.0),
            max_iterations: Some(80),
            target_exploitability: Some(1.0),
            time_limit_ms: Some(5_000),
            tournament: Some(CoachTournamentInput {
                payouts: vec![500.0, 300.0, 200.0],
                stacks: vec![150.0, 300.0, 250.0, 200.0],
                seats: [0, 1],
            }),
        };
        let resp = solve_postflop(&req).unwrap();
        assert_eq!(resp.street, "turn");
        assert_eq!(resp.payoff_unit, "cste");
        assert_eq!(resp.board.len(), 4);
        assert_eq!(resp.range_matrix.len(), 169);
        let hero = resp.hero.as_ref().unwrap();
        assert_eq!(hero.hand_class, "AA");
        assert_eq!(hero.made_hand, "Overpair");
        assert!(hero.chosen_action.is_some());
    }
}
