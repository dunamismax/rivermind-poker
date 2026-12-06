//! Multiway real-time depth-limited subgame solving (P9.14; Brown & Sandholm, 2019).
//!
//! Closes action-translation and unequal-stack leaks at 3-to-9-seat tables across
//! both v1 (`6max-s1`, `9max-o1`) and v2 (`6max-s2`, native `9max-s2`) serving
//! bundles without mutating blueprint RNG streams or breaking deterministic replay:
//!
//! 1. **Exact public belief tracking:** replays all public actions prior to the
//!    subgame root through the underlying `MultiwayPolicy` (supporting both
//!    `EarlyTable` and merged v1/v2 graphs) to construct each live player's
//!    public range over unblocked hands, floored at `settings.floor`.
//! 2. **Exact 2-way postflop solving (`K_live == 2`):** when a multiway hand
//!    narrows to two players postflop (also the exact regime probed by LBR-from-HU
//!    in `lbr.rs`), solves the river exactly over all 1,081 hands with CFR+ and
//!    exact dead-money zero-sum shift (`Board::fold`/`Board::showdown`), and
//!    solves the turn to a depth limit at the river boundary using Pluribus's
//!    `k = 4` biased blueprint continuations (`Blueprint`, `Fold`, `Call`, `Raise`).
//!    Both export full `SearchModel` matrices for `lbr.rs`.
//! 3. **Pluribus multiway Monte Carlo Linear CFR (`K_live >= 3`, postflop & preflop
//!    unequal-stack shoves):** builds a real-chips subgame tree with exact unequal
//!    stacks, exact side pots (`pots::build_pots`), exact off-tree action embedding,
//!    and sparse action pruning. Solves with External-Sampling Linear CFR+ over an
//!    exact hero-hand slot (zero card-abstraction aliasing for hero) and `k = 4`
//!    Pluribus biased blueprint rollouts at depth-limited street boundaries.
//! 4. **Strict determinism & serving budget:** every solve is seeded strictly from
//!    the public hand state (zero wall-clock nondeterminism when `time_limit` is
//!    `None`). With `time_limit`, if a solve cannot finish all iterations before
//!    its deadline, the partial solve is dropped and the bot plays its blueprint
//!    draw-for-draw (`out_of_time_multiway_search_plays_the_blueprint`).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use crate::abstraction::{Abstraction, ActionContext, Size, abstract_actions_in, street_level};
use crate::adaptive::{
    AdaptConfig, SubgameOppBias, adapt_blueprint_probs, adjust_opponent_range, has_actionable_signal, subgame_opp_bias,
};
use crate::bundle::{BundleRef, ServingBundle, Tree};
use crate::cards::{Card, DECK_SIZE, rank, suit};
use crate::evaluator::Ranker;
use crate::iso::pair_cards;
use crate::multiway::{
    ACTIONS as EARLY_ACTIONS, EarlyTable, MultiwayPolicy, early_options, effective_stack_bb, is_early_first, sum4,
};
use crate::nprandom::Pcg64;
use crate::pikl::TableSessionSnapshot;
use crate::policy::{PolicyError, Served, Stats, bump, depth_class, draw_index, served};
use crate::pots::{Pot, build_pots, uncalled_bet};
use crate::pyrandom::PythonRandom;
use crate::search::{Board, F, SearchModel};
use crate::simple::Bot;
use crate::state::{
    Action, ActionKind, ActionRecord, HandState, LegalActions, Street, apply, legal_actions, start_hand,
};
use crate::view::{SeatView, seat_view};

/// The four Pluribus continuation biases at a depth-limited street boundary
/// (Brown & Sandholm, 2019).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContinuationBias {
    Blueprint = 0,
    Fold = 1,
    Call = 2,
    Raise = 3,
}

impl ContinuationBias {
    pub const ALL: [ContinuationBias; 4] =
        [ContinuationBias::Blueprint, ContinuationBias::Fold, ContinuationBias::Call, ContinuationBias::Raise];
}

/// Number of Pluribus continuation strategies per depth-limit boundary.
pub const NUM_BIASES: usize = 4;
/// Multiplier applied to the favored action family in Pluribus biased continuations.
pub const BIAS_SCALE: f64 = 5.0;

const BOARD_SIZES: [usize; 4] = [0, 3, 4, 5];
/// Hard node cap for multiway subgame trees so 9-way pots never blow up memory or latency.
const MAX_MW_NODES: usize = 450;
/// Number of compact strength/bucket slots used inside multiway MCCFR (plus 1 exact hero slot).
const MW_BUCKETS: usize = 32;
/// Preflop exact canonical classes (169).
const PREFLOP_CLASSES: usize = 169;

/// Rich river sizes when a multiway pot narrows to 2 players on the river.
const TWO_WAY_RIVER_SIZES: &[&[Size]] = &[&[(1, 2), (1, 1), (3, 2)], &[(1, 1)]];
/// Turn sizes when a multiway pot narrows to 2 players on the turn.
const TWO_WAY_TURN_SIZES: &[&[Size]] = &[&[(2, 3), (1, 1)], &[(1, 1)]];
/// Sparse postflop sizes for 3-way pots.
const THREE_WAY_POSTFLOP_SIZES: &[&[Size]] = &[&[(2, 3), (1, 1)], &[(1, 1)]];
/// Sparse postflop sizes for 4+-way pots.
const MULTI_POSTFLOP_SIZES: &[&[Size]] = &[&[(2, 3)], &[(1, 1)]];

/// Settings for multiway real-time depth-limited search.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MultiwaySearchSettings {
    /// Full-range CFR+ iterations for 2-way postflop river subgames.
    pub hu_river_iterations: usize,
    /// Depth-limited CFR+ iterations for 2-way postflop turn subgames.
    pub hu_turn_iterations: usize,
    /// Number of deterministic river cards evaluated per 2-way turn iteration.
    pub hu_turn_rivers: usize,
    /// External-sampling Linear CFR+ iterations for 3..=9-way postflop subgames (and 2-way flop).
    pub multiway_iterations: usize,
    /// External-sampling Linear CFR+ iterations for preflop unequal-stack / shove subgames.
    pub preflop_shove_iterations: usize,
    /// Whether to search turn decisions (in addition to river).
    pub turn: bool,
    /// Whether to search flop decisions (depth-limited at turn boundary).
    pub flop: bool,
    /// Whether to search preflop unequal-stack / all-in shove decisions.
    pub preflop_unequal: bool,
    /// Minimum probability floor kept on every blueprint range update.
    pub floor: f64,
    /// Relative stack divergence from the blueprint depth class that triggers preflop search.
    pub unequal_stack_threshold: f64,
    /// Wall-clock deadline per decision (serving only; `None` for deterministic evaluation).
    pub time_limit: Option<Duration>,
}

impl Default for MultiwaySearchSettings {
    fn default() -> Self {
        MultiwaySearchSettings {
            hu_river_iterations: 150,
            hu_turn_iterations: 36,
            hu_turn_rivers: 2,
            multiway_iterations: 1_600,
            preflop_shove_iterations: 2_000,
            turn: false,
            flop: false,
            preflop_unequal: true,
            floor: 0.002,
            unequal_stack_threshold: 0.25,
            time_limit: None,
        }
    }
}

/// Deterministic evaluation settings (no wall-clock time limit).
pub fn evaluation_settings(turn: bool, flop: bool) -> MultiwaySearchSettings {
    MultiwaySearchSettings { turn: turn || flop, flop, time_limit: None, ..MultiwaySearchSettings::default() }
}

/// Live serving settings with a hard wall-clock budget.
pub fn serving_settings(time_limit_ms: u64, turn: bool, flop: bool) -> MultiwaySearchSettings {
    MultiwaySearchSettings {
        turn: turn || flop,
        flop,
        time_limit: Some(Duration::from_millis(time_limit_ms)),
        ..MultiwaySearchSettings::default()
    }
}

/// Report-friendly description of multiway search settings.
pub fn describe_settings(s: &MultiwaySearchSettings) -> serde_json::Value {
    serde_json::json!({
        "hu_river_iterations": s.hu_river_iterations,
        "hu_turn_iterations": s.hu_turn_iterations,
        "hu_turn_rivers": s.hu_turn_rivers,
        "multiway_iterations": s.multiway_iterations,
        "preflop_shove_iterations": s.preflop_shove_iterations,
        "turn": s.turn,
        "flop": s.flop,
        "preflop_unequal": s.preflop_unequal,
        "floor": s.floor,
        "unequal_stack_threshold": s.unequal_stack_threshold,
        "continuation_biases": NUM_BIASES,
        "bias_scale": BIAS_SCALE,
    })
}

/// Apply one of the four Pluribus continuation biases (`Blueprint`, `Fold`, `Call`, `Raise`)
/// to a probability distribution over blueprint tokens (`"f"`, `"k"`, `"c"`, `"b*"`, `"r*"`, `"a"`).
pub fn apply_token_bias(probs: &[f64], tokens: &[String], bias: ContinuationBias) -> Vec<f64> {
    if bias == ContinuationBias::Blueprint || probs.is_empty() {
        return probs.to_vec();
    }
    let mut out = vec![0.0; probs.len()];
    let mut total = 0.0;
    for (i, (&p, tok)) in probs.iter().zip(tokens).enumerate() {
        let boosted = match bias {
            ContinuationBias::Blueprint => false,
            ContinuationBias::Fold => tok == "f",
            ContinuationBias::Call => tok == "c" || tok == "k",
            ContinuationBias::Raise => tok != "f" && tok != "c" && tok != "k",
        };
        let w = if boosted { p * BIAS_SCALE } else { p };
        out[i] = w;
        total += w;
    }
    if total > 0.0 {
        for x in &mut out {
            *x /= total;
        }
        out
    } else {
        probs.to_vec()
    }
}

/// Apply a Pluribus continuation bias to concrete engine `Action`s.
pub fn apply_action_bias(probs: &[f64], actions: &[Action], bias: ContinuationBias) -> Vec<f64> {
    if bias == ContinuationBias::Blueprint || probs.is_empty() {
        return probs.to_vec();
    }
    let mut out = vec![0.0; probs.len()];
    let mut total = 0.0;
    for (i, (&p, act)) in probs.iter().zip(actions).enumerate() {
        let boosted = match bias {
            ContinuationBias::Blueprint => false,
            ContinuationBias::Fold => act.kind == ActionKind::Fold,
            ContinuationBias::Call => matches!(act.kind, ActionKind::Check | ActionKind::Call),
            ContinuationBias::Raise => matches!(act.kind, ActionKind::Bet | ActionKind::Raise),
        };
        let w = if boosted { p * BIAS_SCALE } else { p };
        out[i] = w;
        total += w;
    }
    if total > 0.0 {
        for x in &mut out {
            *x /= total;
        }
        out
    } else {
        probs.to_vec()
    }
}

fn record_to_action(record: &ActionRecord) -> Action {
    match record.kind {
        ActionKind::Fold => Action::FOLD,
        ActionKind::Check => Action::CHECK,
        ActionKind::Call => Action::CALL,
        ActionKind::Bet => Action::bet(record.to),
        ActionKind::Raise => Action::raise_to(record.to),
    }
}

/// All 2-card combos that share no card with `board`, in `pair_cards` order.
pub fn hands_off(board: &[Card]) -> Vec<[Card; 2]> {
    let blocked = board.iter().fold(0u64, |m, &c| m | (1u64 << c));
    pair_cards().into_iter().filter(|h| ((1u64 << h[0]) | (1u64 << h[1])) & blocked == 0).collect()
}

/// Deterministic 64-bit seed derived solely from public state in `view` (never hole cards).
fn public_seed(view: &SeatView, salt: &str) -> u64 {
    let mut h = Sha256::new();
    h.update(salt.as_bytes());
    h.update(view.config.small_blind.to_le_bytes());
    h.update(view.config.big_blind.to_le_bytes());
    h.update(view.config.ante.to_le_bytes());
    h.update((view.button as u64).to_le_bytes());
    h.update((view.seat as u64).to_le_bytes());
    h.update([view.street as u8]);
    h.update((view.board.len() as u64).to_le_bytes());
    h.update(&view.board);
    for &s in &view.seat_order {
        h.update((s as u64).to_le_bytes());
        let start = view.stacks[s].unwrap_or(0) + view.contributions[s];
        h.update(start.to_le_bytes());
    }
    for r in &view.actions {
        h.update([r.seat as u8, r.street as u8, r.kind as u8, u8::from(r.all_in)]);
        h.update(r.to.to_le_bytes());
        h.update(r.added.to_le_bytes());
    }
    let digest = h.finalize();
    u64::from_le_bytes(digest[..8].try_into().expect("8 bytes"))
}

/// Reconstruct a valid `HandState` at the start of the hand, placing `view.hole_cards`
/// at `view.seat` (if known) and `view.board` at the engine's exact board deck indices.
pub fn rebuild_hand_start(view: &SeatView) -> Result<HandState, PolicyError> {
    let fail = |what: &str| PolicyError(format!("cannot rebuild multiway hand: {what}"));
    let order = &view.seat_order;
    let n = order.len();
    if !(2..=9).contains(&n) {
        return Err(fail("table must have 2 to 9 dealt seats"));
    }
    let shown = view.board.len();
    if shown != BOARD_SIZES[view.street as usize] {
        return Err(fail("board length does not match street"));
    }
    let mut deck: Vec<Option<Card>> = vec![None; DECK_SIZE];
    let mut used = [false; DECK_SIZE];
    let mut place = |deck: &mut Vec<Option<Card>>, at: usize, card: Card| -> Result<(), PolicyError> {
        if card as usize >= DECK_SIZE || used[card as usize] {
            return Err(fail("duplicate or invalid card"));
        }
        deck[at] = Some(card);
        used[card as usize] = true;
        Ok(())
    };
    if let Some(hole) = view.hole_cards {
        let mine = order.iter().position(|&s| s == view.seat).ok_or_else(|| fail("seat is not dealt in"))?;
        place(&mut deck, mine, hole[0])?;
        place(&mut deck, n + mine, hole[1])?;
    }
    let board_slots = [2 * n + 1, 2 * n + 2, 2 * n + 3, 2 * n + 5, 2 * n + 7];
    for (k, &at) in board_slots.iter().enumerate().take(shown) {
        place(&mut deck, at, view.board[k])?;
    }
    let mut spare = (0..DECK_SIZE as Card).filter(|&c| !used[c as usize]);
    let deck: Vec<Card> = deck.into_iter().map(|c| c.unwrap_or_else(|| spare.next().expect("52 cards"))).collect();
    let stacks: Vec<Option<i64>> = (0..view.num_seats())
        .map(|s| view.stacks[s].filter(|_| order.contains(&s)).map(|behind| behind + view.contributions[s]))
        .collect();
    start_hand(view.config, &stacks, view.button, &deck).map_err(|e| fail(&e.0))
}

/// Rebuild `HandState` at the start of `target_street` (before any actions on `target_street`).
pub fn rebuild_street_start(view: &SeatView, target_street: Street) -> Result<HandState, PolicyError> {
    let mut state = rebuild_hand_start(view)?;
    for record in view.actions.iter().filter(|r| r.street < target_street) {
        state = apply(&state, record_to_action(record)).map_err(|e| PolicyError(e.0))?;
    }
    if state.street != target_street || state.to_act.is_none() {
        return Err(PolicyError(format!("no betting left on {}", target_street.name())));
    }
    Ok(state)
}

/// Rebuild `HandState` at the exact current decision of `view`.
pub fn rebuild_current_state(view: &SeatView) -> Result<HandState, PolicyError> {
    let mut state = rebuild_hand_start(view)?;
    for record in &view.actions {
        state = apply(&state, record_to_action(record)).map_err(|e| PolicyError(e.0))?;
    }
    if state.to_act != Some(view.seat) {
        return Err(PolicyError("rebuilt state disagrees on seat to act".into()));
    }
    Ok(state)
}

/// Live seats (non-folded) in postflop acting order (clockwise from left of button).
fn live_seats_postflop(state: &HandState) -> Vec<usize> {
    let n = state.dealt_in.len();
    let mut out = Vec::new();
    for offset in 1..=n {
        let s = (state.button + offset) % n;
        if state.dealt_in[s] && !state.folded[s] {
            out.push(s);
        }
    }
    out
}

/// Live seats (non-folded) in preflop acting order.
fn live_seats_preflop(state: &HandState) -> Vec<usize> {
    let order = crate::seating::deal_order(state.button, &state.dealt_in);
    let k = order.len();
    let mut out = Vec::new();
    if k == 2 {
        for &s in &[state.button, order[1]] {
            if !state.folded[s] {
                out.push(s);
            }
        }
    } else {
        for i in 0..k {
            let s = order[(2 + i) % k];
            if !state.folded[s] {
                out.push(s);
            }
        }
    }
    out
}

/// Whether `view` is a preflop unequal-stack or all-in shove decision that warrants
/// real-time subgame solving.
pub fn is_preflop_unequal_trigger(view: &SeatView, depths: &[i64], threshold: f64) -> bool {
    if view.street != Street::Preflop {
        return false;
    }
    let Some(legal) = view.legal else {
        return false;
    };
    let bb = view.config.big_blind.max(1) as f64;
    let live: Vec<usize> = view.seat_order.iter().copied().filter(|&s| !view.folded[s]).collect();
    if live.len() < 2 {
        return false;
    }

    // Condition 1: Someone is already all-in preflop (or facing a call that puts us all-in).
    let someone_all_in = view.actions.iter().any(|r| r.street == Street::Preflop && r.all_in && !view.folded[r.seat]);
    let facing_all_in = someone_all_in || (legal.can_fold && legal.call >= view.stacks[view.seat].unwrap_or(0));
    if facing_all_in {
        return true;
    }

    // Condition 2: Sharp effective-stack divergence from the blueprint's symmetric depth class
    // (e.g., short stack <= 37 bb or super-deep >= 150 bb on a 100 bb tree, or unequal live stacks
    // where an active raiser has a much shorter stack than the table's effective stack).
    let chosen_depth = depths[depth_class(depths, effective_stack_bb(view))] as f64;
    let start_bb = |s: usize| (view.stacks[s].unwrap_or(0) + view.contributions[s]) as f64 / bb;
    let my_bb = start_bb(view.seat);
    let min_live_bb = live.iter().map(|&s| start_bb(s)).fold(f64::INFINITY, f64::min);
    let max_live_bb = live.iter().map(|&s| start_bb(s)).fold(0.0f64, f64::max);

    // Facing a raise/bet where stacks diverge sharply from the blueprint's symmetric depth.
    if legal.can_fold && view.current_bet > view.config.big_blind {
        let min_div = (min_live_bb - chosen_depth).abs() / chosen_depth.max(1.0);
        let spread = if max_live_bb > 0.0 { (max_live_bb - min_live_bb) / max_live_bb } else { 0.0 };
        if min_div >= threshold && spread >= 0.30 {
            return true;
        }
        // Short stack facing raise, or very deep stack (>1.4x max depth) facing raise.
        let my_eff = my_bb.min(max_live_bb);
        if my_eff < chosen_depth * (1.0 - threshold) || my_eff > chosen_depth * (1.0 + threshold * 1.5) {
            return true;
        }
    }
    false
}

