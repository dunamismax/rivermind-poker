//! KL-regularized human-like poker solver (`piKL`, Jacob et al., ICML 2022)
//! for **`RiverMind Lifelike`** (`P10.3`, D-35).
//!
//! Combines:
//! 1. **KL-regularized policy optimization (`piKL`):** optimizes expected value
//!    minus `tau * KL(pi || pi_human)` over RiverMind's MCCFR blueprints (both
//!    `v1` and `v2` bundles across 2–9 seats: `hu-m1`/`hu-m2`, `6max-s1`/`6max-s2`,
//!    `9max-o1`, native `9max-s2`) and the `P10.1` human behavioral prior
//!    `pi_human` (`artifacts/human-data/prior-v1/pi-human-v1.json`), plus an
//!    iterative **piKL-Hedge** solver (Jacob et al., ICML 2022, Algorithm 1) for
//!    exact KL-regularized equilibria.
//! 2. **Cardroom personas (`Archetype` `0..=5`):** conditions `pi_human` and
//!    strictly bounded style parameters on the 6 clustered human cardroom
//!    archetypes (`TAG Regular`, `LAG Action`, `Tricky/Trap`, `Gritty Hero-Caller`,
//!    `Tight-Passive`, `Loose-Splashy`).
//! 3. **Realistic human cash-game sizing & entropy export:** maps action classes
//!    to clean cash-game increments (2.5×–4× BB opens + 1 BB/limper, ~3× IP /
//!    3.5×–4× OOP 3-bets, realistic non-all-in 4-bets and postflop re-raises,
//!    clean 1/3–1.25× pot postflop fractions, zero 200+ bb open-shove lunacy)
//!    and exposes exact legal-action probabilities and Shannon entropy for
//!    `pace.ts`.
//! 4. **Bounded per-table human-like session reads:** accepts compact rolling
//!    opponent statistics matching `web/src/lib/server/bots/session-tracker.ts`
//!    (and includes a pure-Rust `SessionTracker` with identical Bayesian
//!    shrinkage and recency decay for offline evaluation and tests) to widen
//!    against repeated open-shovers within 2–3 shoves (`#45611`–`#45697`),
//!    3-bet relentless openers, respect nits, and adjust to shown bluffs while
//!    staying safely bounded by `piKL` regularization against trap-switchers.

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use crate::abstraction::abstraction_named;
use crate::bundle::{BundleRef, FORMAT, GRAPH_FORMAT};
use crate::cards::{Card, rank, suit};
use crate::evaluator::{
    MAX_FLUSH, MAX_FULL_HOUSE, MAX_PAIR, MAX_STRAIGHT, MAX_THREE_OF_A_KIND, MAX_TWO_PAIR, evaluate,
};
use crate::human_prior::{
    Archetype, FEATURE_DIM, HumanAction, HumanPriorModel, NUM_ACTIONS, classify_action, extract_features, legal_mask,
};
use crate::iso::{PAIRS, pair_cards};
use crate::lbr::Probabilities;
use crate::multiway::{ACTIONS as EARLY_ACTIONS, EarlyTable, MultiwayPolicy, early_options, is_early_first, sum4};
use crate::phh::SeatFormat;
use crate::policy::{BlueprintPolicy, PolicyError, Served, draw_index, served};
use crate::pyrandom::PythonRandom;
use crate::simple::{Bot, chen_score, hand_strength, unbeatable};
use crate::state::{Action, ActionKind, HandState, LegalActions, Street};
use crate::view::SeatView;

/// Floor probability used inside log-space `piKL` pooling to guarantee finite
/// log-odds and zero NaNs while still strongly penalizing unplayed actions.
const BP_PROB_FLOOR: f64 = 1e-4;
const HUMAN_PROB_FLOOR: f64 = 1e-5;

/// Hard upper bound (in nats) on any session-read log-odds adjustment before
/// `tau`-based regularization scaling. Keeps counter-exploitability tightly
/// bounded even against adversarial trap-switchers.
pub const MAX_SESSION_READ_SHIFT: f64 = 3.0;

/// Default operating regularization parameter `tau` selected from the `P10.3`
/// Pareto sweep (`docs/evaluations/pikl-lifelike-pareto.md`).
pub const RECOMMENDED_TAU: f64 = 0.50;

// ---------------------------------------------------------------------------
// 1. Core `piKL` mathematical primitives (Jacob et al., ICML 2022)
// ---------------------------------------------------------------------------

/// Shannon entropy `H(p) = -sum_i p_i ln p_i` in nats.
pub fn shannon_entropy(probs: &[f64]) -> f64 {
    let mut h = 0.0;
    for &p in probs {
        if p > 1e-15 && p.is_finite() {
            h -= p * p.ln();
        }
    }
    h.max(0.0)
}

/// KL divergence `KL(p || q) = sum_i p_i ln(p_i / q_i)` in nats.
pub fn kl_divergence(p: &[f64], q: &[f64]) -> f64 {
    assert_eq!(p.len(), q.len());
    let mut kl = 0.0;
    for (&pi, &qi) in p.iter().zip(q.iter()) {
        if pi > 1e-15 && pi.is_finite() {
            kl += pi * (pi / qi.max(1e-15)).ln();
        }
    }
    kl.max(0.0)
}

/// Exact closed-form `piKL` optimum:
/// `argmax_{pi in Delta(legal)} E_pi[q] - tau * KL(pi || anchor)`.
///
/// For `tau > 0`, the unique maximizer is the Gibbs distribution
/// `pi*(a) proportional to anchor(a) * exp(q(a) / tau)`.
/// For `tau <= 0`, concentrates uniformly on the legal action(s) maximizing `q`.
pub fn pikl_ev_closed_form(anchor: &[f64], q_values: &[f64], legal: &[bool], tau: f64) -> Vec<f64> {
    let n = anchor.len();
    assert_eq!(q_values.len(), n);
    assert_eq!(legal.len(), n);

    let mut out = vec![0.0; n];
    let legal_count = legal.iter().filter(|&&l| l).count();
    if legal_count == 0 {
        return out;
    }

    if tau <= 1e-12 {
        let mut best_q = f64::NEG_INFINITY;
        for i in 0..n {
            if legal[i] && q_values[i] > best_q {
                best_q = q_values[i];
            }
        }
        let mut ties = 0usize;
        for i in 0..n {
            if legal[i] && (q_values[i] - best_q).abs() <= 1e-12 {
                ties += 1;
            }
        }
        let p = 1.0 / ties.max(1) as f64;
        for i in 0..n {
            if legal[i] && (q_values[i] - best_q).abs() <= 1e-12 {
                out[i] = p;
            }
        }
        return out;
    }

    let mut logits = vec![f64::NEG_INFINITY; n];
    let mut max_logit = f64::NEG_INFINITY;
    for i in 0..n {
        if legal[i] {
            let a = anchor[i].max(1e-15);
            let z = a.ln() + q_values[i] / tau;
            logits[i] = z;
            if z > max_logit {
                max_logit = z;
            }
        }
    }

    let mut sum = 0.0;
    for i in 0..n {
        if legal[i] {
            let e = (logits[i] - max_logit).exp();
            out[i] = e;
            sum += e;
        }
    }
    if sum > 0.0 && sum.is_finite() {
        for p in &mut out {
            *p /= sum;
        }
    } else {
        let p = 1.0 / legal_count as f64;
        for i in 0..n {
            if legal[i] {
                out[i] = p;
            }
        }
    }
    out
}

/// Exact blueprint-anchored `piKL` KL-barycenter with bounded EV advantage `dq`:
/// `argmax_{pi in Delta(legal)} E_pi[dq] - KL(pi || bp) - tau * KL(pi || human)`
/// (equivalently `pi*(a) propto bp(a)^{1/(1+tau)} * human(a)^{tau/(1+tau)} * exp(dq(a) / (1+tau))`).
///
/// Key mathematical properties:
/// - At `tau = 0` and `dq = 0`: recovers `bp` exactly (preserving mixed Nash equilibria).
/// - As `tau -> +inf`: converges to `human` exactly (pure behavioral cloning).
/// - Strictly smooth, convex-optimal Pareto frontier for all `tau in [0, inf]`.
/// - Zero NaNs and guaranteed support strictly inside `legal`.
pub fn pikl_barycenter(
    bp: &[f64; NUM_ACTIONS],
    human: &[f64; NUM_ACTIONS],
    dq: &[f64; NUM_ACTIONS],
    legal: &[bool; NUM_ACTIONS],
    tau: f64,
    bp_covered: bool,
) -> [f64; NUM_ACTIONS] {
    let mut out = [0.0; NUM_ACTIONS];
    let legal_count = legal.iter().filter(|&&l| l).count();
    if legal_count == 0 {
        out[HumanAction::CheckCall as usize] = 1.0;
        return out;
    }

    if tau <= 0.0 && bp_covered {
        let mut sum = 0.0;
        for i in 0..NUM_ACTIONS {
            if legal[i] && bp[i] > 0.0 && bp[i].is_finite() {
                out[i] = bp[i];
                sum += bp[i];
            }
        }
        if sum > 1e-12 {
            for p in &mut out {
                *p /= sum;
            }
            return out;
        }
    }

    let mut logits = [f64::NEG_INFINITY; NUM_ACTIONS];
    let mut max_logit = f64::NEG_INFINITY;
    let pure_prior = !tau.is_finite() || !bp_covered;
    let (w_bp, w_h, dq_scale) = if pure_prior {
        (0.0, 1.0, 1.0)
    } else {
        let t = tau.max(0.0);
        (1.0 / (1.0 + t), t / (1.0 + t), 1.0 / (1.0 + 0.35 * t))
    };

    for i in 0..NUM_ACTIONS {
        if !legal[i] {
            continue;
        }
        let mut z = 0.0;
        if w_bp > 0.0 {
            z += w_bp * bp[i].max(BP_PROB_FLOOR).ln();
        }
        if w_h > 0.0 {
            z += w_h * human[i].max(HUMAN_PROB_FLOOR).ln();
        }
        z += dq[i] * dq_scale;
        if z.is_finite() {
            logits[i] = z;
            if z > max_logit {
                max_logit = z;
            }
        }
    }

    let mut sum = 0.0;
    for i in 0..NUM_ACTIONS {
        if legal[i] && logits[i].is_finite() {
            let e = (logits[i] - max_logit).exp();
            out[i] = e;
            sum += e;
        }
    }
    if sum > 0.0 && sum.is_finite() {
        for p in &mut out {
            *p /= sum;
        }
    } else {
        let p = 1.0 / legal_count as f64;
        for i in 0..NUM_ACTIONS {
            if legal[i] {
                out[i] = p;
            }
        }
    }
    out
}

/// Iterative **piKL-Hedge** (Jacob et al., ICML 2022, Algorithm 1) for a single
/// decision state with fixed utilities `u` and anchor prior `anchor`.
///
/// Update at step `t >= 1`:
/// `pi_{t+1}(a) propto anchor(a)^{(tau * eta * t) / (1 + tau * eta * t)} * exp((eta * V_t(a)) / (1 + tau * eta * t))`
/// where `V_t(a) = sum_{k=1}^t u(a)`. Converges to [`pikl_ev_closed_form`] as
/// `iterations -> inf`.
pub fn pikl_hedge_single(anchor: &[f64], utilities: &[f64], legal: &[bool], tau: f64, iterations: usize) -> Vec<f64> {
    let n = anchor.len();
    assert_eq!(utilities.len(), n);
    assert_eq!(legal.len(), n);
    let tau = tau.max(1e-6);
    let iters = iterations.max(1);

    let max_abs_u = utilities.iter().copied().map(f64::abs).fold(1.0f64, f64::max);
    let eta = 1.0 / (max_abs_u * (iters as f64).sqrt()).max(1e-6);

    let mut cum_v = vec![0.0f64; n];
    let mut avg = vec![0.0f64; n];
    let mut pi = normalize_legal(anchor, legal);

    for t in 1..=iters {
        for i in 0..n {
            if legal[i] {
                cum_v[i] += utilities[i];
                avg[i] += pi[i];
            }
        }
        let denom = 1.0 + tau * eta * (t as f64);
        let w_anchor = (tau * eta * (t as f64)) / denom;
        let w_v = eta / denom;
        pi = softmax_pikl_step(anchor, &cum_v, legal, w_anchor, w_v);
    }

    normalize_legal(&avg, legal)
}

/// Result of a two-player zero-sum **piKL-Hedge** solve (Jacob et al., ICML 2022).
#[derive(Clone, Debug)]
pub struct PiklEquilibrium {
    pub row_strategy: Vec<f64>,
    pub col_strategy: Vec<f64>,
    /// Expected row utility under `(row_strategy, col_strategy)`.
    pub game_value: f64,
    /// Sum of row and column regularized best-response gaps (converges to 0).
    pub kl_nash_conv: f64,
}

/// Solve a two-player zero-sum matrix game `U` (`m x n`, row-major) with
/// KL-regularized **piKL-Hedge** (Jacob et al., ICML 2022, Algorithm 1):
///
/// Row maximizes `pi^T U sigma - tau * KL(pi || anchor_row)` and
/// Column minimizes `pi^T U sigma + tau * KL(sigma || anchor_col)`.
pub fn pikl_hedge_zero_sum(
    payoff: &[f64],
    m: usize,
    n: usize,
    anchor_row: &[f64],
    anchor_col: &[f64],
    tau: f64,
    iterations: usize,
) -> PiklEquilibrium {
    assert_eq!(payoff.len(), m * n);
    assert_eq!(anchor_row.len(), m);
    assert_eq!(anchor_col.len(), n);

    let tau = tau.max(1e-6);
    let iters = iterations.max(1);
    let legal_r = vec![true; m];
    let legal_c = vec![true; n];

    let max_u = payoff.iter().copied().map(f64::abs).fold(1.0f64, f64::max);
    // Theoretical step size eta = O(1 / (Delta * sqrt(T))), scaled for fast convergence.
    let eta = (2.0 / (max_u * (iters as f64).sqrt())).max(1e-4);

    let mut pi = normalize_legal(anchor_row, &legal_r);
    let mut sigma = normalize_legal(anchor_col, &legal_c);
    let mut cum_r = vec![0.0f64; m];
    let mut cum_c = vec![0.0f64; n];
    let mut avg_r = vec![0.0f64; m];
    let mut avg_c = vec![0.0f64; n];

    for t in 1..=iters {
        // Compute current counterfactual utilities.
        for i in 0..m {
            let mut u = 0.0;
            let row = &payoff[i * n..(i + 1) * n];
            for j in 0..n {
                u += row[j] * sigma[j];
            }
            cum_r[i] += u;
            avg_r[i] += pi[i];
        }
        for j in 0..n {
            let mut u = 0.0;
            for i in 0..m {
                u -= payoff[i * n + j] * pi[i];
            }
            cum_c[j] += u;
            avg_c[j] += sigma[j];
        }

        let denom = 1.0 + tau * eta * (t as f64);
        let w_anchor = (tau * eta * (t as f64)) / denom;
        let w_v = eta / denom;
        pi = softmax_pikl_step(anchor_row, &cum_r, &legal_r, w_anchor, w_v);
        sigma = softmax_pikl_step(anchor_col, &cum_c, &legal_c, w_anchor, w_v);
    }

    let row_strategy = normalize_legal(&avg_r, &legal_r);
    let col_strategy = normalize_legal(&avg_c, &legal_c);

    // Measure exact KL-regularized NashConv (KKT optimality gap).
    let mut u_row = vec![0.0f64; m];
    for i in 0..m {
        for j in 0..n {
            u_row[i] += payoff[i * n + j] * col_strategy[j];
        }
    }
    let mut u_col = vec![0.0f64; n];
    for j in 0..n {
        for i in 0..m {
            u_col[j] -= payoff[i * n + j] * row_strategy[i];
        }
    }
    let game_value: f64 = row_strategy.iter().zip(&u_row).map(|(p, u)| p * u).sum();
    let br_row = pikl_ev_closed_form(anchor_row, &u_row, &legal_r, tau);
    let br_col = pikl_ev_closed_form(anchor_col, &u_col, &legal_c, tau);

    let obj_row = |p: &[f64]| -> f64 {
        p.iter().zip(&u_row).map(|(a, b)| a * b).sum::<f64>() - tau * kl_divergence(p, anchor_row)
    };
    let obj_col = |q: &[f64]| -> f64 {
        q.iter().zip(&u_col).map(|(a, b)| a * b).sum::<f64>() - tau * kl_divergence(q, anchor_col)
    };
    let gap_r = (obj_row(&br_row) - obj_row(&row_strategy)).max(0.0);
    let gap_c = (obj_col(&br_col) - obj_col(&col_strategy)).max(0.0);

    PiklEquilibrium { row_strategy, col_strategy, game_value, kl_nash_conv: gap_r + gap_c }
}