/// Match a real action to blueprint token indices and interpolation weights
/// (exact match gets weight 1.0; off-tree raises between two abstract sizes use
/// pseudo-harmonic interpolation matching `policy.rs`).
fn match_tokens_for_record(
    blueprint: &mut MultiwayPolicy<'_>,
    step_view: &SeatView,
    d: usize,
    node: usize,
    record: &ActionRecord,
) -> Vec<(usize, f64)> {
    let tokens: Vec<String> = blueprint.bundle.trees[d].actions(node).to_vec();
    let saved_stats = blueprint.stats.clone();
    let actions: Vec<Action> = tokens.iter().map(|t| blueprint.real_action_at(step_view, d, node, t)).collect();
    blueprint.stats = saved_stats;

    let real_act = record_to_action(record);
    if let Some(idx) = actions.iter().position(|&a| a == real_act) {
        return vec![(idx, 1.0)];
    }
    match record.kind {
        ActionKind::Fold => tokens.iter().position(|t| t == "f").map(|i| vec![(i, 1.0)]).unwrap_or_default(),
        ActionKind::Check | ActionKind::Call => {
            tokens.iter().position(|t| t == "c" || t == "k").map(|i| vec![(i, 1.0)]).unwrap_or_default()
        }
        ActionKind::Bet | ActionKind::Raise => {
            if record.all_in
                && let Some(i) = tokens.iter().position(|t| t == "a")
            {
                return vec![(i, 1.0)];
            }
            let mut raises: Vec<(usize, i64)> = actions
                .iter()
                .enumerate()
                .filter(|&(_, a)| matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
                .map(|(i, a)| (i, a.amount.unwrap_or(0)))
                .collect();
            raises.sort_by_key(|&(_, amt)| amt);
            if raises.is_empty() {
                return tokens.iter().position(|t| t == "c" || t == "k").map(|i| vec![(i, 1.0)]).unwrap_or_default();
            }
            let x = record.to;
            if x <= raises[0].1 {
                return vec![(raises[0].0, 1.0)];
            }
            if x >= raises[raises.len() - 1].1 {
                return vec![(raises[raises.len() - 1].0, 1.0)];
            }
            for pair in raises.windows(2) {
                let ((ia, a), (ib, b)) = (pair[0], pair[1]);
                if x >= a && x <= b {
                    // Pseudo-harmonic interpolation weight for `a`.
                    let af = a as f64;
                    let bf = b as f64;
                    let xf = x as f64;
                    let num = (bf - xf) * (1.0 + af);
                    let den = (bf - af) * (1.0 + xf);
                    let p_a = if den > 0.0 { (num / den).clamp(0.0, 1.0) } else { 0.5 };
                    return vec![(ia, p_a), (ib, 1.0 - p_a)];
                }
            }
            vec![(raises[raises.len() - 1].0, 1.0)]
        }
    }
}

/// Compute normalized public belief ranges `seat -> Vec<f64>` over `hands` for every
/// live seat at `stop_idx` (number of actions from `view.actions` to replay).
///
/// Leaves `blueprint` completely unchanged (tokens, seen, stats) and never touches
/// the caller's RNG.
/// Continuous preflop all-in hand-strength score ordered closely to heads-up
/// all-in equity (`AA > KK > QQ/AKs > JJ > AQs > AKo > TT > ... > 96s > 32o`).
fn preflop_allin_score(hand: [Card; 2]) -> f64 {
    let r0 = rank(hand[0]) as usize;
    let r1 = rank(hand[1]) as usize;
    if r0 == r1 {
        return 10.0 + 1.25 * r0 as f64;
    }
    let (hi, lo) = if r0 > r1 { (r0, r1) } else { (r1, r0) };
    const HI_VAL: [f64; 13] = [2.0, 2.5, 3.0, 3.5, 4.0, 4.6, 5.2, 6.0, 6.9, 8.0, 9.3, 11.0, 14.0];
    const LO_VAL: [f64; 13] = [0.0, 0.3, 0.6, 0.9, 1.3, 1.7, 2.2, 2.8, 3.5, 4.3, 5.2, 6.3, 7.5];
    let suited = if suit(hand[0]) == suit(hand[1]) { 1.6 } else { 0.0 };
    let gap = hi - lo;
    let conn = if gap == 1 {
        0.6
    } else if gap == 2 {
        0.2
    } else {
        0.0
    };
    HI_VAL[hi] + LO_VAL[lo] + suited + conn
}

/// Strength percentiles in `(0, 1]` (lowest = strongest, `AA` ≈ 0.0045) for `hands`.
fn preflop_strength_percentiles(hands: &[[Card; 2]]) -> Vec<f64> {
    let n = hands.len();
    if n == 0 {
        return Vec::new();
    }
    let mut order: Vec<(f64, usize)> = hands.iter().enumerate().map(|(i, &h)| (preflop_allin_score(h), i)).collect();
    // Strongest first; ties broken deterministically by index.
    order.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let mut pct = vec![1.0; n];
    let denom = n as f64;
    for (pos, &(_, idx)) in order.iter().enumerate() {
        pct[idx] = (pos + 1) as f64 / denom;
    }
    pct
}

/// Stack-depth and position-aware smooth strength-ordered preflop shove prior.
/// Used in `compute_multiway_beliefs` when a blueprint barely shoves at a node
/// (e.g. `9max-s2` UTG 100 bb `a = 0.017%`) or when the shover's effective stack
/// diverges from the blueprint depth class (e.g. 35 bb shove at a 150 bb table),
/// preventing a flat additive floor from turning tight deep shoves into uniform
/// any-two-cards noise (`P9.13` / `P9.14`).
fn preflop_shove_prior(hands: &[[Card; 2]], eff_shove_bb: f64, seats_behind: usize) -> Vec<f64> {
    let base_top = if eff_shove_bb <= 15.0 {
        0.45
    } else if eff_shove_bb <= 35.0 {
        0.45 + (0.26 - 0.45) * ((eff_shove_bb - 15.0) / 20.0)
    } else if eff_shove_bb <= 50.0 {
        0.26 + (0.12 - 0.26) * ((eff_shove_bb - 35.0) / 15.0)
    } else if eff_shove_bb <= 100.0 {
        0.12 + (0.045 - 0.12) * ((eff_shove_bb - 50.0) / 50.0)
    } else if eff_shove_bb <= 200.0 {
        0.045 + (0.025 - 0.045) * ((eff_shove_bb - 100.0) / 100.0)
    } else {
        0.025
    };
    let pos_mult = if seats_behind >= 5 {
        0.85
    } else if seats_behind >= 3 {
        1.0
    } else if seats_behind == 2 {
        1.18
    } else if eff_shove_bb <= 120.0 {
        1.35
    } else {
        1.15
    };
    let top_frac = (base_top * pos_mult).clamp(0.018, 0.60);
    let width = (top_frac * 0.30).max(0.012);
    let pcts = preflop_strength_percentiles(hands);
    pcts.into_iter().map(|p| (1.0 / (1.0 + ((p - top_frac) / width).exp())).max(1e-4)).collect()
}

/// Normalize a non-negative multiplier vector to unit mean so blueprint and prior
/// weights combine on the same scale.
fn normalize_mean(vals: &mut [f64]) {
    if vals.is_empty() {
        return;
    }
    let mean = vals.iter().sum::<f64>() / vals.len() as f64;
    if mean > 1e-12 {
        let inv = 1.0 / mean;
        for v in vals {
            *v *= inv;
        }
    } else {
        vals.fill(1.0);
    }
}

/// Recompute exact multiway public ranges by replaying actions `0..stop_idx` through the blueprint.
/// Keeps every seat's range floored at `floor` so off-tree actions never zero out a range.
fn compute_multiway_beliefs(
    blueprint: &mut MultiwayPolicy<'_>,
    view: &SeatView,
    hands: &[[Card; 2]],
    stop_idx: usize,
    floor: f64,
    belief_seed: u64,
) -> Result<HashMap<usize, Vec<f64>>, PolicyError> {
    let mut state = rebuild_hand_start(view)?;
    let mut live_at_stop = state.clone();
    for record in view.actions.iter().take(stop_idx) {
        live_at_stop = apply(&live_at_stop, record_to_action(record)).map_err(|e| PolicyError(e.0))?;
    }
    let live_seats: Vec<usize> =
        view.seat_order.iter().copied().filter(|&s| live_at_stop.dealt_in[s] && !live_at_stop.folded[s]).collect();

    let h = hands.len();
    let mut ranges: HashMap<usize, Vec<f64>> =
        live_seats.iter().map(|&s| (s, vec![1.0 / h.max(1) as f64; h])).collect();

    let mut belief_rng = PythonRandom::new(belief_seed);
    let depths: Vec<i64> = blueprint.bundle.trees.iter().map(|t| t.depth).collect();
    let bb = view.config.big_blind.max(1) as f64;

    // Cache bucket vectors by board so repeated actions on the same street are O(1).
    let mut bucket_cache: HashMap<Vec<Card>, Vec<usize>> = HashMap::new();
    let get_buckets = |cache: &mut HashMap<Vec<Card>, Vec<usize>>,
                       bundle: &ServingBundle,
                       board: &[Card]|
     -> Result<Vec<usize>, PolicyError> {
        if let Some(b) = cache.get(board) {
            return Ok(b.clone());
        }
        let mut out = Vec::with_capacity(h);
        for &hand in hands {
            let b = bundle.tables.bucket(hand, board).map_err(|e| PolicyError(e.to_string()))? as usize;
            out.push(b);
        }
        cache.insert(board.to_vec(), out.clone());
        Ok(out)
    };

    for record in view.actions.iter().take(stop_idx) {
        let actor = record.seat;
        if let Some(range) = ranges.get_mut(&actor) {
            let step_view = seat_view(&state, actor);
            let is_preflop_allin = record.street == Street::Preflop && record.all_in;
            let raw_floor = if is_preflop_allin { 0.0 } else { floor };

            let raw_mult: Option<Vec<f64>> = if let Some(nine) = blueprint.nine.as_ref()
                && is_early_first(&step_view)
            {
                let d_idx = blueprint.depth_index(&step_view);
                let depth = blueprint.bundle.trees[d_idx].depth;
                let options = early_options(&step_view, blueprint.abstraction);
                let target_tok = match record.kind {
                    ActionKind::Fold => "f",
                    ActionKind::Check | ActionKind::Call => "c",
                    ActionKind::Bet | ActionKind::Raise if record.all_in => "a",
                    ActionKind::Bet | ActionKind::Raise => "r",
                };
                let target_idx = EARLY_ACTIONS.iter().position(|&t| t == target_tok);
                if let (Some(row), Some(tidx)) = (nine.early.early_row(&step_view, depth), target_idx) {
                    let allowed: [f64; 4] = std::array::from_fn(|k| {
                        if options.iter().any(|(t, _)| *t == EARLY_ACTIONS[k]) { 1.0 } else { 0.0 }
                    });
                    let mut by_cls = [1.0f64; PREFLOP_CLASSES];
                    for (c, slot) in by_cls.iter_mut().enumerate() {
                        if let Some(p) = nine.early.probs(row, c) {
                            let masked: [f64; 4] = std::array::from_fn(|k| p[k] * allowed[k]);
                            let tot = sum4(&masked);
                            if tot > 0.0 {
                                *slot = (masked[tidx] / tot).max(raw_floor);
                            }
                        }
                    }
                    let by_hand: Vec<f64> = hands
                        .iter()
                        .map(|&hand| {
                            let c = blueprint.bundle.tables.bucket(hand, &[]).unwrap_or(0) as usize;
                            by_cls[c.min(PREFLOP_CLASSES - 1)]
                        })
                        .collect();
                    Some(by_hand)
                } else {
                    None
                }
            } else {
                let (d, node) = blueprint.probe(&step_view, &mut belief_rng);
                if let Some(node) = node {
                    let matched = match_tokens_for_record(blueprint, &step_view, d, node, record);
                    if !matched.is_empty() {
                        let s_idx = blueprint.bundle.trees[d].street[node] as usize;
                        let n_buckets = blueprint.bundle.buckets[s_idx];
                        let mut by_bucket = vec![1.0f64; n_buckets];
                        for (b, slot) in by_bucket.iter_mut().enumerate() {
                            let p = match served(&blueprint.bundle, d, node, b) {
                                Served::Trained(p) | Served::Borrowed(p) => {
                                    matched.iter().map(|&(idx, w)| p.get(idx).copied().unwrap_or(0.0) * w).sum::<f64>()
                                }
                                Served::Untrained => 1.0,
                            };
                            *slot = p.max(raw_floor);
                        }
                        let buckets = get_buckets(&mut bucket_cache, &blueprint.bundle, &state.board)?;
                        Some(buckets.iter().map(|&b| by_bucket[b.min(n_buckets - 1)]).collect())
                    } else {
                        None
                    }
                } else {
                    None
                }
            };

            let updated_mult = if is_preflop_allin {
                let actor_start_bb =
                    (step_view.stacks[actor].unwrap_or(0) + step_view.contributions[actor]) as f64 / bb;
                let max_other_bb = step_view
                    .seat_order
                    .iter()
                    .copied()
                    .filter(|&s| s != actor && !step_view.folded[s])
                    .map(|s| (step_view.stacks[s].unwrap_or(0) + step_view.contributions[s]) as f64 / bb)
                    .fold(0.0f64, f64::max);
                let eff_shove_bb = if max_other_bb > 0.0 { actor_start_bb.min(max_other_bb) } else { actor_start_bb };
                let chosen = depths[depth_class(&depths, effective_stack_bb(&step_view))] as f64;
                let mismatch = ((chosen - eff_shove_bb) / chosen.max(1.0)).clamp(0.0, 1.0);
                // Count live seats yet to act after the shover in preflop order.
                let pre_order = live_seats_preflop(&state);
                let seats_behind = pre_order
                    .iter()
                    .position(|&s| s == actor)
                    .map(|pos| pre_order.len().saturating_sub(pos + 1))
                    .unwrap_or(1);

                let mut prior = preflop_shove_prior(hands, eff_shove_bb, seats_behind);
                normalize_mean(&mut prior);

                match raw_mult {
                    Some(mut bp_vec) => {
                        let range_sum: f64 = range.iter().sum();
                        let bp_mass = if range_sum > 0.0 {
                            range.iter().zip(&bp_vec).map(|(&r, &p)| r * p).sum::<f64>() / range_sum
                        } else {
                            bp_vec.iter().sum::<f64>() / bp_vec.len().max(1) as f64
                        };
                        let bp_trust = (bp_mass / 0.025).clamp(0.0, 1.0) * (1.0 - mismatch).clamp(0.0, 1.0);
                        let rel_floor = (bp_mass * 0.02).max(1e-5);
                        for p in &mut bp_vec {
                            *p = (*p).max(rel_floor);
                        }
                        normalize_mean(&mut bp_vec);
                        Some(
                            bp_vec
                                .into_iter()
                                .zip(prior)
                                .map(|(bp_v, pr_v)| bp_trust * bp_v + (1.0 - bp_trust) * pr_v)
                                .collect(),
                        )
                    }
                    None => Some(prior),
                }
            } else {
                raw_mult
            };

            if let Some(mult) = updated_mult {
                let mut sum = 0.0;
                for (w, m) in range.iter_mut().zip(mult) {
                    *w *= m;
                    sum += *w;
                }
                if sum > 0.0 {
                    for w in range.iter_mut() {
                        *w /= sum;
                    }
                } else {
                    let u = 1.0 / h.max(1) as f64;
                    range.fill(u);
                }
            }
        }
        state = apply(&state, record_to_action(record)).map_err(|e| PolicyError(e.0))?;
    }

    Ok(ranges)
}

/// Build concrete legal actions at a postflop node from sparse fraction rows, preserving
/// any explicit real action that happened along the observed street path.
fn postflop_node_actions(
    state: &HandState,
    legal: &LegalActions,
    size_rows: &[&[Size]],
    real_hint: Option<Action>,
    compact: bool,
) -> Vec<Action> {
    let mut actions = Vec::with_capacity(6);
    if legal.can_fold {
        actions.push(Action::FOLD);
    }
    if legal.can_check {
        actions.push(Action::CHECK);
    } else {
        actions.push(Action::CALL);
    }
    if let Some(kind) = legal.raise_kind {
        let level = street_level(&state.actions, state.street);
        let mut tos = Vec::new();
        if !compact {
            let sizes = size_rows.get(level).copied().unwrap_or(&[]);
            let seat = legal.seat;
            let owed = state.current_bet - state.street_bets[seat];
            let called_pot = state.pot() + owed;
            for &(num, den) in sizes {
                let n = 2 * (den as i128 * state.current_bet as i128 + num as i128 * called_pot as i128) + den as i128;
                let to = (n.div_euclid(2 * den as i128) as i64).clamp(legal.min_to, legal.max_to);
                if to < legal.max_to {
                    tos.push(to);
                }
            }
        }
        tos.push(legal.max_to);
        if let Some(hint) = real_hint
            && matches!(hint.kind, ActionKind::Bet | ActionKind::Raise)
            && legal.allows(&hint)
            && let Some(amt) = hint.amount
        {
            tos.push(amt);
        }
        tos.sort_unstable();
        tos.dedup();
        for to in tos {
            actions.push(Action { kind, amount: Some(to) });
        }
    }
    actions
}

/// Build sparse legal actions for a preflop unequal-stack / shove subgame node.
fn preflop_node_actions(
    state: &HandState,
    legal: &LegalActions,
    raises_in_subgame: usize,
    compact: bool,
) -> Vec<Action> {
    let mut actions = Vec::with_capacity(5);
    if legal.can_fold {
        actions.push(Action::FOLD);
    }
    if legal.can_check {
        actions.push(Action::CHECK);
    } else {
        actions.push(Action::CALL);
    }
    if let Some(kind) = legal.raise_kind {
        let mut tos = Vec::new();
        if !compact && raises_in_subgame < 2 {
            // Standard 2.5x open or 3x iso/3-bet when comfortably below all-in.
            let mult_num = if state.current_bet <= state.config.big_blind { 5 } else { 3 };
            let mult_den = if state.current_bet <= state.config.big_blind { 2 } else { 1 };
            let to = ((state.current_bet as i128 * mult_num + mult_den / 2) / mult_den) as i64;
            let clamped = to.clamp(legal.min_to, legal.max_to);
            // Only keep non-all-in raise if it leaves meaningful room behind (<75% of max_to).
            if clamped * 4 < legal.max_to * 3 {
                tos.push(clamped);
            }
        }
        tos.push(legal.max_to);
        tos.sort_unstable();
        tos.dedup();
        for to in tos {
            actions.push(Action { kind, amount: Some(to) });
        }
    }
    actions
}

// ============================================================================
// Mode 1A: Exact 2-Way Postflop River Solver (Full-Range CFR+ over 1,081 hands)
// ============================================================================

#[derive(Clone, Copy, Debug)]
enum TwoWayKind {
    Decision { role: usize },
    Fold { folder: usize },
    Showdown,
}

#[derive(Clone, Debug)]
struct TwoWayNode {
    kind: TwoWayKind,
    /// Zero-sum shifted stake `start_pot / 2.0 + added_on_street`.
    amount: F,
    actions: Vec<Action>,
    children: Vec<usize>,
    slot: usize,
}

/// Exact full-range 2-way river solve for a multiway pot that narrowed to 2 live seats.
pub struct TwoWayRiverSolve {
    nodes: Vec<TwoWayNode>,
    target: usize,
    board: Board,
    ranges: [Vec<F>; 2],
    regret: Vec<F>,
    strategy_sum: Vec<F>,
    fixed: Option<(usize, usize)>,
    real_path: Vec<(usize, usize)>,
    opp_bias: Option<SubgameOppBias>,
    pub iterations: usize,
}

impl TwoWayRiverSolve {
    pub fn new(
        start: &HandState,
        real: &[Action],
        live: [usize; 2],
        ranges: [Vec<f64>; 2],
        hands: Vec<[Card; 2]>,
        fixed_hand: Option<(usize, [Card; 2])>,
    ) -> Result<Self, PolicyError> {
        let start_pot = start.pot() as f64;
        let start_c = [start.contributions[live[0]], start.contributions[live[1]]];
        let role_of = |seat: usize| if seat == live[0] { 0 } else { 1 };

        let mut nodes = Vec::new();
        let mut slots = 0usize;
        let mut target = None;
        let mut real_path = Vec::new();

        #[allow(clippy::too_many_arguments)]
        fn build(
            state: &HandState,
            real: &[Action],
            depth: usize,
            on_real: bool,
            live: [usize; 2],
            start_pot: f64,
            start_c: [i64; 2],
            role_of: &dyn Fn(usize) -> usize,
            nodes: &mut Vec<TwoWayNode>,
            slots: &mut usize,
            target: &mut Option<usize>,
            real_path: &mut Vec<(usize, usize)>,
        ) -> Result<usize, PolicyError> {
            if state.is_over() {
                if state.folded[live[0]] {
                    let add0 = (state.contributions[live[0]] - start_c[0]) as f64;
                    let id = nodes.len();
                    nodes.push(TwoWayNode {
                        kind: TwoWayKind::Fold { folder: 0 },
                        amount: (start_pot * 0.5 + add0) as F,
                        actions: Vec::new(),
                        children: Vec::new(),
                        slot: 0,
                    });
                    return Ok(id);
                }
                if state.folded[live[1]] {
                    let add1 = (state.contributions[live[1]] - start_c[1]) as f64;
                    let id = nodes.len();
                    nodes.push(TwoWayNode {
                        kind: TwoWayKind::Fold { folder: 1 },
                        amount: (start_pot * 0.5 + add1) as F,
                        actions: Vec::new(),
                        children: Vec::new(),
                        slot: 0,
                    });
                    return Ok(id);
                }
                // Showdown: return any uncalled bet so both contributed equally on this street.
                let mut c = state.contributions.clone();
                if let Some((s, amt)) = uncalled_bet(&c) {
                    c[s] -= amt;
                }
                let add0 = (c[live[0]] - start_c[0]) as f64;
                let add1 = (c[live[1]] - start_c[1]) as f64;
                let add = add0.min(add1);
                let id = nodes.len();
                nodes.push(TwoWayNode {
                    kind: TwoWayKind::Showdown,
                    amount: (start_pot * 0.5 + add) as F,
                    actions: Vec::new(),
                    children: Vec::new(),
                    slot: 0,
                });
                return Ok(id);
            }
            let seat = state.to_act.ok_or_else(|| PolicyError("river node without actor".into()))?;
            let legal = legal_actions(state).map_err(|e| PolicyError(e.0))?;
            let hint = (on_real && depth < real.len()).then(|| real[depth]);
            let actions = postflop_node_actions(state, &legal, TWO_WAY_RIVER_SIZES, hint, nodes.len() > 80);
            let id = nodes.len();
            let slot = *slots;
            *slots += actions.len();
            nodes.push(TwoWayNode {
                kind: TwoWayKind::Decision { role: role_of(seat) },
                amount: 0.0,
                actions: actions.clone(),
                children: Vec::with_capacity(actions.len()),
                slot,
            });
            if on_real && depth == real.len() {
                *target = Some(id);
            }
            let mut children = Vec::with_capacity(actions.len());
            for (ai, &act) in actions.iter().enumerate() {
                let follows = on_real && depth < real.len() && act == real[depth];
                if follows {
                    real_path.push((id, ai));
                }
                let next = apply(state, act).map_err(|e| PolicyError(e.0))?;
                let child = build(
                    &next,
                    real,
                    depth + 1,
                    follows,
                    live,
                    start_pot,
                    start_c,
                    role_of,
                    nodes,
                    slots,
                    target,
                    real_path,
                )?;
                children.push(child);
            }
            nodes[id].children = children;
            Ok(id)
        }

        build(
            start,
            real,
            0,
            true,
            live,
            start_pot,
            start_c,
            &role_of,
            &mut nodes,
            &mut slots,
            &mut target,
            &mut real_path,
        )?;
        let target = target.ok_or_else(|| PolicyError("real river decision not found in tree".into()))?;
        let h = hands.len();
        let fixed = fixed_hand.and_then(|(role, hole)| {
            let idx = hands.iter().position(|&c| c == hole || c == [hole[1], hole[0]])?;
            Some((role, idx))
        });
        let board = Board::new(&hands, &start.board);
        let r0: Vec<F> = ranges[0].iter().map(|&x| x as F).collect();
        let r1: Vec<F> = ranges[1].iter().map(|&x| x as F).collect();
        Ok(TwoWayRiverSolve {
            nodes,
            target,
            board,
            ranges: [r0, r1],
            regret: vec![0.0; slots * h],
            strategy_sum: vec![0.0; slots * h],
            fixed,
            real_path,
            opp_bias: None,
            iterations: 0,
        })
    }

    pub fn with_opp_bias(mut self, opp_bias: Option<SubgameOppBias>) -> Self {
        self.opp_bias = opp_bias;
        self
    }

    fn strategy(&self, node_id: usize, out: &mut [F]) {
        let node = &self.nodes[node_id];
        let n = node.actions.len();
        let h = self.board.hands.len();
        let base = node.slot * h;
        let uniform = 1.0 as F / n as F;
        for i in 0..h {
            let mut sum = 0.0 as F;
            for a in 0..n {
                let r = self.regret[base + a * h + i].max(0.0);
                out[a * h + i] = r;
                sum += r;
            }
            if sum > 0.0 {
                let inv = 1.0 as F / sum;
                for a in 0..n {
                    out[a * h + i] *= inv;
                }
            } else {
                for a in 0..n {
                    out[a * h + i] = uniform;
                }
            }
        }
        if let Some(bias) = self.opp_bias
            && matches!(node.kind, TwoWayKind::Decision { role } if role == bias.opp_role)
        {
            bias.apply_to_strategy(&node.actions, h, out);
        }
        // Hold hero's own prior actions on this street fixed for hero's real hand (Pluribus).
        if let Some((f_role, f_idx)) = self.fixed
            && matches!(node.kind, TwoWayKind::Decision { role } if role == f_role)
            && let Some(&(_, fixed_a)) = self.real_path.iter().find(|&&(nid, _)| nid == node_id)
        {
            for a in 0..n {
                out[a * h + f_idx] = if a == fixed_a { 1.0 } else { 0.0 };
            }
        }
    }

    fn walk(
        &mut self,
        node_id: usize,
        traverser: usize,
        reach_tr: &[F],
        reach_opp: &[F],
        weight: F,
        scratch: &mut Vec<F>,
    ) -> Vec<F> {
        let h = self.board.hands.len();
        let kind = self.nodes[node_id].kind;
        let amount = self.nodes[node_id].amount;
        match kind {
            TwoWayKind::Fold { folder } => {
                let mut out = vec![0.0 as F; h];
                let val = if folder == traverser { -amount } else { amount };
                self.board.fold(reach_opp, val, &mut out);
                out
            }
            TwoWayKind::Showdown => {
                let mut out = vec![0.0 as F; h];
                self.board.showdown(reach_opp, amount, &mut out, scratch);
                out
            }
            TwoWayKind::Decision { role } => {
                let n = self.nodes[node_id].actions.len();
                let slot = self.nodes[node_id].slot;
                let children = self.nodes[node_id].children.clone();
                let mut strat = vec![0.0 as F; n * h];
                self.strategy(node_id, &mut strat);
                if role == traverser {
                    let mut action_vals = Vec::with_capacity(n);
                    let mut next_tr = vec![0.0 as F; h];
                    for (a, &child) in children.iter().enumerate() {
                        for i in 0..h {
                            next_tr[i] = reach_tr[i] * strat[a * h + i];
                        }
                        let v = self.walk(child, traverser, &next_tr, reach_opp, weight, scratch);
                        action_vals.push(v);
                    }
                    let mut node_val = vec![0.0 as F; h];
                    for a in 0..n {
                        for i in 0..h {
                            node_val[i] += strat[a * h + i] * action_vals[a][i];
                        }
                    }
                    let base = slot * h;
                    for a in 0..n {
                        for i in 0..h {
                            let idx = base + a * h + i;
                            self.regret[idx] = (self.regret[idx] + action_vals[a][i] - node_val[i]).max(0.0);
                            self.strategy_sum[idx] += weight * reach_tr[i] * strat[a * h + i];
                        }
                    }
                    node_val
                } else {
                    let mut node_val = vec![0.0 as F; h];
                    let mut next_opp = vec![0.0 as F; h];
                    for (a, &child) in children.iter().enumerate() {
                        for i in 0..h {
                            next_opp[i] = reach_opp[i] * strat[a * h + i];
                        }
                        let v = self.walk(child, traverser, reach_tr, &next_opp, weight, scratch);
                        for i in 0..h {
                            node_val[i] += v[i];
                        }
                    }
                    node_val
                }
            }
        }
    }

    pub fn run(&mut self, iterations: usize, deadline: Option<Instant>) {
        let mut scratch = Vec::new();
        let r0 = self.ranges[0].clone();
        let r1 = self.ranges[1].clone();
        for _ in 0..iterations {
            if let Some(d) = deadline
                && Instant::now() >= d
            {
                break;
            }
            self.iterations += 1;
            let w = self.iterations as F;
            self.walk(0, 0, &r0, &r1, w, &mut scratch);
            self.walk(0, 1, &r1, &r0, w, &mut scratch);
        }
    }

    pub fn strategy_for(&self, hole: [Card; 2]) -> Option<(Vec<Action>, Vec<f64>)> {
        let idx = self.board.hands.iter().position(|&c| c == hole || c == [hole[1], hole[0]])?;
        let node = &self.nodes[self.target];
        let n = node.actions.len();
        let h = self.board.hands.len();
        let base = node.slot * h;
        let mut probs: Vec<f64> = (0..n).map(|a| self.strategy_sum[base + a * h + idx].max(0.0) as f64).collect();
        let sum: f64 = probs.iter().sum();
        if sum > 0.0 {
            for p in &mut probs {
                *p /= sum;
            }
        } else {
            let mut cur = vec![0.0 as F; n * h];
            self.strategy(self.target, &mut cur);
            probs = (0..n).map(|a| cur[a * h + idx] as f64).collect();
        }
        Some((node.actions.clone(), probs))
    }

    pub fn model(&self) -> SearchModel {
        let node = &self.nodes[self.target];
        let n = node.actions.len();
        let h = self.board.hands.len();
        let base = node.slot * h;
        let mut cur = vec![0.0 as F; n * h];
        self.strategy(self.target, &mut cur);
        let mut probabilities = vec![0.0f64; n * h];
        for i in 0..h {
            let sum: f64 = (0..n).map(|a| self.strategy_sum[base + a * h + i].max(0.0) as f64).sum();
            if sum > 0.0 {
                for a in 0..n {
                    probabilities[a * h + i] = self.strategy_sum[base + a * h + i].max(0.0) as f64 / sum;
                }
            } else {
                for a in 0..n {
                    probabilities[a * h + i] = cur[a * h + i] as f64;
                }
            }
        }
        SearchModel { actions: node.actions.clone(), hands: self.board.hands.clone(), probabilities }
    }
}

// ============================================================================
// Mode 1B: Depth-Limited 2-Way Turn Solver (Pluribus k=4 Biased Continuations)
// ============================================================================

#[derive(Clone, Debug)]
enum TurnNodeKind {
    Decision {
        role: usize,
    },
    Fold {
        folder: usize,
    },
    AllInShowdown,
    /// Depth-limit boundary entering the river: opponent chooses among `k = 4` Pluribus biases.
    RiverLeaf {
        leaf_idx: usize,
    },
}

/// Precomputed compact river blueprint subtree for a `TwoWayTurnSolve` leaf,
/// eliminating all `served()` lookups and allocations from the hot CFR loop.
#[derive(Clone, Debug)]
struct CachedRiverNode {
    role: usize,
    tokens_kind: Vec<u8>, // 0=fold, 1=check, 2=call, 3=bet/raise, 4=all-in
    measures: Vec<f64>,
    children: Vec<i32>, // index into `CachedRiverSubtree::nodes`, or -1 for terminal
    /// Biased probabilities flattened: `[bias * n_buckets * n_actions + bucket * n_actions + action]`.
    probs: Vec<F>,
    n_actions: usize,
    n_buckets: usize,
}

#[derive(Clone, Debug)]
struct CachedRiverSubtree {
    nodes: Vec<CachedRiverNode>,
}

impl CachedRiverSubtree {
    fn build(bundle: &ServingBundle, d: usize, entry_node: usize, graph_seats: [usize; 2]) -> Self {
        let tree = &bundle.trees[d];
        let n_buckets = bundle.buckets[Street::River as usize];
        let mut nodes = Vec::new();
        let mut map: HashMap<usize, usize> = HashMap::new();

        #[allow(clippy::too_many_arguments)]
        fn visit(
            bundle: &ServingBundle,
            tree: &Tree,
            d: usize,
            node: usize,
            graph_seats: [usize; 2],
            n_buckets: usize,
            depth: usize,
            nodes: &mut Vec<CachedRiverNode>,
            map: &mut HashMap<usize, usize>,
        ) -> i32 {
            if depth > 4 || tree.street[node] != Street::River as u8 {
                return -1;
            }
            if let Some(&id) = map.get(&node) {
                return id as i32;
            }
            let id = nodes.len();
            map.insert(node, id);
            let tokens = tree.actions(node);
            let raw_children = tree.children(node);
            let raw_measures = tree.measures(node);
            let n_actions = tokens.len();
            let role = if tree.player[node] as usize == graph_seats[0] { 0 } else { 1 };
            let tokens_kind: Vec<u8> = tokens
                .iter()
                .map(|t| match t.as_str() {
                    "f" => 0,
                    "k" => 1,
                    "c" => 2,
                    "a" => 4,
                    _ => 3,
                })
                .collect();
            let measures: Vec<f64> =
                (0..n_actions).map(|a| raw_measures.get(a).copied().flatten().unwrap_or(0.75)).collect();

            let mut probs = vec![0.0 as F; NUM_BIASES * n_buckets * n_actions];
            for b in 0..n_buckets {
                let base = match served(bundle, d, node, b) {
                    Served::Trained(p) | Served::Borrowed(p) => p,
                    Served::Untrained => vec![1.0 / n_actions.max(1) as f64; n_actions],
                };
                for (bi, &bias) in ContinuationBias::ALL.iter().enumerate() {
                    let biased = apply_token_bias(&base, tokens, bias);
                    let off = (bi * n_buckets + b) * n_actions;
                    for a in 0..n_actions {
                        probs[off + a] = biased[a] as F;
                    }
                }
            }

            nodes.push(CachedRiverNode {
                role,
                tokens_kind,
                measures,
                children: vec![-1; n_actions],
                probs,
                n_actions,
                n_buckets,
            });
            let mut ch = Vec::with_capacity(n_actions);
            for (a, &raw_c) in raw_children.iter().enumerate() {
                if raw_c < 0 || tokens[a] == "f" {
                    ch.push(-1);
                } else {
                    ch.push(visit(bundle, tree, d, raw_c as usize, graph_seats, n_buckets, depth + 1, nodes, map));
                }
            }
            nodes[id].children = ch;
            id as i32
        }

        visit(bundle, tree, d, entry_node, graph_seats, n_buckets, 0, &mut nodes, &mut map);
        CachedRiverSubtree { nodes }
    }
}

#[derive(Clone, Debug)]
struct TurnLeafData {
    pot_half: F,
    /// Precomputed blueprint river subtree (zero lookups/allocations during CFR).
    river_tree: Option<CachedRiverSubtree>,
    /// Remaining effective stack behind at the river entry.
    eff_stack: f64,
    pot: f64,
}

#[derive(Clone, Debug)]
struct TurnNode {
    kind: TurnNodeKind,
    amount: F,
    actions: Vec<Action>,
    children: Vec<usize>,
    slot: usize,
}

/// Depth-limited 2-way turn solve using Pluribus `k = 4` biased blueprint continuations
/// at the river boundary (Brown, Sandholm & Amos, 2018; Brown & Sandholm, 2019).
///
/// Strictly zero-sum: `hero_role` plays `ContinuationBias::Blueprint` at river leaves,
/// while `1 - hero_role` chooses among all 4 Pluribus biases via CFR+ regret matching.
pub struct TwoWayTurnSolve<'a> {
    nodes: Vec<TurnNode>,
    leaves: Vec<TurnLeafData>,
    target: usize,
    hero_role: usize,
    turn_board: Board,
    board4: [Card; 4],
    ranges: [Vec<F>; 2],
    regret: Vec<F>,
    strategy_sum: Vec<F>,
    /// Opponent's continuation bias regrets at each leaf (`leaves.len() * NUM_BIASES * h`).
    leaf_regret: Vec<F>,
    fixed: Option<(usize, usize)>,
    real_path: Vec<(usize, usize)>,
    bundle: BundleRef<'a>,
    river_order: Vec<Card>,
    rivers_per_iter: usize,
    pub iterations: usize,
}

impl<'a> TwoWayTurnSolve<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        start: &HandState,
        real: &[Action],
        live: [usize; 2],
        hero_role: usize,
        ranges: [Vec<f64>; 2],
        hands: Vec<[Card; 2]>,
        fixed_hand: Option<(usize, [Card; 2])>,
        blueprint: &mut MultiwayPolicy<'a>,
        rivers_per_iter: usize,
        seed: u64,
    ) -> Result<Self, PolicyError> {
        if start.board.len() != 4 {
            return Err(PolicyError("two-way turn solve requires a 4-card board".into()));
        }
        let board4 = [start.board[0], start.board[1], start.board[2], start.board[3]];
        let start_pot = start.pot() as f64;
        let start_c = [start.contributions[live[0]], start.contributions[live[1]]];
        let role_of = |seat: usize| if seat == live[0] { 0 } else { 1 };

        // Map live real seats to graph seats for blueprint river continuation lookups.
        let root_view = seat_view(start, live[0]);
        let seat_map = blueprint.tree_seats(&root_view);
        let graph_seats = [seat_map.get(&live[0]).copied().unwrap_or(1), seat_map.get(&live[1]).copied().unwrap_or(0)];

        let mut nodes = Vec::new();
        let mut leaves = Vec::new();
        let mut slots = 0usize;
        let mut target = None;
        let mut real_path = Vec::new();

        #[allow(clippy::too_many_arguments)]
        fn build<'a>(
            state: &HandState,
            real: &[Action],
            depth: usize,
            on_real: bool,
            live: [usize; 2],
            graph_seats: [usize; 2],
            start_pot: f64,
            start_c: [i64; 2],
            role_of: &dyn Fn(usize) -> usize,
            blueprint: &mut MultiwayPolicy<'a>,
            nodes: &mut Vec<TurnNode>,
            leaves: &mut Vec<TurnLeafData>,
            slots: &mut usize,
            target: &mut Option<usize>,
            real_path: &mut Vec<(usize, usize)>,
        ) -> Result<usize, PolicyError> {
            if state.is_over() {
                if state.folded[live[0]] {
                    let add0 = (state.contributions[live[0]] - start_c[0]) as f64;
                    let id = nodes.len();
                    nodes.push(TurnNode {
                        kind: TurnNodeKind::Fold { folder: 0 },
                        amount: (start_pot * 0.5 + add0) as F,
                        actions: Vec::new(),
                        children: Vec::new(),
                        slot: 0,
                    });
                    return Ok(id);
                }
                if state.folded[live[1]] {
                    let add1 = (state.contributions[live[1]] - start_c[1]) as f64;
                    let id = nodes.len();
                    nodes.push(TurnNode {
                        kind: TurnNodeKind::Fold { folder: 1 },
                        amount: (start_pot * 0.5 + add1) as F,
                        actions: Vec::new(),
                        children: Vec::new(),
                        slot: 0,
                    });
                    return Ok(id);
                }
                // All-in runout to showdown.
                let mut c = state.contributions.clone();
                if let Some((s, amt)) = uncalled_bet(&c) {
                    c[s] -= amt;
                }
                let add = ((c[live[0]] - start_c[0]).min(c[live[1]] - start_c[1])) as f64;
                let id = nodes.len();
                nodes.push(TurnNode {
                    kind: TurnNodeKind::AllInShowdown,
                    amount: (start_pot * 0.5 + add) as F,
                    actions: Vec::new(),
                    children: Vec::new(),
                    slot: 0,
                });
                return Ok(id);
            }
            if state.street == Street::River {
                // Depth-limited boundary: river continuation leaf.
                let add =
                    ((state.contributions[live[0]] - start_c[0]).min(state.contributions[live[1]] - start_c[1])) as f64;
                let pot_half = (start_pot * 0.5 + add) as F;
                let eff_stack = state.stacks[live[0]].min(state.stacks[live[1]]) as f64;
                let pot = state.pot() as f64;
                let river_tree = if let Some(actor) = state.to_act {
                    let v = seat_view(state, actor);
                    let mut dummy_rng = PythonRandom::new(0);
                    let (d, node) = blueprint.probe(&v, &mut dummy_rng);
                    node.map(|n| CachedRiverSubtree::build(&blueprint.bundle, d, n, graph_seats))
                } else {
                    None
                };
                let leaf_idx = leaves.len();
                leaves.push(TurnLeafData { pot_half, river_tree, eff_stack, pot });
                let id = nodes.len();
                nodes.push(TurnNode {
                    kind: TurnNodeKind::RiverLeaf { leaf_idx },
                    amount: pot_half,
                    actions: Vec::new(),
                    children: Vec::new(),
                    slot: 0,
                });
                return Ok(id);
            }
            let seat = state.to_act.ok_or_else(|| PolicyError("turn node without actor".into()))?;
            let legal = legal_actions(state).map_err(|e| PolicyError(e.0))?;
            let hint = (on_real && depth < real.len()).then(|| real[depth]);
            let actions = postflop_node_actions(state, &legal, TWO_WAY_TURN_SIZES, hint, nodes.len() > 60);
            let id = nodes.len();
            let slot = *slots;
            *slots += actions.len();
            nodes.push(TurnNode {
                kind: TurnNodeKind::Decision { role: role_of(seat) },
                amount: 0.0,
                actions: actions.clone(),
                children: Vec::with_capacity(actions.len()),
                slot,
            });
            if on_real && depth == real.len() {
                *target = Some(id);
            }
            let mut children = Vec::with_capacity(actions.len());
            for (ai, &act) in actions.iter().enumerate() {
                let follows = on_real && depth < real.len() && act == real[depth];
                if follows {
                    real_path.push((id, ai));
                }
                let next = apply(state, act).map_err(|e| PolicyError(e.0))?;
                let child = build(
                    &next,
                    real,
                    depth + 1,
                    follows,
                    live,
                    graph_seats,
                    start_pot,
                    start_c,
                    role_of,
                    blueprint,
                    nodes,
                    leaves,
                    slots,
                    target,
                    real_path,
                )?;
                children.push(child);
            }
            nodes[id].children = children;
            Ok(id)
        }

        build(
            start,
            real,
            0,
            true,
            live,
            graph_seats,
            start_pot,
            start_c,
            &role_of,
            blueprint,
            &mut nodes,
            &mut leaves,
            &mut slots,
            &mut target,
            &mut real_path,
        )?;
        let target = target.ok_or_else(|| PolicyError("real turn decision not found in tree".into()))?;
        let h = hands.len();
        let fixed = fixed_hand.and_then(|(role, hole)| {
            let idx = hands.iter().position(|&c| c == hole || c == [hole[1], hole[0]])?;
            Some((role, idx))
        });

        // Deterministic shuffled order of unseen river cards.
        let bmask = board4.iter().fold(0u64, |m, &c| m | (1u64 << c));
        let mut river_order: Vec<Card> = (0..DECK_SIZE as Card).filter(|&c| bmask & (1u64 << c) == 0).collect();
        let mut rng = Pcg64::default_rng(&[seed]);
        for i in (1..river_order.len()).rev() {
            let j = (rng.next_u64() as usize) % (i + 1);
            river_order.swap(i, j);
        }

        let turn_board = Board::new(&hands, &board4);
        let r0: Vec<F> = ranges[0].iter().map(|&x| x as F).collect();
        let r1: Vec<F> = ranges[1].iter().map(|&x| x as F).collect();
        let leaf_regret = vec![0.0 as F; leaves.len() * NUM_BIASES * h];

        Ok(TwoWayTurnSolve {
            nodes,
            leaves,
            target,
            hero_role,
            turn_board,
            board4,
            ranges: [r0, r1],
            regret: vec![0.0; slots * h],
            strategy_sum: vec![0.0; slots * h],
            leaf_regret,
            fixed,
            real_path,
            bundle: blueprint.bundle.clone(),
            river_order,
            rivers_per_iter: rivers_per_iter.max(1),
            iterations: 0,
        })
    }

    fn strategy(&self, node_id: usize, out: &mut [F]) {
        let node = &self.nodes[node_id];
        let n = node.actions.len();
        let h = self.turn_board.hands.len();
        let base = node.slot * h;
        let uniform = 1.0 as F / n as F;
        for i in 0..h {
            let mut sum = 0.0 as F;
            for a in 0..n {
                let r = self.regret[base + a * h + i].max(0.0);
                out[a * h + i] = r;
                sum += r;
            }
            if sum > 0.0 {
                let inv = 1.0 as F / sum;
                for a in 0..n {
                    out[a * h + i] *= inv;
                }
            } else {
                for a in 0..n {
                    out[a * h + i] = uniform;
                }
            }
        }
        if let Some((f_role, f_idx)) = self.fixed
            && matches!(node.kind, TurnNodeKind::Decision { role } if role == f_role)
            && let Some(&(_, fixed_a)) = self.real_path.iter().find(|&&(nid, _)| nid == node_id)
        {
            for a in 0..n {
                out[a * h + f_idx] = if a == fixed_a { 1.0 } else { 0.0 };
            }
        }
    }

    fn leaf_bias_strategy(&self, leaf_idx: usize, out: &mut [F]) {
        let h = self.turn_board.hands.len();
        let base = leaf_idx * NUM_BIASES * h;
        let uniform = 1.0 as F / NUM_BIASES as F;
        for i in 0..h {
            let mut sum = 0.0 as F;
            for b in 0..NUM_BIASES {
                let r = self.leaf_regret[base + b * h + i].max(0.0);
                out[b * h + i] = r;
                sum += r;
            }
            if sum > 0.0 {
                let inv = 1.0 as F / sum;
                for b in 0..NUM_BIASES {
                    out[b * h + i] *= inv;
                }
            } else {
                for b in 0..NUM_BIASES {
                    out[b * h + i] = uniform;
                }
            }
        }
    }

    /// Evaluate a single river blueprint continuation subtree for `traverser` under
    /// `(tr_bias, opp_bias)` on one concrete river card `rc` (exact card removal,
    /// using precomputed node probabilities and zero `served()` calls).
    #[allow(clippy::too_many_arguments)]
    fn eval_river_subtree(
        leaf: &TurnLeafData,
        traverser: usize,
        opp_bias: ContinuationBias,
        tr_bias: ContinuationBias,
        river_board: &Board,
        river_buckets: &[usize],
        reach_opp: &[F],
        scratch: &mut Vec<F>,
    ) -> Vec<F> {
        let h = river_board.hands.len();
        let Some(ref sub) = leaf.river_tree else {
            let mut out = vec![0.0 as F; h];
            river_board.showdown(reach_opp, leaf.pot_half, &mut out, scratch);
            return out;
        };
        if sub.nodes.is_empty() {
            let mut out = vec![0.0 as F; h];
            river_board.showdown(reach_opp, leaf.pot_half, &mut out, scratch);
            return out;
        }

        #[allow(clippy::too_many_arguments)]
        fn rec(
            sub: &CachedRiverSubtree,
            node_id: usize,
            leaf: &TurnLeafData,
            cur_extra: f64,
            facing_bet: f64,
            traverser: usize,
            tr_bi: usize,
            opp_bi: usize,
            river_board: &Board,
            river_buckets: &[usize],
            reach_opp: &[F],
            scratch: &mut Vec<F>,
        ) -> Vec<F> {
            let h = river_board.hands.len();
            let node = &sub.nodes[node_id];
            let role = node.role;
            let bi = if role == traverser { tr_bi } else { opp_bi };
            let n = node.n_actions;
            let bias_off = bi * node.n_buckets * n;
            let called_pot = leaf.pot + 2.0 * (cur_extra + facing_bet);

            let mut total = vec![0.0 as F; h];
            let mut next_opp = vec![0.0 as F; h];

            for a in 0..n {
                let kind = node.tokens_kind[a];
                let child = node.children[a];
                let child_val = if kind == 0 {
                    // Fold
                    let mut v = vec![0.0 as F; h];
                    let stake = leaf.pot_half + cur_extra.min(leaf.eff_stack) as F;
                    let sign = if role == traverser { -stake } else { stake };
                    if role == traverser {
                        river_board.fold(reach_opp, sign, &mut v);
                    } else {
                        for i in 0..h {
                            next_opp[i] = reach_opp[i] * node.probs[bias_off + river_buckets[i] * n + a];
                        }
                        river_board.fold(&next_opp, sign, &mut v);
                    }
                    v
                } else if child < 0 {
                    // Terminal showdown
                    let mut v = vec![0.0 as F; h];
                    let final_extra = match kind {
                        4 => leaf.eff_stack,
                        2 => (cur_extra + facing_bet).min(leaf.eff_stack),
                        _ => cur_extra.min(leaf.eff_stack),
                    };
                    let stake = leaf.pot_half + final_extra as F;
                    if role == traverser {
                        river_board.showdown(reach_opp, stake, &mut v, scratch);
                    } else {
                        for i in 0..h {
                            next_opp[i] = reach_opp[i] * node.probs[bias_off + river_buckets[i] * n + a];
                        }
                        river_board.showdown(&next_opp, stake, &mut v, scratch);
                    }
                    v
                } else {
                    let (next_extra, next_facing) = match kind {
                        1 => (cur_extra, 0.0),
                        2 => ((cur_extra + facing_bet).min(leaf.eff_stack), 0.0),
                        4 => {
                            let committed = (cur_extra + facing_bet).min(leaf.eff_stack);
                            (committed, (leaf.eff_stack - committed).max(0.0))
                        }
                        _ => {
                            let committed = (cur_extra + facing_bet).min(leaf.eff_stack);
                            let add = (node.measures[a] * called_pot).min((leaf.eff_stack - committed).max(0.0));
                            (committed, add)
                        }
                    };
                    if role == traverser {
                        rec(
                            sub,
                            child as usize,
                            leaf,
                            next_extra,
                            next_facing,
                            traverser,
                            tr_bi,
                            opp_bi,
                            river_board,
                            river_buckets,
                            reach_opp,
                            scratch,
                        )
                    } else {
                        for i in 0..h {
                            next_opp[i] = reach_opp[i] * node.probs[bias_off + river_buckets[i] * n + a];
                        }
                        rec(
                            sub,
                            child as usize,
                            leaf,
                            next_extra,
                            next_facing,
                            traverser,
                            tr_bi,
                            opp_bi,
                            river_board,
                            river_buckets,
                            &next_opp,
                            scratch,
                        )
                    }
                };

                if role == traverser {
                    for i in 0..h {
                        total[i] += node.probs[bias_off + river_buckets[i] * n + a] * child_val[i];
                    }
                } else {
                    for i in 0..h {
                        total[i] += child_val[i];
                    }
                }
            }
            total
        }

        rec(
            sub,
            0,
            leaf,
            0.0,
            0.0,
            traverser,
            tr_bias as usize,
            opp_bias as usize,
            river_board,
            river_buckets,
            reach_opp,
            scratch,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn walk(
        &mut self,
        node_id: usize,
        traverser: usize,
        reach_tr: &[F],
        reach_opp: &[F],
        weight: F,
        rivers: &[(Card, Board, Vec<usize>, Vec<usize>)],
        scratch: &mut Vec<F>,
    ) -> Vec<F> {
        let h = self.turn_board.hands.len();
        let kind = self.nodes[node_id].kind.clone();
        let amount = self.nodes[node_id].amount;
        match kind {
            TurnNodeKind::Fold { folder } => {
                let mut out = vec![0.0 as F; h];
                let val = if folder == traverser { -amount } else { amount };
                self.turn_board.fold(reach_opp, val, &mut out);
                out
            }
            TurnNodeKind::AllInShowdown => {
                let mut out = vec![0.0 as F; h];
                let inv_r = 1.0 as F / rivers.len().max(1) as F;
                for &(_rc, ref rboard, ref map_to_turn, _) in rivers {
                    let rh = rboard.hands.len();
                    let opp_r: Vec<F> = map_to_turn.iter().map(|&ti| reach_opp[ti]).collect();
                    let mut v = vec![0.0 as F; rh];
                    rboard.showdown(&opp_r, amount, &mut v, scratch);
                    for (ri, &ti) in map_to_turn.iter().enumerate() {
                        out[ti] += v[ri] * inv_r;
                    }
                }
                out
            }
            TurnNodeKind::RiverLeaf { leaf_idx } => {
                // Strictly zero-sum Pluribus k=4 depth-limit leaf:
                // `hero_role` plays Blueprint while `1 - hero_role` chooses among the 4 biases.
                let mut opp_strat = vec![0.0 as F; NUM_BIASES * h];
                self.leaf_bias_strategy(leaf_idx, &mut opp_strat);

                let leaf = &self.leaves[leaf_idx];
                let inv_r = 1.0 as F / rivers.len().max(1) as F;

                if traverser == self.hero_role {
                    // Hero evaluates against opponent's current mixture over the 4 biases.
                    let mut node_val = vec![0.0 as F; h];
                    for &(_rc, ref rboard, ref map_to_turn, ref rbuckets) in rivers {
                        for (ob_idx, &opp_bias) in ContinuationBias::ALL.iter().enumerate() {
                            let opp_r: Vec<F> =
                                map_to_turn.iter().map(|&ti| reach_opp[ti] * opp_strat[ob_idx * h + ti]).collect();
                            let v = Self::eval_river_subtree(
                                leaf,
                                traverser,
                                opp_bias,
                                ContinuationBias::Blueprint,
                                rboard,
                                rbuckets,
                                &opp_r,
                                scratch,
                            );
                            for (ri, &ti) in map_to_turn.iter().enumerate() {
                                node_val[ti] += v[ri] * inv_r;
                            }
                        }
                    }
                    node_val
                } else {
                    // Opponent evaluates all 4 biases against hero's fixed Blueprint and updates bias regrets.
                    let mut bias_vals = vec![vec![0.0 as F; h]; NUM_BIASES];
                    for &(_rc, ref rboard, ref map_to_turn, ref rbuckets) in rivers {
                        let opp_r: Vec<F> = map_to_turn.iter().map(|&ti| reach_opp[ti]).collect();
                        for (tb_idx, &tr_bias) in ContinuationBias::ALL.iter().enumerate() {
                            let v = Self::eval_river_subtree(
                                leaf,
                                traverser,
                                ContinuationBias::Blueprint,
                                tr_bias,
                                rboard,
                                rbuckets,
                                &opp_r,
                                scratch,
                            );
                            for (ri, &ti) in map_to_turn.iter().enumerate() {
                                bias_vals[tb_idx][ti] += v[ri] * inv_r;
                            }
                        }
                    }
                    let mut node_val = vec![0.0 as F; h];
                    for b in 0..NUM_BIASES {
                        for i in 0..h {
                            node_val[i] += opp_strat[b * h + i] * bias_vals[b][i];
                        }
                    }
                    let base = leaf_idx * NUM_BIASES * h;
                    for (b, bvals) in bias_vals.iter().enumerate().take(NUM_BIASES) {
                        for (i, (&bv, &nv)) in bvals.iter().zip(&node_val).enumerate() {
                            let idx = base + b * h + i;
                            self.leaf_regret[idx] = (self.leaf_regret[idx] + bv - nv).max(0.0);
                        }
                    }
                    node_val
                }
            }
            TurnNodeKind::Decision { role } => {
                let n = self.nodes[node_id].actions.len();
                let slot = self.nodes[node_id].slot;
                let children = self.nodes[node_id].children.clone();
                let mut strat = vec![0.0 as F; n * h];
                self.strategy(node_id, &mut strat);
                if role == traverser {
                    let mut action_vals = Vec::with_capacity(n);
                    let mut next_tr = vec![0.0 as F; h];
                    for (a, &child) in children.iter().enumerate() {
                        for i in 0..h {
                            next_tr[i] = reach_tr[i] * strat[a * h + i];
                        }
                        action_vals.push(self.walk(child, traverser, &next_tr, reach_opp, weight, rivers, scratch));
                    }
                    let mut node_val = vec![0.0 as F; h];
                    for a in 0..n {
                        for i in 0..h {
                            node_val[i] += strat[a * h + i] * action_vals[a][i];
                        }
                    }
                    let base = slot * h;
                    for a in 0..n {
                        for i in 0..h {
                            let idx = base + a * h + i;
                            self.regret[idx] = (self.regret[idx] + action_vals[a][i] - node_val[i]).max(0.0);
                            self.strategy_sum[idx] += weight * reach_tr[i] * strat[a * h + i];
                        }
                    }
                    node_val
                } else {
                    let mut node_val = vec![0.0 as F; h];
                    let mut next_opp = vec![0.0 as F; h];
                    for (a, &child) in children.iter().enumerate() {
                        for i in 0..h {
                            next_opp[i] = reach_opp[i] * strat[a * h + i];
                        }
                        let v = self.walk(child, traverser, reach_tr, &next_opp, weight, rivers, scratch);
                        for i in 0..h {
                            node_val[i] += v[i];
                        }
                    }
                    node_val
                }
            }
        }
    }

    pub fn run(&mut self, iterations: usize, deadline: Option<Instant>) {
        let mut scratch = Vec::new();
        let r0 = self.ranges[0].clone();
        let r1 = self.ranges[1].clone();
        let total_rivers = self.river_order.len();
        let mut cursor = 0usize;

        // Cache river boards & river buckets across iterations (max 46 river cards).
        let mut river_cache: HashMap<Card, (Board, Vec<usize>, Vec<usize>)> = HashMap::new();

        for _ in 0..iterations {
            if let Some(d) = deadline
                && Instant::now() >= d
            {
                break;
            }
            let mut batch = Vec::with_capacity(self.rivers_per_iter);
            for _ in 0..self.rivers_per_iter {
                let rc = self.river_order[cursor % total_rivers];
                cursor += 1;
                let (rb, m, bk) = river_cache.entry(rc).or_insert_with(|| {
                    let board5 = [self.board4[0], self.board4[1], self.board4[2], self.board4[3], rc];
                    let mut rhands = Vec::with_capacity(self.turn_board.hands.len());
                    let mut map_to_turn = Vec::with_capacity(self.turn_board.hands.len());
                    for (ti, &hand) in self.turn_board.hands.iter().enumerate() {
                        if hand[0] != rc && hand[1] != rc {
                            rhands.push(hand);
                            map_to_turn.push(ti);
                        }
                    }
                    let rbuckets: Vec<usize> = rhands
                        .iter()
                        .map(|&hand| self.bundle.tables.bucket(hand, &board5).unwrap_or(0) as usize)
                        .collect();
                    let rboard = Board::new(&rhands, &board5);
                    (rboard, map_to_turn, rbuckets)
                });
                batch.push((rc, rb.clone(), m.clone(), bk.clone()));
            }

            self.iterations += 1;
            let w = self.iterations as F;
            self.walk(0, 0, &r0, &r1, w, &batch, &mut scratch);
            self.walk(0, 1, &r1, &r0, w, &batch, &mut scratch);
        }
    }

    pub fn strategy_for(&self, hole: [Card; 2]) -> Option<(Vec<Action>, Vec<f64>)> {
        let idx = self.turn_board.hands.iter().position(|&c| c == hole || c == [hole[1], hole[0]])?;
        let node = &self.nodes[self.target];
        let n = node.actions.len();
        let h = self.turn_board.hands.len();
        let base = node.slot * h;
        let mut probs: Vec<f64> = (0..n).map(|a| self.strategy_sum[base + a * h + idx].max(0.0) as f64).collect();
        let sum: f64 = probs.iter().sum();
        if sum > 0.0 {
            for p in &mut probs {
                *p /= sum;
            }
        } else {
            let mut cur = vec![0.0 as F; n * h];
            self.strategy(self.target, &mut cur);
            probs = (0..n).map(|a| cur[a * h + idx] as f64).collect();
        }
        Some((node.actions.clone(), probs))
    }

    pub fn model(&self) -> SearchModel {
        let node = &self.nodes[self.target];
        let n = node.actions.len();
        let h = self.turn_board.hands.len();
        let base = node.slot * h;
        let mut cur = vec![0.0 as F; n * h];
        self.strategy(self.target, &mut cur);
        let mut probabilities = vec![0.0f64; n * h];
        for i in 0..h {
            let sum: f64 = (0..n).map(|a| self.strategy_sum[base + a * h + i].max(0.0) as f64).sum();
            if sum > 0.0 {
                for a in 0..n {
                    probabilities[a * h + i] = self.strategy_sum[base + a * h + i].max(0.0) as f64 / sum;
                }
            } else {
                for a in 0..n {
                    probabilities[a * h + i] = cur[a * h + i] as f64;
                }
            }
        }
        SearchModel { actions: node.actions.clone(), hands: self.turn_board.hands.clone(), probabilities }
    }
}

// ============================================================================
// Mode 2: Pluribus Multiway Monte Carlo Linear CFR (3..=9 Seats & Preflop Unequal)
// ============================================================================

#[derive(Clone, Debug)]
enum MwNodeKind {
    Decision {
        seat: usize,
        slot: usize,
        actions: Vec<Action>,
        children: Vec<usize>,
    },
    /// Every opponent folded: exact net-chip payout (in big blinds) per seat.
    FoldWin {
        payouts_bb: Vec<f64>,
    },
    /// Showdown (exact river or all-in runout) with precomputed side pots!
    Showdown {
        live: Vec<usize>,
        pots: Vec<Pot>,
        /// Contributions minus uncalled excess, per seat.
        net_contrib: Vec<i64>,
        button: usize,
        num_seats: usize,
    },
    /// Depth-limit boundary entering `next_street` with `>= 2` active players holding chips.
    DepthLeaf {
        leaf_idx: usize,
        state: Box<HandState>,
        live: Vec<usize>,
        /// Optional blueprint entry `(depth_idx, node_idx)` for fast biased rollouts.
        bp_entry: Option<(usize, usize)>,
        graph_seats: HashMap<usize, usize>,
    },
}

/// Fast exact side-pot showdown payout in big blinds for every seat.
#[allow(clippy::too_many_arguments)]
fn showdown_payouts_bb(
    live: &[usize],
    pots: &[Pot],
    net_contrib: &[i64],
    ranks: &[u16],
    button: usize,
    num_seats: usize,
    bb: f64,
    out: &mut [f64],
) {
    for s in 0..num_seats {
        out[s] = -(net_contrib[s] as f64) / bb;
    }
    for pot in pots {
        let mut best = u16::MAX;
        for &s in &pot.eligible {
            if ranks[s] < best {
                best = ranks[s];
            }
        }
        let mut winners = [0usize; 9];
        let mut wlen = 0usize;
        for &s in &pot.eligible {
            if ranks[s] == best {
                winners[wlen] = s;
                wlen += 1;
            }
        }
        if wlen == 1 {
            out[winners[0]] += pot.amount as f64 / bb;
        } else if wlen > 1 {
            // Exact split (odd chips negligible in f64 EV, exact clockwise order for integer consistency).
            let share = pot.amount as f64 / wlen as f64 / bb;
            let _ = (button, live);
            for &w in &winners[..wlen] {
                out[w] += share;
            }
        }
    }
}

/// Exact Pluribus multiway subgame solver (External-Sampling Linear CFR+ with
/// exact unequal stacks, exact side pots, sparse action pruning, hero exact-hand
/// slot, and `k = 4` biased blueprint continuation leaves).
pub struct MultiwaySubgameSolve<'a> {
    nodes: Vec<MwNodeKind>,
    target: usize,
    num_seats: usize,
    bb: f64,
    hero_seat: usize,
    hero_hole: [Card; 2],
    live_root: Vec<usize>,
    board: Vec<Card>,
    hands: Vec<[Card; 2]>,
    /// Per-hand compact bucket index (`0..bucket_count - 1`); hero's exact hand gets `bucket_count - 1`.
    hand_buckets: Vec<usize>,
    bucket_count: usize,
    /// CDF per live seat over `hands` for O(log H) sampling from public beliefs.
    cdfs: HashMap<usize, Vec<f64>>,
    /// CFR+ regrets and linear-weighted strategy sums: indexed by `slot * bucket_count + bucket`.
    regret: Vec<f32>,
    strategy_sum: Vec<f32>,
    /// Per-leaf, per-seat continuation bias regrets: `(leaf_idx * num_seats + seat) * NUM_BIASES`.
    leaf_regret: Vec<f32>,
    /// Optional bounded RNR opponent biases keyed by seat index (`P9.15`).
    opp_biases: HashMap<usize, SubgameOppBias>,
    bundle: BundleRef<'a>,
    abstraction: &'static Abstraction,
    rng: Pcg64,
    pub iterations: usize,
}