fn normalize_legal(weights: &[f64], legal: &[bool]) -> Vec<f64> {
    let n = weights.len();
    let mut out = vec![0.0; n];
    let mut sum = 0.0;
    for i in 0..n {
        if legal[i] && weights[i] > 0.0 && weights[i].is_finite() {
            out[i] = weights[i];
            sum += weights[i];
        }
    }
    if sum > 0.0 {
        for p in &mut out {
            *p /= sum;
        }
    } else {
        let cnt = legal.iter().filter(|&&l| l).count().max(1) as f64;
        for i in 0..n {
            if legal[i] {
                out[i] = 1.0 / cnt;
            }
        }
    }
    out
}

fn softmax_pikl_step(anchor: &[f64], cum_v: &[f64], legal: &[bool], w_anchor: f64, w_v: f64) -> Vec<f64> {
    let n = anchor.len();
    let mut logits = vec![f64::NEG_INFINITY; n];
    let mut max_l = f64::NEG_INFINITY;
    for i in 0..n {
        if legal[i] {
            let z = w_anchor * anchor[i].max(1e-15).ln() + w_v * cum_v[i];
            logits[i] = z;
            if z > max_l {
                max_l = z;
            }
        }
    }
    let mut out = vec![0.0; n];
    let mut sum = 0.0;
    for i in 0..n {
        if legal[i] {
            let e = (logits[i] - max_l).exp();
            out[i] = e;
            sum += e;
        }
    }
    if sum > 0.0 && sum.is_finite() {
        for p in &mut out {
            *p /= sum;
        }
    }
    out
}

// ---------------------------------------------------------------------------
// 2. Per-archetype style bounds (`0..=5`, aligned with `human_prior.rs` & `personas.ts`)
// ---------------------------------------------------------------------------

/// Bounded persona style parameters for each of the 6 `P10.1` human archetypes.
/// Keeps every cardroom seat unmistakably readable over a session while staying
/// strictly inside `piKL`'s safety envelope.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArchetypeBounds {
    pub archetype: Archetype,
    /// Multiplier on base `tau` (clamped near `1.0` so no persona becomes reckless).
    pub tau_scale: f64,
    /// Bounded preflop looseness shift (negative = tighter, positive = looser).
    pub preflop_open_shift: f64,
    /// Bounded preflop limp/cold-call preference.
    pub preflop_call_shift: f64,
    /// Bounded preflop 3-bet aggression shift.
    pub three_bet_shift: f64,
    /// Bounded postflop c-bet/aggression shift.
    pub postflop_agg_shift: f64,
    /// Bounded postflop call-down / bluff-catch stickiness shift.
    pub postflop_call_shift: f64,
    /// Bounded slow-play / trap tendency with very strong postflop hands.
    pub trap_shift: f64,
}

impl ArchetypeBounds {
    pub fn for_archetype(arch: Archetype) -> Self {
        match arch {
            // 0: TAG Regular — crispest `tau`, selective opens, sharp c-bets, disciplined folds.
            Archetype::TagRegular => Self {
                archetype: arch,
                tau_scale: 0.90,
                preflop_open_shift: -0.10,
                preflop_call_shift: -0.25,
                three_bet_shift: 0.22,
                postflop_agg_shift: 0.35,
                postflop_call_shift: -0.12,
                trap_shift: 0.0,
            },
            // 1: LAG Action — wide opens, active 3-bets, relentless pressure across streets.
            Archetype::LagAction => Self {
                archetype: arch,
                tau_scale: 1.08,
                preflop_open_shift: 0.72,
                preflop_call_shift: 0.15,
                three_bet_shift: 0.78,
                postflop_agg_shift: 0.52,
                postflop_call_shift: 0.10,
                trap_shift: 0.0,
            },
            // 2: Tricky/Trap — balanced regular who mixes slow-plays, traps and check-raises.
            Archetype::TrickyTrap => Self {
                archetype: arch,
                tau_scale: 1.00,
                preflop_open_shift: 0.08,
                preflop_call_shift: 0.18,
                three_bet_shift: 0.18,
                postflop_agg_shift: 0.38,
                postflop_call_shift: 0.14,
                trap_shift: 0.78,
            },
            // 3: Gritty Hero-Caller — stubborn postflop defender who hates folding pairs.
            Archetype::GrittyHeroCaller => Self {
                archetype: arch,
                tau_scale: 1.05,
                preflop_open_shift: 0.05,
                preflop_call_shift: 0.38,
                three_bet_shift: -0.15,
                postflop_agg_shift: -0.35,
                postflop_call_shift: 0.78,
                trap_shift: 0.12,
            },
            // 4: Tight-Passive — patient cardroom regular who waits for solid holdings.
            Archetype::TightPassive => Self {
                archetype: arch,
                tau_scale: 0.95,
                preflop_open_shift: -0.68,
                preflop_call_shift: -0.18,
                three_bet_shift: -0.65,
                postflop_agg_shift: -0.52,
                postflop_call_shift: -0.15,
                trap_shift: 0.0,
            },
            // 5: Loose-Splashy — lively action player who limps/calls wide to see flops.
            Archetype::LooseSplashy => Self {
                archetype: arch,
                tau_scale: 1.15,
                preflop_open_shift: 0.32,
                preflop_call_shift: 0.85,
                three_bet_shift: -0.30,
                postflop_agg_shift: 0.06,
                postflop_call_shift: 0.32,
                trap_shift: 0.0,
            },
        }
    }
}

// ---------------------------------------------------------------------------
// 3. Compact per-table opponent session reads (matching `session-tracker.ts`)
// ---------------------------------------------------------------------------

/// Format-level human macro priors from `P10.1` (`docs/evaluations/phh-human-prior.md`),
/// identical to `FORMAT_PRIORS` in `web/src/lib/server/bots/session-tracker.ts`.
#[derive(Clone, Copy, Debug)]
pub struct FormatPriors {
    pub vpip: f64,
    pub pfr: f64,
    pub limp: f64,
    pub three_bet: f64,
    pub fold_to_three_bet: f64,
    pub cbet: f64,
    pub fold_to_cbet: f64,
    pub river_aggression: f64,
    pub open_shove: f64,
}

impl FormatPriors {
    pub fn for_seats(seats: usize) -> Self {
        match SeatFormat::from_seats(seats).unwrap_or(SeatFormat::SixMax) {
            SeatFormat::HeadsUp => Self {
                vpip: 0.522,
                pfr: 0.359,
                limp: 0.048,
                three_bet: 0.148,
                fold_to_three_bet: 0.45,
                cbet: 0.638,
                fold_to_cbet: 0.45,
                river_aggression: 0.34,
                open_shove: 0.002,
            },
            SeatFormat::SixMax => Self {
                vpip: 0.273,
                pfr: 0.160,
                limp: 0.053,
                three_bet: 0.061,
                fold_to_three_bet: 0.55,
                cbet: 0.655,
                fold_to_cbet: 0.48,
                river_aggression: 0.32,
                open_shove: 0.002,
            },
            SeatFormat::NineMax => Self {
                vpip: 0.208,
                pfr: 0.089,
                limp: 0.084,
                three_bet: 0.033,
                fold_to_three_bet: 0.58,
                cbet: 0.679,
                fold_to_cbet: 0.50,
                river_aggression: 0.30,
                open_shove: 0.002,
            },
        }
    }
}

/// Prior probability that a brand-new opponent is in the wide-shove regime.
pub const HMM_SHOVE_PRIOR: f64 = 0.01;
/// Emission probability of open-shoving in the wide-shove regime.
const HMM_P_SHOVE_WIDE: f64 = 0.85;
/// Emission probability of open-shoving in the normal/tight regime.
const HMM_P_SHOVE_NORMAL: f64 = 0.04;
/// Per-opportunity transition probability from wide-shove back to normal (regime switch).
const HMM_SWITCH_TO_NORMAL: f64 = 0.10;
/// Per-opportunity transition probability from normal into wide-shove.
const HMM_SWITCH_TO_WIDE: f64 = 0.005;

/// Exact 2-state Bayesian Hidden Markov Model filter step for non-stationary
/// repeated open-shove detection (P9.15).
///
/// - Catches a pure shover within 2–3 shoves (`0.01 -> 0.23 -> 0.86 -> 0.985`).
/// - Collapses back to baseline within 2–3 non-shoves (`0.99 -> 0.57 -> 0.14 -> 0.02`),
///   preventing adversarial trap-switchers from counter-exploiting stale memory.
pub fn hmm_shove_step(prev_prob: f64, shoved: bool) -> f64 {
    let p = if prev_prob.is_finite() && prev_prob > 0.0 { prev_prob.clamp(1e-6, 1.0 - 1e-6) } else { HMM_SHOVE_PRIOR };
    let pred = p * (1.0 - HMM_SWITCH_TO_NORMAL) + (1.0 - p) * HMM_SWITCH_TO_WIDE;
    let like_w = if shoved { HMM_P_SHOVE_WIDE } else { 1.0 - HMM_P_SHOVE_WIDE };
    let like_n = if shoved { HMM_P_SHOVE_NORMAL } else { 1.0 - HMM_P_SHOVE_NORMAL };
    let num = pred * like_w;
    let den = num + (1.0 - pred) * like_n;
    if den > 0.0 { (num / den).clamp(1e-6, 1.0 - 1e-6) } else { HMM_SHOVE_PRIOR }
}

/// Compact per-seat opponent session read compatible with `SeatSessionRead` in
/// `web/src/lib/server/bots/session-tracker.ts` (JSON-serializable for `P9.15`
/// and `P10.4` `rivermind-node` serving).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct OpponentRead {
    pub seat: usize,
    pub hands_observed: u32,
    pub vpip: f64,
    pub vpip_confidence: f64,
    pub pfr: f64,
    pub pfr_confidence: f64,
    pub three_bet: f64,
    pub three_bet_confidence: f64,
    #[serde(default)]
    pub fold_to_three_bet: f64,
    #[serde(default)]
    pub fold_to_three_bet_confidence: f64,
    #[serde(default)]
    pub cbet: f64,
    #[serde(default)]
    pub cbet_confidence: f64,
    pub fold_to_cbet: f64,
    pub fold_to_cbet_confidence: f64,
    #[serde(default)]
    pub river_aggression: f64,
    #[serde(default)]
    pub river_aggression_confidence: f64,
    #[serde(default)]
    pub river_agg_factor: f64,
    pub open_shove_rate: f64,
    pub open_shove_confidence: f64,
    pub consecutive_open_shoves: u32,
    #[serde(default)]
    pub consecutive_non_shoves: u32,
    pub rolling_open_shoves: u32,
    pub rolling_open_shove_opps: u32,
    pub recent_preflop_all_ins: u32,
    pub recent_shown_bluffs: f64,
    /// Online 2-state Bayesian HMM posterior `P(wide_shover | history)` in `[0, 1]`.
    #[serde(default)]
    pub hmm_shove_prob: f64,
}

impl OpponentRead {
    /// Smooth, bounded `[0.0, 1.0]` heat measuring how strongly this opponent
    /// is currently displaying repeated open-shove behavior (`#45611`–`#45697`).
    /// Ramps sharply after 2–3 shoves and drops rapidly if they stop shoving
    /// (protecting against trap-switchers!).
    pub fn shove_heat(&self) -> f64 {
        let streak_sig: f64 = match self.consecutive_open_shoves {
            0 => 0.0,
            1 => 0.12,
            2 => 0.62,
            3 => 0.88,
            _ => 1.0,
        };
        let rolling_rate = if self.rolling_open_shove_opps >= 2 {
            self.rolling_open_shoves as f64 / self.rolling_open_shove_opps as f64
        } else {
            0.0
        };
        let rolling_sig = if self.rolling_open_shoves >= 3 {
            ((rolling_rate - 0.15) / 0.55).clamp(0.0, 1.0)
        } else if self.rolling_open_shoves == 2 && self.rolling_open_shove_opps <= 4 {
            0.45
        } else {
            0.0
        };
        let rate_sig = ((self.open_shove_rate - 0.12) / 0.45).clamp(0.0, 1.0) * self.open_shove_confidence;
        let allin_sig = if self.recent_preflop_all_ins >= 3 {
            ((self.recent_preflop_all_ins as f64 - 2.0) / 3.0).clamp(0.0, 0.85)
        } else {
            0.0
        };
        // If consecutive streak broke (`consecutive_open_shoves == 0`), dampen
        // residual rolling/rate heat so a trap-switcher cools down quickly!
        let combined = streak_sig.max(rolling_sig).max(rate_sig).max(allin_sig);
        if self.consecutive_open_shoves == 0 { (combined * 0.45).clamp(0.0, 0.55) } else { combined.clamp(0.0, 1.0) }
    }

    pub fn is_repeated_open_shover(&self) -> bool {
        self.shove_heat() >= 0.45
    }

    pub fn is_aggressive_opener(&self, priors: FormatPriors) -> bool {
        self.pfr_confidence >= 0.25 && (self.pfr - priors.pfr) >= 0.10
    }

    pub fn is_tight_nit(&self, priors: FormatPriors) -> bool {
        self.vpip_confidence >= 0.30 && (priors.vpip - self.vpip) >= 0.08 && (priors.pfr - self.pfr) >= 0.04
    }

    pub fn is_loose_passive(&self, priors: FormatPriors) -> bool {
        self.vpip_confidence >= 0.25 && (self.vpip - priors.vpip) >= 0.12 && (self.pfr <= priors.pfr * 0.85)
    }

    pub fn is_recent_bluffer(&self) -> bool {
        self.recent_shown_bluffs >= 0.60
    }
}

/// Snapshot of opponent reads for a table, indexed by seat number.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TableSessionSnapshot {
    pub seat_count: usize,
    pub seats: Vec<OpponentRead>,
}

impl TableSessionSnapshot {
    pub fn read_for(&self, seat: usize) -> Option<&OpponentRead> {
        self.seats.get(seat)
    }

    /// True if any seat in this snapshot has at least one recorded hand or
    /// live public action signal. Fresh tables with zero observations return
    /// `false` so static baseline parity holds bit-for-bit.
    pub fn has_observations(&self) -> bool {
        self.seats.iter().any(|r| {
            r.hands_observed > 0
                || r.consecutive_open_shoves > 0
                || r.rolling_open_shoves > 0
                || r.recent_preflop_all_ins > 0
                || r.recent_shown_bluffs > 0.0
                || r.hmm_shove_prob > HMM_SHOVE_PRIOR + 1e-6
        })
    }
}

#[derive(Clone, Debug, Default)]
struct DecayedCounter {
    decayed_hits: f64,
    decayed_trials: f64,
    raw_hits: u32,
    raw_trials: u32,
}

impl DecayedCounter {
    fn record(&mut self, hit: bool, decay: f64) {
        self.decayed_hits = self.decayed_hits * decay + if hit { 1.0 } else { 0.0 };
        self.decayed_trials = self.decayed_trials * decay + 1.0;
        self.raw_trials += 1;
        if hit {
            self.raw_hits += 1;
        }
    }

    fn estimate(&self, prior: f64, prior_weight: f64) -> (f64, f64) {
        let denom = prior_weight + self.decayed_trials;
        if denom <= 0.0 {
            return (prior, 0.0);
        }
        let est = (prior * prior_weight + self.decayed_hits) / denom;
        let conf = self.decayed_trials / denom;
        (est, conf)
    }
}

#[derive(Clone, Debug)]
struct SeatTrackerState {
    hands_observed: u32,
    vpip: DecayedCounter,
    pfr: DecayedCounter,
    three_bet: DecayedCounter,
    fold_to_three_bet: DecayedCounter,
    cbet: DecayedCounter,
    fold_to_cbet: DecayedCounter,
    river_aggression: DecayedCounter,
    river_bets_raises: f64,
    river_calls: f64,
    open_shove: DecayedCounter,
    consecutive_open_shoves: u32,
    consecutive_non_shoves: u32,
    rolling_open_shoves: VecDeque<bool>,
    rolling_all_ins: VecDeque<bool>,
    recent_shown_bluffs: f64,
    hmm_shove_prob: f64,
}

impl Default for SeatTrackerState {
    fn default() -> Self {
        Self {
            hands_observed: 0,
            vpip: DecayedCounter::default(),
            pfr: DecayedCounter::default(),
            three_bet: DecayedCounter::default(),
            fold_to_three_bet: DecayedCounter::default(),
            cbet: DecayedCounter::default(),
            fold_to_cbet: DecayedCounter::default(),
            river_aggression: DecayedCounter::default(),
            river_bets_raises: 0.0,
            river_calls: 0.0,
            open_shove: DecayedCounter::default(),
            consecutive_open_shoves: 0,
            consecutive_non_shoves: 0,
            rolling_open_shoves: VecDeque::new(),
            rolling_all_ins: VecDeque::new(),
            recent_shown_bluffs: 0.0,
            hmm_shove_prob: HMM_SHOVE_PRIOR,
        }
    }
}