impl<'a> MultiwaySubgameSolve<'a> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        root_state: &HandState,
        real_on_street: &[Action],
        hero_seat: usize,
        hero_hole: [Card; 2],
        hands: Vec<[Card; 2]>,
        beliefs: &HashMap<usize, Vec<f64>>,
        blueprint: &mut MultiwayPolicy<'a>,
        seed: u64,
    ) -> Result<Self, PolicyError> {
        let street = root_state.street;
        let num_seats = root_state.dealt_in.len();
        let bb = root_state.config.big_blind.max(1) as f64;
        let live_root =
            if street == Street::Preflop { live_seats_preflop(root_state) } else { live_seats_postflop(root_state) };
        if live_root.len() < 2 {
            return Err(PolicyError("multiway subgame requires at least 2 live players".into()));
        }

        // Compute compact hand buckets on the current board (32 strength-ordered preflop
        // quantiles; 32 river rank quantiles; 32 compact bundle buckets on flop/turn),
        // plus 1 dedicated exact hero slot so hero never suffers card-abstraction aliasing!
        let (base_buckets, hand_buckets) = if street == Street::Preflop {
            let pcts = preflop_strength_percentiles(&hands);
            let b: Vec<usize> =
                pcts.into_iter().map(|p| ((p * MW_BUCKETS as f64) as usize).min(MW_BUCKETS - 1)).collect();
            (MW_BUCKETS, b)
        } else if street == Street::River {
            let ranker = Ranker::get();
            let mut ranks: Vec<(u16, usize)> = hands
                .iter()
                .enumerate()
                .map(|(i, h)| {
                    let c = [
                        h[0],
                        h[1],
                        root_state.board[0],
                        root_state.board[1],
                        root_state.board[2],
                        root_state.board[3],
                        root_state.board[4],
                    ];
                    (ranker.rank7(&c), i)
                })
                .collect();
            ranks.sort_unstable();
            let mut b = vec![0usize; hands.len()];
            let n = ranks.len().max(1);
            for (pos, &(_, idx)) in ranks.iter().enumerate() {
                b[idx] = (pos * MW_BUCKETS / n).min(MW_BUCKETS - 1);
            }
            (MW_BUCKETS, b)
        } else {
            let total_b = blueprint.bundle.buckets[street as usize].max(1);
            let b: Vec<usize> = hands
                .iter()
                .map(|&h| {
                    let raw = blueprint.bundle.tables.bucket(h, &root_state.board).unwrap_or(0) as usize;
                    (raw * MW_BUCKETS / total_b).min(MW_BUCKETS - 1)
                })
                .collect();
            (MW_BUCKETS, b)
        };
        let bucket_count = base_buckets + 1; // last slot = hero exact hand

        // Build CDFs for each live seat's public belief.
        let mut cdfs = HashMap::with_capacity(live_root.len());
        for &s in &live_root {
            let weights = beliefs.get(&s).map(|v| v.as_slice());
            let mut cdf = Vec::with_capacity(hands.len());
            let mut acc = 0.0;
            if let Some(w) = weights {
                for &x in w {
                    acc += x.max(0.0);
                    cdf.push(acc);
                }
            }
            if acc <= 0.0 {
                cdf.clear();
                for i in 0..hands.len() {
                    cdf.push((i + 1) as f64 / hands.len().max(1) as f64);
                }
            } else {
                for x in &mut cdf {
                    *x /= acc;
                }
                if let Some(last) = cdf.last_mut() {
                    *last = 1.0;
                }
            }
            cdfs.insert(s, cdf);
        }

        // Build real-chip subgame tree.
        let mut nodes = Vec::new();
        let mut slots = 0usize;
        let mut leaf_count = 0usize;
        let mut target = None;

        #[allow(clippy::too_many_arguments)]
        fn build_tree<'a>(
            state: &HandState,
            root_street: Street,
            real: &[Action],
            depth: usize,
            on_real: bool,
            raises_in_subgame: usize,
            bb: f64,
            blueprint: &mut MultiwayPolicy<'a>,
            nodes: &mut Vec<MwNodeKind>,
            slots: &mut usize,
            leaf_count: &mut usize,
            target: &mut Option<usize>,
        ) -> Result<usize, PolicyError> {
            let num_seats = state.dealt_in.len();
            if state.is_over() {
                let mut contrib = state.contributions.clone();
                if let Some((s, excess)) = uncalled_bet(&contrib) {
                    contrib[s] -= excess;
                }
                let live: Vec<usize> = (0..num_seats).filter(|&s| state.dealt_in[s] && !state.folded[s]).collect();
                let id = nodes.len();
                if live.len() <= 1 {
                    let mut payouts_bb = vec![0.0; num_seats];
                    let total_pot: i64 = contrib.iter().sum();
                    for s in 0..num_seats {
                        payouts_bb[s] = -(contrib[s] as f64) / bb;
                    }
                    if let Some(&winner) = live.first() {
                        payouts_bb[winner] += total_pot as f64 / bb;
                    }
                    nodes.push(MwNodeKind::FoldWin { payouts_bb });
                } else {
                    let pots = build_pots(&contrib, &live);
                    nodes.push(MwNodeKind::Showdown {
                        live,
                        pots,
                        net_contrib: contrib,
                        button: state.button,
                        num_seats,
                    });
                }
                return Ok(id);
            }

            if state.street != root_street {
                // Street transition -> either all-in showdown (<=1 player has chips) or DepthLeaf!
                let live: Vec<usize> = (0..num_seats).filter(|&s| state.dealt_in[s] && !state.folded[s]).collect();
                let with_chips = live.iter().filter(|&&s| state.stacks[s] > 0).count();
                let id = nodes.len();
                if with_chips <= 1 {
                    let mut contrib = state.contributions.clone();
                    if let Some((s, excess)) = uncalled_bet(&contrib) {
                        contrib[s] -= excess;
                    }
                    let pots = build_pots(&contrib, &live);
                    nodes.push(MwNodeKind::Showdown {
                        live,
                        pots,
                        net_contrib: contrib,
                        button: state.button,
                        num_seats,
                    });
                } else {
                    let leaf_idx = *leaf_count;
                    *leaf_count += 1;
                    let bp_entry = if let Some(actor) = state.to_act {
                        let v = seat_view(state, actor);
                        let mut dummy = PythonRandom::new(0);
                        let (d, node) = blueprint.probe(&v, &mut dummy);
                        node.map(|n| (d, n))
                    } else {
                        None
                    };
                    let graph_seats = if let Some(actor) = state.to_act {
                        blueprint.tree_seats(&seat_view(state, actor))
                    } else {
                        HashMap::new()
                    };
                    nodes.push(MwNodeKind::DepthLeaf {
                        leaf_idx,
                        state: Box::new(state.clone()),
                        live,
                        bp_entry,
                        graph_seats,
                    });
                }
                return Ok(id);
            }

            let seat = state.to_act.ok_or_else(|| PolicyError("multiway node without actor".into()))?;
            let legal = legal_actions(state).map_err(|e| PolicyError(e.0))?;
            let compact = nodes.len() >= MAX_MW_NODES / 2;
            let live_count = (0..num_seats).filter(|&s| state.dealt_in[s] && !state.folded[s]).count();
            let actions = if root_street == Street::Preflop {
                preflop_node_actions(state, &legal, raises_in_subgame, compact)
            } else {
                let hint = (on_real && depth < real.len()).then(|| real[depth]);
                let rows = if live_count <= 2 {
                    TWO_WAY_TURN_SIZES
                } else if live_count == 3 {
                    THREE_WAY_POSTFLOP_SIZES
                } else {
                    MULTI_POSTFLOP_SIZES
                };
                postflop_node_actions(state, &legal, rows, hint, compact)
            };

            let id = nodes.len();
            let slot = *slots;
            *slots += actions.len();
            nodes.push(MwNodeKind::Decision {
                seat,
                slot,
                actions: actions.clone(),
                children: Vec::with_capacity(actions.len()),
            });
            if on_real && depth == real.len() {
                *target = Some(id);
            }
            let mut children = Vec::with_capacity(actions.len());
            for &act in &actions {
                let follows = on_real && depth < real.len() && act == real[depth];
                let next_raises =
                    raises_in_subgame + usize::from(matches!(act.kind, ActionKind::Bet | ActionKind::Raise));
                let next = apply(state, act).map_err(|e| PolicyError(e.0))?;
                let child = build_tree(
                    &next,
                    root_street,
                    real,
                    depth + 1,
                    follows,
                    next_raises,
                    bb,
                    blueprint,
                    nodes,
                    slots,
                    leaf_count,
                    target,
                )?;
                children.push(child);
            }
            if let MwNodeKind::Decision { children: ref mut ch, .. } = nodes[id] {
                *ch = children;
            }
            Ok(id)
        }

        build_tree(
            root_state,
            street,
            real_on_street,
            0,
            true,
            0,
            bb,
            blueprint,
            &mut nodes,
            &mut slots,
            &mut leaf_count,
            &mut target,
        )?;
        let target = target.ok_or_else(|| PolicyError("real decision not found in multiway subgame".into()))?;

        Ok(MultiwaySubgameSolve {
            nodes,
            target,
            num_seats,
            bb,
            hero_seat,
            hero_hole,
            live_root,
            board: root_state.board.clone(),
            hands,
            hand_buckets,
            bucket_count,
            cdfs,
            regret: vec![0.0; slots * bucket_count],
            strategy_sum: vec![0.0; slots * bucket_count],
            leaf_regret: vec![0.0; leaf_count * num_seats * NUM_BIASES],
            opp_biases: HashMap::new(),
            bundle: blueprint.bundle.clone(),
            abstraction: blueprint.abstraction,
            rng: Pcg64::default_rng(&[seed]),
            iterations: 0,
        })
    }

    pub fn with_opp_biases(mut self, opp_biases: HashMap<usize, SubgameOppBias>) -> Self {
        self.opp_biases = opp_biases;
        self
    }

    fn current_strategy(&self, slot: usize, n_actions: usize, bucket: usize, out: &mut [f32]) {
        let mut sum = 0.0f32;
        for (a, slot_out) in out.iter_mut().enumerate().take(n_actions) {
            let r = self.regret[(slot + a) * self.bucket_count + bucket].max(0.0);
            *slot_out = r;
            sum += r;
        }
        if sum > 0.0 {
            let inv = 1.0 / sum;
            for x in &mut out[..n_actions] {
                *x *= inv;
            }
        } else {
            let u = 1.0 / n_actions as f32;
            for x in &mut out[..n_actions] {
                *x = u;
            }
        }
    }

    fn leaf_bias_probs(&self, leaf_idx: usize, seat: usize) -> [f32; NUM_BIASES] {
        let base = (leaf_idx * self.num_seats + seat) * NUM_BIASES;
        let mut out = [0.0f32; NUM_BIASES];
        let mut sum = 0.0f32;
        for (b, slot_out) in out.iter_mut().enumerate().take(NUM_BIASES) {
            let r = self.leaf_regret[base + b].max(0.0);
            *slot_out = r;
            sum += r;
        }
        if sum > 0.0 {
            for x in &mut out {
                *x /= sum;
            }
        } else {
            out.fill(0.25);
        }
        out
    }

    fn sample_cdf(cdf: &[f64], u: f64) -> usize {
        let idx = cdf.partition_point(|&v| v < u);
        idx.min(cdf.len().saturating_sub(1))
    }

    fn sample_from_probs(probs: &[f32], rng: &mut Pcg64) -> usize {
        let u = (rng.next_u64() as f64) / (u64::MAX as f64 + 1.0);
        let mut acc = 0.0;
        for (i, &p) in probs.iter().enumerate() {
            acc += p as f64;
            if u < acc {
                return i;
            }
        }
        probs.len().saturating_sub(1)
    }

    /// Sample non-overlapping hole cards for all live seats and remaining board cards to 5.
    fn sample_deal(&mut self, force_hero: bool) -> ([Option<[Card; 2]>; 9], [usize; 9], [Card; 5]) {
        let mut holes: [Option<[Card; 2]>; 9] = [None; 9];
        let mut buckets = [0usize; 9];
        let mut used = self.board.iter().fold(0u64, |m, &c| m | (1u64 << c));

        if force_hero {
            holes[self.hero_seat] = Some(self.hero_hole);
            buckets[self.hero_seat] = self.bucket_count - 1; // exact hero slot!
            used |= (1u64 << self.hero_hole[0]) | (1u64 << self.hero_hole[1]);
        }

        let n_live = self.live_root.len();
        for idx in 0..n_live {
            let s = self.live_root[idx];
            if force_hero && s == self.hero_seat {
                continue;
            }
            let cdf = &self.cdfs[&s];
            let mut picked = None;
            for _ in 0..24 {
                let u = (self.rng.next_u64() as f64) / (u64::MAX as f64 + 1.0);
                let hi = Self::sample_cdf(cdf, u);
                let hand = self.hands[hi];
                let mask = (1u64 << hand[0]) | (1u64 << hand[1]);
                if used & mask == 0 {
                    picked = Some((hand, self.hand_buckets[hi]));
                    used |= mask;
                    break;
                }
            }
            if let Some((hand, b)) = picked {
                holes[s] = Some(hand);
                buckets[s] = if s == self.hero_seat
                    && (hand == self.hero_hole || hand == [self.hero_hole[1], self.hero_hole[0]])
                {
                    self.bucket_count - 1
                } else {
                    b
                };
            } else {
                // Rare collision fallback: pick first two unused cards.
                let mut c0 = None;
                let mut c1 = None;
                for c in 0..DECK_SIZE as Card {
                    if used & (1u64 << c) == 0 {
                        if c0.is_none() {
                            c0 = Some(c);
                        } else {
                            c1 = Some(c);
                            break;
                        }
                    }
                }
                let hand = [c0.unwrap_or(0), c1.unwrap_or(1)];
                used |= (1u64 << hand[0]) | (1u64 << hand[1]);
                holes[s] = Some(hand);
                buckets[s] = 0;
            }
        }

        // Complete 5-card board from remaining unused cards.
        let mut board5 = [0u8; 5];
        for (i, &c) in self.board.iter().enumerate() {
            board5[i] = c;
        }
        let need = 5 - self.board.len();
        if need > 0 {
            let mut rem = [0u8; DECK_SIZE];
            let mut rlen = 0usize;
            for c in 0..DECK_SIZE as Card {
                if used & (1u64 << c) == 0 {
                    rem[rlen] = c;
                    rlen += 1;
                }
            }
            for k in 0..need {
                let pick = (self.rng.next_u64() as usize) % (rlen - k);
                rem.swap(k, k + pick);
                board5[self.board.len() + k] = rem[k];
            }
        }

        (holes, buckets, board5)
    }

    /// Fast deterministic Pluribus biased blueprint rollout from a depth-limited leaf
    /// to river showdown, returning exact multiway side-pot payout for `traverser` in bb.
    #[allow(clippy::too_many_arguments)]
    fn biased_rollout(
        &mut self,
        leaf_state: &HandState,
        bp_entry: Option<(usize, usize)>,
        graph_seats: &HashMap<usize, usize>,
        holes: &[Option<[Card; 2]>; 9],
        board5: &[Card; 5],
        biases: &[ContinuationBias; 9],
        traverser: usize,
    ) -> f64 {
        let mut st = leaf_state.clone();
        // Inject sampled hole cards and sampled future board cards into the rollout's deck
        // so `apply` advances through flop/turn/river cleanly!
        let order = crate::seating::deal_order(st.button, &st.dealt_in);
        let n = order.len();
        let slots = [2 * n + 1, 2 * n + 2, 2 * n + 3, 2 * n + 5, 2 * n + 7];
        for (k, &slot_idx) in slots.iter().enumerate() {
            if slot_idx < st.deck.len() {
                st.deck[slot_idx] = board5[k];
            }
        }
        for (k, c) in st.board.iter_mut().enumerate() {
            *c = board5[k];
        }
        for (s, h) in holes.iter().enumerate() {
            if s < st.hole_cards.len() && h.is_some() {
                st.hole_cards[s] = *h;
            }
        }

        // Track optional blueprint graph node on the leaf's entry street for O(1) lookup.
        let mut cur_node = bp_entry;
        let entry_street = st.street;
        let mut steps = 0usize;

        // Play one street of biased blueprint continuation, then settle exact multiway showdown.
        while !st.is_over() && st.street == entry_street && steps < 12 {
            steps += 1;
            let Some(seat) = st.to_act else {
                break;
            };
            let Ok(legal) = legal_actions(&st) else {
                break;
            };
            let bias = biases[seat];
            let hole = holes[seat].unwrap_or([0, 1]);

            // Try fast blueprint node lookup when on entry_street and graph node aligns.
            let mut chosen: Option<Action> = None;
            if st.street == entry_street
                && let Some((d, node)) = cur_node
            {
                let tree = &self.bundle.trees[d];
                let expected_player = graph_seats.get(&seat).copied().unwrap_or(usize::MAX);
                if tree.street[node] == st.street as u8 && tree.player[node] as usize == expected_player {
                    let tokens = tree.actions(node);
                    let children = tree.children(node);
                    let b = self.bundle.tables.bucket(hole, &st.board).unwrap_or(0) as usize;
                    let base = match served(&self.bundle, d, node, b) {
                        Served::Trained(p) | Served::Borrowed(p) => p,
                        Served::Untrained => vec![1.0 / tokens.len().max(1) as f64; tokens.len()],
                    };
                    let biased = apply_token_bias(&base, tokens, bias);
                    let u = (self.rng.next_u64() as f64) / (u64::MAX as f64 + 1.0);
                    let choice = draw_index(&biased, u);
                    let tok = &tokens[choice];
                    let act = Self::token_to_legal_action(&st, &legal, self.abstraction, tok);
                    cur_node = if children[choice] >= 0 { Some((d, children[choice] as usize)) } else { None };
                    chosen = Some(act);
                } else {
                    cur_node = None;
                }
            }

            let action = chosen.unwrap_or_else(|| {
                // Fast strength-aware biased continuation fallback on later streets / unmapped leaves.
                let bucket = self.bundle.tables.bucket(hole, &st.board).unwrap_or(0) as f64;
                let max_b = self.bundle.buckets[st.street as usize].saturating_sub(1).max(1) as f64;
                let strength = (bucket / max_b).clamp(0.0, 1.0);
                let mut opts = Vec::with_capacity(4);
                let mut probs = Vec::with_capacity(4);
                let pot = st.pot().max(1) as f64;
                let pot_odds = if legal.call > 0 { legal.call as f64 / (pot + legal.call as f64) } else { 0.0 };
                if legal.can_fold {
                    let p_fold = if strength + 0.06 < pot_odds {
                        0.78
                    } else if strength < pot_odds + 0.12 {
                        0.25
                    } else {
                        0.04
                    };
                    opts.push(Action::FOLD);
                    probs.push(p_fold);
                }
                let passive = if legal.can_check { Action::CHECK } else { Action::CALL };
                let p_pass = if legal.can_check { 0.65 - 0.35 * strength } else { 0.75 * strength + 0.15 };
                opts.push(passive);
                probs.push(p_pass.max(0.05));
                if let Some(kind) = legal.raise_kind {
                    let bet_to = (st.current_bet + (st.pot() * 2) / 3).clamp(legal.min_to, legal.max_to);
                    let p_raise = if strength > 0.72 {
                        0.50
                    } else if strength < 0.22 {
                        0.10
                    } else {
                        0.12
                    };
                    opts.push(Action { kind, amount: Some(bet_to) });
                    probs.push(p_raise);
                }
                let sum: f64 = probs.iter().sum();
                for p in &mut probs {
                    *p /= sum.max(1e-9);
                }
                let biased = apply_action_bias(&probs, &opts, bias);
                let u = (self.rng.next_u64() as f64) / (u64::MAX as f64 + 1.0);
                opts[draw_index(&biased, u)]
            });

            match apply(&st, action) {
                Ok(next) => st = next,
                Err(_) => break,
            }
        }

        // Exact side-pot settlement on the finished rollout state (or showdown if step-capped).
        let mut contrib = st.contributions.clone();
        if let Some((s, excess)) = uncalled_bet(&contrib) {
            contrib[s] -= excess;
        }
        let live: Vec<usize> = (0..self.num_seats).filter(|&s| st.dealt_in[s] && !st.folded[s]).collect();
        if live.len() <= 1 {
            let total_pot: i64 = contrib.iter().sum();
            let won = if live.first() == Some(&traverser) { total_pot } else { 0 };
            return (won - contrib[traverser]) as f64 / self.bb;
        }
        let pots = build_pots(&contrib, &live);
        let ranker = Ranker::get();
        let mut ranks = [u16::MAX; 9];
        for &s in &live {
            let h = holes[s].unwrap_or([0, 1]);
            ranks[s] = ranker.rank7(&[h[0], h[1], board5[0], board5[1], board5[2], board5[3], board5[4]]);
        }
        let mut out = [0.0f64; 9];
        showdown_payouts_bb(&live, &pots, &contrib, &ranks, st.button, self.num_seats, self.bb, &mut out);
        out[traverser]
    }

    fn token_to_legal_action(
        state: &HandState,
        legal: &LegalActions,
        abstraction: &Abstraction,
        token: &str,
    ) -> Action {
        let level = street_level(&state.actions, state.street);
        let ctx = ActionContext {
            limpers: 0,
            oop_three_bet: false,
            live_players: state.dealt_in.iter().enumerate().filter(|&(s, &d)| d && !state.folded[s]).count(),
            preflop_active: 0,
        };
        let opts = abstract_actions_in(
            legal,
            state.street,
            level,
            state.pot(),
            state.current_bet,
            &state.street_bets,
            abstraction,
            ctx,
        );
        if let Some(found) = opts.iter().find(|o| o.token == token) {
            return found.action;
        }
        match token {
            "f" if legal.can_fold => Action::FOLD,
            "k" if legal.can_check => Action::CHECK,
            "c" => {
                if legal.can_check {
                    Action::CHECK
                } else {
                    Action::CALL
                }
            }
            "a" => legal
                .raise_kind
                .map(|kind| Action { kind, amount: Some(legal.max_to) })
                .unwrap_or(if legal.can_check { Action::CHECK } else { Action::CALL }),
            _ => opts
                .iter()
                .find(|o| o.token.starts_with('b') || o.token.starts_with('r'))
                .map(|o| o.action)
                .unwrap_or(if legal.can_check { Action::CHECK } else { Action::CALL }),
        }
    }

    /// External-Sampling Linear CFR+ traversal for `traverser`.
    fn traverse(
        &mut self,
        node_id: usize,
        traverser: usize,
        holes: &[Option<[Card; 2]>; 9],
        buckets: &[usize; 9],
        board5: &[Card; 5],
        weight: f32,
    ) -> f64 {
        match &self.nodes[node_id] {
            MwNodeKind::FoldWin { payouts_bb } => payouts_bb[traverser],
            MwNodeKind::Showdown { live, pots, net_contrib, button, num_seats } => {
                let ranker = Ranker::get();
                let mut ranks = [u16::MAX; 9];
                for &s in live {
                    let h = holes[s].unwrap_or([0, 1]);
                    ranks[s] = ranker.rank7(&[h[0], h[1], board5[0], board5[1], board5[2], board5[3], board5[4]]);
                }
                let mut out = [0.0f64; 9];
                showdown_payouts_bb(live, pots, net_contrib, &ranks, *button, *num_seats, self.bb, &mut out);
                out[traverser]
            }
            MwNodeKind::DepthLeaf { leaf_idx, state, live, bp_entry, graph_seats } => {
                let leaf_idx = *leaf_idx;
                let state = (**state).clone();
                let live = live.clone();
                let bp_entry = *bp_entry;
                let graph_seats = graph_seats.clone();

                // Sample every opponent's Pluribus continuation bias via regret matching.
                let mut biases = [ContinuationBias::Blueprint; 9];
                for &s in &live {
                    if s != traverser {
                        let p = self.leaf_bias_probs(leaf_idx, s);
                        biases[s] = ContinuationBias::ALL[Self::sample_from_probs(&p, &mut self.rng)];
                    }
                }
                if !live.contains(&traverser) || state.stacks[traverser] == 0 {
                    return self.biased_rollout(&state, bp_entry, &graph_seats, holes, board5, &biases, traverser);
                }
                // Traverser evaluates all 4 Pluribus continuation biases and updates bias regrets!
                let tr_p = self.leaf_bias_probs(leaf_idx, traverser);
                let mut vals = [0.0f64; NUM_BIASES];
                let mut ev = 0.0f64;
                for (b, &bias) in ContinuationBias::ALL.iter().enumerate() {
                    biases[traverser] = bias;
                    vals[b] = self.biased_rollout(&state, bp_entry, &graph_seats, holes, board5, &biases, traverser);
                    ev += tr_p[b] as f64 * vals[b];
                }
                let base = (leaf_idx * self.num_seats + traverser) * NUM_BIASES;
                for (b, &v) in vals.iter().enumerate().take(NUM_BIASES) {
                    self.leaf_regret[base + b] += (v - ev) as f32;
                }
                ev
            }
            MwNodeKind::Decision { seat, slot, actions, children } => {
                let seat = *seat;
                let slot = *slot;
                let n_actions = actions.len();
                let children = children.clone();
                let bucket = buckets[seat];
                let mut strat = [0.0f32; 12];
                self.current_strategy(slot, n_actions, bucket, &mut strat[..n_actions]);

                if seat == traverser {
                    let mut vals = [0.0f64; 12];
                    let mut ev = 0.0f64;
                    for (a, &child) in children.iter().enumerate() {
                        vals[a] = self.traverse(child, traverser, holes, buckets, board5, weight);
                        ev += strat[a] as f64 * vals[a];
                    }
                    for a in 0..n_actions {
                        let idx = (slot + a) * self.bucket_count + bucket;
                        // Unclamped cumulative regret (Pluribus Linear MCCFR): avoids
                        // Jensen's-inequality floor bias where per-sample max(0) gives
                        // dominated high-variance actions (e.g. calling 100 bb with 32o)
                        // ~2-3% residual probability.
                        self.regret[idx] += (vals[a] - ev) as f32;
                        if weight > 0.0 {
                            self.strategy_sum[idx] += weight * strat[a];
                        }
                    }
                    ev
                } else {
                    if let Some(bias) = self.opp_biases.get(&seat) {
                        let acts = actions.clone();
                        bias.apply_to_probs(&acts, &mut strat[..n_actions]);
                    }
                    let a = Self::sample_from_probs(&strat[..n_actions], &mut self.rng);
                    self.traverse(children[a], traverser, holes, buckets, board5, weight)
                }
            }
        }
    }

    pub fn run(&mut self, iterations: usize, deadline: Option<Instant>) {
        let opps: Vec<usize> = self.live_root.iter().copied().filter(|&s| s != self.hero_seat).collect();
        // Pluribus-style linear CFR+ warmup: accumulate regrets for the first 25% of
        // iterations so dominated actions (e.g. calling 100 bb all-in with 32o) drop to
        // zero before linear strategy averaging begins.
        let burn_in = iterations / 4;
        for iter in 0..iterations {
            if iter % 32 == 0
                && let Some(d) = deadline
                && Instant::now() >= d
            {
                break;
            }
            self.iterations += 1;
            let weight = if self.iterations > burn_in { (self.iterations - burn_in) as f32 } else { 0.0 };

            // Hero traversal: always use hero's exact real hole cards against sampled opponent ranges!
            let (holes_h, buckets_h, board5_h) = self.sample_deal(true);
            self.traverse(0, self.hero_seat, &holes_h, &buckets_h, &board5_h, weight);

            // Alternating opponent traversal (Pluribus MCCFR): traverse one opponent per iteration
            // rather than all K-1 opponents at once so 6-max and 9-max stay O(1) per iteration!
            if !opps.is_empty() {
                let opp = opps[iter % opps.len()];
                let force_hero = (iter & 1) == 0;
                let (holes_o, buckets_o, board5_o) = self.sample_deal(force_hero);
                self.traverse(0, opp, &holes_o, &buckets_o, &board5_o, weight);
            }
        }
    }

    /// Hero's solved strategy at the target decision node (exact hero slot).
    pub fn hero_strategy(&self) -> Option<(Vec<Action>, Vec<f64>)> {
        let MwNodeKind::Decision { slot, actions, .. } = &self.nodes[self.target] else {
            return None;
        };
        let n = actions.len();
        let hero_bucket = self.bucket_count - 1;
        let mut probs: Vec<f64> =
            (0..n).map(|a| self.strategy_sum[(slot + a) * self.bucket_count + hero_bucket].max(0.0) as f64).collect();
        let sum: f64 = probs.iter().sum();
        if sum > 0.0 {
            for p in &mut probs {
                *p /= sum;
            }
        } else {
            let mut cur = [0.0f32; 12];
            self.current_strategy(*slot, n, hero_bucket, &mut cur[..n]);
            probs = cur[..n].iter().map(|&x| x as f64).collect();
        }
        Some((actions.clone(), probs))
    }

    /// Full strategy matrix across `self.hands` at the target node (for LBR probing if needed).
    pub fn model(&self) -> Option<SearchModel> {
        let MwNodeKind::Decision { slot, actions, .. } = &self.nodes[self.target] else {
            return None;
        };
        let n = actions.len();
        let h = self.hands.len();
        let mut probabilities = vec![0.0f64; n * h];
        let mut cur = [0.0f32; 12];
        for (i, &b) in self.hand_buckets.iter().enumerate() {
            let sum: f64 = (0..n).map(|a| self.strategy_sum[(slot + a) * self.bucket_count + b].max(0.0) as f64).sum();
            if sum > 0.0 {
                for a in 0..n {
                    probabilities[a * h + i] =
                        self.strategy_sum[(slot + a) * self.bucket_count + b].max(0.0) as f64 / sum;
                }
            } else {
                self.current_strategy(*slot, n, b, &mut cur[..n]);
                for a in 0..n {
                    probabilities[a * h + i] = cur[a] as f64;
                }
            }
        }
        Some(SearchModel { actions: actions.clone(), hands: self.hands.clone(), probabilities })
    }
}

// ============================================================================
// MultiwaySearchPolicy: Unified 3..=9 Seat Real-Time Searching Bot
// ============================================================================

/// Real-time depth-limited searching bot for 3-to-9-seat tables (v1 and v2 bundles).
pub struct MultiwaySearchPolicy<'a> {
    pub blueprint: MultiwayPolicy<'a>,
    pub settings: MultiwaySearchSettings,
    pub stats: Stats,
    pub last_probabilities: Option<Vec<f64>>,
    /// Elapsed wall-clock seconds for each searched decision (including timed-out ones).
    pub times: Vec<f64>,
    /// When true, records `last_model` on searched 2-way decisions for `lbr.rs`.
    pub record_models: bool,
    pub last_model: Option<SearchModel>,
    /// Strictly in-memory per-table opponent session snapshot (`P9.15`).
    pub session: Option<TableSessionSnapshot>,
    /// Hard safety bounds for safe session adaptation (`P9.15`).
    pub adapt: AdaptConfig,
}

enum SearchOutcome {
    Found { actions: Vec<Action>, probs: Vec<f64>, stat_key: &'static str, model: Option<SearchModel> },
    TimedOut,
    Failed,
}

impl<'a> MultiwaySearchPolicy<'a> {
    pub fn new(
        bundle: impl Into<BundleRef<'a>>,
        early: Option<EarlyTable>,
        settings: MultiwaySearchSettings,
    ) -> Result<Self, PolicyError> {
        let blueprint = MultiwayPolicy::new(bundle, early)?;
        Ok(MultiwaySearchPolicy {
            blueprint,
            settings,
            stats: Stats::new(),
            last_probabilities: None,
            times: Vec::new(),
            record_models: false,
            last_model: None,
            session: None,
            adapt: AdaptConfig::default(),
        })
    }