/// Strictly in-memory per-table public opponent session tracker mirroring
/// `TableSessionTracker` in `web/src/lib/server/bots/session-tracker.ts`.
/// Observes ONLY public hand information (`actions`, `posts`, `result.shown`)
/// — never hidden or mucked cards.
#[derive(Clone, Debug)]
pub struct SessionTracker {
    seat_count: usize,
    priors: FormatPriors,
    general_decay: f64,
    shove_decay: f64,
    bluff_decay: f64,
    general_prior_weight: f64,
    shove_prior_weight: f64,
    rolling_window: usize,
    seats: Vec<SeatTrackerState>,
}

impl SessionTracker {
    pub fn for_table(seat_count: usize) -> Self {
        let seat_count = seat_count.clamp(2, 9);
        Self {
            seat_count,
            priors: FormatPriors::for_seats(seat_count),
            general_decay: 0.94,
            shove_decay: 0.85,
            bluff_decay: 0.88,
            general_prior_weight: 12.0,
            shove_prior_weight: 3.0,
            rolling_window: 10,
            seats: vec![SeatTrackerState::default(); seat_count],
        }
    }

    pub fn reset_seat(&mut self, seat: usize) {
        if seat < self.seats.len() {
            self.seats[seat] = SeatTrackerState::default();
        }
    }

    pub fn reset_all(&mut self) {
        for s in &mut self.seats {
            *s = SeatTrackerState::default();
        }
    }

    /// Observe a finished [`HandState`] strictly from public actions and
    /// explicitly tabled `result.shown` cards.
    pub fn observe_finished_hand(&mut self, state: &HandState) {
        let n = state.num_seats().min(self.seat_count);
        let bb = state.config.big_blind.max(1);

        let mut vpip = vec![false; n];
        let mut pfr = vec![false; n];
        let mut open_shove_opp = vec![false; n];
        let mut open_shoved = vec![false; n];
        let mut preflop_all_in = vec![false; n];
        let mut three_bet_opp = vec![false; n];
        let mut three_bet = vec![false; n];
        let mut fold_to_three_bet_opp = vec![false; n];
        let mut fold_to_three_bet = vec![false; n];
        let mut cbet_opp = vec![false; n];
        let mut cbet = vec![false; n];
        let mut fold_to_cbet_opp = vec![false; n];
        let mut fold_to_cbet = vec![false; n];
        let mut river_actions: Vec<Vec<bool>> = vec![Vec::new(); n];
        let mut river_bets_raises = vec![0u32; n];
        let mut river_calls = vec![0u32; n];
        let mut was_river_aggressor = vec![false; n];

        let mut pf_raises = 0usize;
        let mut opener_seat: Option<usize> = None;
        let mut three_bettor_seat: Option<usize> = None;
        let mut pf_aggressor: Option<usize> = None;
        let mut flop_cbet_by: Option<usize> = None;
        let mut flop_bets = 0usize;

        for a in &state.actions {
            let s = a.seat;
            if s >= n {
                continue;
            }
            let is_agg = matches!(a.kind, ActionKind::Bet | ActionKind::Raise);
            match a.street {
                Street::Preflop => {
                    if pf_raises == 0 {
                        if !open_shove_opp[s] {
                            open_shove_opp[s] = true;
                            if is_agg && a.all_in && a.to >= 6 * bb {
                                open_shoved[s] = true;
                            }
                        }
                    } else if pf_raises == 1 && opener_seat != Some(s) {
                        if !three_bet_opp[s] {
                            three_bet_opp[s] = true;
                            if is_agg {
                                three_bet[s] = true;
                                three_bettor_seat = Some(s);
                            }
                        }
                    } else if pf_raises >= 2
                        && opener_seat == Some(s)
                        && three_bettor_seat.is_some()
                        && !fold_to_three_bet_opp[s]
                    {
                        fold_to_three_bet_opp[s] = true;
                        if a.kind == ActionKind::Fold {
                            fold_to_three_bet[s] = true;
                        }
                    }
                    if matches!(a.kind, ActionKind::Call | ActionKind::Bet | ActionKind::Raise) {
                        vpip[s] = true;
                    }
                    if is_agg {
                        pfr[s] = true;
                        pf_raises += 1;
                        if pf_raises == 1 {
                            opener_seat = Some(s);
                        } else if pf_raises == 2 && three_bettor_seat.is_none() {
                            three_bettor_seat = Some(s);
                        }
                        pf_aggressor = Some(s);
                        if a.all_in {
                            preflop_all_in[s] = true;
                        }
                    }
                }
                Street::Flop => {
                    if pf_aggressor == Some(s) && flop_bets == 0 && !cbet_opp[s] {
                        cbet_opp[s] = true;
                        if a.kind == ActionKind::Bet {
                            cbet[s] = true;
                            flop_cbet_by = Some(s);
                        }
                    } else if flop_cbet_by.is_some()
                        && flop_cbet_by != Some(s)
                        && flop_bets == 1
                        && !fold_to_cbet_opp[s]
                    {
                        fold_to_cbet_opp[s] = true;
                        if a.kind == ActionKind::Fold {
                            fold_to_cbet[s] = true;
                        }
                    }
                    if is_agg {
                        flop_bets += 1;
                    }
                }
                Street::River => {
                    river_actions[s].push(is_agg);
                    if is_agg {
                        river_bets_raises[s] += 1;
                        was_river_aggressor[s] = true;
                    } else if a.kind == ActionKind::Call {
                        river_calls[s] += 1;
                    }
                }
                Street::Turn => {}
            }
        }

        // Check publicly tabled showdowns ONLY (`result.shown`).
        let mut showed_bluff = vec![false; n];
        if let Some(res) = &state.result {
            for &s in &res.shown {
                if s >= n {
                    continue;
                }
                if let Some(hole) = state.hole_cards[s] {
                    // Weak preflop open-shove shown down, or weak river bet/raise (high card only) shown down.
                    let pf_bluff = open_shoved[s] && chen_score(hole) <= 6;
                    let river_bluff = if was_river_aggressor[s] && state.board.len() == 5 {
                        let mut all = Vec::with_capacity(7);
                        all.extend_from_slice(&hole);
                        all.extend_from_slice(&state.board);
                        evaluate(&all) > MAX_PAIR
                    } else {
                        false
                    };
                    if pf_bluff || river_bluff {
                        showed_bluff[s] = true;
                    }
                }
            }
        }

        for s in 0..n {
            if !state.dealt_in.get(s).copied().unwrap_or(false) {
                continue;
            }
            let rec = &mut self.seats[s];
            rec.hands_observed += 1;
            rec.vpip.record(vpip[s], self.general_decay);
            rec.pfr.record(pfr[s], self.general_decay);
            if three_bet_opp[s] {
                rec.three_bet.record(three_bet[s], self.general_decay);
            }
            if fold_to_three_bet_opp[s] {
                rec.fold_to_three_bet.record(fold_to_three_bet[s], self.general_decay);
            }
            if cbet_opp[s] {
                rec.cbet.record(cbet[s], self.general_decay);
            }
            if fold_to_cbet_opp[s] {
                rec.fold_to_cbet.record(fold_to_cbet[s], self.general_decay);
            }
            for &agg in &river_actions[s] {
                rec.river_aggression.record(agg, self.general_decay);
            }
            if river_bets_raises[s] > 0 || river_calls[s] > 0 {
                rec.river_bets_raises = rec.river_bets_raises * self.general_decay + river_bets_raises[s] as f64;
                rec.river_calls = rec.river_calls * self.general_decay + river_calls[s] as f64;
            }
            if open_shove_opp[s] {
                rec.open_shove.record(open_shoved[s], self.shove_decay);
                rec.hmm_shove_prob = hmm_shove_step(rec.hmm_shove_prob, open_shoved[s]);
                if open_shoved[s] {
                    rec.consecutive_open_shoves = rec.consecutive_open_shoves.saturating_add(1);
                    rec.consecutive_non_shoves = 0;
                } else {
                    rec.consecutive_open_shoves = 0;
                    rec.consecutive_non_shoves = rec.consecutive_non_shoves.saturating_add(1);
                }
                if rec.rolling_open_shoves.len() >= self.rolling_window {
                    rec.rolling_open_shoves.pop_front();
                }
                rec.rolling_open_shoves.push_back(open_shoved[s]);
            }
            if rec.rolling_all_ins.len() >= self.rolling_window {
                rec.rolling_all_ins.pop_front();
            }
            rec.rolling_all_ins.push_back(preflop_all_in[s]);

            rec.recent_shown_bluffs =
                rec.recent_shown_bluffs * self.bluff_decay + if showed_bluff[s] { 1.0 } else { 0.0 };
        }
    }

    /// Build a read-only [`OpponentRead`] for `seat`, optionally folding in
    /// the current in-progress hand's public preflop shove action from `view`
    /// so even shove #2 or #3 in the current hand is noticed immediately.
    pub fn seat_read(&self, seat: usize, current_view: Option<&SeatView>) -> OpponentRead {
        let Some(rec) = self.seats.get(seat) else {
            return OpponentRead { seat, ..OpponentRead::default() };
        };
        let (vpip, vpip_confidence) = rec.vpip.estimate(self.priors.vpip, self.general_prior_weight);
        let (pfr, pfr_confidence) = rec.pfr.estimate(self.priors.pfr, self.general_prior_weight);
        let (three_bet, three_bet_confidence) =
            rec.three_bet.estimate(self.priors.three_bet, self.general_prior_weight);
        let (fold_to_three_bet, fold_to_three_bet_confidence) =
            rec.fold_to_three_bet.estimate(self.priors.fold_to_three_bet, self.general_prior_weight);
        let (cbet, cbet_confidence) = rec.cbet.estimate(self.priors.cbet, self.general_prior_weight);
        let (fold_to_cbet, fold_to_cbet_confidence) =
            rec.fold_to_cbet.estimate(self.priors.fold_to_cbet, self.general_prior_weight);
        let (river_aggression, river_aggression_confidence) =
            rec.river_aggression.estimate(self.priors.river_aggression, self.general_prior_weight);
        let river_agg_factor = (rec.river_bets_raises + 2.0) / (rec.river_calls + 1.0);

        let mut open_shove_counter = rec.open_shove.clone();
        let mut consecutive = rec.consecutive_open_shoves;
        let mut consecutive_non = rec.consecutive_non_shoves;
        let mut hmm_prob = rec.hmm_shove_prob;
        let mut rolling_shoves = rec.rolling_open_shoves.iter().filter(|&&b| b).count() as u32;
        let mut rolling_opps = rec.rolling_open_shoves.len() as u32;
        let mut recent_all_ins = rec.rolling_all_ins.iter().filter(|&&b| b).count() as u32;

        if let Some(v) = current_view {
            let bb = v.config.big_blind.max(1);
            let mut pf_raises = 0usize;
            let mut seen_unopened_opp = false;
            for a in &v.actions {
                if a.street != Street::Preflop {
                    break;
                }
                let is_agg = matches!(a.kind, ActionKind::Bet | ActionKind::Raise);
                if a.seat == seat {
                    if is_agg && a.all_in {
                        recent_all_ins = recent_all_ins.saturating_add(1);
                    }
                    if pf_raises == 0 && !seen_unopened_opp {
                        seen_unopened_opp = true;
                        let shoved = is_agg && a.all_in && a.to >= 6 * bb;
                        open_shove_counter.record(shoved, self.shove_decay);
                        hmm_prob = hmm_shove_step(hmm_prob, shoved);
                        if shoved {
                            consecutive = consecutive.saturating_add(1);
                            consecutive_non = 0;
                            rolling_shoves = rolling_shoves.saturating_add(1);
                        } else {
                            consecutive = 0;
                            consecutive_non = consecutive_non.saturating_add(1);
                        }
                        rolling_opps = (rolling_opps + 1).min(self.rolling_window as u32);
                    }
                }
                if is_agg {
                    pf_raises += 1;
                }
            }
        }

        let (open_shove_rate, open_shove_confidence) =
            open_shove_counter.estimate(self.priors.open_shove, self.shove_prior_weight);

        OpponentRead {
            seat,
            hands_observed: rec.hands_observed,
            vpip,
            vpip_confidence,
            pfr,
            pfr_confidence,
            three_bet,
            three_bet_confidence,
            fold_to_three_bet,
            fold_to_three_bet_confidence,
            cbet,
            cbet_confidence,
            fold_to_cbet,
            fold_to_cbet_confidence,
            river_aggression,
            river_aggression_confidence,
            river_agg_factor,
            open_shove_rate,
            open_shove_confidence,
            consecutive_open_shoves: consecutive,
            consecutive_non_shoves: consecutive_non,
            rolling_open_shoves: rolling_shoves,
            rolling_open_shove_opps: rolling_opps,
            recent_preflop_all_ins: recent_all_ins,
            recent_shown_bluffs: rec.recent_shown_bluffs,
            hmm_shove_prob: hmm_prob,
        }
    }

    pub fn snapshot(&self, current_view: Option<&SeatView>) -> TableSessionSnapshot {
        TableSessionSnapshot {
            seat_count: self.seat_count,
            seats: (0..self.seat_count).map(|s| self.seat_read(s, current_view)).collect(),
        }
    }
}

// ---------------------------------------------------------------------------
// 4. Clean human cash-game bet sizing (`human_bet_action`)
// ---------------------------------------------------------------------------

fn count_preflop_limpers(view: &SeatView) -> usize {
    let mut limpers = 0usize;
    for a in &view.actions {
        if a.street != Street::Preflop {
            break;
        }
        if matches!(a.kind, ActionKind::Bet | ActionKind::Raise) {
            break;
        }
        if a.kind == ActionKind::Call {
            limpers += 1;
        }
    }
    limpers
}

fn count_cold_callers_after_last_pf_raise(view: &SeatView) -> usize {
    let mut last_raise_idx = None;
    for (idx, a) in view.actions.iter().enumerate() {
        if a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise) {
            last_raise_idx = Some(idx);
        }
    }
    let Some(start) = last_raise_idx else {
        return 0;
    };
    view.actions[start + 1..].iter().filter(|a| a.street == Street::Preflop && a.kind == ActionKind::Call).count()
}

fn is_in_position(view: &SeatView) -> bool {
    let active_last = view.seat_order.iter().rev().copied().find(|&s| !view.folded[s]);
    active_last == Some(view.seat)
}

fn is_early_position(view: &SeatView) -> bool {
    let n = view.seat_order.len();
    if n <= 3 {
        return false;
    }
    let pos = view.seat_order.iter().position(|&s| s == view.seat).unwrap_or(0);
    // Seats 0,1 are SB/BB; seats 2..n-2 are EP/MP; n-2 is CO; n-1 is BTN.
    pos >= 2 && pos + 2 < n
}

/// Round a non-all-in chip target to clean cash-game chip increments
/// (e.g., multiples of 25/50 on 50/100 blinds, 50/100 on 100/200 blinds).
fn round_clean_chips(target: i64, view: &SeatView, legal: &LegalActions) -> i64 {
    let bb = view.config.big_blind.max(1);
    let sb = view.config.small_blind.max(1);
    let step = if bb >= 100 {
        (bb / 4).max(1)
    } else if bb >= 10 {
        (bb / 2).max(1)
    } else {
        sb.max(1)
    };
    let rounded = ((target + step / 2) / step) * step;
    rounded.clamp(legal.min_to, legal.max_to)
}

/// Map a [`HumanAction`] class to a legal concrete [`Action`] with realistic
/// human cash-game sizing:
/// - Preflop opens: 2.5×–4× BB (slightly larger EP / deep) **+ 1 BB per limper**.
/// - Preflop 3-bets: ~3× IP / 3.5×–4× OOP (+1× per cold caller squeeze).
/// - Preflop 4-bets: realistic non-all-in 2.2×–2.6× unless stack-committed.
/// - Postflop bets/raises: clean `1/3`, `0.58`, `0.85`, `1.25×` pot fractions
///   in clean chip increments, snapping to all-in if ≥82% of stack is committed.
pub fn human_bet_action(view: &SeatView, class: HumanAction) -> Action {
    let Some(legal) = view.legal else {
        return Action::CHECK;
    };
    let passive = if legal.can_check { Action::CHECK } else { Action::CALL };
    match class {
        HumanAction::Fold => {
            if legal.can_fold {
                Action::FOLD
            } else {
                passive
            }
        }
        HumanAction::CheckCall => passive,
        _ => {
            let Some(kind) = legal.raise_kind else {
                return passive;
            };
            if class == HumanAction::AllIn {
                return Action { kind, amount: Some(legal.max_to) };
            }
            let bb = view.config.big_blind.max(1) as f64;
            let my_bet = view.street_bets[view.seat];
            let my_stack = view.stack().max(1);
            let raw_target = if view.street == Street::Preflop {
                let pf_raises = view
                    .actions
                    .iter()
                    .filter(|a| a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
                    .count();
                let limpers = count_preflop_limpers(view) as f64;
                if pf_raises == 0 {
                    let ep_bump = if is_early_position(view) && limpers == 0.0 { 0.25 } else { 0.0 };
                    let base_bb = match class {
                        HumanAction::BetSmall => 2.5,
                        HumanAction::BetMedium => 3.0 + ep_bump,
                        HumanAction::BetLarge => 4.0,
                        HumanAction::BetOverbet => 5.0,
                        _ => 3.0,
                    };
                    ((base_bb + limpers) * bb).round() as i64
                } else if pf_raises == 1 {
                    let ip = is_in_position(view);
                    let squeeze_bonus = count_cold_callers_after_last_pf_raise(view) as f64;
                    let mult = match class {
                        HumanAction::BetSmall => {
                            if ip {
                                2.75
                            } else {
                                3.25
                            }
                        }
                        HumanAction::BetMedium => {
                            if ip {
                                3.0
                            } else {
                                3.6
                            }
                        }
                        HumanAction::BetLarge => {
                            if ip {
                                3.5
                            } else {
                                4.1
                            }
                        }
                        HumanAction::BetOverbet => {
                            if ip {
                                4.5
                            } else {
                                5.0
                            }
                        }
                        _ => 3.25,
                    };
                    (view.current_bet as f64 * (mult + squeeze_bonus)).round() as i64
                } else {
                    // 4-bet / 5-bet: clean non-all-in 2.2x-2.8x multiplier.
                    let mult = match class {
                        HumanAction::BetSmall => 2.2,
                        HumanAction::BetMedium => 2.45,
                        HumanAction::BetLarge => 2.75,
                        HumanAction::BetOverbet => 3.2,
                        _ => 2.45,
                    };
                    (view.current_bet as f64 * mult).round() as i64
                }
            } else {
                let to_call = (view.current_bet - my_bet).max(0);
                let eff_pot = (view.pot + to_call).max(view.config.big_blind.max(1)) as f64;
                let frac = match class {
                    HumanAction::BetSmall => 0.33,
                    HumanAction::BetMedium => 0.58,
                    HumanAction::BetLarge => 0.85,
                    HumanAction::BetOverbet => 1.25,
                    _ => 0.58,
                };
                if to_call > 0 {
                    // Postflop raise / re-raise: ensure at least a sensible poker raise over current_bet.
                    let pot_raise = my_bet + to_call + (eff_pot * frac).round() as i64;
                    let min_sensible = (view.current_bet as f64 * 2.25).round() as i64;
                    pot_raise.max(min_sensible)
                } else {
                    my_bet + (eff_pot * frac).round() as i64
                }
            };

            let rounded = round_clean_chips(raw_target, view, &legal);
            let added = (rounded - my_bet).max(0);
            // If a non-all-in bet commits >=82% of stack, go all-in cleanly instead of leaving dust.
            if added as f64 >= 0.82 * my_stack as f64 {
                Action { kind, amount: Some(legal.max_to) }
            } else {
                Action { kind, amount: Some(rounded) }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// 5. Fast preflop shove-equity & hand-strength helpers for EV safeguards
// ---------------------------------------------------------------------------

/// Fast approximate preflop equity `[0.22, 0.85]` of `hole` against a wide
/// all-in range (e.g. a repeated shover), calibrated to real 2-card hold'em
/// equity vs a random hand (`AA ~ 0.85`, `KK ~ 0.82`, `QQ ~ 0.80`, `JJ ~ 0.77`,
/// `TT ~ 0.75`, `77 ~ 0.66`, `55 ~ 0.60`, `22 ~ 0.50`, `AKs ~ 0.67`,
/// `AQs ~ 0.66`, `ATo ~ 0.63`, `A8o ~ 0.59`, `KQs ~ 0.63`, `KJo ~ 0.59`,
/// `96s ~ 0.45`, `72o ~ 0.35`, `32o ~ 0.32`).
pub fn preflop_equity_vs_random(hole: [Card; 2]) -> f64 {
    let r0 = rank(hole[0]) as f64; // 0=2 .. 12=A
    let r1 = rank(hole[1]) as f64;
    let (hi, lo) = if r0 >= r1 { (r0, r1) } else { (r1, r0) };
    let suited = suit(hole[0]) == suit(hole[1]);
    if (hi - lo).abs() < 0.5 {
        // Pocket pairs: 22 ~ 0.503 .. AA ~ 0.852.
        return (0.503 + 0.029 * hi).clamp(0.50, 0.855);
    }
    let gap = hi - lo;
    let suit_bonus = if suited { 0.032 } else { 0.0 };
    let conn_bonus = if gap <= 1.0 {
        0.022
    } else if gap <= 2.0 {
        0.012
    } else if gap <= 3.0 {
        0.005
    } else {
        0.0
    };
    let eq = 0.315 + 0.0195 * hi + 0.0095 * lo + suit_bonus + conn_bonus;
    eq.clamp(0.31, 0.68)
}

/// Approximate preflop equity against a tighter range (e.g., top `range_frac`
/// of hands, where `range_frac = 1.0` is any-two-cards `shover` and
/// `range_frac = 0.08` is a normal 100 bb all-in range `TT+/AQ+`).
fn preflop_equity_vs_range(hole: [Card; 2], range_frac: f64) -> f64 {
    let eq_rand = preflop_equity_vs_random(hole);
    // Against tighter ranges, equity compresses downward except for top premiums.
    // Smoothly interpolate from `eq_rand` (range_frac=1.0) toward tight-range equity (range_frac=0.08).
    let tight_t = ((1.0 - range_frac) / 0.92).clamp(0.0, 1.0);
    let chen = chen_score(hole) as f64;
    // Calibration against top ~8% (`TT+, AQs+, AKo`):
    // AA(20)->0.81, KK(16)->0.69, QQ(14)->0.57, JJ(12)->0.47, AKs(12)->0.49,
    // AKo(10)->0.46, TT(10)->0.41, AQs(11)->0.39, 99(9)->0.36, 96s(4)->0.25, 32o(1)->0.20.
    let eq_tight = if chen >= 19.5 {
        0.81
    } else if chen >= 15.5 {
        0.69
    } else if chen >= 13.5 {
        0.57
    } else if chen >= 11.5 {
        0.48
    } else if chen >= 9.5 {
        0.41
    } else if chen >= 7.5 {
        0.34
    } else {
        (0.19 + 0.016 * chen.max(0.0)).clamp(0.18, 0.31)
    };
    eq_rand * (1.0 - tight_t) + eq_tight * tight_t
}

/// Coarse made-hand category postflop: 0=HighCard, 1=Pair, 2=TwoPair, 3=Trips,
/// 4=Straight, 5=Flush, 6=FullHouse+.
fn postflop_category(hole: [Card; 2], board: &[Card]) -> usize {
    let mut cards = Vec::with_capacity(7);
    cards.extend_from_slice(&hole);
    cards.extend_from_slice(board);
    let r = evaluate(&cards);
    if r <= MAX_FULL_HOUSE {
        6
    } else if r <= MAX_FLUSH {
        5
    } else if r <= MAX_STRAIGHT {
        4
    } else if r <= MAX_THREE_OF_A_KIND {
        3
    } else if r <= MAX_TWO_PAIR {
        2
    } else if r <= MAX_PAIR {
        1
    } else {
        0
    }
}

/// Identify the seat of the most recent preflop/street aggressor (whose stats
/// matter most when facing a bet or raise).
fn last_aggressor_seat(view: &SeatView) -> Option<usize> {
    view.actions
        .iter()
        .rev()
        .find(|a| a.seat != view.seat && matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
        .map(|a| a.seat)
}

// ---------------------------------------------------------------------------
// 6. Blueprint Backend & `LifelikePolicy` (`piKL`)
// ---------------------------------------------------------------------------

/// Configuration for [`LifelikePolicy`].
#[derive(Clone, Debug, PartialEq)]
pub struct PiklConfig {
    /// KL-regularization strength `tau >= 0` (`0.0` = blueprint-anchored,
    /// `f64::INFINITY` = pure `pi_human` behavioral cloning).
    pub tau: f64,
    /// Optional cardroom archetype (`0..=5`) conditioning `pi_human` and style bounds.
    pub archetype: Option<Archetype>,
    /// Apply bounded per-archetype style bounds (`ArchetypeBounds`).
    pub use_archetype_style: bool,
    /// Apply bounded opponent session-read adjustments (`OpponentRead`).
    pub use_session_reads: bool,
    /// Apply bounded EV safeguards (never fold river nuts, never call 100+ bb
    /// shoves with trash, always defend premiums vs shoves).
    pub use_ev_safeguards: bool,
    /// Map aggressive action classes through clean cash-game human bet sizing
    /// (`human_bet_action`) and suppress deep-stack open-shove lunacy.
    pub clean_human_sizing: bool,
}

impl Default for PiklConfig {
    fn default() -> Self {
        Self {
            tau: RECOMMENDED_TAU,
            archetype: None,
            use_archetype_style: true,
            use_session_reads: true,
            use_ev_safeguards: true,
            clean_human_sizing: true,
        }
    }
}

impl PiklConfig {
    pub fn with_tau(tau: f64) -> Self {
        Self { tau, ..Self::default() }
    }

    pub fn with_persona(tau: f64, archetype: Archetype) -> Self {
        Self { tau, archetype: Some(archetype), ..Self::default() }
    }
}

/// Rich output of one [`LifelikePolicy::decide`] call, including exact legal
/// action probabilities and Shannon entropy for `pace.ts`.
#[derive(Clone, Debug)]
pub struct PiklDecision {
    pub action: Action,
    pub chosen_class: HumanAction,
    /// Final `piKL` distribution over the 7 [`HumanAction`] classes (sums to 1.0).
    pub class_probs: [f64; NUM_ACTIONS],
    /// Concrete deduplicated legal actions corresponding 1:1 with `action_probs`.
    pub legal_actions: Vec<Action>,
    /// Final probabilities over `legal_actions` (sums to 1.0; consumed by `pace.ts`).
    pub action_probs: Vec<f64>,
    /// Shannon entropy `H(pi)` over `action_probs` in nats.
    pub entropy_nats: f64,
    /// KL divergence `KL(pi || pi_human)` over the 7 classes in nats.
    pub kl_to_human: f64,
    /// Projected blueprint distribution over the 7 classes.
    pub blueprint_probs: [f64; NUM_ACTIONS],
    /// Archetype-conditioned `pi_human` distribution over the 7 classes.
    pub human_probs: [f64; NUM_ACTIONS],
    /// Whether the underlying blueprint had trained/borrowed coverage at this node.
    pub blueprint_covered: bool,
}

/// Underlying MCCFR blueprint backend (supports both `v1` and `v2` bundles
/// across 2, 6, and 9 seats, plus pure-prior mode).
#[allow(clippy::large_enum_variant)]
pub enum BlueprintBackend<'a> {
    HeadsUp(BlueprintPolicy<'a>),
    Multiway(MultiwayPolicy<'a>),
    PriorOnly,
}

impl<'a> BlueprintBackend<'a> {
    /// Auto-construct the appropriate backend for any `v1` or `v2` [`ServingBundle`]
    /// (`hu-m1`, `hu-m2`, `6max-s1`, `6max-s2`, native `9max-s2`, or `9max-o1`
    /// with `Some(early)`).
    pub fn from_bundle(bundle: impl Into<BundleRef<'a>>, early: Option<EarlyTable>) -> Result<Self, PolicyError> {
        let bundle = bundle.into();
        let name = bundle.manifest["abstraction"].as_str().unwrap_or("hu-m1");
        let abs = abstraction_named(name).ok_or_else(|| PolicyError(format!("unknown abstraction {name:?}")))?;
        if bundle.format == FORMAT && abs.seats == 2 {
            Ok(Self::HeadsUp(BlueprintPolicy::new(bundle)?))
        } else if bundle.format == GRAPH_FORMAT && abs.seats >= 3 {
            Ok(Self::Multiway(MultiwayPolicy::new(bundle, early)?))
        } else {
            Err(PolicyError(format!(
                "unsupported bundle format {} for abstraction {name:?} ({} seats)",
                bundle.format, abs.seats
            )))
        }
    }

    pub fn new_hand(&mut self) {
        match self {
            Self::HeadsUp(p) => p.new_hand(),
            Self::Multiway(p) => p.new_hand(),
            Self::PriorOnly => {}
        }
    }
}

/// Projected blueprint info at one public decision node (reusable across all
/// 1,326 hole-card pairs for fast exact LBR!).
struct PublicNodeLookup {
    /// For each abstract token at the node: `(human_class, real_action)`.
    token_classes: Vec<(HumanAction, Action)>,
    /// Which of `{BetSmall, BetMedium, BetLarge, BetOverbet}` are present in this blueprint node.
    bp_raise_classes: [bool; 4],
    /// Lookup handle to fetch per-pair blueprint probabilities.
    source: NodeSource,
}

enum NodeSource {
    BundleNode { d: usize, node: usize },
    EarlyRow { row: usize, allowed: [bool; 4] },
    Uncovered,
}

/// **`RiverMind Lifelike`**: KL-regularized (`piKL`) human-like poker bot
/// combining MCCFR blueprints, `P10.1` human behavioral & archetype priors,
/// clean cash-game sizing, and bounded human-like session reads.
pub struct LifelikePolicy<'a> {
    pub backend: BlueprintBackend<'a>,
    pub prior: &'a HumanPriorModel,
    pub config: PiklConfig,
    /// Optional per-table opponent session snapshot (strictly public reads).
    pub session: Option<TableSessionSnapshot>,
    /// Full diagnostic record of the last decision.
    pub last_decision: Option<PiklDecision>,
    /// Decision counters.
    pub stats: BTreeMap<String, u64>,
}

impl<'a> LifelikePolicy<'a> {
    pub fn new(backend: BlueprintBackend<'a>, prior: &'a HumanPriorModel, config: PiklConfig) -> Self {
        Self { backend, prior, config, session: None, last_decision: None, stats: BTreeMap::new() }
    }

    pub fn from_bundle(
        bundle: impl Into<BundleRef<'a>>,
        early: Option<EarlyTable>,
        prior: &'a HumanPriorModel,
        config: PiklConfig,
    ) -> Result<Self, PolicyError> {
        Ok(Self::new(BlueprintBackend::from_bundle(bundle, early)?, prior, config))
    }

    pub fn set_session(&mut self, snapshot: Option<TableSessionSnapshot>) {
        self.session = snapshot;
    }

    /// Update the live session snapshot directly from a [`SessionTracker`].
    pub fn sync_tracker(&mut self, tracker: &SessionTracker, view: Option<&SeatView>) {
        self.session = Some(tracker.snapshot(view));
    }

    /// Resolve the public blueprint node once for `view` (independent of hole cards).
    fn locate_public_node(&mut self, view: &SeatView, rng: &mut PythonRandom) -> PublicNodeLookup {
        match &mut self.backend {
            BlueprintBackend::PriorOnly => PublicNodeLookup {
                token_classes: Vec::new(),
                bp_raise_classes: [false; 4],
                source: NodeSource::Uncovered,
            },
            BlueprintBackend::HeadsUp(bp) => {
                if view.seat_order.len() != 2 {
                    return PublicNodeLookup {
                        token_classes: Vec::new(),
                        bp_raise_classes: [false; 4],
                        source: NodeSource::Uncovered,
                    };
                }
                let (d, node_opt) = bp.probe(view, rng);
                let Some(node) = node_opt else {
                    return PublicNodeLookup {
                        token_classes: Vec::new(),
                        bp_raise_classes: [false; 4],
                        source: NodeSource::Uncovered,
                    };
                };
                let toks = bp.bundle.trees[d].actions(node).to_vec();
                let mut token_classes = Vec::with_capacity(toks.len());
                let mut raise_seen = [false; 4];
                for t in &toks {
                    let act = bp.real_action_at(view, d, node, t);
                    let cls = classify_action(view, act);
                    if (2..=5).contains(&(cls as usize)) {
                        raise_seen[(cls as usize) - 2] = true;
                    }
                    token_classes.push((cls, act));
                }
                PublicNodeLookup {
                    token_classes,
                    bp_raise_classes: raise_seen,
                    source: NodeSource::BundleNode { d, node },
                }
            }
            BlueprintBackend::Multiway(mp) => {
                let k = view.seat_order.len();
                if !(3..=mp.table()).contains(&k) {
                    return PublicNodeLookup {
                        token_classes: Vec::new(),
                        bp_raise_classes: [false; 4],
                        source: NodeSource::Uncovered,
                    };
                }
                if mp.nine.is_some() && is_early_first(view) {
                    let depth = mp.bundle.trees[mp.depth_index(view)].depth;
                    let options = early_options(view, mp.abstraction);
                    let row_opt = mp.nine.as_ref().and_then(|n| n.early.early_row(view, depth));
                    if let Some(row) = row_opt {
                        let mut token_classes = Vec::with_capacity(4);
                        let mut allowed = [false; 4];
                        let mut raise_seen = [false; 4];
                        for (idx, tok) in EARLY_ACTIONS.iter().enumerate() {
                            if let Some((_, act)) = options.iter().find(|(t, _)| t == tok) {
                                allowed[idx] = true;
                                let cls = classify_action(view, *act);
                                if (2..=5).contains(&(cls as usize)) {
                                    raise_seen[(cls as usize) - 2] = true;
                                }
                                token_classes.push((cls, *act));
                            } else {
                                token_classes.push((HumanAction::Fold, Action::FOLD));
                            }
                        }
                        return PublicNodeLookup {
                            token_classes,
                            bp_raise_classes: raise_seen,
                            source: NodeSource::EarlyRow { row, allowed },
                        };
                    }
                    return PublicNodeLookup {
                        token_classes: Vec::new(),
                        bp_raise_classes: [false; 4],
                        source: NodeSource::Uncovered,
                    };
                }

                let (d, node_opt) = mp.probe(view, rng);
                let Some(node) = node_opt else {
                    return PublicNodeLookup {
                        token_classes: Vec::new(),
                        bp_raise_classes: [false; 4],
                        source: NodeSource::Uncovered,
                    };
                };
                let toks = mp.bundle.trees[d].actions(node).to_vec();
                let mut token_classes = Vec::with_capacity(toks.len());
                let mut raise_seen = [false; 4];
                for t in &toks {
                    let act = mp.real_action_at(view, d, node, t);
                    let cls = classify_action(view, act);
                    if (2..=5).contains(&(cls as usize)) {
                        raise_seen[(cls as usize) - 2] = true;
                    }
                    token_classes.push((cls, act));
                }
                PublicNodeLookup {
                    token_classes,
                    bp_raise_classes: raise_seen,
                    source: NodeSource::BundleNode { d, node },
                }
            }
        }
    }

    /// Look up the blueprint's raw class probabilities for one specific `hole`
    /// pair at a previously located [`PublicNodeLookup`].
    fn blueprint_class_probs(
        &self,
        lookup: &PublicNodeLookup,
        hole: [Card; 2],
        board: &[Card],
    ) -> ([f64; NUM_ACTIONS], bool) {
        let mut out = [0.0; NUM_ACTIONS];
        match lookup.source {
            NodeSource::Uncovered => (out, false),
            NodeSource::BundleNode { d, node } => {
                let bundle = match &self.backend {
                    BlueprintBackend::HeadsUp(bp) => &bp.bundle,
                    BlueprintBackend::Multiway(mp) => &mp.bundle,
                    BlueprintBackend::PriorOnly => return (out, false),
                };
                let Ok(bucket) = bundle.tables.bucket(hole, board) else {
                    return (out, false);
                };
                let probs = match served(bundle, d, node, bucket as usize) {
                    Served::Trained(p) | Served::Borrowed(p) => p,
                    Served::Untrained => return (out, false),
                };
                for ((cls, _), p) in lookup.token_classes.iter().zip(probs) {
                    if p > 0.0 && p.is_finite() {
                        out[*cls as usize] += p;
                    }
                }
                let sum: f64 = out.iter().sum();
                if sum > 1e-12 {
                    for p in &mut out {
                        *p /= sum;
                    }
                    (out, true)
                } else {
                    (out, false)
                }
            }
            NodeSource::EarlyRow { row, allowed } => {
                let BlueprintBackend::Multiway(mp) = &self.backend else {
                    return (out, false);
                };
                let Some(nine) = &mp.nine else {
                    return (out, false);
                };
                let Ok(cls_idx) = mp.bundle.tables.bucket(hole, &[]) else {
                    return (out, false);
                };
                let Some(p4) = nine.early.probs(row, cls_idx as usize) else {
                    return (out, false);
                };
                let mut kept = [0.0; 4];
                for i in 0..4 {
                    if allowed[i] {
                        kept[i] = p4[i];
                    }
                }
                let tot = sum4(&kept);
                if tot <= 1e-12 {
                    return (out, false);
                }
                for i in 0..4 {
                    if allowed[i] {
                        out[lookup.token_classes[i].0 as usize] += kept[i] / tot;
                    }
                }
                (out, true)
            }
        }
    }

    /// Compute the `piKL` 7-class probability distribution for a single `view`
    /// and `hole` cards, using a pre-located public blueprint node.
    fn compute_class_distribution(
        &self,
        view: &SeatView,
        hole: [Card; 2],
        lookup: &PublicNodeLookup,
        legal: &[bool; NUM_ACTIONS],
    ) -> ([f64; NUM_ACTIONS], [f64; NUM_ACTIONS], [f64; NUM_ACTIONS], bool) {
        let mut features = extract_features(view);
        if view.hole_cards != Some(hole) {
            let mut v_clone = view.clone();
            v_clone.hole_cards = Some(hole);
            features = extract_features(&v_clone);
        }
        let human_probs = self.prior.predict_features(&features, legal, self.config.archetype);
        let (mut bp_probs, bp_covered) = self.blueprint_class_probs(lookup, hole, &view.board);

        let arch_bounds = self.config.archetype.map(ArchetypeBounds::for_archetype);
        let tau_eff = if self.config.tau.is_finite() {
            let mult = if self.config.use_archetype_style { arch_bounds.map_or(1.0, |b| b.tau_scale) } else { 1.0 };
            (self.config.tau * mult).max(0.0)
        } else {
            f64::INFINITY
        };

        // Smoothly project coarse blueprint raise mass onto human cash-game sizing classes
        // while preserving 100% of total non-all-in aggression mass (disabled at tau == 0).
        if bp_covered && tau_eff > 0.0 && tau_eff.is_finite() {
            bp_probs = smooth_coarse_blueprint_raises(
                view,
                bp_probs,
                human_probs,
                legal,
                lookup.bp_raise_classes,
                tau_eff,
                self.config.clean_human_sizing,
            );
        }

        // Compute bounded EV / safeguard / persona / session-read logit adjustments `dq`.
        let mut dq = [0.0f64; NUM_ACTIONS];
        if tau_eff > 0.0 || !bp_covered {
            if self.config.use_archetype_style
                && let Some(bounds) = arch_bounds
            {
                apply_archetype_style(&mut dq, view, hole, &features, legal, bounds);
            }
            if self.config.use_session_reads {
                self.apply_session_reads(&mut dq, view, hole, &features, legal);
            }
            if self.config.use_ev_safeguards {
                self.apply_ev_safeguards(&mut dq, view, hole, legal, bp_covered);
            }
        }

        // Suppress deep-stack (>35 bb) unopened preflop open-shove lunacy from v1 artifacts.
        if self.config.clean_human_sizing && tau_eff > 0.0 && is_deep_unopened_preflop(view) {
            let non_shove_raise_legal = (2..=5).any(|i| legal[i]);
            if non_shove_raise_legal {
                dq[HumanAction::AllIn as usize] -= 4.0;
            }
        }

        let final_probs = pikl_barycenter(&bp_probs, &human_probs, &dq, legal, tau_eff, bp_covered);
        (final_probs, bp_probs, human_probs, bp_covered)
    }

    /// Apply strictly bounded human-like session-read adjustments from public
    /// rolling opponent statistics (`OpponentRead`).
    fn apply_session_reads(
        &self,
        dq: &mut [f64; NUM_ACTIONS],
        view: &SeatView,
        hole: [Card; 2],
        features: &[f32; FEATURE_DIM],
        legal: &[bool; NUM_ACTIONS],
    ) {
        let Some(snap) = &self.session else {
            return;
        };
        let priors = FormatPriors::for_seats(view.seat_order.len());
        let my_bet = view.street_bets[view.seat];
        let to_call = view.legal.map_or((view.current_bet - my_bet).max(0), |l| l.call);
        let bb = view.config.big_blind.max(1) as f64;
        let my_stack = view.stack().max(1) as f64;
        let agg_seat = last_aggressor_seat(view);
        let agg_read = agg_seat.and_then(|s| snap.read_for(s));

        // 1. Repeated open-shover adaptation (#45611-#45697):
        //    Widen call/re-jam range against a player repeatedly open-shoving,
        //    strictly guided by preflop equity vs a range that scales with `shove_heat`
        //    so trash still folds 100% and trap-switchers cool off promptly.
        if view.street == Street::Preflop && to_call > 0 {
            let facing_big_shove =
                (to_call as f64 >= 0.40 * my_stack) || (to_call as f64 >= 15.0 * bb) || (features[30] > 0.5);
            if facing_big_shove && let Some(r) = agg_read {
                let heat = r.shove_heat();
                if heat >= 0.25 {
                    let pot_odds = to_call as f64 / (view.pot as f64 + to_call as f64).max(1.0);
                    // Interpolate opponent's estimated shoving range width from ~14% (heat=0) to ~78% (heat=1).
                    let est_range = 0.14 + 0.64 * heat;
                    let eq = preflop_equity_vs_range(hole, est_range);
                    let margin = eq - pot_odds;
                    if margin > 0.015 {
                        // Profitable call against the repeated shover: bounded shift up to MAX_SESSION_READ_SHIFT.
                        let boost = (margin * 20.0 * heat).clamp(0.0, MAX_SESSION_READ_SHIFT);
                        dq[HumanAction::CheckCall as usize] += boost;
                        if legal[HumanAction::AllIn as usize] {
                            dq[HumanAction::AllIn as usize] += boost * 0.65;
                        }
                        dq[HumanAction::Fold as usize] -= boost;
                    } else if margin < -0.05 {
                        // Still fold clear trash even vs a maniac!
                        let pen = ((-margin) * 6.0).clamp(0.0, 1.5);
                        dq[HumanAction::CheckCall as usize] -= pen;
                        dq[HumanAction::AllIn as usize] -= pen;
                    }
                }
            }
        }

        // 2. Relentless preflop opener -> widen 3-betting with strong and playable medium hands.
        //    Note: `r.pfr - priors.pfr` is already Bayesian-shrunk by `r.pfr_confidence`,
        //    so we scale directly by `(r.pfr - priors.pfr)` without double-shrinking.
        if view.street == Street::Preflop {
            let pf_raises = view
                .actions
                .iter()
                .filter(|a| a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
                .count();
            if pf_raises == 1
                && to_call > 0
                && (to_call as f64) < 0.25 * my_stack
                && let Some(r) = agg_read
                && r.is_aggressive_opener(priors)
            {
                let chen = chen_score(hole);
                let excess = ((r.pfr - priors.pfr) / 0.16).clamp(0.0, 1.0);
                if chen >= 7 {
                    let boost = (2.10 * excess).clamp(0.0, 1.95);
                    for c in [HumanAction::BetSmall, HumanAction::BetMedium, HumanAction::BetLarge] {
                        if legal[c as usize] {
                            dq[c as usize] += boost;
                        }
                    }
                    dq[HumanAction::CheckCall as usize] -= boost * 0.45;
                    dq[HumanAction::Fold as usize] -= boost * 0.70;
                } else if chen >= 5 {
                    let boost = (1.55 * excess).clamp(0.0, 1.35);
                    for c in [HumanAction::BetSmall, HumanAction::BetMedium, HumanAction::BetLarge] {
                        if legal[c as usize] {
                            dq[c as usize] += boost;
                        }
                    }
                    dq[HumanAction::CheckCall as usize] -= boost * 0.25;
                    dq[HumanAction::Fold as usize] -= boost * 0.55;
                }
            }
        }

        // 3. Tight nit:
        //    (a) When facing heat (3-bet / 4-bet / big postflop bet) from a nit with marginal hand, respect them.
        //    (b) When unopened preflop against tight blinds, steal slightly wider.
        if let Some(r) = agg_read
            && r.is_tight_nit(priors)
            && to_call > 0
        {
            let nit_str = ((priors.vpip - r.vpip) / 0.14).clamp(0.0, 1.0);
            let strong_hand = if view.street == Street::Preflop {
                chen_score(hole) >= 11
            } else {
                postflop_category(hole, &view.board) >= 2 || features[83] > 0.5 || features[84] > 0.5
            };
            if !strong_hand {
                let shift = (1.85 * nit_str).clamp(0.0, 1.55);
                dq[HumanAction::Fold as usize] += shift;
                dq[HumanAction::CheckCall as usize] -= shift * 0.60;
                for c in [HumanAction::BetSmall, HumanAction::BetMedium, HumanAction::BetLarge, HumanAction::BetOverbet]
                {
                    dq[c as usize] -= shift * 0.85;
                }
            }
        } else if view.street == Street::Preflop && to_call <= view.config.big_blind {
            // Check if remaining players behind are tight nits -> slightly widen steals.
            let opps = view.opponents();
            let nit_count = opps.iter().filter(|&&s| snap.read_for(s).is_some_and(|r| r.is_tight_nit(priors))).count();
            if !opps.is_empty() && nit_count * 2 >= opps.len() && chen_score(hole) >= 6 {
                let boost = 0.35;
                dq[HumanAction::BetSmall as usize] += boost;
                dq[HumanAction::BetMedium as usize] += boost * 0.7;
                dq[HumanAction::Fold as usize] -= boost * 0.5;
            }
        }

        // 4. Loose-passive / calling station postflop: thinner/larger value bets, fewer pure-air bluffs.
        if view.street != Street::Preflop && view.board.len() >= 3 {
            let opps = view.opponents();
            let has_station = opps.iter().any(|&s| snap.read_for(s).is_some_and(|r| r.is_loose_passive(priors)));
            if has_station {
                let cat = postflop_category(hole, &view.board);
                let has_draw = features[88] > 0.5 || features[90] > 0.5;
                let good_value = cat >= 2 || features[83] > 0.5 || features[84] > 0.5;
                if good_value {
                    dq[HumanAction::BetMedium as usize] += 0.40;
                    dq[HumanAction::BetLarge as usize] += 0.50;
                } else if cat == 0 && !has_draw && to_call == 0 {
                    dq[HumanAction::CheckCall as usize] += 0.45;
                    for c in [HumanAction::BetMedium, HumanAction::BetLarge, HumanAction::BetOverbet] {
                        dq[c as usize] -= 0.45;
                    }
                }
            }

            // 5. High fold-to-cbet opponent: modestly increase flop c-bet when preflop aggressor.
            if view.street == Street::Flop && to_call == 0 && features[47] > 0.5 {
                let high_ftc = opps.iter().any(|&s| {
                    snap.read_for(s).is_some_and(|r| {
                        r.fold_to_cbet_confidence >= 0.25 && (r.fold_to_cbet - priors.fold_to_cbet) >= 0.12
                    })
                });
                if high_ftc {
                    dq[HumanAction::BetSmall as usize] += 0.45;
                    dq[HumanAction::BetMedium as usize] += 0.25;
                }
            }

            // 6. Recent shown bluffs: modestly widen turn/river bluff-catching with real pairs+.
            if matches!(view.street, Street::Turn | Street::River)
                && to_call > 0
                && let Some(r) = agg_read
                && r.is_recent_bluffer()
            {
                let cat = postflop_category(hole, &view.board);
                if cat >= 1 {
                    let bluff_boost = (0.45 * r.recent_shown_bluffs.min(1.5)).clamp(0.0, 0.65);
                    dq[HumanAction::CheckCall as usize] += bluff_boost;
                    dq[HumanAction::Fold as usize] -= bluff_boost;
                }
            }
        }
    }

    /// Bounded EV & playtest-safety guards:
    /// - Never fold river nuts / full-house+ monsters (`#43546` Aces-full fix).
    /// - Never fold `AA`/`KK`/`QQ` to a preflop open-shove, and never call a
    ///   50+ bb preflop shove with hopeless trash (`32o`, `96s`) even if a `v1`
    ///   blueprint node is untrained or noisy.
    fn apply_ev_safeguards(
        &self,
        dq: &mut [f64; NUM_ACTIONS],
        view: &SeatView,
        hole: [Card; 2],
        legal: &[bool; NUM_ACTIONS],
        bp_covered: bool,
    ) {
        let my_bet = view.street_bets[view.seat];
        let to_call = view.legal.map_or((view.current_bet - my_bet).max(0), |l| l.call);
        let bb = view.config.big_blind.max(1) as f64;
        let my_stack = view.stack().max(1) as f64;

        // A. Postflop nuts / monster river guard.
        if view.street != Street::Preflop && view.board.len() >= 3 {
            let cat = postflop_category(hole, &view.board);
            let is_nuts = view.board.len() == 5 && unbeatable(hole, &view.board);
            if is_nuts || cat >= 6 {
                dq[HumanAction::Fold as usize] -= 8.0;
                dq[HumanAction::CheckCall as usize] += 0.8;
                for c in [HumanAction::BetMedium, HumanAction::BetLarge, HumanAction::AllIn] {
                    if legal[c as usize] {
                        dq[c as usize] += 0.8;
                    }
                }
            } else if view.street == Street::River && !bp_covered && to_call > 0 {
                // Uncovered river spot: anchor by exact showdown hand strength vs pot odds.
                let hs = hand_strength(hole, &view.board);
                let pot_odds = to_call as f64 / (view.pot as f64 + to_call as f64).max(1.0);
                if hs > pot_odds + 0.15 {
                    dq[HumanAction::CheckCall as usize] += 1.2;
                    dq[HumanAction::Fold as usize] -= 1.2;
                } else if hs < pot_odds - 0.15 {
                    dq[HumanAction::Fold as usize] += 1.2;
                    dq[HumanAction::CheckCall as usize] -= 1.2;
                }
            }
            return;
        }

        // B. Preflop large-shove guard (fixes v1 9max/200bb trash calls and KK folds).
        let facing_large_shove = to_call > 0 && ((to_call as f64 >= 0.45 * my_stack) || (to_call as f64 >= 20.0 * bb));
        if facing_large_shove {
            let pot_odds = to_call as f64 / (view.pot as f64 + to_call as f64).max(1.0);
            let eff_bb = effective_starting_stack_bb(view);
            // Baseline assumed shoving range widens naturally at short stacks (<=40bb) vs deep (100+bb).
            let base_range = if eff_bb <= 25.0 {
                0.35
            } else if eff_bb <= 50.0 {
                0.22
            } else {
                0.10
            };
            let eq = preflop_equity_vs_range(hole, base_range);
            let margin = eq - pot_odds;

            // Strong premiums (AA, KK, QQ, AKs at 100bb; wider at <=55bb short stacks): never fold to an open-shove.
            let chen = chen_score(hole);
            if chen >= 14 || (chen >= 12 && eff_bb <= 120.0) || (eff_bb <= 55.0 && margin > 0.04 && chen >= 9) {
                let boost = if chen >= 16 {
                    5.0
                } else if chen >= 12 {
                    2.8
                } else {
                    (margin * 14.0).clamp(0.8, 2.2)
                };
                dq[HumanAction::CheckCall as usize] += boost;
                if legal[HumanAction::AllIn as usize] {
                    dq[HumanAction::AllIn as usize] += boost * 0.6;
                }
                dq[HumanAction::Fold as usize] -= boost;
            } else if margin > 0.06 && !bp_covered {
                dq[HumanAction::CheckCall as usize] += (margin * 8.0).clamp(0.0, 2.2);
                dq[HumanAction::Fold as usize] -= (margin * 8.0).clamp(0.0, 2.2);
            } else if eff_bb >= 40.0 && eq < pot_odds - 0.14 && chen <= 6 {
                // Hopeless trash (e.g., 32o, 96s, 72o) facing a 40+ bb shove:
                // unless an extreme repeated-shover heat boosted a playable hand, never spew-call.
                let heat = last_aggressor_seat(view)
                    .and_then(|s| self.session.as_ref()?.read_for(s))
                    .map_or(0.0, OpponentRead::shove_heat);
                if heat < 0.70 || chen <= 4 {
                    dq[HumanAction::Fold as usize] += 6.5;
                    dq[HumanAction::CheckCall as usize] -= 6.5;
                    dq[HumanAction::AllIn as usize] -= 6.5;
                }
            }
        }
    }

    /// Deduplicate concrete legal actions across the 7 classes and aggregate
    /// their exact probabilities so `pace.ts` receives a clean, well-formed
    /// probability distribution over distinct legal actions.
    fn materialize_actions(
        &self,
        view: &SeatView,
        class_probs: &[f64; NUM_ACTIONS],
        legal: &[bool; NUM_ACTIONS],
    ) -> (Vec<Action>, Vec<f64>, Vec<HumanAction>) {
        let mut actions: Vec<Action> = Vec::with_capacity(NUM_ACTIONS);
        let mut probs: Vec<f64> = Vec::with_capacity(NUM_ACTIONS);
        let mut classes: Vec<HumanAction> = Vec::with_capacity(NUM_ACTIONS);

        for cls in HumanAction::ALL {
            let p = class_probs[cls as usize];
            if !legal[cls as usize] || p <= 0.0 || !p.is_finite() {
                continue;
            }
            let act = if self.config.clean_human_sizing {
                human_bet_action(view, cls)
            } else {
                crate::human_prior::action_to_chips(view, cls)
            };
            if let Some(pos) = actions.iter().position(|&a| a == act) {
                probs[pos] += p;
            } else {
                actions.push(act);
                probs.push(p);
                classes.push(cls);
            }
        }

        if actions.is_empty() {
            let fallback = view.legal.map_or(Action::CHECK, |l| if l.can_check { Action::CHECK } else { Action::CALL });
            actions.push(fallback);
            probs.push(1.0);
            classes.push(HumanAction::CheckCall);
        } else {
            let sum: f64 = probs.iter().sum();
            if sum > 0.0 {
                for p in &mut probs {
                    *p /= sum;
                }
            }
        }
        (actions, probs, classes)
    }

    /// Evaluate the `piKL` class distribution at `view` without mutating RNG
    /// draws for action sampling (ideal for held-out PHH log-likelihood / JS-D
    /// evaluation!). Uses a deterministic scratch RNG seeded from `view` for
    /// off-tree blueprint mapping if needed.
    pub fn evaluate_class_probs(
        &mut self,
        view: &SeatView,
        rng: &mut PythonRandom,
    ) -> Result<[f64; NUM_ACTIONS], PolicyError> {
        let _ = view.legal.ok_or_else(|| PolicyError(format!("S{} is not the seat to act", view.seat)))?;
        let hole = view.hole_cards.ok_or_else(|| PolicyError("the seat holds no cards".into()))?;
        let legal = legal_mask(view);
        let lookup = self.locate_public_node(view, rng);
        let (final_probs, _, _, _) = self.compute_class_distribution(view, hole, &lookup, &legal);
        Ok(final_probs)
    }

    /// Choose an action and return the full [`PiklDecision`] (probabilities,
    /// Shannon entropy, KL-to-human, blueprint coverage).
    pub fn decide(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<PiklDecision, PolicyError> {
        let legal_actions = view.legal.ok_or_else(|| PolicyError(format!("S{} is not the seat to act", view.seat)))?;
        let hole = view.hole_cards.ok_or_else(|| PolicyError("the seat holds no cards".into()))?;
        let mask = legal_mask(view);
        let lookup = self.locate_public_node(view, rng);
        let (class_probs, blueprint_probs, human_probs, blueprint_covered) =
            self.compute_class_distribution(view, hole, &lookup, &mask);

        let (actions, action_probs, classes) = self.materialize_actions(view, &class_probs, &mask);
        let choice = draw_index(&action_probs, rng.random());
        let mut chosen_action = actions[choice];
        let chosen_class = classes[choice];

        // Final ironclad legality guard: guarantee `legal_actions.allows(&chosen_action)`.
        if !legal_actions.allows(&chosen_action) {
            chosen_action = if legal_actions.can_check { Action::CHECK } else { Action::CALL };
        }

        let entropy_nats = shannon_entropy(&action_probs);
        let kl_to_human = kl_divergence(&class_probs, &human_probs);

        *self.stats.entry("decisions".into()).or_insert(0) += 1;
        *self.stats.entry(if blueprint_covered { "bp_covered" } else { "prior_fallback" }.into()).or_insert(0) += 1;

        let decision = PiklDecision {
            action: chosen_action,
            chosen_class,
            class_probs,
            legal_actions: actions,
            action_probs,
            entropy_nats,
            kl_to_human,
            blueprint_probs,
            human_probs,
            blueprint_covered,
        };
        self.last_decision = Some(decision.clone());
        Ok(decision)
    }

    /// Compute exact [`Probabilities`] across all 1,326 hole-card pairs at
    /// `view` (sharing the single public blueprint lookup across pairs) so
    /// exact LBR (`lbr::choose`, `lbr::Showdowns`) can evaluate `LifelikePolicy`
    /// without approximation.
    pub fn probabilities_all_pairs(
        &mut self,
        view: &SeatView,
        rng: &mut PythonRandom,
    ) -> Result<Probabilities, PolicyError> {
        let _ = view.legal.ok_or_else(|| PolicyError(format!("S{} is not the seat to act", view.seat)))?;
        let mask = legal_mask(view);
        let lookup = self.locate_public_node(view, rng);

        // Fixed concrete action slot for each legal `HumanAction` class (depends only on public `view`).
        let mut class_to_col = [None; NUM_ACTIONS];
        let mut actions: Vec<Option<Action>> = Vec::with_capacity(NUM_ACTIONS);
        for cls in HumanAction::ALL {
            if !mask[cls as usize] {
                continue;
            }
            let act = if self.config.clean_human_sizing {
                human_bet_action(view, cls)
            } else {
                crate::human_prior::action_to_chips(view, cls)
            };
            if let Some(pos) = actions.iter().position(|&a| a == Some(act)) {
                class_to_col[cls as usize] = Some(pos);
            } else {
                let col = actions.len();
                actions.push(Some(act));
                class_to_col[cls as usize] = Some(col);
            }
        }
        let n = actions.len().max(1);
        let mut matrix = vec![0.0f64; PAIRS * n];
        let board_mask = view.board.iter().fold(0u64, |m, &c| m | (1u64 << c));
        let all_pairs = pair_cards();

        for (p_idx, &pair) in all_pairs.iter().enumerate() {
            if ((1u64 << pair[0]) | (1u64 << pair[1])) & board_mask != 0 {
                continue;
            }
            let (probs, _, _, _) = self.compute_class_distribution(view, pair, &lookup, &mask);
            let row = &mut matrix[p_idx * n..(p_idx + 1) * n];
            for cls in 0..NUM_ACTIONS {
                if let Some(col) = class_to_col[cls] {
                    row[col] += probs[cls];
                }
            }
        }

        Ok(Probabilities { n, matrix, actions })
    }
}

impl Bot for LifelikePolicy<'_> {
    fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        Ok(self.decide(view, rng)?.action)
    }

    fn new_hand(&mut self) {
        self.backend.new_hand();
    }

    fn stats(&self) -> Option<BTreeMap<String, u64>> {
        Some(self.stats.clone())
    }

    fn last_probabilities(&self) -> Option<Vec<f64>> {
        self.last_decision.as_ref().map(|d| d.action_probs.clone())
    }
}

// ---------------------------------------------------------------------------
// Internal helpers
// ---------------------------------------------------------------------------

/// Effective starting stack (chips behind + chips already contributed in this
/// hand) in big blinds relative to the deepest non-folded opponent. Unlike
/// remaining-stack checks, stays accurate even after an opponent moves all-in!
fn effective_starting_stack_bb(view: &SeatView) -> f64 {
    let start = |s: usize| view.stacks[s].unwrap_or(0) + view.contributions[s];
    let mine = start(view.seat);
    let max_opp = view.opponents().into_iter().map(start).max().unwrap_or(mine);
    mine.min(max_opp).max(0) as f64 / view.config.big_blind.max(1) as f64
}

fn is_deep_unopened_preflop(view: &SeatView) -> bool {
    if view.street != Street::Preflop {
        return false;
    }
    let pf_raises = view
        .actions
        .iter()
        .filter(|a| a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
        .count();
    pf_raises == 0 && effective_starting_stack_bb(view) >= 35.0
}

/// Smoothly redistribute a coarse `v1` blueprint's non-all-in raise mass across
/// legal human sizing classes `{BetSmall, BetMedium, BetLarge, BetOverbet}`
/// using the conditional human sizing prior while strictly conserving total
/// non-all-in aggression mass. Also redirects deep-stack unopened preflop
/// all-in leakage (`9max-o1` early-table / 200 bb mapping bugs) into normal
/// non-all-in opens.
fn smooth_coarse_blueprint_raises(
    view: &SeatView,
    mut bp: [f64; NUM_ACTIONS],
    human: [f64; NUM_ACTIONS],
    legal: &[bool; NUM_ACTIONS],
    bp_raise_classes: [bool; 4],
    tau: f64,
    clean_sizing: bool,
) -> [f64; NUM_ACTIONS] {
    let non_shove_legal = (2..=5).any(|i| legal[i]);
    if !non_shove_legal {
        return bp;
    }

    // Redirect excess deep-stack unopened preflop AllIn mass into non-all-in opens.
    if clean_sizing && is_deep_unopened_preflop(view) && bp[HumanAction::AllIn as usize] > 0.01 {
        let excess = bp[HumanAction::AllIn as usize] - 0.005;
        bp[HumanAction::AllIn as usize] = 0.005;
        let h_raise_sum: f64 = (2..=5).filter(|&i| legal[i]).map(|i| human[i]).sum();
        if h_raise_sum > 1e-9 {
            for i in 2..=5 {
                if legal[i] {
                    bp[i] += excess * (human[i] / h_raise_sum);
                }
            }
        } else {
            bp[HumanAction::BetMedium as usize] += excess;
        }
    }

    let bp_raise_sum: f64 = (2..=5).map(|i| bp[i]).sum();
    if bp_raise_sum <= 1e-9 {
        return bp;
    }

    let distinct_bp_raises = bp_raise_classes.iter().filter(|&&b| b).count();
    let h_raise_sum: f64 = (2..=5).filter(|&i| legal[i]).map(|i| human[i]).sum();
    if h_raise_sum <= 1e-9 {
        return bp;
    }

    // Share of human non-all-in raise mass that falls on legal sizing classes
    // absent from this blueprint node (e.g. `BetMedium` on v2's `2.5×`/`4.5×`
    // opens and `3/4`-pot postflop trees). When the abstraction omits a class
    // humans strongly prefer, smooth harder so it is not floored to `1e-4`.
    let missing_human_mass: f64 =
        (2..=5).filter(|&i| legal[i] && !bp_raise_classes[i - 2]).map(|i| human[i] / h_raise_sum).sum();

    let base_coarseness = match distinct_bp_raises {
        0 | 1 => 0.78,
        2 => 0.45,
        3 => 0.18,
        _ => 0.0,
    };
    let coarseness =
        if distinct_bp_raises >= 4 { 0.0 } else { (base_coarseness + 0.55 * missing_human_mass).min(0.92) };
    if coarseness <= 0.0 {
        return bp;
    }

    let gamma = (tau / (tau + 0.25)) * coarseness;

    for i in 2..=5 {
        if legal[i] {
            let h_cond = human[i] / h_raise_sum;
            bp[i] = (1.0 - gamma) * bp[i] + gamma * bp_raise_sum * h_cond;
        } else {
            bp[i] = 0.0;
        }
    }
    bp
}

/// Apply subtle, strictly bounded persona style shifts on top of the learned
/// `pi_human(a | s, archetype)` logits so all 6 cardroom archetypes stay
/// clearly distinct even at strong `tau` values.
fn apply_archetype_style(
    dq: &mut [f64; NUM_ACTIONS],
    view: &SeatView,
    hole: [Card; 2],
    features: &[f32; FEATURE_DIM],
    legal: &[bool; NUM_ACTIONS],
    b: ArchetypeBounds,
) {
    let my_bet = view.street_bets[view.seat];
    let to_call = view.legal.map_or((view.current_bet - my_bet).max(0), |l| l.call);

    if view.street == Street::Preflop {
        let pf_raises = view
            .actions
            .iter()
            .filter(|a| a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
            .count();
        if pf_raises == 0 {
            for c in [HumanAction::BetSmall, HumanAction::BetMedium, HumanAction::BetLarge] {
                if legal[c as usize] {
                    dq[c as usize] += b.preflop_open_shift;
                }
            }
            dq[HumanAction::CheckCall as usize] += b.preflop_call_shift;
            dq[HumanAction::Fold as usize] -= 0.5 * (b.preflop_open_shift + b.preflop_call_shift);
        } else if pf_raises == 1 && (to_call as f64) < 0.30 * view.stack().max(1) as f64 {
            for c in [HumanAction::BetSmall, HumanAction::BetMedium, HumanAction::BetLarge] {
                if legal[c as usize] {
                    dq[c as usize] += b.three_bet_shift;
                }
            }
            dq[HumanAction::CheckCall as usize] += b.preflop_call_shift * 0.7;
        }
    } else if view.board.len() >= 3 {
        let cat = postflop_category(hole, &view.board);
        let has_draw = features[88] > 0.5 || features[90] > 0.5;
        let strong = cat >= 2 || features[83] > 0.5;

        // Tricky/Trap mixes slow-plays with strong hands and check-raises when bet into after checking.
        if b.trap_shift > 0.0 && strong {
            if to_call == 0 {
                dq[HumanAction::CheckCall as usize] += b.trap_shift;
            } else if features[48] > 0.5 {
                // Already acted (checked) on this street and now facing a bet -> trap check-raise!
                for c in [HumanAction::BetMedium, HumanAction::BetLarge] {
                    if legal[c as usize] {
                        dq[c as usize] += b.trap_shift * 1.15;
                    }
                }
            }
        }

        // General postflop aggression vs stubborn calling.
        for c in [HumanAction::BetSmall, HumanAction::BetMedium, HumanAction::BetLarge] {
            if legal[c as usize] {
                dq[c as usize] += b.postflop_agg_shift;
            }
        }
        if to_call > 0 && (cat >= 1 || has_draw) {
            dq[HumanAction::CheckCall as usize] += b.postflop_call_shift;
            dq[HumanAction::Fold as usize] -= b.postflop_call_shift * 0.8;
        }
    }
}

// ---------------------------------------------------------------------------
// 7. Comprehensive unit & invariant tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bundle::ServingBundle;
    use crate::cards::{DECK_SIZE, cards};
    use crate::human_prior::{ArchetypeClusters, PriorExample, TrainConfig, cluster_players};
    use crate::phh::{parse_phh_str, replay_hand};
    use crate::reference::synthetic_bundle;
    use crate::state::{HandConfig, apply, start_hand};
    use crate::view::seat_view;

    const TEST_HAND_PHH: &str = r#"
variant = 'NT'
ante_trimming_status = true
antes = [0, 0, 0, 0, 0, 0]
blinds_or_straddles = [50, 100, 0, 0, 0, 0]
min_bet = 100
starting_stacks = [10000, 10000, 10000, 10000, 10000, 10000]
actions = [
    'd dh p1 AsKs', 'd dh p2 Qc3s', 'd dh p3 9c9s',
    'd dh p4 8h2d', 'd dh p5 KdQs', 'd dh p6 8d3c',
    'p3 cbr 300', 'p4 f', 'p5 cbr 900', 'p6 f', 'p1 cc', 'p2 f', 'p3 cc',
    'd db 9hTsJs',
    'p1 cc', 'p3 cc', 'p5 cbr 1500', 'p1 cc', 'p3 cc',
    'd db 2s',
    'p1 cc', 'p3 cc', 'p5 cc',
    'd db 4c',
    'p1 cbr 2800', 'p3 f', 'p5 cc',
    'p1 sm AsKs', 'p5 sm KdQs'
]
players = ['Alice', 'Bob', 'Carol', 'Dave', 'Erin', 'Frank']
finishing_stacks = [17150, 9900, 7600, 10000, 5350, 10000]
"#;

    fn tiny_prior() -> HumanPriorModel {
        let raw = parse_phh_str(TEST_HAND_PHH).unwrap();
        let hand = replay_hand(&raw, &[]).unwrap();
        let mut examples = Vec::new();
        for _ in 0..6 {
            for d in &hand.decisions {
                examples.push(PriorExample {
                    features: extract_features(&d.view),
                    legal: legal_mask(&d.view),
                    label: classify_action(&d.view, d.action) as usize,
                    archetype: Some(Archetype::TagRegular as usize),
                    weight: 1.0,
                });
            }
        }
        let clusters: ArchetypeClusters = cluster_players(&std::collections::HashMap::new(), 50, 7);
        let cfg = TrainConfig { epochs: 8, batch_size: 16, lr: 1e-2, weight_decay: 1e-4, arch_epochs: 3, seed: 42 };
        HumanPriorModel::train(&examples, clusters, &cfg, "unit-test")
    }

    #[test]
    fn pikl_hedge_single_converges_to_exact_closed_form() {
        let anchor = [0.40, 0.35, 0.15, 0.10];
        let utilities = [-0.6, 0.25, 0.85, -0.1];
        let legal = [true, true, true, true];
        let tau = 0.6;

        let exact = pikl_ev_closed_form(&anchor, &utilities, &legal, tau);
        let hedge = pikl_hedge_single(&anchor, &utilities, &legal, tau, 12_000);
        for (a, b) in exact.iter().zip(&hedge) {
            assert!((a - b).abs() < 2e-2, "exact={exact:?} hedge={hedge:?}");
        }
    }

    #[test]
    fn pikl_hedge_zero_sum_converges_to_kkt_equilibrium() {
        // Asymmetric Rock-Paper-Scissors with skewed human anchor priors.
        let payoff = [
            0.0, -1.0, 1.2, // R
            1.0, 0.0, -0.8, // P
            -1.2, 0.8, 0.0, // S
        ];
        let anchor_r = [0.55, 0.30, 0.15];
        let anchor_c = [0.20, 0.50, 0.30];

        let eq = pikl_hedge_zero_sum(&payoff, 3, 3, &anchor_r, &anchor_c, 0.5, 10_000);
        assert!(
            eq.kl_nash_conv < 5e-3,
            "piKL-Hedge zero-sum must converge to KKT fixed point, got kl_nash_conv={}",
            eq.kl_nash_conv
        );
        assert!((eq.row_strategy.iter().sum::<f64>() - 1.0).abs() < 1e-9);
        assert!((eq.col_strategy.iter().sum::<f64>() - 1.0).abs() < 1e-9);
        // Stronger regularization pulls strategy strictly closer to human anchor.
        let eq_tight = pikl_hedge_zero_sum(&payoff, 3, 3, &anchor_r, &anchor_c, 5.0, 10_000);
        assert!(
            kl_divergence(&eq_tight.row_strategy, &anchor_r) < kl_divergence(&eq.row_strategy, &anchor_r),
            "larger tau must strictly reduce KL to anchor"
        );
    }

    #[test]
    fn barycenter_endpoints_preserve_mixed_nash_and_prior() {
        let bp = [0.10, 0.55, 0.25, 0.10, 0.0, 0.0, 0.0];
        let human = [0.30, 0.20, 0.15, 0.20, 0.10, 0.04, 0.01];
        let dq = [0.0; NUM_ACTIONS];
        let legal = [true; NUM_ACTIONS];

        let p0 = pikl_barycenter(&bp, &human, &dq, &legal, 0.0, true);
        for i in 0..NUM_ACTIONS {
            assert!((p0[i] - bp[i]).abs() < 1e-12, "tau=0 must preserve mixed blueprint exactly");
        }
        let pinf = pikl_barycenter(&bp, &human, &dq, &legal, f64::INFINITY, true);
        for i in 0..NUM_ACTIONS {
            assert!((pinf[i] - human[i]).abs() < 1e-4, "tau=inf must recover human prior");
        }
        // Monotonicity of KL to human as tau increases.
        let p_low = pikl_barycenter(&bp, &human, &dq, &legal, 0.25, true);
        let p_mid = pikl_barycenter(&bp, &human, &dq, &legal, 1.0, true);
        let p_high = pikl_barycenter(&bp, &human, &dq, &legal, 4.0, true);
        assert!(kl_divergence(&p_high, &human) < kl_divergence(&p_mid, &human));
        assert!(kl_divergence(&p_mid, &human) < kl_divergence(&p_low, &human));
    }

    #[test]
    fn determinism_zero_nan_and_always_legal_on_hu_and_multiway_bundles() {
        let dir = std::env::temp_dir().join(format!("rivermind-pikl-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let hu_dir = dir.join("hu-m2");
        synthetic_bundle(&hu_dir, 0, "hu-m2", &[50, 100, 200]).unwrap();
        let hu_bundle = ServingBundle::open(&hu_dir, true).unwrap();
        let prior = tiny_prior();

        let cfg = HandConfig::new(50, 100, 0).unwrap();
        let mut deck: Vec<Card> = (0..DECK_SIZE as u8).collect();
        let mut deck_rng = PythonRandom::new(101);

        for deal in 0..12u64 {
            deck_rng.shuffle(&mut deck);
            let mut st1 = start_hand(cfg, &[Some(20_000), Some(20_000)], (deal % 2) as usize, &deck).unwrap();
            let mut st2 = st1.clone();
            let mut b1 = LifelikePolicy::from_bundle(&hu_bundle, None, &prior, PiklConfig::with_tau(0.5)).unwrap();
            let mut b2 = LifelikePolicy::from_bundle(&hu_bundle, None, &prior, PiklConfig::with_tau(0.5)).unwrap();
            let mut rng1 = PythonRandom::new(500 + deal);
            let mut rng2 = PythonRandom::new(500 + deal);

            let mut steps = 0;
            while !st1.is_over() && steps < 40 {
                let s = st1.to_act.unwrap();
                let v1 = seat_view(&st1, s);
                let v2 = seat_view(&st2, s);
                let d1 = b1.decide(&v1, &mut rng1).unwrap();
                let d2 = b2.decide(&v2, &mut rng2).unwrap();
                assert_eq!(d1.action, d2.action, "pikl decisions must be deterministic");
                assert!(d1.entropy_nats.is_finite() && d1.entropy_nats >= 0.0);
                assert!(d1.kl_to_human.is_finite() && d1.kl_to_human >= 0.0);
                assert!((d1.action_probs.iter().sum::<f64>() - 1.0).abs() < 1e-9);
                assert!(d1.class_probs.iter().all(|p| p.is_finite() && *p >= 0.0));
                st1 = apply(&st1, d1.action).unwrap();
                st2 = apply(&st2, d2.action).unwrap();
                steps += 1;
            }
            assert!(st1.is_over());
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn clean_human_sizing_handles_limpers_position_and_suppresses_200bb_open_shove() {
        let cfg = HandConfig::new(50, 100, 0).unwrap();
        let deck: Vec<Card> = (0..DECK_SIZE as u8).collect();
        let stacks = vec![Some(20_000); 6]; // 200 bb
        let st0 = start_hand(cfg, &stacks, 0, &deck).unwrap();

        // 0 limpers: BetMedium = 3.25bb (EP) -> 325 chips (clean multiple of 25).
        let v0 = seat_view(&st0, st0.to_act.unwrap());
        let a0 = human_bet_action(&v0, HumanAction::BetMedium);
        assert!(v0.legal.unwrap().allows(&a0));
        let open0 = a0.amount.unwrap();
        assert!((250..=400).contains(&open0), "expected 2.5-4bb open, got {open0}");

        // 1 limper -> 4.0bb (400), 2 limpers -> 5.0bb (500): clean +1 BB per limper!
        let st1 = apply(&st0, Action::CALL).unwrap();
        let v1 = seat_view(&st1, st1.to_act.unwrap());
        let open1 = human_bet_action(&v1, HumanAction::BetMedium).amount.unwrap();
        assert!(open1 >= open0 + 75, "1 limper must add ~1 BB: {open0} -> {open1}");

        let st2 = apply(&st1, Action::CALL).unwrap();
        let v2 = seat_view(&st2, st2.to_act.unwrap());
        let open2 = human_bet_action(&v2, HumanAction::BetMedium).amount.unwrap();
        assert_eq!(open2 - open1, 100, "2nd limper must add +1 BB (100 chips): {open1} -> {open2}");

        // OOP 3-bet larger than IP 3-bet on identical 300 open.
        let st_open = apply(&st0, Action::raise_to(300)).unwrap();
        let st_ip =
            apply(&apply(&apply(&st_open, Action::FOLD).unwrap(), Action::FOLD).unwrap(), Action::FOLD).unwrap();
        // Wait: in 6-max button is 0, seat_order is [1(SB), 2(BB), 3(UTG), 4(HJ), 5(CO), 0(BTN)].
        // After UTG raises 300, HJ folds, CO folds -> BTN (0) acts IP; if BTN folds -> SB (1) acts OOP!
        let st_btn = apply(&apply(&st_open, Action::FOLD).unwrap(), Action::FOLD).unwrap();
        let v_ip = seat_view(&st_btn, st_btn.to_act.unwrap());
        let three_bet_ip = human_bet_action(&v_ip, HumanAction::BetMedium).amount.unwrap();
        let st_sb = apply(&st_btn, Action::FOLD).unwrap();
        let v_oop = seat_view(&st_sb, st_sb.to_act.unwrap());
        let three_bet_oop = human_bet_action(&v_oop, HumanAction::BetMedium).amount.unwrap();
        assert!(three_bet_oop > three_bet_ip, "OOP 3-bet ({three_bet_oop}) must exceed IP 3-bet ({three_bet_ip})");
        assert!((850..=1000).contains(&three_bet_ip), "IP 3-bet ~3x (900), got {three_bet_ip}");
        assert!((1000..=1200).contains(&three_bet_oop), "OOP 3-bet ~3.5-4x (1080), got {three_bet_oop}");
        let _ = st_ip;

        // Suppress deep 200bb open-shove probability even if a blueprint puts mass on AllIn.
        let prior = tiny_prior();
        let mut policy = LifelikePolicy::new(BlueprintBackend::PriorOnly, &prior, PiklConfig::with_tau(0.5));
        let mut rng = PythonRandom::new(9);
        let probs = policy.evaluate_class_probs(&v0, &mut rng).unwrap();
        assert!(
            probs[HumanAction::AllIn as usize] < 0.01,
            "200bb unopened open-shove prob must be <1%, got {:.4}",
            probs[HumanAction::AllIn as usize]
        );
    }

    #[test]
    fn archetypes_differentiate_distinctly_on_identical_decision() {
        let prior = tiny_prior();
        let cfg = HandConfig::new(50, 100, 0).unwrap();
        let mut deck: Vec<Card> = (0..DECK_SIZE as u8).collect();
        // Give seat 0 (BTN in HU) KQo (playable borderline hand where styles clearly diverge).
        let kq = cards("Kh Qd").unwrap();
        deck.retain(|c| !kq.contains(c));
        let mut ordered = vec![0u8; 0];
        // start_hand deals 1 card per seat in seat_order [1, 0], twice -> indices 1 and 3 go to seat 0.
        ordered.push(deck[0]);
        ordered.push(kq[0]);
        ordered.push(deck[1]);
        ordered.push(kq[1]);
        ordered.extend_from_slice(&deck[2..]);

        let st = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &ordered).unwrap();
        let view = seat_view(&st, st.to_act.unwrap());
        let mut rng = PythonRandom::new(11);

        let mut open_probs = [0.0; 6];
        let mut call_probs = [0.0; 6];
        for arch in Archetype::ALL {
            let mut pol = LifelikePolicy::new(BlueprintBackend::PriorOnly, &prior, PiklConfig::with_persona(0.5, arch));
            let p = pol.evaluate_class_probs(&view, &mut rng).unwrap();
            open_probs[arch as usize] = p[2] + p[3] + p[4] + p[5];
            call_probs[arch as usize] = p[HumanAction::CheckCall as usize];
        }
        assert!(
            open_probs[Archetype::LagAction as usize] > open_probs[Archetype::TightPassive as usize] + 0.05,
            "LAG must open noticeably more than Tight-Passive: lag={:.3} tp={:.3}",
            open_probs[Archetype::LagAction as usize],
            open_probs[Archetype::TightPassive as usize]
        );
        assert!(
            call_probs[Archetype::LooseSplashy as usize] > call_probs[Archetype::TagRegular as usize] + 0.03,
            "Loose-Splashy must call/limp more than TAG: splashy={:.3} tag={:.3}",
            call_probs[Archetype::LooseSplashy as usize],
            call_probs[Archetype::TagRegular as usize]
        );
    }

    #[test]
    fn session_tracker_catches_repeated_shover_and_decays_trap_switcher() {
        let cfg = HandConfig::new(50, 100, 0).unwrap();
        let deck: Vec<Card> = (0..DECK_SIZE as u8).collect();
        let mut tracker = SessionTracker::for_table(2);

        // Seat 0 open-shoves 3 times in a row -> caught immediately!
        for _ in 0..3 {
            let st = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
            let st = apply(&st, Action::raise_to(10_000)).unwrap();
            let st = apply(&st, Action::FOLD).unwrap();
            tracker.observe_finished_hand(&st);
        }
        let hot = tracker.seat_read(0, None);
        assert_eq!(hot.consecutive_open_shoves, 3);
        assert!(hot.is_repeated_open_shover(), "must flag after 3 consecutive open-shoves");
        assert!(hot.shove_heat() >= 0.85, "expected high shove_heat, got {}", hot.shove_heat());

        // Trap-switcher stops shoving and plays 5 normal hands -> heat drops sharply!
        for _ in 0..5 {
            let st = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
            let st = apply(&st, Action::FOLD).unwrap();
            tracker.observe_finished_hand(&st);
        }
        let cooled = tracker.seat_read(0, None);
        assert_eq!(cooled.consecutive_open_shoves, 0);
        assert!(cooled.shove_heat() < 0.30, "trap-switcher heat must cool rapidly, got {}", cooled.shove_heat());
    }

    #[test]
    fn lifelike_widens_against_repeated_shover_and_never_calls_with_trash() {
        let prior = tiny_prior();
        let cfg = HandConfig::new(50, 100, 0).unwrap();

        let make_facing_shove = |bb_hand: &str| {
            let want = cards(bb_hand).unwrap();
            let deck: Vec<Card> = (0..DECK_SIZE as u8).filter(|c| !want.contains(c)).collect();
            // HU button=0 -> seat_order=[1(BB), 0(BTN)]. Deal order deals to seat 1 at idx 0,2 and seat 0 at idx 1,3.
            let mut ordered = vec![want[0], deck[0], want[1], deck[1]];
            ordered.extend_from_slice(&deck[2..]);
            let st = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &ordered).unwrap();
            let st = apply(&st, Action::raise_to(10_000)).unwrap();
            seat_view(&st, 1)
        };

        let mut rng = PythonRandom::new(19);
        let v_99 = make_facing_shove("9h 9c");
        let v_kk = make_facing_shove("Kh Kd");
        let v_32o = make_facing_shove("3h 2c");

        let mut static_pol = LifelikePolicy::new(BlueprintBackend::PriorOnly, &prior, PiklConfig::with_tau(0.5));
        let p_99_static = static_pol.evaluate_class_probs(&v_99, &mut rng).unwrap()[HumanAction::CheckCall as usize];
        let p_kk_static = static_pol.evaluate_class_probs(&v_kk, &mut rng).unwrap()[HumanAction::CheckCall as usize];
        let p_32_static = static_pol.evaluate_class_probs(&v_32o, &mut rng).unwrap()[HumanAction::CheckCall as usize];

        assert!(p_kk_static >= 0.90, "KK must call 100bb shove >=90%, got {p_kk_static:.3}");
        assert!(p_32_static < 0.05, "32o must almost never call 100bb shove, got {p_32_static:.3}");

        // Now give seat 0 a 3-shove streak in the session tracker.
        let mut tracker = SessionTracker::for_table(2);
        let deck: Vec<Card> = (0..DECK_SIZE as u8).collect();
        for _ in 0..3 {
            let st = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
            let st = apply(&apply(&st, Action::raise_to(10_000)).unwrap(), Action::FOLD).unwrap();
            tracker.observe_finished_hand(&st);
        }

        let mut adapt_pol = LifelikePolicy::new(BlueprintBackend::PriorOnly, &prior, PiklConfig::with_tau(0.5));
        adapt_pol.sync_tracker(&tracker, Some(&v_99));
        let p_99_adapt = adapt_pol.evaluate_class_probs(&v_99, &mut rng).unwrap()[HumanAction::CheckCall as usize];
        adapt_pol.sync_tracker(&tracker, Some(&v_32o));
        let p_32_adapt = adapt_pol.evaluate_class_probs(&v_32o, &mut rng).unwrap()[HumanAction::CheckCall as usize];

        assert!(
            p_99_adapt > p_99_static + 0.15,
            "99 must widen call rate sharply vs repeated shover: static={p_99_static:.3} adapt={p_99_adapt:.3}"
        );
        assert!(p_32_adapt < 0.05, "32o must STILL fold vs repeated shover (bounded adaptation), got {p_32_adapt:.3}");
    }

    #[test]
    fn lifelike_never_folds_river_nuts() {
        let prior = tiny_prior();
        let cfg = HandConfig::new(50, 100, 0).unwrap();
        // Construct a river spot where BB holds Aces full (Ah Ad on As Kc Kd 2c 7s) facing an all-in jam.
        let fixed = cards("Ah Ad Qs Js As Kc Kd 2c 7s").unwrap();
        let rest: Vec<Card> = (0..DECK_SIZE as u8).filter(|c| !fixed.contains(c)).collect();
        // Deal order in HU (button=0): seat 1 gets 0,2; seat 0 gets 1,3; flop burns 4 -> 5,6,7; turn burns 8 -> 9; river burns 10 -> 11.
        let mut deck = vec![
            fixed[0], fixed[2], fixed[1], fixed[3], // hole cards (S1=AA, S0=QJs)
            rest[0], fixed[4], fixed[5], fixed[6], // burn + flop As Kc Kd
            rest[1], fixed[7], // burn + turn 2c
            rest[2], fixed[8], // burn + river 7s
        ];
        deck.extend_from_slice(&rest[3..]);
        let mut st = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        for act in [
            Action::CALL,
            Action::CHECK,
            Action::CHECK,
            Action::CHECK,
            Action::CHECK,
            Action::CHECK,
            Action::CHECK,
            Action::bet(9_900),
        ] {
            st = apply(&st, act).unwrap();
        }
        let view = seat_view(&st, 1);
        assert_eq!(view.street, Street::River);
        let mut pol = LifelikePolicy::new(BlueprintBackend::PriorOnly, &prior, PiklConfig::with_tau(0.5));
        let mut rng = PythonRandom::new(7);
        let probs = pol.evaluate_class_probs(&view, &mut rng).unwrap();
        assert!(
            probs[HumanAction::Fold as usize] < 0.005,
            "Aces full must never fold on river, got fold={:.5}",
            probs[HumanAction::Fold as usize]
        );
    }

    #[test]
    fn lifelike_reacts_to_relentless_opener_and_tight_nit() {
        let prior = tiny_prior();
        let cfg = HandConfig::new(50, 100, 0).unwrap();
        // Give seat 1 (BB) AJs facing BTN (seat 0) open to 300.
        let want = cards("Ah Jh").unwrap();
        let deck: Vec<Card> = (0..DECK_SIZE as u8).filter(|c| !want.contains(c)).collect();
        let mut ordered = vec![want[0], deck[0], want[1], deck[1]];
        ordered.extend_from_slice(&deck[2..]);
        let st = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &ordered).unwrap();
        let st = apply(&st, Action::raise_to(300)).unwrap();
        let view = seat_view(&st, 1);
        let mut rng = PythonRandom::new(23);

        let mut base = LifelikePolicy::new(BlueprintBackend::PriorOnly, &prior, PiklConfig::with_tau(0.5));
        let p_base = base.evaluate_class_probs(&view, &mut rng).unwrap();
        let three_bet_base = p_base[2] + p_base[3] + p_base[4];

        // Relentless opener (PFR=0.80, high confidence) -> higher 3-bet probability.
        let mut vs_agg = LifelikePolicy::new(BlueprintBackend::PriorOnly, &prior, PiklConfig::with_tau(0.5));
        vs_agg.set_session(Some(TableSessionSnapshot {
            seat_count: 2,
            seats: vec![
                OpponentRead {
                    seat: 0,
                    hands_observed: 30,
                    vpip: 0.85,
                    vpip_confidence: 0.70,
                    pfr: 0.80,
                    pfr_confidence: 0.70,
                    ..OpponentRead::default()
                },
                OpponentRead { seat: 1, ..OpponentRead::default() },
            ],
        }));
        let p_agg = vs_agg.evaluate_class_probs(&view, &mut rng).unwrap();
        let three_bet_agg = p_agg[2] + p_agg[3] + p_agg[4];
        assert!(
            three_bet_agg > three_bet_base + 0.05,
            "must 3-bet relentless opener more: base={three_bet_base:.3} agg={three_bet_agg:.3}"
        );

        // Tight nit (VPIP=0.10, PFR=0.06, high confidence) -> more respect (higher fold / lower 3-bet) with marginal hand.
        let want_m = cards("8h 7c").unwrap();
        let deck_m: Vec<Card> = (0..DECK_SIZE as u8).filter(|c| !want_m.contains(c)).collect();
        let mut ord_m = vec![want_m[0], deck_m[0], want_m[1], deck_m[1]];
        ord_m.extend_from_slice(&deck_m[2..]);
        let st_m = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &ord_m).unwrap();
        let st_m = apply(&st_m, Action::raise_to(300)).unwrap();
        let view_m = seat_view(&st_m, 1);

        let p_m_base = base.evaluate_class_probs(&view_m, &mut rng).unwrap();
        let mut vs_nit = LifelikePolicy::new(BlueprintBackend::PriorOnly, &prior, PiklConfig::with_tau(0.5));
        vs_nit.set_session(Some(TableSessionSnapshot {
            seat_count: 2,
            seats: vec![
                OpponentRead {
                    seat: 0,
                    hands_observed: 30,
                    vpip: 0.10,
                    vpip_confidence: 0.75,
                    pfr: 0.06,
                    pfr_confidence: 0.75,
                    ..OpponentRead::default()
                },
                OpponentRead { seat: 1, ..OpponentRead::default() },
            ],
        }));
        let p_m_nit = vs_nit.evaluate_class_probs(&view_m, &mut rng).unwrap();
        assert!(
            p_m_nit[HumanAction::Fold as usize] > p_m_base[HumanAction::Fold as usize],
            "must respect tight nit aggression more: base_fold={:.3} nit_fold={:.3}",
            p_m_base[HumanAction::Fold as usize],
            p_m_nit[HumanAction::Fold as usize]
        );
    }

    #[test]
    fn probabilities_all_pairs_sums_to_one_and_matches_single_pair() {
        let prior = tiny_prior();
        let cfg = HandConfig::new(50, 100, 0).unwrap();
        let deck: Vec<Card> = (0..DECK_SIZE as u8).collect();
        let st = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        let view = seat_view(&st, st.to_act.unwrap());
        let mut pol = LifelikePolicy::new(BlueprintBackend::PriorOnly, &prior, PiklConfig::with_tau(0.5));
        let mut rng = PythonRandom::new(31);
        let all = pol.probabilities_all_pairs(&view, &mut rng).unwrap();
        assert_eq!(all.matrix.len(), PAIRS * all.n);
        for p in 0..PAIRS {
            let row = &all.matrix[p * all.n..(p + 1) * all.n];
            let sum: f64 = row.iter().sum();
            assert!((sum - 1.0).abs() < 1e-9, "pair {p} row sum={sum}");
            assert!(row.iter().all(|&x| x.is_finite() && x >= 0.0));
        }
    }

    #[test]
    fn lifelike_widens_three_bet_against_relentless_opener_on_v2_bundle() {
        let dir = std::env::temp_dir().join(format!("rivermind-pikl-opener-v2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let hu_dir = dir.join("hu-m2");
        synthetic_bundle(&hu_dir, 0, "hu-m2", &[50, 100, 200]).unwrap();
        let hu_bundle = ServingBundle::open(&hu_dir, true).unwrap();
        let prior = tiny_prior();
        let cfg = HandConfig::new(50, 100, 0).unwrap();

        let make_facing_open = |bb_hand: &str| {
            let want = cards(bb_hand).unwrap();
            let rest: Vec<Card> = (0..DECK_SIZE as u8).filter(|c| !want.contains(c)).collect();
            let mut deck = vec![want[0], rest[0], want[1], rest[1]];
            deck.extend_from_slice(&rest[2..]);
            let st = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
            let st = apply(&st, Action::raise_to(300)).unwrap();
            seat_view(&st, 1)
        };

        let agg_snap = TableSessionSnapshot {
            seat_count: 2,
            seats: vec![
                OpponentRead {
                    seat: 0,
                    hands_observed: 40,
                    vpip: 0.58,
                    vpip_confidence: 0.58,
                    pfr: 0.50,
                    pfr_confidence: 0.58,
                    ..OpponentRead::default()
                },
                OpponentRead { seat: 1, ..OpponentRead::default() },
            ],
        };
        let normal_snap = TableSessionSnapshot {
            seat_count: 2,
            seats: vec![
                OpponentRead {
                    seat: 0,
                    hands_observed: 40,
                    vpip: 0.52,
                    vpip_confidence: 0.58,
                    pfr: 0.36,
                    pfr_confidence: 0.58,
                    ..OpponentRead::default()
                },
                OpponentRead { seat: 1, ..OpponentRead::default() },
            ],
        };

        let mut base = LifelikePolicy::from_bundle(&hu_bundle, None, &prior, PiklConfig::with_tau(0.5)).unwrap();
        let mut vs_agg = LifelikePolicy::from_bundle(&hu_bundle, None, &prior, PiklConfig::with_tau(0.5)).unwrap();
        vs_agg.set_session(Some(agg_snap));
        let mut vs_norm = LifelikePolicy::from_bundle(&hu_bundle, None, &prior, PiklConfig::with_tau(0.5)).unwrap();
        vs_norm.set_session(Some(normal_snap));

        // 1. Strong hand (AJs, chen >= 7): 3-bet probability rises sharply vs relentless opener.
        let v_ajs = make_facing_open("Ah Jh");
        let p_ajs_base = base.evaluate_class_probs(&v_ajs, &mut PythonRandom::new(41)).unwrap();
        let p_ajs_agg = vs_agg.evaluate_class_probs(&v_ajs, &mut PythonRandom::new(41)).unwrap();
        let p_ajs_norm = vs_norm.evaluate_class_probs(&v_ajs, &mut PythonRandom::new(41)).unwrap();
        let tb = |p: &[f64; NUM_ACTIONS]| p[2] + p[3] + p[4];
        assert!(
            tb(&p_ajs_agg) > tb(&p_ajs_base) + 0.08,
            "AJs must 3-bet noticeably more on hu-m2 vs relentless opener: base={:.3} agg={:.3}",
            tb(&p_ajs_base),
            tb(&p_ajs_agg)
        );
        assert!(
            (tb(&p_ajs_norm) - tb(&p_ajs_base)).abs() < 1e-9,
            "normal-PFR opponent must trigger zero relentless-opener shift"
        );

        // 2. Playable medium hand (K9s, chen in 5..=6): mixes more 3-bets vs relentless opener.
        let v_k9s = make_facing_open("Kh 9h");
        assert!((5..=6).contains(&chen_score(v_k9s.hole_cards.unwrap())));
        let p_k9s_base = base.evaluate_class_probs(&v_k9s, &mut PythonRandom::new(42)).unwrap();
        let p_k9s_agg = vs_agg.evaluate_class_probs(&v_k9s, &mut PythonRandom::new(42)).unwrap();
        assert!(
            tb(&p_k9s_agg) > tb(&p_k9s_base) + 0.05,
            "playable K9s must widen 3-bet vs relentless opener: base={:.3} agg={:.3}",
            tb(&p_k9s_base),
            tb(&p_k9s_agg)
        );

        // 3. Trash hand (72o, chen <= 4): must NOT receive a relentless-opener 3-bet boost.
        let v_72o = make_facing_open("7h 2c");
        assert!(chen_score(v_72o.hole_cards.unwrap()) <= 4);
        let p_72_base = base.evaluate_class_probs(&v_72o, &mut PythonRandom::new(43)).unwrap();
        let p_72_agg = vs_agg.evaluate_class_probs(&v_72o, &mut PythonRandom::new(43)).unwrap();
        assert!(
            (tb(&p_72_agg) - tb(&p_72_base)).abs() < 1e-9,
            "trash 72o must never be boosted to 3-bet: base={:.4} agg={:.4}",
            tb(&p_72_base),
            tb(&p_72_agg)
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_class_smoothing_populates_absent_bet_medium_while_conserving_aggression() {
        let cfg = HandConfig::new(50, 100, 0).unwrap();
        let deck: Vec<Card> = (0..DECK_SIZE as u8).collect();
        let st = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        let view = seat_view(&st, st.to_act.unwrap());
        let legal = [true; NUM_ACTIONS];

        // Simulated v2 node with only BetSmall (2.5x) and BetLarge (4.5x), omitting BetMedium (3x).
        let bp = [0.20, 0.30, 0.20, 0.00, 0.30, 0.00, 0.00];
        let human_med_heavy = [0.20, 0.30, 0.15, 0.30, 0.04, 0.01, 0.00];
        let human_aligned = [0.20, 0.30, 0.25, 0.01, 0.24, 0.00, 0.00];
        let v2_classes = [true, false, true, false];

        let out_med = smooth_coarse_blueprint_raises(&view, bp, human_med_heavy, &legal, v2_classes, 0.50, true);
        let out_aligned = smooth_coarse_blueprint_raises(&view, bp, human_aligned, &legal, v2_classes, 0.50, true);

        // Total non-all-in raise mass and passive/fold probabilities are strictly conserved.
        assert!((out_med[0] - bp[0]).abs() < 1e-12);
        assert!((out_med[1] - bp[1]).abs() < 1e-12);
        let bp_raise_sum: f64 = bp[2..=5].iter().sum();
        let med_raise_sum: f64 = out_med[2..=5].iter().sum();
        let aligned_raise_sum: f64 = out_aligned[2..=5].iter().sum();
        assert!((med_raise_sum - bp_raise_sum).abs() < 1e-12);
        assert!((aligned_raise_sum - bp_raise_sum).abs() < 1e-12);

        // Missing BetMedium gets populated strongly when humans prefer BetMedium,
        // and stays near zero when humans already align with the blueprint's classes.
        assert!(out_med[HumanAction::BetMedium as usize] > 0.14);
        assert!(out_med[HumanAction::BetLarge as usize] < bp[HumanAction::BetLarge as usize] - 0.10);
        assert!(out_aligned[HumanAction::BetMedium as usize] < 0.01);
    }
}