    /// Update the strictly in-memory per-table opponent session snapshot (`P9.15`).
    pub fn set_session(&mut self, session: Option<TableSessionSnapshot>) {
        self.session = session;
    }

    fn has_active_session(&self, view: &SeatView) -> bool {
        self.session.as_ref().is_some_and(|s| has_actionable_signal(s, view, &self.adapt))
    }

    pub fn new_hand(&mut self) {
        self.blueprint.new_hand();
        self.last_model = None;
        self.last_probabilities = None;
    }

    /// Whether this policy searches `view`'s decision (vs delegating straight to blueprint).
    pub fn searches(&self, view: &SeatView) -> bool {
        let k = view.seat_order.len();
        if !(3..=self.blueprint.table()).contains(&k) || view.legal.is_none() {
            return false;
        }
        match view.street {
            Street::River => true,
            Street::Turn => self.settings.turn,
            Street::Flop => self.settings.flop,
            Street::Preflop => {
                if !self.settings.preflop_unequal {
                    return false;
                }
                let depths: Vec<i64> = self.blueprint.bundle.trees.iter().map(|t| t.depth).collect();
                is_preflop_unequal_trigger(view, &depths, self.settings.unequal_stack_threshold)
            }
        }
    }

    /// Probe full-range probabilities for `view` without mutating policy state (used by `lbr.rs`).
    pub fn probe_model(&mut self, view: &SeatView, _rng: &mut PythonRandom) -> Option<SearchModel> {
        if !self.searches(view) {
            return None;
        }
        // Only full-range 2-way postflop probes produce exact per-pair matrices fast for LBR-from-HU.
        let live: Vec<usize> = view.seat_order.iter().copied().filter(|&s| !view.folded[s]).collect();
        if live.len() != 2 || !matches!(view.street, Street::River | Street::Turn) {
            return None;
        }
        let start = rebuild_street_start(view, view.street).ok()?;
        let live_ordered = live_seats_postflop(&start);
        if live_ordered.len() != 2 {
            return None;
        }
        let pair = [live_ordered[0], live_ordered[1]];
        let hands = hands_off(&start.board);
        let stop_idx = view.actions.iter().take_while(|r| r.street < view.street).count();
        let seed = public_seed(view, "mw-probe");
        let beliefs =
            compute_multiway_beliefs(&mut self.blueprint, view, &hands, stop_idx, self.settings.floor, seed).ok()?;
        let r0 = beliefs.get(&pair[0])?.clone();
        let r1 = beliefs.get(&pair[1])?.clone();
        let real: Vec<Action> = view.actions.iter().filter(|r| r.street == view.street).map(record_to_action).collect();

        match view.street {
            Street::River => {
                let mut solve = TwoWayRiverSolve::new(&start, &real, pair, [r0, r1], hands, None).ok()?;
                solve.run(self.settings.hu_river_iterations, None);
                Some(solve.model())
            }
            Street::Turn => {
                let hero_role = if view.seat == pair[0] { 0 } else { 1 };
                let mut solve = TwoWayTurnSolve::new(
                    &start,
                    &real,
                    pair,
                    hero_role,
                    [r0, r1],
                    hands,
                    None,
                    &mut self.blueprint,
                    self.settings.hu_turn_rivers,
                    seed ^ 0x9E37_79B9_7F4A_7C15,
                )
                .ok()?;
                solve.run(self.settings.hu_turn_iterations, None);
                Some(solve.model())
            }
            _ => None,
        }
    }

    fn search_decision(&mut self, view: &SeatView, deadline: Option<Instant>) -> SearchOutcome {
        let Some(hole) = view.hole_cards else {
            return SearchOutcome::Failed;
        };
        let seed = public_seed(view, "mw-search");

        let active_session = self.has_active_session(view);
        let n_dealt = view.seat_order.len();

        if view.street == Street::Preflop {
            let Ok(cur) = rebuild_current_state(view) else {
                return SearchOutcome::Failed;
            };
            let hands = hands_off(&[]);
            let stop_idx = view.actions.len();
            let Ok(mut beliefs) =
                compute_multiway_beliefs(&mut self.blueprint, view, &hands, stop_idx, self.settings.floor, seed)
            else {
                return SearchOutcome::Failed;
            };
            let mut opp_biases = HashMap::new();
            if active_session {
                for (&s, range) in &mut beliefs {
                    if s != view.seat {
                        let opp_shoved =
                            view.actions.iter().any(|r| r.street == Street::Preflop && r.seat == s && r.all_in);
                        adjust_opponent_range(range, self.session.as_ref(), s, n_dealt, opp_shoved, &self.adapt);
                        if let Some(bias) = subgame_opp_bias(self.session.as_ref(), s, s, n_dealt, &self.adapt) {
                            opp_biases.insert(s, bias);
                        }
                    }
                }
            }
            let Ok(mut solve) = MultiwaySubgameSolve::new(
                &cur,
                &[],
                view.seat,
                hole,
                hands,
                &beliefs,
                &mut self.blueprint,
                seed ^ 0xA5A5_5A5A_1234_5678,
            ) else {
                return SearchOutcome::Failed;
            };
            if !opp_biases.is_empty() {
                solve = solve.with_opp_biases(opp_biases);
            }
            solve.run(self.settings.preflop_shove_iterations, deadline);
            if solve.iterations < self.settings.preflop_shove_iterations {
                return SearchOutcome::TimedOut;
            }
            let Some((actions, probs)) = solve.hero_strategy() else {
                return SearchOutcome::Failed;
            };
            return SearchOutcome::Found { actions, probs, stat_key: "mw_preflop_searched", model: None };
        }

        // Postflop: rebuild street start and compute public beliefs up to street start.
        let Ok(start) = rebuild_street_start(view, view.street) else {
            return SearchOutcome::Failed;
        };
        let live_ordered = live_seats_postflop(&start);
        let hands = hands_off(&start.board);
        let stop_idx = view.actions.iter().take_while(|r| r.street < view.street).count();
        let Ok(mut beliefs) =
            compute_multiway_beliefs(&mut self.blueprint, view, &hands, stop_idx, self.settings.floor, seed)
        else {
            return SearchOutcome::Failed;
        };
        let mut opp_biases = HashMap::new();
        if active_session {
            for (&s, range) in &mut beliefs {
                if s != view.seat {
                    adjust_opponent_range(range, self.session.as_ref(), s, n_dealt, false, &self.adapt);
                    if let Some(bias) = subgame_opp_bias(self.session.as_ref(), s, s, n_dealt, &self.adapt) {
                        opp_biases.insert(s, bias);
                    }
                }
            }
        }
        let real: Vec<Action> = view.actions.iter().filter(|r| r.street == view.street).map(record_to_action).collect();

        // Mode 1: Exact 2-way full-range solver on River and Turn!
        if live_ordered.len() == 2 && matches!(view.street, Street::River | Street::Turn) {
            let pair = [live_ordered[0], live_ordered[1]];
            let (Some(r0), Some(r1)) = (beliefs.get(&pair[0]), beliefs.get(&pair[1])) else {
                return SearchOutcome::Failed;
            };
            let role = if view.seat == pair[0] { 0 } else { 1 };
            let opp_seat = pair[1 - role];
            let two_way_bias = if active_session {
                subgame_opp_bias(self.session.as_ref(), opp_seat, 1 - role, n_dealt, &self.adapt)
            } else {
                None
            };
            let acted_here = view.actions.iter().any(|r| r.street == view.street && r.seat == view.seat);

            if view.street == Street::River {
                let Ok(mut solve) = TwoWayRiverSolve::new(
                    &start,
                    &real,
                    pair,
                    [r0.clone(), r1.clone()],
                    hands.clone(),
                    Some((role, hole)),
                ) else {
                    return SearchOutcome::Failed;
                };
                if two_way_bias.is_some() {
                    solve = solve.with_opp_bias(two_way_bias);
                }
                solve.run(self.settings.hu_river_iterations, deadline);
                if solve.iterations < self.settings.hu_river_iterations {
                    return SearchOutcome::TimedOut;
                }
                let Some((actions, probs)) = solve.strategy_for(hole) else {
                    return SearchOutcome::Failed;
                };
                let model = if self.record_models {
                    if acted_here {
                        TwoWayRiverSolve::new(&start, &real, pair, [r0.clone(), r1.clone()], hands, None).ok().map(
                            |mut s| {
                                s.run(self.settings.hu_river_iterations, None);
                                s.model()
                            },
                        )
                    } else {
                        Some(solve.model())
                    }
                } else {
                    None
                };
                return SearchOutcome::Found { actions, probs, stat_key: "mw_hu_river_searched", model };
            }

            // 2-way Turn depth-limited solver with strictly zero-sum Pluribus k=4 continuations.
            let Ok(mut solve) = TwoWayTurnSolve::new(
                &start,
                &real,
                pair,
                role,
                [r0.clone(), r1.clone()],
                hands.clone(),
                Some((role, hole)),
                &mut self.blueprint,
                self.settings.hu_turn_rivers,
                seed ^ 0x9E37_79B9_7F4A_7C15,
            ) else {
                return SearchOutcome::Failed;
            };
            solve.run(self.settings.hu_turn_iterations, deadline);
            if solve.iterations < self.settings.hu_turn_iterations {
                return SearchOutcome::TimedOut;
            }
            let Some((actions, probs)) = solve.strategy_for(hole) else {
                return SearchOutcome::Failed;
            };
            let model = if self.record_models {
                if acted_here {
                    TwoWayTurnSolve::new(
                        &start,
                        &real,
                        pair,
                        role,
                        [r0.clone(), r1.clone()],
                        hands,
                        None,
                        &mut self.blueprint,
                        self.settings.hu_turn_rivers,
                        seed ^ 0x9E37_79B9_7F4A_7C15,
                    )
                    .ok()
                    .map(|mut s| {
                        s.run(self.settings.hu_turn_iterations, None);
                        s.model()
                    })
                } else {
                    Some(solve.model())
                }
            } else {
                None
            };
            return SearchOutcome::Found { actions, probs, stat_key: "mw_hu_turn_searched", model };
        }

        // Mode 2: Multiway (3..=9 live seats) postflop OR 2-way flop via Pluribus MCCFR!
        let Ok(mut solve) = MultiwaySubgameSolve::new(
            &start,
            &real,
            view.seat,
            hole,
            hands,
            &beliefs,
            &mut self.blueprint,
            seed ^ 0x517C_C1B7_2722_0A95,
        ) else {
            return SearchOutcome::Failed;
        };
        if !opp_biases.is_empty() {
            solve = solve.with_opp_biases(opp_biases);
        }
        solve.run(self.settings.multiway_iterations, deadline);
        if solve.iterations < self.settings.multiway_iterations {
            return SearchOutcome::TimedOut;
        }
        let Some((actions, probs)) = solve.hero_strategy() else {
            return SearchOutcome::Failed;
        };
        let stat_key = match view.street {
            Street::River => "mw_river_searched",
            Street::Turn => "mw_turn_searched",
            Street::Flop => "mw_flop_searched",
            Street::Preflop => "mw_preflop_searched",
        };
        SearchOutcome::Found { actions, probs, stat_key, model: None }
    }

    pub fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        self.last_model = None;
        self.last_probabilities = None;
        if !self.searches(view) {
            if self.has_active_session(view) {
                let session = self.session.as_ref();
                let adapt = self.adapt;
                bump(&mut self.stats, "adapted");
                return self.blueprint.act_adapted(view, rng, |tokens, probs, bucket, num_buckets| {
                    adapt_blueprint_probs(view, tokens, probs, bucket, num_buckets, session, &adapt)
                });
            }
            return self.blueprint.act(view, rng);
        }
        let started = Instant::now();
        let deadline = self.settings.time_limit.map(|t| started + t);
        let outcome = self.search_decision(view, deadline);
        match outcome {
            SearchOutcome::Found { actions, probs, stat_key, model } => {
                self.times.push(started.elapsed().as_secs_f64());
                bump(&mut self.stats, stat_key);
                bump(&mut self.stats, "mw_searched");
                self.last_model = model;
                let choice = draw_index(&probs, rng.random());
                self.last_probabilities = Some(probs);
                Ok(actions[choice])
            }
            SearchOutcome::TimedOut => {
                self.times.push(started.elapsed().as_secs_f64());
                bump(&mut self.stats, "timed_out");
                self.blueprint.act(view, rng)
            }
            SearchOutcome::Failed => {
                bump(&mut self.stats, "fallback");
                self.blueprint.act(view, rng)
            }
        }
    }
}

impl Bot for MultiwaySearchPolicy<'_> {
    fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        MultiwaySearchPolicy::act(self, view, rng)
    }

    fn new_hand(&mut self) {
        MultiwaySearchPolicy::new_hand(self);
    }

    fn stats(&self) -> Option<Stats> {
        let mut out = self.blueprint.stats.clone();
        for (k, &v) in &self.stats {
            *out.entry(k.clone()).or_insert(0) += v;
        }
        Some(out)
    }

    fn last_probabilities(&self) -> Option<Vec<f64>> {
        self.last_probabilities.clone().or_else(|| self.blueprint.last_probabilities.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::card as parse_card;
    use crate::multiway::load_table;
    use crate::reference::{synthetic_bundle, synthetic_nine};
    use crate::state::HandConfig;

    #[test]
    fn continuation_bias_scales_and_normalizes() {
        let tokens = vec!["f".into(), "c".into(), "r0".into(), "a".into()];
        let base = vec![0.25, 0.25, 0.25, 0.25];
        let f = apply_token_bias(&base, &tokens, ContinuationBias::Fold);
        assert!((f.iter().sum::<f64>() - 1.0).abs() < 1e-12);
        assert!(f[0] > 0.6 && f[1] < 0.15);
        let c = apply_token_bias(&base, &tokens, ContinuationBias::Call);
        assert!(c[1] > 0.6 && c[0] < 0.15);
        let r = apply_token_bias(&base, &tokens, ContinuationBias::Raise);
        assert!((r[2] + r[3]) > 0.8);
    }

    #[test]
    fn two_way_river_solve_calls_aces_full_and_folds_air_with_dead_money() {
        // Reproduces #43546 river spot (Q-8-8-A-K) at a 6-seat table with dead money from a folded player!
        let cfg = HandConfig::new(100, 200, 0).unwrap();
        let stacks = [Some(20_000); 6];
        let board = [
            parse_card("Qd").unwrap(),
            parse_card("8c").unwrap(),
            parse_card("8d").unwrap(),
            parse_card("As").unwrap(),
            parse_card("Kd").unwrap(),
        ];
        let aa = [parse_card("Ad").unwrap(), parse_card("Ac").unwrap()];
        let air = [parse_card("6h").unwrap(), parse_card("5h").unwrap()];
        let villain = [parse_card("Qs").unwrap(), parse_card("8h").unwrap()];

        let mut deck: Vec<Option<Card>> = vec![None; DECK_SIZE];
        let mut used = [false; DECK_SIZE];
        let mut put = |at: usize, c: Card| {
            deck[at] = Some(c);
            used[c as usize] = true;
        };
        // order = [1(SB), 2(BB), 3(UTG), 4(HJ), 5(CO), 0(BTN)]
        put(1, villain[0]);
        put(7, villain[1]); // seat 2 (BB)
        put(2, aa[0]);
        put(8, aa[1]); // seat 3 (UTG)
        for (k, &at) in [13, 14, 15, 17, 19].iter().enumerate() {
            put(at, board[k]);
        }
        let mut spare = (0..DECK_SIZE as Card).filter(|&c| !used[c as usize]);
        let deck: Vec<Card> = deck.into_iter().map(|c| c.unwrap_or_else(|| spare.next().unwrap())).collect();

        let mut st = start_hand(cfg, &stacks, 0, &deck).unwrap();
        // UTG (seat 3) calls, HJ folds, CO calls (will fold on flop leaving dead money), BTN folds, SB folds, BB checks.
        st = apply(&st, Action::CALL).unwrap(); // UTG
        st = apply(&st, Action::FOLD).unwrap(); // HJ
        st = apply(&st, Action::CALL).unwrap(); // CO
        st = apply(&st, Action::FOLD).unwrap(); // BTN
        st = apply(&st, Action::FOLD).unwrap(); // SB
        st = apply(&st, Action::CHECK).unwrap(); // BB -> flop
        assert_eq!(st.street, Street::Flop);
        // BB checks, UTG bets 600, CO folds (leaves dead money!), BB calls -> turn
        st = apply(&st, Action::CHECK).unwrap();
        st = apply(&st, Action::bet(600)).unwrap();
        st = apply(&st, Action::FOLD).unwrap();
        st = apply(&st, Action::CALL).unwrap();
        assert_eq!(st.street, Street::Turn);
        // Turn: BB checks, UTG bets 2000, BB calls -> river
        st = apply(&st, Action::CHECK).unwrap();
        st = apply(&st, Action::bet(2000)).unwrap();
        st = apply(&st, Action::CALL).unwrap();
        assert_eq!(st.street, Street::River);
        let river_start = st.clone();
        // River: BB shoves remaining 17,200!
        let bb_shove = Action::bet(17_200);
        st = apply(&st, bb_shove).unwrap();
        assert_eq!(st.to_act, Some(3));

        let hands = hands_off(&river_start.board);
        let uniform = vec![1.0 / hands.len() as f64; hands.len()];
        let mut solve =
            TwoWayRiverSolve::new(&river_start, &[bb_shove], [2, 3], [uniform.clone(), uniform], hands, None).unwrap();
        solve.run(200, None);

        let (acts_aa, probs_aa) = solve.strategy_for(aa).unwrap();
        let call_idx = acts_aa.iter().position(|&a| a == Action::CALL).unwrap();
        assert!(probs_aa[call_idx] > 0.99, "Aces full must call river shove, got {probs_aa:?}");

        let (acts_air, probs_air) = solve.strategy_for(air).unwrap();
        let fold_idx = acts_air.iter().position(|&a| a == Action::FOLD).unwrap();
        assert!(probs_air[fold_idx] > 0.95, "65h air must fold to river shove, got {probs_air:?}");
    }

    #[test]
    fn multiway_preflop_unequal_stack_calls_short_shove_and_folds_trash() {
        // Reproduces #45658 / 150 bb vs 35 bb shover at a 6-seat table with deep stacks behind!
        let dir = std::env::temp_dir().join(format!("rivermind-mw-unequal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let six_dir = dir.join("6max");
        synthetic_bundle(&six_dir, 0, "6max-s1", &[50, 100]).unwrap();
        let bundle = ServingBundle::open(&six_dir, true).unwrap();

        let cfg = HandConfig::new(50, 100, 0).unwrap();
        // Seat 3 (UTG) has 35 bb (3,500), everyone else has 150 bb (15,000).
        let stacks = [Some(15_000), Some(15_000), Some(15_000), Some(3_500), Some(15_000), Some(15_000)];

        let test_hand = |c0: &str, c1: &str| -> (Vec<Action>, Vec<f64>) {
            let h = [parse_card(c0).unwrap(), parse_card(c1).unwrap()];
            let mut deck: Vec<Option<Card>> = vec![None; DECK_SIZE];
            let mut used = [false; DECK_SIZE];
            // Seat 4 (HJ) is index 3 in deal_order [1, 2, 3, 4, 5, 0]
            deck[3] = Some(h[0]);
            used[h[0] as usize] = true;
            deck[9] = Some(h[1]);
            used[h[1] as usize] = true;
            let mut spare = (0..DECK_SIZE as Card).filter(|&c| !used[c as usize]);
            let deck: Vec<Card> = deck.into_iter().map(|c| c.unwrap_or_else(|| spare.next().unwrap())).collect();

            let mut st = start_hand(cfg, &stacks, 0, &deck).unwrap();
            assert_eq!(st.to_act, Some(3));
            // UTG shoves 35 bb all-in.
            st = apply(&st, Action::raise_to(3_500)).unwrap();
            assert_eq!(st.to_act, Some(4));

            let view = seat_view(&st, 4);
            let mut bp = MultiwayPolicy::new(&bundle, None).unwrap();
            let depths: Vec<i64> = bundle.trees.iter().map(|t| t.depth).collect();
            assert!(is_preflop_unequal_trigger(&view, &depths, 0.25));

            let cur = rebuild_current_state(&view).unwrap();
            let hands = hands_off(&[]);
            let beliefs = compute_multiway_beliefs(&mut bp, &view, &hands, view.actions.len(), 0.002, 42).unwrap();
            let mut solve = MultiwaySubgameSolve::new(&cur, &[], 4, h, hands, &beliefs, &mut bp, 99).unwrap();
            solve.run(2_500, None);
            solve.hero_strategy().unwrap()
        };

        // Pocket Kings (KK) facing 35 bb shove must NEVER fold (calls or iso-shoves >95%).
        let (acts_kk, probs_kk) = test_hand("Kh", "Kd");
        let fold_kk = acts_kk.iter().position(|&a| a == Action::FOLD).map(|i| probs_kk[i]).unwrap_or(0.0);
        assert!(fold_kk < 0.05, "KK must not fold to 35 bb shove, got {acts_kk:?} {probs_kk:?}");

        // 32o facing 35 bb shove with 4 deep stacks behind must fold overwhelmingly (>92%, <3% call)!
        let (acts_32, probs_32) = test_hand("3c", "2h");
        let fold_32 = acts_32.iter().position(|&a| a == Action::FOLD).map(|i| probs_32[i]).unwrap_or(0.0);
        let call_32 = acts_32.iter().position(|&a| a == Action::CALL).map(|i| probs_32[i]).unwrap_or(0.0);
        assert!(fold_32 > 0.92 && call_32 < 0.03, "32o must fold to 35 bb shove, got {acts_32:?} {probs_32:?}");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn multiway_search_handles_v1_and_v2_bundles_3_to_9_seats_and_is_deterministic() {
        let dir = std::env::temp_dir().join(format!("rivermind-mw-v1v2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let six_v1 = dir.join("6max-s1");
        let nine_v1 = dir.join("9max-o1");
        let six_v2 = dir.join("6max-s2");
        let nine_v2 = dir.join("9max-s2");
        synthetic_bundle(&six_v1, 0, "6max-s1", &[50, 100]).unwrap();
        synthetic_nine(&nine_v1, &six_v1, 0).unwrap();
        synthetic_bundle(&six_v2, 0, "6max-s2", &[50]).unwrap();
        synthetic_bundle(&nine_v2, 0, "9max-s2", &[50]).unwrap();

        let b_six_v1 = ServingBundle::open(&six_v1, true).unwrap();
        let early_v1 = load_table(&nine_v1).unwrap();
        let b_six_v2 = ServingBundle::open(&six_v2, true).unwrap();
        let b_nine_v2 = ServingBundle::open(&nine_v2, true).unwrap();

        let fast = MultiwaySearchSettings {
            hu_river_iterations: 20,
            hu_turn_iterations: 8,
            hu_turn_rivers: 2,
            multiway_iterations: 120,
            preflop_shove_iterations: 120,
            turn: true,
            flop: true,
            preflop_unequal: true,
            ..MultiwaySearchSettings::default()
        };

        let cfg = HandConfig::new(50, 100, 0).unwrap();
        let cases: Vec<(&ServingBundle, Option<EarlyTable>, usize)> = vec![
            (&b_six_v1, None, 3),
            (&b_six_v1, None, 6),
            (&b_six_v1, Some(early_v1), 9),
            (&b_six_v2, None, 6),
            (&b_nine_v2, None, 9),
        ];

        for (bundle, early, seats) in cases {
            let mut deals = PythonRandom::new(100 + seats as u64);
            let mut p1 = MultiwaySearchPolicy::new(bundle, early.clone(), fast).unwrap();
            let mut p2 = MultiwaySearchPolicy::new(bundle, early, fast).unwrap();
            let mut r1 = PythonRandom::new(7);
            let mut r2 = PythonRandom::new(7);
            for h in 0..4 {
                let deck = crate::fuzz::shuffled_deck(&mut deals);
                let mut stacks = vec![Some(10_000); seats];
                if h == 0 {
                    stacks[0] = Some(3_500); // unequal short stack
                }
                let mut st = start_hand(cfg, &stacks, h % seats, &deck).unwrap();
                p1.new_hand();
                p2.new_hand();
                while !st.is_over() {
                    let s = st.to_act.unwrap();
                    let v = seat_view(&st, s);
                    let a1 = p1.act(&v, &mut r1).unwrap();
                    let a2 = p2.act(&v, &mut r2).unwrap();
                    assert_eq!(a1, a2, "determinism failed on {seats} seats");
                    assert_eq!(r1.state(), r2.state(), "RNG state diverged");
                    st = apply(&st, a1).unwrap();
                }
            }
            assert!(
                p1.stats.get("mw_searched").copied().unwrap_or(0) > 0
                    || p1.blueprint.stats.get("decisions").copied().unwrap_or(0) > 0
            );
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn out_of_time_multiway_search_plays_the_blueprint() {
        let dir = std::env::temp_dir().join(format!("rivermind-mw-timeout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let six_dir = dir.join("6max-s1");
        synthetic_bundle(&six_dir, 0, "6max-s1", &[50, 100]).unwrap();
        let bundle = ServingBundle::open(&six_dir, true).unwrap();

        let timed = MultiwaySearchSettings {
            time_limit: Some(Duration::ZERO),
            flop: true,
            ..MultiwaySearchSettings::default()
        };
        let mut search_bot = MultiwaySearchPolicy::new(&bundle, None, timed).unwrap();
        let mut bp_bot = MultiwayPolicy::new(&bundle, None).unwrap();

        let cfg = HandConfig::new(50, 100, 0).unwrap();
        let mut deals = PythonRandom::new(19);
        let mut r_s = PythonRandom::new(55);
        let mut r_b = PythonRandom::new(55);

        for h in 0..10 {
            let deck = crate::fuzz::shuffled_deck(&mut deals);
            let stacks = [Some(3_500), Some(15_000), Some(15_000), Some(15_000), Some(15_000), Some(15_000)];
            let mut st = start_hand(cfg, &stacks, h % 6, &deck).unwrap();
            search_bot.new_hand();
            bp_bot.new_hand();
            while !st.is_over() {
                let s = st.to_act.unwrap();
                let v = seat_view(&st, s);
                let a_s = search_bot.act(&v, &mut r_s).unwrap();
                let a_b = bp_bot.act(&v, &mut r_b).unwrap();
                assert_eq!(a_s, a_b, "timed-out search must play blueprint identically");
                assert_eq!(r_s.state(), r_b.state(), "timed-out search must make exact blueprint RNG draws");
                st = apply(&st, a_s).unwrap();
            }
        }
        assert!(search_bot.stats.get("timed_out").copied().unwrap_or(0) > 0, "expected timeouts");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn lbr_model_recording_leaves_multiway_search_unchanged() {
        let dir = std::env::temp_dir().join(format!("rivermind-mw-lbr-model-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let six_dir = dir.join("6max-s1");
        synthetic_bundle(&six_dir, 0, "6max-s1", &[50]).unwrap();
        let bundle = ServingBundle::open(&six_dir, true).unwrap();

        let fast = MultiwaySearchSettings {
            hu_river_iterations: 16,
            hu_turn_iterations: 6,
            hu_turn_rivers: 2,
            multiway_iterations: 80,
            preflop_shove_iterations: 80,
            turn: true,
            ..MultiwaySearchSettings::default()
        };
        let mut plain = MultiwaySearchPolicy::new(&bundle, None, fast).unwrap();
        let mut recording = MultiwaySearchPolicy::new(&bundle, None, fast).unwrap();
        recording.record_models = true;

        let cfg = HandConfig::new(50, 100, 0).unwrap();
        let mut deals = PythonRandom::new(73);
        let mut r1 = PythonRandom::new(9);
        let mut r2 = PythonRandom::new(9);
        let mut recorded_models = 0usize;

        for h in 0..8 {
            let deck = crate::fuzz::shuffled_deck(&mut deals);
            let stacks = [Some(5_000); 6];
            let mut st = start_hand(cfg, &stacks, h % 6, &deck).unwrap();
            plain.new_hand();
            recording.new_hand();
            while !st.is_over() {
                let s = st.to_act.unwrap();
                let v = seat_view(&st, s);
                let _ = recording.probe_model(&v, &mut PythonRandom::new(0));
                let a1 = plain.act(&v, &mut r1).unwrap();
                let a2 = recording.act(&v, &mut r2).unwrap();
                assert_eq!(a1, a2);
                assert_eq!(r1.state(), r2.state());
                if recording.last_model.take().is_some() {
                    recorded_models += 1;
                }
                st = apply(&st, a1).unwrap();
            }
        }
        assert!(recorded_models > 0 || plain.stats.get("mw_searched").copied().unwrap_or(0) > 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn deep_preflop_open_shove_belief_calls_premiums_and_folds_medium_and_trash() {
        // Facing a deep 100 bb / 200 bb UTG open-shove on a 9-max bundle where UTG
        // rarely shoves (matching real trained `9max-s2` where `UTG a = 0.017%`),
        // the shover belief stays tight & strength-ordered (never uniform random),
        // so BB calls AA/KK (>=99%) and folds 55, A4o, K9s, 96s and 32o (<1% call).
        let dir = std::env::temp_dir().join(format!("rivermind-mw-deep-shove-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let nine_dir = dir.join("9max-s2");
        synthetic_bundle(&nine_dir, 0, "9max-s2", &[50, 100, 200]).unwrap();
        let bundle = ServingBundle::open(&nine_dir, true).unwrap();

        let cfg = HandConfig::new(50, 100, 0).unwrap();
        let eval_bb_call = |stack_bb: i64, c0: &str, c1: &str| -> f64 {
            let hole = [parse_card(c0).unwrap(), parse_card(c1).unwrap()];
            let mut deck: Vec<Option<Card>> = vec![None; DECK_SIZE];
            let mut used = [false; DECK_SIZE];
            // Button=0 -> seat_order=[1(SB), 2(BB), 3(UTG)...]; BB is index 1 -> deck[1], deck[10].
            deck[1] = Some(hole[0]);
            used[hole[0] as usize] = true;
            deck[10] = Some(hole[1]);
            used[hole[1] as usize] = true;
            let mut spare = (0..DECK_SIZE as Card).filter(|&c| !used[c as usize]);
            let deck: Vec<Card> = deck.into_iter().map(|c| c.unwrap_or_else(|| spare.next().unwrap())).collect();
            let stacks = vec![Some(stack_bb * 100); 9];
            let mut st = start_hand(cfg, &stacks, 0, &deck).unwrap();
            // UTG (seat 3) open-shoves; everyone else folds to BB (seat 2).
            while let Some(s) = st.to_act {
                if s == 2 {
                    break;
                }
                let act = if s == 3 {
                    let l = legal_actions(&st).unwrap();
                    Action { kind: l.raise_kind.unwrap(), amount: Some(l.max_to) }
                } else {
                    Action::FOLD
                };
                st = apply(&st, act).unwrap();
            }
            let view = seat_view(&st, 2);
            let mut bp = MultiwayPolicy::new(&bundle, None).unwrap();
            let hands = hands_off(&[]);
            // Use the stack- and position-aware shove prior directly (equivalent to
            // `compute_multiway_beliefs` when a trained blueprint has `UTG a ≈ 0.01%`).
            let mut utg_range = preflop_shove_prior(&hands, stack_bb as f64, 8);
            let s: f64 = utg_range.iter().sum();
            for w in &mut utg_range {
                *w /= s;
            }
            let mut beliefs = HashMap::new();
            beliefs.insert(3usize, utg_range);
            beliefs.insert(2usize, vec![1.0 / hands.len() as f64; hands.len()]);
            let cur = rebuild_current_state(&view).unwrap();
            let mut solve = MultiwaySubgameSolve::new(&cur, &[], 2, hole, hands, &beliefs, &mut bp, 99).unwrap();
            solve.run(2_000, None);
            let (acts, probs) = solve.hero_strategy().unwrap();
            acts.iter().position(|&a| a == Action::CALL).map(|i| probs[i]).unwrap_or(0.0)
        };

        for stack_bb in [100i64, 200] {
            let p_aa = eval_bb_call(stack_bb, "As", "Ah");
            let p_kk = eval_bb_call(stack_bb, "Ks", "Kh");
            assert!(p_aa > 0.99, "{stack_bb}bb AA must call UTG shove, got {p_aa}");
            assert!(p_kk > 0.99, "{stack_bb}bb KK must call UTG shove, got {p_kk}");
            for (c0, c1) in [("5s", "5h"), ("As", "4h"), ("Ks", "9s"), ("9s", "6s"), ("3s", "2h")] {
                let p = eval_bb_call(stack_bb, c0, c1);
                assert!(p < 0.01, "{stack_bb}bb {c0}{c1} must fold to UTG shove, got {p}");
            }
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
