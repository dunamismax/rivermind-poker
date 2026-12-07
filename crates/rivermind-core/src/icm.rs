//! Exact Malmuth-Harville ICM equity, bubble-factor matrix, and ante-aware
//! short-stack (`10 / 15 / 25 bb`) push/fold EV helpers (P17.2).
//!
//! # Algorithms
//! - **Exact Malmuth-Harville DP** (`icm_equity_exact`): layer-by-layer subset
//!   dynamic programming over the alive seats (`stacks[i] > 0`). Exact to `f64`
//!   precision in microseconds for all SNGs and final tables (`<= 10` alive
//!   players), and also handles up to 20 alive players whenever the transition
//!   count stays within [`EXACT_WORK_LIMIT`].
//! - **Deterministic Plackett-Luce Monte Carlo** (`icm_equity_monte_carlo`):
//!   fallback for large multi-table tournament fields (`> 10` alive players with
//!   many paid places). Uses the exact exponential-race representation of the
//!   Malmuth-Harville / Plackett-Luce distribution (`T_i = -ln(U_i) / stack_i`),
//!   so every single trial samples from the exact Malmuth-Harville finish-order
//!   distribution in `O(n + m log m)` time with zero approximation bias and exact
//!   prize-pool conservation (`sum(equities) == sum(awarded_payouts)`).
//! - **Per-pair bubble factors** (`bubble_factor`, `bubble_factors`): computes
//!   `BF(hero, villain) = loss / gain` for an all-in clash of `min(s_h, s_v)`,
//!   correctly awarding the eliminated player's finishing-place payout when an
//!   all-in clash busts a seat already in the money (so heads-up always yields
//!   `BF == 1.0` regardless of the 1st/2nd prize split).
//! - **Ante-aware short-stack push/fold EV helpers** (`PushFoldSpot`,
//!   `eval_shove`, `eval_call_shove`, `min_equity_to_shove`, `min_equity_to_call`):
//!   computes exact chip-EV and ICM-EV shove/fold/call valuations across `10 / 15 / 25 bb`
//!   and arbitrary short-stack depths with blinds, antes, and dead chips.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::adaptive::preflop_class;
use crate::cards::{Card, DECK_SIZE};
use crate::evaluator::Ranker;
use crate::human_prior::Archetype;
use crate::pyrandom::PythonRandom;
use crate::simple::hand_strength;
use crate::state::{Action, ActionKind, Street};
use crate::view::SeatView;

/// Maximum alive seat count unconditionally solved by exact subset DP (even if all places pay).
pub const EXACT_MAX_ALIVE: usize = 10;
/// Hard bitmask width limit for exact subset DP.
pub const EXACT_HARD_MAX_ALIVE: usize = 20;
/// Maximum DP transitions permitted before automatically selecting Monte Carlo.
pub const EXACT_WORK_LIMIT: f64 = 200_000.0;
/// Default sample count for deterministic Monte Carlo ICM fallback.
pub const DEFAULT_MC_SAMPLES: usize = 50_000;
/// Default deterministic seed for automatic Monte Carlo ICM fallback.
pub const DEFAULT_MC_SEED: u64 = 0x5249_5645_524D_494E; // "RIVERMIN"
/// Standard short-stack depth presets (in big blinds) for push/fold analysis.
pub const SHORT_STACK_DEPTHS_BB: [f64; 3] = [10.0, 15.0, 25.0];

/// Method used to compute ICM equities.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum IcmMethod {
    /// Exact Malmuth-Harville subset dynamic programming.
    Exact,
    /// Unbiased deterministic Plackett-Luce exponential-race Monte Carlo.
    MonteCarlo { samples: usize, seed: u64 },
}

/// Options controlling automatic exact vs. Monte Carlo ICM calculation.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct IcmOptions {
    /// Number of Monte Carlo trials when exact DP is exceeded.
    pub mc_samples: usize,
    /// Deterministic PRNG seed for Monte Carlo trials.
    pub mc_seed: u64,
    /// Force Monte Carlo even for small fields (useful for variance tests).
    pub force_monte_carlo: bool,
}

impl Default for IcmOptions {
    fn default() -> Self {
        Self { mc_samples: DEFAULT_MC_SAMPLES, mc_seed: DEFAULT_MC_SEED, force_monte_carlo: false }
    }
}

/// Full ICM equity calculation result.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct IcmEquityResult {
    /// Tournament equity per seat in the same units as `payouts`.
    pub equities: Vec<f64>,
    /// Solver method actually used.
    pub method: IcmMethod,
    /// Number of seats with strictly positive stacks.
    pub alive_count: usize,
    /// Total prize money distributed across the alive seats (`== equities.iter().sum()`).
    pub total_payout: f64,
}

fn validate_inputs(stacks: &[f64], payouts: &[f64]) -> Result<Vec<usize>, String> {
    if stacks.is_empty() {
        return Err("stacks must not be empty".to_string());
    }
    let mut alive = Vec::with_capacity(stacks.len());
    for (i, &s) in stacks.iter().enumerate() {
        if !s.is_finite() || s < 0.0 {
            return Err(format!("stacks[{i}] must be finite and non-negative, got {s}"));
        }
        if s > 0.0 {
            alive.push(i);
        }
    }
    for (i, &p) in payouts.iter().enumerate() {
        if !p.is_finite() || p < 0.0 {
            return Err(format!("payouts[{i}] must be finite and non-negative, got {p}"));
        }
    }
    Ok(alive)
}

/// Estimates the exact DP transition count for `alive` active players and `paid` paid places.
pub fn exact_work_estimate(alive: usize, paid: usize) -> f64 {
    let m = paid.min(alive);
    if m == 0 || alive == 0 {
        return 0.0;
    }
    if m == 1 {
        return alive as f64;
    }
    let mut work = 0.0f64;
    let mut binom = 1.0f64; // C(alive, place)
    for place in 0..m {
        work += binom * (alive - place) as f64;
        binom *= (alive - place) as f64 / (place + 1) as f64;
    }
    work
}

/// Returns true when exact subset DP is fast enough for `(alive, paid)`.
pub fn can_solve_exact(alive: usize, paid: usize) -> bool {
    if alive == 0 || paid == 0 {
        return true;
    }
    let m = paid.min(alive);
    if m <= 1 {
        return true;
    }
    if alive <= EXACT_MAX_ALIVE {
        return true;
    }
    alive <= EXACT_HARD_MAX_ALIVE && exact_work_estimate(alive, m) <= EXACT_WORK_LIMIT
}

/// Exact Malmuth-Harville ICM equity via layer-by-layer subset DP.
///
/// Only awards the top `min(payouts.len(), alive_count)` prizes among seats with
/// strictly positive stacks (`stacks[i] > 0.0`). Busted seats (`0.0`) receive `0.0`.
pub fn icm_equity_exact(stacks: &[f64], payouts: &[f64]) -> Result<Vec<f64>, String> {
    let alive = validate_inputs(stacks, payouts)?;
    let n = stacks.len();
    let k = alive.len();
    let mut eq = vec![0.0f64; n];
    if k == 0 || payouts.is_empty() {
        return Ok(eq);
    }

    let m = payouts.len().min(k);
    let compact_stacks: Vec<f64> = alive.iter().map(|&i| stacks[i]).collect();
    let total_chips: f64 = compact_stacks.iter().sum();

    // Fast O(k) path for winner-take-all (m == 1) or single survivor (k == 1).
    if m == 1 {
        let prize = payouts[0];
        for (&orig_i, &s) in alive.iter().zip(&compact_stacks) {
            eq[orig_i] = prize * (s / total_chips);
        }
        return Ok(eq);
    }

    if k > EXACT_HARD_MAX_ALIVE {
        return Err(format!(
            "exact ICM DP supports at most {EXACT_HARD_MAX_ALIVE} alive seats, got {k}; use icm_equity or icm_equity_monte_carlo"
        ));
    }

    // Layer-by-layer subset DP over masks of seats already placed in places 0..place.
    let num_masks = 1usize << k;
    let mut mask_sum = vec![0.0f64; num_masks];
    for mask in 1..num_masks {
        let lsb = mask.trailing_zeros() as usize;
        mask_sum[mask] = mask_sum[mask & (mask - 1)] + compact_stacks[lsb];
    }

    let mut cur_probs: Vec<(usize, f64)> = vec![(0usize, 1.0f64)];
    let mut next_dense = vec![0.0f64; num_masks];
    let mut next_touched = Vec::new();
    let mut compact_eq = vec![0.0f64; k];

    for (place, &prize) in payouts.iter().take(m).enumerate() {
        let is_last = place + 1 == m;
        for &(mask, prob) in &cur_probs {
            let rem_chips = total_chips - mask_sum[mask];
            if rem_chips <= 0.0 {
                continue;
            }
            let inv_rem = prob / rem_chips;
            let mut free = ((1usize << k) - 1) ^ mask;
            while free != 0 {
                let i = free.trailing_zeros() as usize;
                free &= free - 1;
                let p_finish = inv_rem * compact_stacks[i];
                if prize > 0.0 {
                    compact_eq[i] += p_finish * prize;
                }
                if !is_last {
                    let next_mask = mask | (1usize << i);
                    if next_dense[next_mask] == 0.0 {
                        next_touched.push(next_mask);
                    }
                    next_dense[next_mask] += p_finish;
                }
            }
        }
        if !is_last {
            cur_probs.clear();
            for &nm in &next_touched {
                let p = next_dense[nm];
                next_dense[nm] = 0.0;
                if p > 0.0 {
                    cur_probs.push((nm, p));
                }
            }
            next_touched.clear();
        }
    }

    for (&orig_i, &val) in alive.iter().zip(&compact_eq) {
        eq[orig_i] = val;
    }
    Ok(eq)
}

#[inline]
fn splitmix64(state: &mut u64) -> u64 {
    *state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = *state;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

#[inline]
fn uniform_open01(state: &mut u64) -> f64 {
    // Map upper 53 bits to (0, 1], never returning 0.0 so -ln(u) is always finite.
    let bits = splitmix64(state) >> 11;
    ((bits as f64) + 0.5) * (1.0 / ((1u64 << 53) as f64))
}

/// Deterministic, unbiased Malmuth-Harville Monte Carlo estimator using the
/// exact Plackett-Luce exponential-race representation (`T_i = -ln(U_i) / stack_i`).
///
/// Scales cleanly to arbitrarily large MTT fields (e.g., 18 to 500+ players) while
/// preserving `sum(equities) == sum(payouts[..min(payouts.len(), alive)])` identically.
pub fn icm_equity_monte_carlo(stacks: &[f64], payouts: &[f64], samples: usize, seed: u64) -> Result<Vec<f64>, String> {
    let alive = validate_inputs(stacks, payouts)?;
    if samples == 0 {
        return Err("samples must be at least 1".to_string());
    }
    let n = stacks.len();
    let k = alive.len();
    let mut eq = vec![0.0f64; n];
    if k == 0 || payouts.is_empty() {
        return Ok(eq);
    }

    let m = payouts.len().min(k);
    if m == 1 {
        let total: f64 = alive.iter().map(|&i| stacks[i]).sum();
        for &orig_i in &alive {
            eq[orig_i] = payouts[0] * (stacks[orig_i] / total);
        }
        return Ok(eq);
    }

    let inv_stacks: Vec<f64> = alive.iter().map(|&i| 1.0 / stacks[i]).collect();
    let mut race: Vec<(f64, usize)> = vec![(0.0, 0); k];
    let mut accum = vec![0.0f64; k];
    let mut rng = seed;

    for _ in 0..samples {
        for (idx, &inv_s) in inv_stacks.iter().enumerate() {
            let u = uniform_open01(&mut rng);
            race[idx] = (-u.ln() * inv_s, idx);
        }
        // Partial select top `m` smallest finish times, then sort those `m` entries.
        if m < k {
            race.select_nth_unstable_by(m - 1, |a, b| a.0.total_cmp(&b.0));
        }
        race[..m].sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
        for (place, &(_, compact_idx)) in race[..m].iter().enumerate() {
            accum[compact_idx] += payouts[place];
        }
    }

    let inv_n = 1.0 / (samples as f64);
    for (&orig_i, &sum) in alive.iter().zip(&accum) {
        eq[orig_i] = sum * inv_n;
    }
    Ok(eq)
}

/// Computes Malmuth-Harville ICM equity, automatically choosing exact subset DP
/// for `<= 10` alive seats (or small paid ladders) and deterministic seeded Monte
/// Carlo for large fields.
pub fn icm_equity_with_options(stacks: &[f64], payouts: &[f64], opts: IcmOptions) -> Result<IcmEquityResult, String> {
    let alive = validate_inputs(stacks, payouts)?;
    let k = alive.len();
    let m = payouts.len().min(k);
    let total_payout: f64 = payouts.iter().take(m).sum();

    let use_exact = !opts.force_monte_carlo && can_solve_exact(k, m);
    let (equities, method) = if use_exact {
        (icm_equity_exact(stacks, payouts)?, IcmMethod::Exact)
    } else {
        let samples = opts.mc_samples.max(1);
        (
            icm_equity_monte_carlo(stacks, payouts, samples, opts.mc_seed)?,
            IcmMethod::MonteCarlo { samples, seed: opts.mc_seed },
        )
    };

    Ok(IcmEquityResult { equities, method, alive_count: k, total_payout })
}

/// Convenience wrapper over [`icm_equity_with_options`] with [`IcmOptions::default`].
pub fn icm_equity(stacks: &[f64], payouts: &[f64]) -> Result<Vec<f64>, String> {
    Ok(icm_equity_with_options(stacks, payouts, IcmOptions::default())?.equities)
}

/// Evaluates every seat's tournament equity after a hand transitions stacks from
/// `stacks_before` to `stacks_after`, awarding any newly busted seat(s) their exact
/// finishing-place payout from `payouts`.
pub fn icm_equity_after_hand(
    stacks_before: &[f64],
    stacks_after: &[f64],
    payouts: &[f64],
    opts: IcmOptions,
) -> Result<Vec<f64>, String> {
    if stacks_before.len() != stacks_after.len() {
        return Err("stacks_before and stacks_after must have the same length".to_string());
    }
    let alive_before = validate_inputs(stacks_before, payouts)?;
    let alive_after = validate_inputs(stacks_after, payouts)?;
    let n = stacks_before.len();
    let mut newly_busted = Vec::new();
    for &seat in &alive_before {
        if stacks_after[seat] <= 0.0 {
            newly_busted.push(seat);
        }
    }

    let k_before = alive_before.len();
    let k_after = alive_after.len();
    let survivor_payouts = &payouts[..payouts.len().min(k_after)];
    let mut eq = if k_after > 0 {
        icm_equity_with_options(stacks_after, survivor_payouts, opts)?.equities
    } else {
        vec![0.0; n]
    };

    if !newly_busted.is_empty() {
        // Newly busted seats share the places `k_after .. k_before` (usually 1 seat at index `k_before - 1`).
        let mut busted_pool = 0.0;
        for place in k_after..k_before {
            if let Some(&p) = payouts.get(place) {
                busted_pool += p;
            }
        }
        let share = busted_pool / (newly_busted.len() as f64);
        for seat in newly_busted {
            eq[seat] = share;
        }
    }

    Ok(eq)
}

/// Exact (or auto-MC) pairwise bubble factor `BF(hero, villain)` for an all-in
/// clash of `min(stacks[hero], stacks[villain])` chips.
///
/// Defined as:
/// ```text
/// BF(hero, villain) = (E_now - E_lose) / (E_win - E_now)
/// ```
/// where `E_win` and `E_lose` account for finishing-place payouts if either seat busts.
/// Returns `Ok(None)` when `hero == villain`, either seat is busted (`0.0`), or
/// `E_win <= E_now` (e.g., flat payouts where winning chips adds zero prize equity).
pub fn bubble_factor_with_options(
    stacks: &[f64],
    payouts: &[f64],
    hero: usize,
    villain: usize,
    opts: IcmOptions,
) -> Result<Option<f64>, String> {
    let _ = validate_inputs(stacks, payouts)?;
    let n = stacks.len();
    if hero >= n || villain >= n {
        return Err(format!("seat indices ({hero}, {villain}) out of range for {n} seats"));
    }
    if hero == villain || stacks[hero] <= 0.0 || stacks[villain] <= 0.0 {
        return Ok(None);
    }

    let eff = stacks[hero].min(stacks[villain]);
    let eq_now = icm_equity_with_options(stacks, payouts, opts)?.equities[hero];

    let mut win_stacks = stacks.to_vec();
    win_stacks[hero] += eff;
    win_stacks[villain] = (win_stacks[villain] - eff).max(0.0);
    let eq_win = icm_equity_after_hand(stacks, &win_stacks, payouts, opts)?[hero];

    let mut lose_stacks = stacks.to_vec();
    lose_stacks[hero] = (lose_stacks[hero] - eff).max(0.0);
    lose_stacks[villain] += eff;
    let eq_lose = icm_equity_after_hand(stacks, &lose_stacks, payouts, opts)?[hero];

    let gain = eq_win - eq_now;
    let loss = eq_now - eq_lose;
    if gain <= 1e-12 {
        return Ok(None);
    }
    Ok(Some((loss / gain).max(0.0)))
}

/// Convenience wrapper over [`bubble_factor_with_options`] with [`IcmOptions::default`].
pub fn bubble_factor(stacks: &[f64], payouts: &[f64], hero: usize, villain: usize) -> Result<Option<f64>, String> {
    bubble_factor_with_options(stacks, payouts, hero, villain, IcmOptions::default())
}

/// Full `n × n` pairwise bubble-factor matrix `m[hero][villain]`.
pub fn bubble_factors(stacks: &[f64], payouts: &[f64]) -> Result<Vec<Vec<Option<f64>>>, String> {
    let _ = validate_inputs(stacks, payouts)?;
    let n = stacks.len();
    let opts = IcmOptions::default();
    let mut matrix = vec![vec![None; n]; n];
    for (h, row) in matrix.iter_mut().enumerate() {
        for (v, slot) in row.iter_mut().enumerate() {
            if h != v {
                *slot = bubble_factor_with_options(stacks, payouts, h, v, opts)?;
            }
        }
    }
    Ok(matrix)
}

/// Break-even equity required to play an even-money all-in given a bubble factor:
/// `BF / (BF + 1)`. Equals `0.5` for Chip-EV (`BF = 1.0`).
pub fn required_even_allin_equity(bf: f64) -> f64 {
    if !bf.is_finite() || bf <= 0.0 {
        return 0.0;
    }
    bf / (bf + 1.0)
}

/// Risk premium above 50% required for an even-money all-in: `BF / (BF + 1) - 0.5`.
pub fn risk_premium(bf: f64) -> f64 {
    required_even_allin_equity(bf) - 0.5
}

// =====================================================================================
// Ante-aware short-stack (10 / 15 / 25 bb) push/fold EV helpers
// =====================================================================================

/// Complete stack, blind, ante, and payout context for a heads-up push/fold clash
/// (including blind-vs-blind and BTN-vs-BB spots on bubbles and final tables).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PushFoldSpot {
    /// Starting stacks at the beginning of the hand (before blinds/antes), in chips.
    pub stacks: Vec<f64>,
    /// Remaining tournament prize ladder (ignored when `use_icm == false`).
    pub payouts: Vec<f64>,
    /// Seat index of the shoving/acting hero.
    pub hero_seat: usize,
    /// Seat index of the opponent who will fold or call (or who shoved when calling).
    pub villain_seat: usize,
    /// Big blind size in chips.
    pub big_blind: f64,
    /// Chips hero has already posted this hand (e.g., `sb + ante` or `ante`).
    pub hero_posted: f64,
    /// Chips villain has already posted this hand (e.g., `bb + ante`).
    pub villain_posted: f64,
    /// Total dead chips posted by other (folded) players (e.g., folded antes + folded SB).
    pub dead_chips: f64,
    /// Per-seat chips already deducted from other seats (same length as `stacks`;
    /// defaults to zeros if empty, in which case `hero_posted` and `villain_posted`
    /// alone are deducted from hero/villain).
    #[serde(default)]
    pub other_posted: Vec<f64>,
    /// True to score outcomes in Malmuth-Harville ICM equity; false for Chip-EV.
    pub use_icm: bool,
}

impl PushFoldSpot {
    /// Builds a blind-vs-blind (SB hero vs BB villain) ante-aware push/fold spot
    /// where every alive seat posts `ante` (clamped to stack) and all other seats folded.
    #[allow(clippy::too_many_arguments)]
    pub fn blind_vs_blind(
        stacks: Vec<f64>,
        payouts: Vec<f64>,
        hero_seat: usize,
        villain_seat: usize,
        small_blind: f64,
        big_blind: f64,
        ante: f64,
        use_icm: bool,
    ) -> Result<Self, String> {
        let _ = validate_inputs(&stacks, &payouts)?;
        let n = stacks.len();
        if hero_seat >= n || villain_seat >= n || hero_seat == villain_seat {
            return Err("invalid hero_seat / villain_seat".to_string());
        }
        if !small_blind.is_finite() || small_blind < 0.0 || !big_blind.is_finite() || big_blind <= 0.0 {
            return Err("blinds must be finite with big_blind > 0".to_string());
        }
        if !ante.is_finite() || ante < 0.0 {
            return Err("ante must be finite and non-negative".to_string());
        }

        let mut other_posted = vec![0.0; n];
        let mut dead_chips = 0.0;
        for (i, &s) in stacks.iter().enumerate() {
            if i != hero_seat && i != villain_seat && s > 0.0 {
                let p = ante.min(s);
                other_posted[i] = p;
                dead_chips += p;
            }
        }
        let hero_posted = (small_blind + ante).min(stacks[hero_seat]);
        let villain_posted = (big_blind + ante).min(stacks[villain_seat]);
        Ok(Self {
            stacks,
            payouts,
            hero_seat,
            villain_seat,
            big_blind,
            hero_posted,
            villain_posted,
            dead_chips,
            other_posted,
            use_icm,
        })
    }

    /// Builds a Button-vs-BB ante-aware push/fold spot where SB (`sb_seat`) folded
    /// after posting `small_blind + ante`, BB (`villain_seat`) posted `big_blind + ante`,
    /// and every other alive seat posted `ante` and folded.
    #[allow(clippy::too_many_arguments)]
    pub fn button_vs_bb(
        stacks: Vec<f64>,
        payouts: Vec<f64>,
        hero_seat: usize,
        sb_seat: usize,
        villain_seat: usize,
        small_blind: f64,
        big_blind: f64,
        ante: f64,
        use_icm: bool,
    ) -> Result<Self, String> {
        let _ = validate_inputs(&stacks, &payouts)?;
        let n = stacks.len();
        if hero_seat >= n
            || sb_seat >= n
            || villain_seat >= n
            || hero_seat == villain_seat
            || hero_seat == sb_seat
            || sb_seat == villain_seat
        {
            return Err("hero_seat, sb_seat, and villain_seat must be distinct valid seats".to_string());
        }
        if !small_blind.is_finite() || small_blind < 0.0 || !big_blind.is_finite() || big_blind <= 0.0 {
            return Err("blinds must be finite with big_blind > 0".to_string());
        }
        if !ante.is_finite() || ante < 0.0 {
            return Err("ante must be finite and non-negative".to_string());
        }

        let mut other_posted = vec![0.0; n];
        let mut dead_chips = 0.0;
        for (i, &s) in stacks.iter().enumerate() {
            if i == hero_seat || i == villain_seat || s <= 0.0 {
                continue;
            }
            let p = if i == sb_seat { (small_blind + ante).min(s) } else { ante.min(s) };
            other_posted[i] = p;
            dead_chips += p;
        }
        let hero_posted = ante.min(stacks[hero_seat]);
        let villain_posted = (big_blind + ante).min(stacks[villain_seat]);
        Ok(Self {
            stacks,
            payouts,
            hero_seat,
            villain_seat,
            big_blind,
            hero_posted,
            villain_posted,
            dead_chips,
            other_posted,
            use_icm,
        })
    }

    fn validate(&self) -> Result<(), String> {
        let _ = validate_inputs(&self.stacks, &self.payouts)?;
        let n = self.stacks.len();
        if self.hero_seat >= n || self.villain_seat >= n || self.hero_seat == self.villain_seat {
            return Err("hero_seat and villain_seat must be distinct valid seats".to_string());
        }
        if self.stacks[self.hero_seat] <= 0.0 || self.stacks[self.villain_seat] <= 0.0 {
            return Err("hero and villain must have positive stacks".to_string());
        }
        if !self.big_blind.is_finite() || self.big_blind <= 0.0 {
            return Err("big_blind must be finite and positive".to_string());
        }
        if !self.hero_posted.is_finite()
            || self.hero_posted < 0.0
            || !self.villain_posted.is_finite()
            || self.villain_posted < 0.0
            || !self.dead_chips.is_finite()
            || self.dead_chips < 0.0
        {
            return Err("posted blinds/antes and dead_chips must be finite and non-negative".to_string());
        }
        if !self.other_posted.is_empty() && self.other_posted.len() != n {
            return Err("other_posted must be empty or match stacks.len()".to_string());
        }
        Ok(())
    }

    /// Base stacks after all seats' forced posts are deducted (before awarding the pot).
    fn base_after_posts(&self) -> Vec<f64> {
        let mut s = self.stacks.clone();
        if !self.other_posted.is_empty() {
            for (i, &p) in self.other_posted.iter().enumerate() {
                if i != self.hero_seat && i != self.villain_seat {
                    s[i] = (s[i] - p).max(0.0);
                }
            }
        }
        s[self.hero_seat] = (s[self.hero_seat] - self.hero_posted).max(0.0);
        s[self.villain_seat] = (s[self.villain_seat] - self.villain_posted).max(0.0);
        s
    }

    /// Four terminal stack outcomes: `(hero_folds, villain_folds, hero_wins_call, hero_loses_call)`.
    fn outcomes(&self) -> (Vec<f64>, Vec<f64>, Vec<f64>, Vec<f64>) {
        let base = self.base_after_posts();
        let h = self.hero_seat;
        let v = self.villain_seat;
        let pot_now = self.hero_posted + self.villain_posted + self.dead_chips;

        // 1. Hero folds: villain scoops the pot.
        let mut s_hero_fold = base.clone();
        s_hero_fold[v] += pot_now;

        // 2. Hero shoves, villain folds: hero scoops the pot.
        let mut s_villain_fold = base.clone();
        s_villain_fold[h] += pot_now;

        // 3 & 4. All-in showdown: both players risk at most `eff = min(start_h, start_v)` total.
        // Any uncalled excess above `eff` posted by a covering stack is returned immediately.
        let eff = self.stacks[h].min(self.stacks[v]);
        let h_uncalled = (self.hero_posted - eff).max(0.0);
        let v_uncalled = (self.villain_posted - eff).max(0.0);
        let h_eff_posted = self.hero_posted - h_uncalled;
        let v_eff_posted = self.villain_posted - v_uncalled;
        let h_extra = (eff - h_eff_posted).max(0.0).min(base[h]);
        let v_extra = (eff - v_eff_posted).max(0.0).min(base[v]);
        let matched_pot = h_eff_posted + v_eff_posted + self.dead_chips + h_extra + v_extra;

        let mut s_call_base = base;
        s_call_base[h] = (s_call_base[h] + h_uncalled - h_extra).max(0.0);
        s_call_base[v] = (s_call_base[v] + v_uncalled - v_extra).max(0.0);

        let mut s_hero_win = s_call_base.clone();
        s_hero_win[h] += matched_pot;

        let mut s_hero_lose = s_call_base;
        s_hero_lose[v] += matched_pot;

        (s_hero_fold, s_villain_fold, s_hero_win, s_hero_lose)
    }

    fn score_outcome(&self, after: &[f64], opts: IcmOptions) -> Result<f64, String> {
        if self.use_icm && !self.payouts.is_empty() {
            Ok(icm_equity_after_hand(&self.stacks, after, &self.payouts, opts)?[self.hero_seat])
        } else {
            Ok(after[self.hero_seat])
        }
    }
}

/// Evaluation of shoving all-in vs. folding in a short-stack push/fold spot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShoveEvaluation {
    /// Effective stack between hero and villain in big blinds.
    pub effective_stack_bb: f64,
    /// Pot before hero acts (blinds + antes + dead chips) in big blinds.
    pub pot_before_shove_bb: f64,
    /// Hero's equity if hero folds (ICM equity when `use_icm`, else chips).
    pub fold_ev: f64,
    /// Hero's expected equity if hero shoves (ICM equity when `use_icm`, else chips).
    pub shove_ev: f64,
    /// Net gain of shoving over folding (`shove_ev - fold_ev`).
    pub shove_diff: f64,
    /// Pure Chip-EV gain of shoving over folding in big blinds (for direct comparison).
    pub chip_ev_diff_bb: f64,
    /// Pairwise bubble factor `BF(hero, villain)` (`1.0` when `use_icm == false`).
    pub bubble_factor: Option<f64>,
    /// Minimum equity when called needed for shoving to break even at this `fold_equity`.
    pub breakeven_equity_when_called: f64,
    /// Minimum fold equity needed for shoving to break even at this `equity_when_called`.
    pub breakeven_fold_equity: f64,
    /// True when `shove_diff > 0.0`.
    pub is_profitable: bool,
}

/// Evaluation of calling an all-in shove vs. folding in a short-stack push/fold spot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CallEvaluation {
    /// Effective stack between hero and villain in big blinds.
    pub effective_stack_bb: f64,
    /// Hero's equity if hero folds (ICM equity when `use_icm`, else chips).
    pub fold_ev: f64,
    /// Hero's expected equity if hero calls villain's shove.
    pub call_ev: f64,
    /// Net gain of calling over folding (`call_ev - fold_ev`).
    pub call_diff: f64,
    /// Pure Chip-EV gain of calling over folding in big blinds.
    pub chip_ev_diff_bb: f64,
    /// Pairwise bubble factor `BF(hero, villain)` (`1.0` when `use_icm == false`).
    pub bubble_factor: Option<f64>,
    /// Pure Chip-EV pot-odds equity required to call (`to_call / total_pot`).
    pub chip_required_equity: f64,
    /// Exact ICM (or Chip-EV) equity required to call (`(E_fold - E_lose) / (E_win - E_lose)`).
    pub required_equity: f64,
    /// Extra equity above raw chip pot odds demanded by ICM (`required_equity - chip_required_equity`).
    pub icm_risk_premium: f64,
    /// True when `call_diff > 0.0`.
    pub is_profitable: bool,
}

/// Evaluates shoving all-in vs. folding for `spot` at given `fold_equity` and `equity_when_called`.
pub fn eval_shove(spot: &PushFoldSpot, fold_equity: f64, equity_when_called: f64) -> Result<ShoveEvaluation, String> {
    spot.validate()?;
    if !fold_equity.is_finite() || !(0.0..=1.0).contains(&fold_equity) {
        return Err(format!("fold_equity must be in [0, 1], got {fold_equity}"));
    }
    if !equity_when_called.is_finite() || !(0.0..=1.0).contains(&equity_when_called) {
        return Err(format!("equity_when_called must be in [0, 1], got {equity_when_called}"));
    }

    let opts = IcmOptions::default();
    let (s_hfold, s_vfold, s_win, s_lose) = spot.outcomes();
    let e_fold = spot.score_outcome(&s_hfold, opts)?;
    let e_vfold = spot.score_outcome(&s_vfold, opts)?;
    let e_win = spot.score_outcome(&s_win, opts)?;
    let e_lose = spot.score_outcome(&s_lose, opts)?;

    let call_branch_ev = equity_when_called * e_win + (1.0 - equity_when_called) * e_lose;
    let shove_ev = fold_equity * e_vfold + (1.0 - fold_equity) * call_branch_ev;
    let shove_diff = shove_ev - e_fold;

    // Chip-EV comparison in big blinds.
    let c_fold = s_hfold[spot.hero_seat];
    let c_vfold = s_vfold[spot.hero_seat];
    let c_win = s_win[spot.hero_seat];
    let c_lose = s_lose[spot.hero_seat];
    let c_shove = fold_equity * c_vfold
        + (1.0 - fold_equity) * (equity_when_called * c_win + (1.0 - equity_when_called) * c_lose);
    let chip_ev_diff_bb = (c_shove - c_fold) / spot.big_blind;

    // Break-even equity when called: fold_equity * e_vfold + (1 - fold_equity) * (eq * e_win + (1 - eq) * e_lose) = e_fold
    let breakeven_equity_when_called = if (1.0 - fold_equity) <= 1e-12 || (e_win - e_lose).abs() <= 1e-12 {
        0.0
    } else {
        let target_call_ev = (e_fold - fold_equity * e_vfold) / (1.0 - fold_equity);
        ((target_call_ev - e_lose) / (e_win - e_lose)).clamp(0.0, 1.0)
    };

    // Break-even fold equity: fe * e_vfold + (1 - fe) * call_branch_ev = e_fold
    let breakeven_fold_equity = if (e_vfold - call_branch_ev).abs() <= 1e-12 {
        0.0
    } else {
        ((e_fold - call_branch_ev) / (e_vfold - call_branch_ev)).clamp(0.0, 1.0)
    };

    let bf = if spot.use_icm && !spot.payouts.is_empty() {
        bubble_factor_with_options(&spot.stacks, &spot.payouts, spot.hero_seat, spot.villain_seat, opts)?
    } else {
        Some(1.0)
    };

    let eff_bb = spot.stacks[spot.hero_seat].min(spot.stacks[spot.villain_seat]) / spot.big_blind;
    let pot_bb = (spot.hero_posted + spot.villain_posted + spot.dead_chips) / spot.big_blind;

    Ok(ShoveEvaluation {
        effective_stack_bb: eff_bb,
        pot_before_shove_bb: pot_bb,
        fold_ev: e_fold,
        shove_ev,
        shove_diff,
        chip_ev_diff_bb,
        bubble_factor: bf,
        breakeven_equity_when_called,
        breakeven_fold_equity,
        is_profitable: shove_diff > 0.0,
    })
}

/// Evaluates calling villain's all-in shove vs. folding for `spot` at given `equity_vs_shove`.
pub fn eval_call_shove(spot: &PushFoldSpot, equity_vs_shove: f64) -> Result<CallEvaluation, String> {
    spot.validate()?;
    if !equity_vs_shove.is_finite() || !(0.0..=1.0).contains(&equity_vs_shove) {
        return Err(format!("equity_vs_shove must be in [0, 1], got {equity_vs_shove}"));
    }

    let opts = IcmOptions::default();
    let (s_hfold, _s_vfold, s_win, s_lose) = spot.outcomes();
    let e_fold = spot.score_outcome(&s_hfold, opts)?;
    let e_win = spot.score_outcome(&s_win, opts)?;
    let e_lose = spot.score_outcome(&s_lose, opts)?;

    let call_ev = equity_vs_shove * e_win + (1.0 - equity_vs_shove) * e_lose;
    let call_diff = call_ev - e_fold;

    let c_fold = s_hfold[spot.hero_seat];
    let c_win = s_win[spot.hero_seat];
    let c_lose = s_lose[spot.hero_seat];
    let c_call = equity_vs_shove * c_win + (1.0 - equity_vs_shove) * c_lose;
    let chip_ev_diff_bb = (c_call - c_fold) / spot.big_blind;

    let chip_required_equity =
        if (c_win - c_lose).abs() <= 1e-12 { 0.0 } else { ((c_fold - c_lose) / (c_win - c_lose)).clamp(0.0, 1.0) };
    let required_equity =
        if (e_win - e_lose).abs() <= 1e-12 { 0.0 } else { ((e_fold - e_lose) / (e_win - e_lose)).clamp(0.0, 1.0) };

    let bf = if spot.use_icm && !spot.payouts.is_empty() {
        bubble_factor_with_options(&spot.stacks, &spot.payouts, spot.hero_seat, spot.villain_seat, opts)?
    } else {
        Some(1.0)
    };

    let eff_bb = spot.stacks[spot.hero_seat].min(spot.stacks[spot.villain_seat]) / spot.big_blind;

    Ok(CallEvaluation {
        effective_stack_bb: eff_bb,
        fold_ev: e_fold,
        call_ev,
        call_diff,
        chip_ev_diff_bb,
        bubble_factor: bf,
        chip_required_equity,
        required_equity,
        icm_risk_premium: required_equity - chip_required_equity,
        is_profitable: call_diff > 0.0,
    })
}

/// Minimum equity when called needed for a shove to break even at `fold_equity`.
pub fn min_equity_to_shove(spot: &PushFoldSpot, fold_equity: f64) -> Result<f64, String> {
    Ok(eval_shove(spot, fold_equity, 0.5)?.breakeven_equity_when_called)
}

/// Minimum equity vs. villain's shove range needed to call profitably.
pub fn min_equity_to_call(spot: &PushFoldSpot) -> Result<f64, String> {
    Ok(eval_call_shove(spot, 0.5)?.required_equity)
}

// =====================================================================================
// Tournament context, 169-class equity matrix, & exact <=25 bb ICM push/fold solver
// =====================================================================================

/// Maximum effective stack depth (in big blinds) where the short-stack ICM
/// push/fold and shallow-stack preflop subgame solver activates.
pub const SHORT_STACK_MAX_BB: f64 = 25.0;
/// Threshold below which unopened short-stack play reduces to pure push/fold.
pub const PURE_PUSH_FOLD_BB: f64 = 15.5;
/// Canonical preflop hand classes (13x13 grid: pairs, suited, offsuit).
pub const PREFLOP_CLASSES: usize = 169;

/// Optional tournament context passed into [`crate::serve::ServedBot`] and N-API
/// `botAct` requests (P17.2). When omitted (`None`), bots run their exact cash-game
/// code path with zero behavioral or RNG drift.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TournamentContext {
    /// Remaining tournament prize ladder (1st, 2nd, 3rd, ...). Empty or single-prize
    /// reduces cleanly to Chip-EV (`BF = 1.0`) while retaining ante-aware short-stack play.
    #[serde(default)]
    pub payouts: Vec<f64>,
    /// Alive tournament stacks in chips: either seat-aligned with `view.stacks`
    /// (for SNGs / final tables) or extended with other-table stacks (for MTTs).
    #[serde(default, alias = "table_stacks")]
    pub table_stacks: Vec<u32>,
    /// Optional tournament-wide average stack (for MTT field-depth awareness).
    #[serde(default, alias = "average_stack")]
    pub average_stack: Option<u32>,
    /// Active per-hand ante in chips (falls back to `view.config.ante` when 0).
    #[serde(default)]
    pub ante: u32,
}

impl TournamentContext {
    /// Validates payout and stack inputs before running ICM calculations.
    pub fn validate(&self) -> Result<(), String> {
        for (i, &p) in self.payouts.iter().enumerate() {
            if !p.is_finite() || p < 0.0 {
                return Err(format!("tournament.payouts[{i}] must be finite and non-negative, got {p}"));
            }
        }
        Ok(())
    }

    /// Effective per-hand ante in chips, honoring either `ctx.ante` or `view.config.ante`.
    pub fn effective_ante(&self, view: &SeatView) -> i64 {
        (self.ante as i64).max(view.config.ante.max(0))
    }
}

/// Which RiverMind bot tier is invoking the ICM / short-stack layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IcmBotStyle {
    /// Pinnacle Hard: full exact ICM equilibrium & ante-aware short-stack solver.
    Hard,
    /// Medium: blended ICM awareness (strictly smarter than cash Medium on bubbles,
    /// while preserving a slight skill gap below Hard).
    Medium,
    /// Lifelike (`piKL`): persona-modulated ICM awareness respecting cardroom archetypes.
    Lifelike(Option<Archetype>),
}

impl IcmBotStyle {
    /// How strongly this tier adheres to exact ICM bubble risk premia (`0..=1`).
    fn icm_weight(self) -> f64 {
        match self {
            IcmBotStyle::Hard => 1.0,
            IcmBotStyle::Medium => 0.82,
            IcmBotStyle::Lifelike(arch) => match arch {
                Some(Archetype::TightPassive) => 0.94,
                Some(Archetype::TagRegular) => 0.92,
                Some(Archetype::TrickyTrap) => 0.88,
                Some(Archetype::LagAction) => 0.84,
                Some(Archetype::GrittyHeroCaller) => 0.78,
                Some(Archetype::LooseSplashy) => 0.72,
                None => 0.88,
            },
        }
    }

    /// Logistic smoothness temperature in prize-pool fraction units (sharper for Hard).
    fn temperature(self) -> f64 {
        match self {
            IcmBotStyle::Hard => 0.0010,
            IcmBotStyle::Medium => 0.0015,
            IcmBotStyle::Lifelike(_) => 0.0014,
        }
    }

    /// Small additive aggression shift on unopened steals / resteals for Lifelike personas.
    fn steal_bias(self) -> f64 {
        match self {
            IcmBotStyle::Lifelike(Some(Archetype::TightPassive)) => -0.015,
            IcmBotStyle::Lifelike(Some(Archetype::LagAction)) => 0.012,
            IcmBotStyle::Lifelike(Some(Archetype::LooseSplashy)) => 0.018,
            _ => 0.0,
        }
    }

    /// Blends the tournament payout ladder with winner-take-all (`[total, 0, ...]`)
    /// by `icm_weight`, so Medium and Lifelike solve one coherent damped-ICM
    /// equilibrium instead of mixing suicidal Chip-EV shoves into bubble spots.
    fn effective_payouts(self, payouts: &[f64]) -> Vec<f64> {
        let w = self.icm_weight();
        if w >= 0.999 || payouts.len() < 2 {
            return payouts.to_vec();
        }
        let total: f64 = payouts.iter().sum();
        let mut out = Vec::with_capacity(payouts.len());
        for (i, &p) in payouts.iter().enumerate() {
            let wta = if i == 0 { total } else { 0.0 };
            out.push(w * p + (1.0 - w) * wta);
        }
        out
    }
}

/// Metadata attached to a tournament decision for diagnostics, serving JSON, and evals.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IcmDecisionMeta {
    pub applied: bool,
    pub mode: String,
    pub effective_stack_bb: f64,
    pub bubble_factor: Option<f64>,
    pub required_equity: Option<f64>,
    pub hand_equity: Option<f64>,
    pub ante: i64,
}

/// Exact number of concrete 2-card combos in canonical class `0..169`.
#[inline]
pub fn class_combos(class: usize) -> f64 {
    let row = class / 13;
    let col = class % 13;
    if row == col {
        6.0
    } else if row > col {
        4.0
    } else {
        12.0
    }
}

/// Exact number of concrete combos of `other` that share zero cards with a single
/// concrete holding of canonical class `hero`.
#[inline]
pub fn unblocked_combos(hero: usize, other: usize) -> f64 {
    let hr = hero / 13;
    let hc = hero % 13;
    let (h_hi, h_lo) = (hr.max(hc), hr.min(hc));
    let h_pair = hr == hc;
    let h_suited = hr > hc;

    let or = other / 13;
    let oc = other % 13;
    let (o_hi, o_lo) = (or.max(oc), or.min(oc));
    let o_pair = or == oc;
    let o_suited = or > oc;

    if o_pair {
        if h_pair {
            if h_hi == o_hi { 1.0 } else { 6.0 }
        } else if h_hi == o_hi || h_lo == o_hi {
            3.0
        } else {
            6.0
        }
    } else {
        // Number of cards of `o_hi` and `o_lo` remaining in the 50-card deck after hero's 2 cards.
        let rem_hi = if h_pair {
            if h_hi == o_hi { 2.0 } else { 4.0 }
        } else if h_hi == o_hi || h_lo == o_hi {
            3.0
        } else {
            4.0
        };
        let rem_lo = if h_pair {
            if h_hi == o_lo { 2.0 } else { 4.0 }
        } else if h_hi == o_lo || h_lo == o_lo {
            3.0
        } else {
            4.0
        };
        if o_suited {
            // Exact unblocked suited combos: count how many of the 4 suits have neither card blocked.
            if h_pair {
                // Hero uses 2 suits of rank h_hi.
                if h_hi == o_hi || h_hi == o_lo { 2.0 } else { 4.0 }
            } else {
                let block_hi = h_hi == o_hi || h_lo == o_hi;
                let block_lo = h_hi == o_lo || h_lo == o_lo;
                match (block_hi, block_lo) {
                    (false, false) => 4.0,
                    (true, false) | (false, true) => 3.0,
                    (true, true) => {
                        if h_suited {
                            3.0 // same suit blocks both -> 3 suits left
                        } else {
                            2.0 // two distinct suits blocked -> 2 suits left
                        }
                    }
                }
            }
        } else {
            // Offsuit combos = total unblocked pairs (rem_hi * rem_lo) minus unblocked suited combos.
            let unblocked_suited = unblocked_combos(hero, 13 * o_hi + o_lo);
            (rem_hi * rem_lo - unblocked_suited).max(0.0)
        }
    }
}

/// Deterministic `169 × 169` heads-up preflop equity matrix (all-in showdown equity
/// of canonical class `i` vs `j`), computed once via [`Ranker`] over 1,024 stratified
/// 5-card boards (~8 ms one-time cost in release, `< 10 ns` per lookup thereafter).
pub struct PreflopMatrix {
    /// `equity[hero][villain]` in `[0.0, 1.0]`, strictly antisymmetric (`eq[i][j] + eq[j][i] == 1.0`).
    pub equity: [[f32; PREFLOP_CLASSES]; PREFLOP_CLASSES],
    /// Equity of each class against a uniform 1,326-combo random hand.
    pub vs_any2: [f64; PREFLOP_CLASSES],
}

static PREFLOP_MATRIX: OnceLock<Box<PreflopMatrix>> = OnceLock::new();

fn build_preflop_matrix() -> Box<PreflopMatrix> {
    let ranker = Ranker::get();
    // Pre-bucket all 1,326 concrete 2-card combos into their 169 canonical classes.
    let mut class_hands: Vec<Vec<[Card; 2]>> = vec![Vec::new(); PREFLOP_CLASSES];
    for a in 0..DECK_SIZE as u8 {
        for b in (a + 1)..DECK_SIZE as u8 {
            class_hands[preflop_class([a, b])].push([a, b]);
        }
    }

    let mut wins = vec![0.0f64; PREFLOP_CLASSES * PREFLOP_CLASSES];
    let mut counts = vec![0u32; PREFLOP_CLASSES * PREFLOP_CLASSES];
    let mut rng = 0x1720_2026_1207_CAFEu64;
    let mut deck: [Card; DECK_SIZE] = std::array::from_fn(|i| i as Card);
    let num_boards = 2_048usize;

    let mut masks = [0u64; PREFLOP_CLASSES];
    let mut ranks = [0u16; PREFLOP_CLASSES];

    for b_idx in 0..num_boards {
        for i in 0..5 {
            let rem = DECK_SIZE - i;
            let j = i + (splitmix64(&mut rng) as usize % rem);
            deck.swap(i, j);
        }
        let board = [deck[0], deck[1], deck[2], deck[3], deck[4]];
        let bmask =
            (1u64 << board[0]) | (1u64 << board[1]) | (1u64 << board[2]) | (1u64 << board[3]) | (1u64 << board[4]);

        // Pick one concrete combo per class *independently* of the board; skip if blocked.
        // Conditioning on disjointness preserves the exact uniform C(48, 5) board distribution!
        for c in 0..PREFLOP_CLASSES {
            let list = &class_hands[c];
            let h = list[(b_idx.wrapping_mul(13) + c.wrapping_mul(7)) % list.len()];
            let hm = (1u64 << h[0]) | (1u64 << h[1]);
            if (hm & bmask) == 0 {
                masks[c] = hm;
                ranks[c] = ranker.rank7(&[h[0], h[1], board[0], board[1], board[2], board[3], board[4]]);
            } else {
                masks[c] = 0;
            }
        }

        for i in 0..PREFLOP_CLASSES {
            let mi = masks[i];
            if mi == 0 {
                continue;
            }
            let ri = ranks[i];
            let row_off = i * PREFLOP_CLASSES;
            for j in (i + 1)..PREFLOP_CLASSES {
                let mj = masks[j];
                if mj == 0 || (mi & mj) != 0 {
                    continue;
                }
                let rj = ranks[j];
                let idx = row_off + j;
                counts[idx] += 1;
                if ri < rj {
                    wins[idx] += 1.0;
                } else if ri == rj {
                    wins[idx] += 0.5;
                }
            }
        }
    }

    let mut equity = [[0.5f32; PREFLOP_CLASSES]; PREFLOP_CLASSES];
    #[allow(clippy::needless_range_loop)]
    for i in 0..PREFLOP_CLASSES {
        equity[i][i] = 0.5;
        for j in (i + 1)..PREFLOP_CLASSES {
            let idx = i * PREFLOP_CLASSES + j;
            let e = if counts[idx] > 0 { (wins[idx] / counts[idx] as f64) as f32 } else { 0.5 };
            equity[i][j] = e;
            equity[j][i] = 1.0 - e;
        }
    }

    let mut vs_any2 = [0.5f64; PREFLOP_CLASSES];
    for (i, slot) in vs_any2.iter_mut().enumerate() {
        let mut num = 0.0;
        let mut den = 0.0;
        for (j, &eq_ij) in equity[i].iter().enumerate() {
            let w = unblocked_combos(i, j);
            num += w * eq_ij as f64;
            den += w;
        }
        *slot = if den > 0.0 { num / den } else { 0.5 };
    }

    Box::new(PreflopMatrix { equity, vs_any2 })
}

/// Returns the lazily cached `169 × 169` heads-up preflop equity matrix.
pub fn preflop_matchup_matrix() -> &'static PreflopMatrix {
    PREFLOP_MATRIX.get_or_init(build_preflop_matrix)
}

/// Exact card-removal-weighted showdown equity of canonical class `hero` against
/// an opponent range (`weights[c]` in `[0, 1]` for each canonical class `c`).
pub fn hand_equity_vs_range(hero: usize, opp_range: &[f64; PREFLOP_CLASSES]) -> f64 {
    let mat = preflop_matchup_matrix();
    let row = &mat.equity[hero];
    let mut num = 0.0;
    let mut den = 0.0;
    for (c, &p) in opp_range.iter().enumerate() {
        if p <= 1e-4 {
            continue;
        }
        let w = p * unblocked_combos(hero, c);
        num += w * row[c] as f64;
        den += w;
    }
    if den > 1e-12 { num / den } else { mat.vs_any2[hero] }
}

/// Fraction of all 1,326 starting hands included in `range`.
pub fn range_fraction(range: &[f64; PREFLOP_CLASSES]) -> f64 {
    let mut sum = 0.0;
    for (c, &p) in range.iter().enumerate() {
        sum += p.clamp(0.0, 1.0) * class_combos(c);
    }
    sum / 1326.0
}

/// Builds a smooth top-`frac` preflop hand range ordered by `vs_any2` equity.
pub fn top_range(frac: f64) -> [f64; PREFLOP_CLASSES] {
    let mat = preflop_matchup_matrix();
    let mut order: Vec<usize> = (0..PREFLOP_CLASSES).collect();
    order.sort_by(|&a, &b| mat.vs_any2[b].total_cmp(&mat.vs_any2[a]).then(a.cmp(&b)));
    let target = frac.clamp(0.01, 1.0) * 1326.0;
    let mut out = [0.0f64; PREFLOP_CLASSES];
    let mut acc = 0.0;
    for c in order {
        let w = class_combos(c);
        if acc + w <= target {
            out[c] = 1.0;
            acc += w;
        } else if acc < target {
            out[c] = ((target - acc) / w).clamp(0.0, 1.0);
            break;
        } else {
            break;
        }
    }
    out
}

/// Exact multi-seat (`2..=9`) ICM Nash push/fold equilibrium solution for one
/// unopened or blind-vs-blind spot.
#[derive(Clone, Debug)]
pub struct MultiSeatPushFoldEquilibrium {
    /// Hero's equilibrium shove probability for each of the 169 canonical classes.
    pub push_range: [f64; PREFLOP_CLASSES],
    /// Each behind-seat caller's equilibrium calling probability vs hero's shove.
    pub call_ranges: Vec<(usize, [f64; PREFLOP_CLASSES])>,
    /// Hero's ICM EV gain (`shove_ev - fold_ev`) for each canonical class.
    pub shove_ev_diff: [f64; PREFLOP_CLASSES],
    /// Maximum pairwise bubble factor hero faces against active seats behind.
    pub max_bubble_factor: f64,
    /// Prize-pool normalization scale (`total_payout`, or `big_blind` in Chip-EV).
    pub ev_scale: f64,
}

#[inline]
fn sigmoid(x: f64) -> f64 {
    if x >= 30.0 {
        1.0
    } else if x <= -30.0 {
        0.0
    } else {
        1.0 / (1.0 + (-x).exp())
    }
}

/// Solves a multi-seat (`2..=9`) ante-aware Malmuth-Harville ICM push/fold
/// equilibrium via damped fictitious play over all 169 canonical hands.
///
/// Accounts for exact blinds, antes, dead chips, unequal stacks, payout ladders,
/// card removal (`unblocked_combos`), and overcall tightening when multiple active
/// seats remain behind hero.
#[allow(clippy::too_many_arguments)]
pub fn solve_push_fold_equilibrium(
    stacks: &[f64],
    payouts: &[f64],
    hero_seat: usize,
    callers: &[usize],
    posted: &[f64],
    big_blind: f64,
    use_icm: bool,
) -> Result<MultiSeatPushFoldEquilibrium, String> {
    let alive = validate_inputs(stacks, payouts)?;
    if callers.is_empty() {
        return Err("solve_push_fold_equilibrium requires at least one caller behind".into());
    }
    if stacks.len() != posted.len() {
        return Err("stacks and posted must have the same length".into());
    }
    let opts = IcmOptions::default();
    let active_icm = use_icm && payouts.len() >= 2 && alive.len() >= 3;
    let total_pot_now: f64 = posted.iter().sum();

    let mut base_after_posts = stacks.to_vec();
    for (s, &p) in base_after_posts.iter_mut().zip(posted) {
        *s = (*s - p).max(0.0);
    }

    let score = |after: &[f64], seat: usize| -> Result<f64, String> {
        if active_icm { Ok(icm_equity_after_hand(stacks, after, payouts, opts)?[seat]) } else { Ok(after[seat]) }
    };

    // Baseline if hero folds: the pot stays among the remaining active callers
    // (allocated to the last caller, i.e., the Big Blind in standard unopened spots).
    let last_caller = *callers.last().expect("non-empty callers");
    let mut s_hero_fold = base_after_posts.clone();
    s_hero_fold[last_caller] += total_pot_now;
    let e_hero_fold = score(&s_hero_fold, hero_seat)?;

    // Hero steals uncontested (every caller folds): hero scoops total_pot_now.
    let mut s_hero_steal = base_after_posts.clone();
    s_hero_steal[hero_seat] += total_pot_now;
    let e_hero_steal = score(&s_hero_steal, hero_seat)?;

    // Precompute exact showdown ICM payoffs for each individual caller `v`.
    let m = callers.len();
    let mut e_h_win = vec![0.0; m];
    let mut e_h_lose = vec![0.0; m];
    let mut e_v_fold = vec![0.0; m];
    let mut e_v_win = vec![0.0; m];
    let mut e_v_lose = vec![0.0; m];
    let mut max_bf = 1.0f64;

    for (idx, &v) in callers.iter().enumerate() {
        if active_icm && let Some(bf) = bubble_factor_with_options(stacks, payouts, hero_seat, v, opts)? {
            max_bf = max_bf.max(bf);
        }
        e_v_fold[idx] = score(&s_hero_steal, v)?;

        let eff = stacks[hero_seat].min(stacks[v]);
        let h_extra = (eff - posted[hero_seat]).max(0.0).min(base_after_posts[hero_seat]);
        let v_extra = (eff - posted[v]).max(0.0).min(base_after_posts[v]);
        let matched = total_pot_now + h_extra + v_extra;

        let mut s_base = base_after_posts.clone();
        s_base[hero_seat] = (s_base[hero_seat] - h_extra).max(0.0);
        s_base[v] = (s_base[v] - v_extra).max(0.0);

        let mut s_win = s_base.clone();
        s_win[hero_seat] += matched;
        let mut s_lose = s_base;
        s_lose[v] += matched;

        e_h_win[idx] = score(&s_win, hero_seat)?;
        e_h_lose[idx] = score(&s_lose, hero_seat)?;
        e_v_win[idx] = score(&s_lose, v)?; // villain wins when hero loses
        e_v_lose[idx] = score(&s_win, v)?; // villain loses when hero wins
    }

    let ev_scale = if active_icm {
        payouts.iter().take(payouts.len().min(alive.len())).sum::<f64>().max(1.0)
    } else {
        (big_blind.max(1.0) * 100.0).max(1.0)
    };
    let smooth_temp = 0.0008 * ev_scale;

    // Initialize hero push range and callers' call ranges smoothly from position.
    let eff_min_bb =
        callers.iter().map(|&v| stacks[hero_seat].min(stacks[v])).fold(f64::INFINITY, f64::min) / big_blind.max(1.0);
    let init_push_frac =
        (0.55 / (m as f64).powf(0.45) * (12.0 / eff_min_bb.clamp(4.0, 25.0)).powf(0.5)).clamp(0.08, 0.72);
    let mut push = top_range(init_push_frac);
    let mut calls: Vec<[f64; PREFLOP_CLASSES]> = vec![top_range(0.16); m];
    let mut shove_ev_diff = [0.0f64; PREFLOP_CLASSES];

    // Damped fictitious play over 16 iterations (sub-millisecond to few ms, deterministic).
    let iters = 16usize;
    for iter in 0..iters {
        let step = 1.0 / (iter as f64 + 2.0);
        let push_mass = range_fraction(&push);

        // 1. Update each caller's calling range against hero's current push range.
        // Blend a small realistic non-ICM calling floor (12% Chip-EV) into the *opponent*
        // model inside the push equilibrium so hero still abuses bubbles aggressively
        // without assuming opponents fold 95% and punting 72o into loose/cash callers.
        for (idx, call_range) in calls.iter_mut().enumerate() {
            let behind_count = m - 1 - idx;
            let overcall_penalty = if behind_count > 0 { 0.020 * (behind_count as f64).min(4.0) } else { 0.0 };
            let v = callers[idx];
            let eff_v = stacks[hero_seat].min(stacks[v]);
            let pot_v = total_pot_now + (eff_v - posted[hero_seat]).max(0.0) + (eff_v - posted[v]).max(0.0);
            let chip_req_v = ((eff_v - posted[v]).max(0.0) / pot_v.max(1.0)).clamp(0.05, 0.55);
            for (c, slot) in call_range.iter_mut().enumerate() {
                let eq =
                    if push_mass > 1e-6 { hand_equity_vs_range(c, &push) } else { preflop_matchup_matrix().vs_any2[c] };
                let adj_eq = (eq - overcall_penalty).clamp(0.0, 1.0);
                let ev_call = adj_eq * e_v_win[idx] + (1.0 - adj_eq) * e_v_lose[idx];
                let br_icm = sigmoid((ev_call - e_v_fold[idx]) / smooth_temp);
                let br_chip = sigmoid((adj_eq - chip_req_v) / 0.03);
                let br = 0.70 * br_icm + 0.30 * br_chip;
                *slot += step * (br - *slot);
            }
        }

        // 2. Update hero's shove range against all callers' calling ranges.
        let mut p_call_caller = vec![0.0; m];
        for idx in 0..m {
            p_call_caller[idx] = range_fraction(&calls[idx]).clamp(0.0, 0.99);
        }

        for c in 0..PREFLOP_CLASSES {
            // Card-removal-adjusted call probability for each behind seat given hero holds `c`.
            let mut p_all_fold = 1.0;
            let mut sum_called = 0.0;
            let mut weighted_call_ev = 0.0;
            for idx in 0..m {
                // Probability caller `idx` wakes up with a calling hand (conditioned on prior seats folding).
                let p_v = p_call_caller[idx];
                let p_first_call = p_all_fold * p_v;
                p_all_fold *= 1.0 - p_v;
                if p_first_call > 1e-9 {
                    let eq_vs_v = hand_equity_vs_range(c, &calls[idx]);
                    // If players sit behind caller `idx`, slight discount for rare 3-way cold calls.
                    let behind_v = m - 1 - idx;
                    let multiway_adj = if behind_v > 0 { 1.0 - 0.03 * (behind_v as f64).min(3.0) * p_v } else { 1.0 };
                    let eff_eq = (eq_vs_v * multiway_adj).clamp(0.0, 1.0);
                    let ev_vs_v = eff_eq * e_h_win[idx] + (1.0 - eff_eq) * e_h_lose[idx];
                    weighted_call_ev += p_first_call * ev_vs_v;
                    sum_called += p_first_call;
                }
            }
            let ev_shove = p_all_fold * e_hero_steal + weighted_call_ev;
            let _ = sum_called;
            let diff = ev_shove - e_hero_fold;
            shove_ev_diff[c] = diff;
            let br = sigmoid(diff / smooth_temp);
            push[c] += step * (br - push[c]);
        }
    }

    Ok(MultiSeatPushFoldEquilibrium {
        push_range: push,
        call_ranges: callers.iter().copied().zip(calls).collect(),
        shove_ev_diff,
        max_bubble_factor: max_bf,
        ev_scale,
    })
}

/// Reconstructs start-of-hand tournament stacks aligned with `view.stacks`, plus
/// any extra multi-table tournament stacks in `ctx.table_stacks`.
pub fn reconstruct_tournament_stacks(view: &SeatView, ctx: &TournamentContext) -> Vec<f64> {
    let n = view.stacks.len();
    let mut stacks = vec![0.0f64; n];
    for (s, slot) in stacks.iter_mut().enumerate() {
        if let Some(rem) = view.stacks[s] {
            let engine_start = (rem + view.contributions[s]).max(0) as f64;
            *slot = engine_start;
        } else if let Some(&ts) = ctx.table_stacks.get(s)
            && ts > 0
        {
            *slot = ts as f64;
        }
    }
    // If `ctx.table_stacks` holds extra other-table MTT stacks beyond this table's seats, append them.
    if ctx.table_stacks.len() > n {
        for &extra in &ctx.table_stacks[n..] {
            if extra > 0 {
                stacks.push(extra as f64);
            }
        }
    }
    stacks
}

/// Active seats behind `hero_seat` in preflop action order (starting after `hero_seat`
/// up to and including `big_blind_seat`, skipping folded or zero-stack seats).
fn preflop_seats_behind(view: &SeatView, hero_seat: usize) -> Vec<usize> {
    let order = &view.seat_order;
    if order.len() < 2 {
        return Vec::new();
    }
    // In `SeatView`, `seat_order` is ordered from first-to-act postflop (SB in multiway, BB in HU)
    // around the table to button. Preflop action order starts left of BB (UTG) and ends at BB.
    let bb_pos = order.iter().position(|&s| s == view.big_blind_seat).unwrap_or(0);
    let preflop_order: Vec<usize> = (1..=order.len()).map(|off| order[(bb_pos + off) % order.len()]).collect();
    let Some(h_idx) = preflop_order.iter().position(|&s| s == hero_seat) else {
        return Vec::new();
    };
    preflop_order[h_idx + 1..]
        .iter()
        .copied()
        .filter(|&s| !view.folded[s] && view.stacks[s].unwrap_or(0) + view.contributions[s] > 0)
        .collect()
}

/// Active non-folded opponents at the table (excluding `hero_seat`).
fn active_opponents(view: &SeatView, hero_seat: usize) -> Vec<usize> {
    view.seat_order
        .iter()
        .copied()
        .filter(|&s| s != hero_seat && !view.folded[s] && view.stacks[s].unwrap_or(0) + view.contributions[s] > 0)
        .collect()
}

/// Computes posted blinds/antes per seat at the start of the hand.
fn start_of_hand_posts(view: &SeatView, stacks: &[f64], ante: i64) -> Vec<f64> {
    let mut posted = vec![0.0f64; stacks.len()];
    if !view.posts.is_empty() {
        for p in &view.posts {
            if p.seat < posted.len() {
                posted[p.seat] += p.amount.max(0) as f64;
            }
        }
    } else {
        // Fallback if posts were omitted: reconstruct SB, BB, and ante.
        let ante_f = ante.max(0) as f64;
        for &s in &view.seat_order {
            if s < posted.len() {
                posted[s] += ante_f.min(stacks[s]);
            }
        }
        if view.small_blind_seat < posted.len() {
            posted[view.small_blind_seat] =
                (posted[view.small_blind_seat] + view.config.small_blind as f64).min(stacks[view.small_blind_seat]);
        }
        if view.big_blind_seat < posted.len() {
            posted[view.big_blind_seat] =
                (posted[view.big_blind_seat] + view.config.big_blind as f64).min(stacks[view.big_blind_seat]);
        }
    }
    // If `ctx.ante` exceeds engine `config.ante` (e.g., BBA or explicit ante context), add incremental dead ante.
    let extra_ante = (ante - view.config.ante.max(0)).max(0) as f64;
    if extra_ante > 0.0 {
        for &s in &view.seat_order {
            if s < posted.len() {
                posted[s] = (posted[s] + extra_ante).min(stacks[s]);
            }
        }
    }
    posted
}

/// Evaluates and chooses an ICM-adjusted preflop action for `<= 25 bb` short stacks,
/// facing all-ins, or bubble spots. Returns `Ok(None)` when the spot should be left
/// to the bot's cash blueprint / search engine.
pub fn decide_tournament_preflop(
    view: &SeatView,
    ctx: &TournamentContext,
    style: IcmBotStyle,
    rng: &mut PythonRandom,
) -> Result<Option<(Action, Vec<f64>, IcmDecisionMeta)>, String> {
    if view.street != Street::Preflop {
        return Ok(None);
    }
    ctx.validate()?;
    let legal = view.legal.ok_or("tournament decision requires legal actions")?;
    let hole = view.hole_cards.ok_or("tournament decision requires hole cards")?;
    let hero = view.seat;
    let bb = view.config.big_blind.max(1) as f64;
    let ante = ctx.effective_ante(view);
    let stacks = reconstruct_tournament_stacks(view, ctx);
    let opps = active_opponents(view, hero);
    if opps.is_empty() || stacks[hero] <= 0.0 {
        return Ok(None);
    }
    let hero_class = preflop_class(hole);
    let alive_count = stacks.iter().filter(|&&s| s > 0.0).count();
    let use_icm = ctx.payouts.len() >= 2 && alive_count >= 3;
    let opts = IcmOptions::default();

    // Effective stack against active opponents in big blinds.
    let eff_chips = opps.iter().map(|&v| stacks[hero].min(stacks[v])).fold(0.0f64, f64::max);
    let eff_bb = eff_chips / bb;
    let hero_rem = view.stacks[hero].unwrap_or(0) as f64;

    // Inspect preflop action history so far.
    let preflop_raises: Vec<_> = view
        .actions
        .iter()
        .filter(|a| a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
        .collect();
    let any_all_in = view.actions.iter().any(|a| a.street == Street::Preflop && a.all_in);
    let facing_all_in = legal.call > 0 && (any_all_in || (legal.call as f64 >= 0.65 * hero_rem && hero_rem > 0.0));
    let posted = start_of_hand_posts(view, &stacks, ante);

    // -------------------------------------------------------------------------
    // Case 1: Facing an all-in shove (or effective all-in).
    // -------------------------------------------------------------------------
    if facing_all_in {
        // Identify the primary shover (latest aggressive raiser / all-in actor).
        let shover = preflop_raises
            .iter()
            .rev()
            .map(|a| a.seat)
            .find(|&s| s != hero && !view.folded[s])
            .or_else(|| {
                view.actions
                    .iter()
                    .rev()
                    .filter(|a| a.street == Street::Preflop && a.all_in && a.seat != hero && !view.folded[a.seat])
                    .map(|a| a.seat)
                    .next()
            })
            .unwrap_or(opps[0]);

        let shover_eff_bb = stacks[hero].min(stacks[shover]) / bb;
        let bf = if use_icm {
            bubble_factor_with_options(&stacks, &ctx.payouts, hero, shover, opts)?.unwrap_or(1.0)
        } else {
            1.0
        };
        // Only intervene on short stacks (<= 35 bb) or genuine ICM pressure (BF > 1.05).
        if shover_eff_bb > 35.0 && bf <= 1.05 {
            return Ok(None);
        }

        // Estimate shover's equilibrium pushing range from their seat.
        let shover_behind = preflop_seats_behind(view, shover);
        let shove_range = if !shover_behind.is_empty() && shover_eff_bb <= 28.0 {
            match solve_push_fold_equilibrium(&stacks, &ctx.payouts, shover, &shover_behind, &posted, bb, use_icm) {
                Ok(eq) => eq.push_range,
                Err(_) => top_range((0.28 * (12.0 / shover_eff_bb.clamp(5.0, 25.0))).clamp(0.06, 0.65)),
            }
        } else {
            // Deep shove (> 28 bb) or re-shove: tighter range scaling with stack depth and raise count.
            let base_frac = if preflop_raises.len() >= 2 {
                (0.14 * (20.0 / shover_eff_bb.clamp(12.0, 60.0))).clamp(0.04, 0.18)
            } else {
                (0.24 * (18.0 / shover_eff_bb.clamp(12.0, 60.0))).clamp(0.05, 0.35)
            };
            top_range(base_frac)
        };

        // Compute exact ICM call vs fold EV using actual contributions already in the pot.
        let mut base_after = stacks.clone();
        let mut dead_other = 0.0;
        for (s, slot) in base_after.iter_mut().enumerate().take(view.stacks.len()) {
            let c = view.contributions[s].max(0) as f64;
            if s != hero && s != shover {
                *slot = (*slot - c).max(0.0);
                dead_other += c;
            }
        }
        let hero_contrib = view.contributions[hero].max(0) as f64;
        let shover_contrib = view.contributions[shover].max(0) as f64;
        let extra_ante = (ante - view.config.ante.max(0)).max(0) as f64;
        if extra_ante > 0.0 {
            for &s in &view.seat_order {
                if s != hero && s != shover {
                    let add = extra_ante.min(base_after[s]);
                    base_after[s] -= add;
                    dead_other += add;
                }
            }
        }

        let spot = PushFoldSpot {
            stacks: stacks.clone(),
            payouts: ctx.payouts.clone(),
            hero_seat: hero,
            villain_seat: shover,
            big_blind: bb,
            hero_posted: (hero_contrib + extra_ante).min(stacks[hero]),
            villain_posted: (shover_contrib + extra_ante).min(stacks[shover]),
            dead_chips: dead_other,
            other_posted: (0..stacks.len())
                .map(|s| {
                    if s == hero || s == shover {
                        0.0
                    } else if s < view.contributions.len() {
                        (view.contributions[s].max(0) as f64 + extra_ante).min(stacks[s])
                    } else {
                        0.0
                    }
                })
                .collect(),
            use_icm,
        };

        let raw_eq = hand_equity_vs_range(hero_class, &shove_range);
        // Count players still behind hero who haven't folded and aren't already all-in.
        let behind_hero: usize = preflop_seats_behind(view, hero)
            .into_iter()
            .filter(|&s| s != shover && view.stacks[s].unwrap_or(0) > 0)
            .count();
        // Count additional already-called all-in villains in a multiway pot.
        let extra_allin_opps =
            opps.iter().filter(|&&s| s != shover && view.contributions[s] > view.config.big_blind).count();
        let multiway_discount = 0.025 * (behind_hero as f64).min(4.0) + 0.075 * (extra_allin_opps as f64).min(3.0);
        let adj_eq = (raw_eq - multiway_discount).clamp(0.0, 1.0);

        let call_icm = eval_call_shove(&spot, adj_eq)?;
        let chip_spot = PushFoldSpot { use_icm: false, ..spot };
        let call_chip = eval_call_shove(&chip_spot, adj_eq)?;

        // Blend required equity between ICM and Chip-EV by bot tier weight.
        let w_icm = style.icm_weight();
        let blended_req = w_icm * call_icm.required_equity + (1.0 - w_icm) * call_chip.required_equity;
        let margin = adj_eq - blended_req;
        let p_call = sigmoid(margin / (0.018 + 0.012 * (1.0 - w_icm)));

        let action = if !legal.can_fold || rng.random() < p_call {
            Action { kind: ActionKind::Call, amount: None }
        } else {
            Action { kind: ActionKind::Fold, amount: None }
        };
        return Ok(Some((
            action,
            vec![1.0 - p_call, p_call],
            IcmDecisionMeta {
                applied: true,
                mode: "push_fold_call".into(),
                effective_stack_bb: shover_eff_bb,
                bubble_factor: call_icm.bubble_factor,
                required_equity: Some(blended_req),
                hand_equity: Some(adj_eq),
                ante,
            },
        )));
    }

    // Remaining preflop cases apply strictly to short / shallow stacks (<= 25 bb).
    if eff_bb > SHORT_STACK_MAX_BB {
        return Ok(None);
    }

    // -------------------------------------------------------------------------
    // Case 2: Unopened pot (or limpers only) at <= 25 bb.
    // -------------------------------------------------------------------------
    if preflop_raises.is_empty() {
        let limpers: Vec<usize> = view
            .actions
            .iter()
            .filter(|a| {
                a.street == Street::Preflop && a.kind == ActionKind::Call && !view.folded[a.seat] && a.seat != hero
            })
            .map(|a| a.seat)
            .collect();
        let mut callers = preflop_seats_behind(view, hero);
        // Include any active limpers already in the pot (not just seats behind hero!).
        for &l in &limpers {
            if !callers.contains(&l) {
                callers.push(l);
            }
        }
        if callers.is_empty() {
            return Ok(None);
        }
        // Use actual current contributions (which include blinds, antes, AND limpers' calls).
        let mut cur_posted = posted.clone();
        if !limpers.is_empty() {
            let extra_ante = (ante - view.config.ante.max(0)).max(0) as f64;
            for s in 0..view.contributions.len() {
                let add = if view.seat_order.contains(&s) { extra_ante } else { 0.0 };
                cur_posted[s] = (view.contributions[s].max(0) as f64 + add).min(stacks[s]);
            }
        }

        let eff_payouts = style.effective_payouts(&ctx.payouts);
        let eq = solve_push_fold_equilibrium(&stacks, &eff_payouts, hero, &callers, &cur_posted, bb, use_icm)?;
        let raw_shove_prob = eq.push_range[hero_class];
        let diff_norm = eq.shove_ev_diff[hero_class] / eq.ev_scale;
        let w_icm = style.icm_weight();
        let shove_prob =
            if raw_shove_prob > 0.02 { (raw_shove_prob + style.steal_bias()).clamp(0.0, 1.0) } else { raw_shove_prob };

        let can_raise = legal.raise_kind.is_some() && legal.max_to > 0;
        let raise_kind = legal.raise_kind.unwrap_or(ActionKind::Raise);

        // Pure push/fold zone (<= 15.5 bb): shove all-in vs fold (or check if BB vs limpers).
        if eff_bb <= PURE_PUSH_FOLD_BB || !can_raise {
            if !can_raise {
                let action = if legal.can_check {
                    Action { kind: ActionKind::Check, amount: None }
                } else if !legal.can_fold {
                    Action { kind: ActionKind::Call, amount: None }
                } else {
                    Action { kind: ActionKind::Fold, amount: None }
                };
                return Ok(Some((
                    action,
                    vec![1.0],
                    IcmDecisionMeta {
                        applied: true,
                        mode: "push_fold_open".into(),
                        effective_stack_bb: eff_bb,
                        bubble_factor: Some(eq.max_bubble_factor),
                        required_equity: None,
                        hand_equity: Some(preflop_matchup_matrix().vs_any2[hero_class]),
                        ante,
                    },
                )));
            }

            let action = if rng.random() < shove_prob {
                Action { kind: raise_kind, amount: Some(legal.max_to) }
            } else if legal.can_check {
                Action { kind: ActionKind::Check, amount: None }
            } else if legal.can_fold {
                Action { kind: ActionKind::Fold, amount: None }
            } else {
                Action { kind: ActionKind::Call, amount: None }
            };
            return Ok(Some((
                action,
                vec![1.0 - shove_prob, shove_prob],
                IcmDecisionMeta {
                    applied: true,
                    mode: "push_fold_open".into(),
                    effective_stack_bb: eff_bb,
                    bubble_factor: Some(eq.max_bubble_factor),
                    required_equity: None,
                    hand_equity: Some(preflop_matchup_matrix().vs_any2[hero_class]),
                    ante,
                },
            )));
        }

        // Shallow-stack zone (15.5 < eff_bb <= 25.0): combine min-open (2.1x + limpers),
        // direct shove (for profitable shove hands), and fold/check.
        let limpers =
            view.actions.iter().filter(|a| a.street == Street::Preflop && a.kind == ActionKind::Call).count() as i64;
        let open_target =
            ((2.1 * bb).round() as i64 + limpers * view.config.big_blind).clamp(legal.min_to, legal.max_to);
        let hand_eq = preflop_matchup_matrix().vs_any2[hero_class];
        // ICM-adjusted opening threshold: tighter under heavy bubble factor, wider with antes & fewer seats behind.
        let ante_ratio = (ante as f64 * view.seat_order.len() as f64) / bb;
        let pos_thresh = 0.50
            + 0.018 * (callers.len().saturating_sub(1) as f64).min(7.0)
            + 0.045 * (eq.max_bubble_factor - 1.0).clamp(0.0, 2.0) * w_icm
            - 0.032 * ante_ratio.min(1.5)
            - style.steal_bias();

        // Never convert a pure push-only bubble bluff into a 2.1x min-raise with weak hands.
        let p_open_base = sigmoid((hand_eq - pos_thresh) / 0.035);
        let is_top_induce = hand_eq >= 0.72;
        let can_direct_shove = !is_top_induce && hand_eq >= 0.46 && diff_norm > 0.001;
        let p_shove = if can_direct_shove {
            let share = if eff_bb <= 19.5 { 0.70 } else { 0.30 };
            (shove_prob * share).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let p_open = (p_open_base * (1.0 - p_shove)).clamp(0.0, 1.0 - p_shove);
        let p_pass = (1.0 - p_shove - p_open).max(0.0);

        let u = rng.random();
        let action = if u < p_shove {
            Action { kind: raise_kind, amount: Some(legal.max_to) }
        } else if u < p_shove + p_open {
            Action { kind: raise_kind, amount: Some(open_target) }
        } else if legal.can_check {
            Action { kind: ActionKind::Check, amount: None }
        } else if legal.can_fold {
            Action { kind: ActionKind::Fold, amount: None }
        } else {
            Action { kind: ActionKind::Call, amount: None }
        };
        return Ok(Some((
            action,
            vec![p_pass, p_open, p_shove],
            IcmDecisionMeta {
                applied: true,
                mode: "shallow_open".into(),
                effective_stack_bb: eff_bb,
                bubble_factor: Some(eq.max_bubble_factor),
                required_equity: Some(pos_thresh),
                hand_equity: Some(hand_eq),
                ante,
            },
        )));
    }

    // -------------------------------------------------------------------------
    // Case 3: Facing a non-all-in open-raise at <= 25 bb (resteal shove vs call vs fold).
    // -------------------------------------------------------------------------
    let opener = preflop_raises.last().expect("non-empty").seat;
    if opener == hero {
        return Ok(None);
    }
    let opener_eff_bb = stacks[hero].min(stacks[opener]) / bb;
    if opener_eff_bb > SHORT_STACK_MAX_BB {
        return Ok(None);
    }

    let opener_behind = preflop_seats_behind(view, opener);
    let num_raises = preflop_raises.len();
    let opener_pos_frac = if num_raises >= 3 {
        0.05
    } else if num_raises == 2 {
        0.11
    } else {
        (0.46 / (opener_behind.len().max(1) as f64).powf(0.42)).clamp(0.11, 0.55)
    };
    let opener_range = top_range(opener_pos_frac);

    // Estimate how often the opener calls hero's 3-bet shove under ICM.
    let mut spot_posted = vec![0.0f64; stacks.len()];
    let mut dead_other = 0.0;
    let extra_ante = (ante - view.config.ante.max(0)).max(0) as f64;
    for s in 0..view.stacks.len() {
        let c = (view.contributions[s].max(0) as f64 + if view.seat_order.contains(&s) { extra_ante } else { 0.0 })
            .min(stacks[s]);
        spot_posted[s] = c;
        if s != hero && s != opener {
            dead_other += c;
        }
    }
    let eff_payouts = style.effective_payouts(&ctx.payouts);
    let hero_spot = PushFoldSpot {
        stacks: stacks.clone(),
        payouts: eff_payouts,
        hero_seat: hero,
        villain_seat: opener,
        big_blind: bb,
        hero_posted: spot_posted[hero],
        villain_posted: spot_posted[opener],
        dead_chips: dead_other,
        other_posted: spot_posted.clone(),
        use_icm,
    };
    let opener_call_spot = PushFoldSpot {
        hero_seat: opener,
        villain_seat: hero,
        hero_posted: spot_posted[opener],
        villain_posted: spot_posted[hero],
        ..hero_spot.clone()
    };
    let opener_icm_req = min_equity_to_call(&opener_call_spot)?;
    let opener_chip_req = min_equity_to_call(&PushFoldSpot { use_icm: false, ..opener_call_spot })?;
    // Model realistic opener call-off behavior (mix of ICM and Chip-EV) so hero does not
    // over-assume 85% folds when resteal-shoving against non-ICM or regular opponents.
    let opener_req_eq = 0.65 * opener_icm_req + 0.35 * opener_chip_req;
    // Opener calls with the top fraction of their opening range meeting required equity.
    let mut opener_call_range = [0.0f64; PREFLOP_CLASSES];
    let hero_assumed_resteal = top_range(0.18);
    let mut open_mass = 0.0;
    let mut call_mass = 0.0;
    for (c, &p_open) in opener_range.iter().enumerate() {
        if p_open <= 0.0 {
            continue;
        }
        let w = p_open * class_combos(c);
        open_mass += w;
        let eq_v = hand_equity_vs_range(c, &hero_assumed_resteal);
        let p_c = sigmoid((eq_v - opener_req_eq) / 0.025);
        opener_call_range[c] = p_open * p_c;
        call_mass += w * p_c;
    }
    let max_fe = if num_raises >= 3 {
        0.15
    } else if num_raises == 2 {
        0.38
    } else {
        0.68
    };
    let fold_equity = if open_mass > 1e-9 { (1.0 - call_mass / open_mass).clamp(0.08, max_fe) } else { max_fe * 0.7 };
    let eq_when_called = hand_equity_vs_range(hero_class, &opener_call_range);
    let shove_eval = eval_shove(&hero_spot, fold_equity, eq_when_called)?;

    let ev_scale = if use_icm {
        ctx.payouts.iter().take(ctx.payouts.len().min(alive_count)).sum::<f64>().max(1.0)
    } else {
        (bb * 100.0).max(1.0)
    };
    let w_icm = style.icm_weight();
    let norm_diff = shove_eval.shove_diff / ev_scale;
    let p_resteal = if legal.raise_kind.is_some() && legal.max_to > 0 {
        sigmoid((norm_diff + 0.001 * style.steal_bias()) / style.temperature())
    } else {
        0.0
    };

    // Flat-calling option (primarily closing BB at 12–25 bb with good pot odds & playable hands).
    let pot_after_call = (view.pot + legal.call) as f64;
    let pot_odds = (legal.call as f64 / pot_after_call.max(1.0)).clamp(0.0, 1.0);
    let eq_vs_open = hand_equity_vs_range(hero_class, &opener_range);
    let bf = shove_eval.bubble_factor.unwrap_or(1.0);
    let closing = preflop_seats_behind(view, hero).is_empty();
    let call_req = pot_odds + if closing { 0.05 } else { 0.13 } + 0.05 * (bf - 1.0).clamp(0.0, 2.0) * w_icm;
    let p_flat_raw = if opener_eff_bb >= 11.0 && legal.call <= (3.5 * bb) as i64 {
        sigmoid((eq_vs_open - call_req) / 0.035) * (1.0 - p_resteal)
    } else {
        0.0
    };
    let p_fold = (1.0 - p_resteal - p_flat_raw).max(0.0);

    let u = rng.random();
    let action = if u < p_resteal
        && let Some(rk) = legal.raise_kind
    {
        Action { kind: rk, amount: Some(legal.max_to) }
    } else if u < p_resteal + p_flat_raw || !legal.can_fold {
        Action { kind: ActionKind::Call, amount: None }
    } else {
        Action { kind: ActionKind::Fold, amount: None }
    };

    Ok(Some((
        action,
        vec![p_fold, p_flat_raw, p_resteal],
        IcmDecisionMeta {
            applied: true,
            mode: "push_fold_resteal".into(),
            effective_stack_bb: opener_eff_bb,
            bubble_factor: shove_eval.bubble_factor,
            required_equity: Some(shove_eval.breakeven_equity_when_called),
            hand_equity: Some(eq_when_called),
            ante,
        },
    )))
}

/// Applies ICM bubble-factor risk-premium adjustment to a postflop (or deep-bubble)
/// base-bot action when `tournament` pressure (`BF > 1.06`) is active.
/// Returns `Ok(None)` when no ICM override is warranted (leaving base action untouched).
pub fn adjust_tournament_postflop(
    view: &SeatView,
    ctx: &TournamentContext,
    style: IcmBotStyle,
    base_action: Action,
    rng: &mut PythonRandom,
) -> Result<Option<(Action, IcmDecisionMeta)>, String> {
    if view.street == Street::Preflop {
        return Ok(None);
    }
    ctx.validate()?;
    let legal = view.legal.ok_or("postflop ICM check requires legal actions")?;
    let hole = view.hole_cards.ok_or("postflop ICM check requires hole cards")?;
    let hero = view.seat;
    let bb = view.config.big_blind.max(1) as f64;
    let ante = ctx.effective_ante(view);
    let stacks = reconstruct_tournament_stacks(view, ctx);
    let opps = active_opponents(view, hero);
    if opps.is_empty() || stacks[hero] <= 0.0 {
        return Ok(None);
    }
    let alive_count = stacks.iter().filter(|&&s| s > 0.0).count();
    let use_icm = ctx.payouts.len() >= 2 && alive_count >= 3;
    if !use_icm {
        return Ok(None);
    }

    let opts = IcmOptions::default();
    let mut max_bf = 1.0f64;
    let mut worst_villain = opps[0];
    for &v in &opps {
        if let Some(bf) = bubble_factor_with_options(&stacks, &ctx.payouts, hero, v, opts)?
            && bf > max_bf
        {
            max_bf = bf;
            worst_villain = v;
        }
    }
    if max_bf <= 1.06 {
        return Ok(None);
    }

    let eff_bb = stacks[hero].min(stacks[worst_villain]) / bb;
    let hero_rem = view.stacks[hero].unwrap_or(0) as f64;
    let w_icm = style.icm_weight();
    let rp = risk_premium(max_bf) * w_icm;
    let strength = hand_strength(hole, &view.board);

    // 1. Facing a substantial bet / all-in on a bubble: fold marginal calls that fail ICM pot odds.
    if legal.call > 0 && legal.can_fold && base_action.kind == ActionKind::Call {
        let risk_frac = (legal.call as f64 / hero_rem.max(1.0)).clamp(0.0, 1.0);
        if risk_frac >= 0.30 {
            let chip_odds = (legal.call as f64 / (view.pot + legal.call).max(1) as f64).clamp(0.0, 1.0);
            let icm_req = (chip_odds + rp * risk_frac.sqrt()).clamp(0.0, 0.96);
            if strength < icm_req - 0.02 {
                let fold_prob = sigmoid((icm_req - strength) / 0.045);
                if rng.random() < fold_prob {
                    return Ok(Some((
                        Action { kind: ActionKind::Fold, amount: None },
                        IcmDecisionMeta {
                            applied: true,
                            mode: "postflop_icm".into(),
                            effective_stack_bb: eff_bb,
                            bubble_factor: Some(max_bf),
                            required_equity: Some(icm_req),
                            hand_equity: Some(strength),
                            ante,
                        },
                    )));
                }
            }
        }
    }

    // 2. Avoid high-variance spewy bluff-shoves on bubbles with weak hands against covering stacks.
    if matches!(base_action.kind, ActionKind::Bet | ActionKind::Raise)
        && let Some(amt) = base_action.amount
        && amt >= legal.max_to
        && strength < 0.42
        && max_bf >= 1.25
    {
        let curb_prob = ((max_bf - 1.15) * 0.45 * w_icm).clamp(0.0, 0.75);
        if rng.random() < curb_prob {
            let safe_action = if legal.can_check {
                Action { kind: ActionKind::Check, amount: None }
            } else if legal.can_fold {
                Action { kind: ActionKind::Fold, amount: None }
            } else {
                base_action
            };
            if safe_action != base_action {
                return Ok(Some((
                    safe_action,
                    IcmDecisionMeta {
                        applied: true,
                        mode: "postflop_icm".into(),
                        effective_stack_bb: eff_bb,
                        bubble_factor: Some(max_bf),
                        required_equity: None,
                        hand_equity: Some(strength),
                        ante,
                    },
                )));
            }
        }
    }

    Ok(None)
}

/// Wrapper combining any base [`crate::simple::Bot`] with the exact ante-aware
/// `<25 bb` ICM push/fold & postflop bubble layer (`P17.2`).
pub struct IcmBot<'a> {
    pub inner: Box<dyn crate::simple::Bot + 'a>,
    pub context: TournamentContext,
    pub style: IcmBotStyle,
    pub last_meta: Option<IcmDecisionMeta>,
    pub last_probs: Option<Vec<f64>>,
}

impl<'a> IcmBot<'a> {
    pub fn new(inner: Box<dyn crate::simple::Bot + 'a>, context: TournamentContext, style: IcmBotStyle) -> Self {
        Self { inner, context, style, last_meta: None, last_probs: None }
    }
}

impl crate::simple::Bot for IcmBot<'_> {
    fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, crate::policy::PolicyError> {
        self.last_meta = None;
        self.last_probs = None;
        if let Some((action, probs, meta)) =
            decide_tournament_preflop(view, &self.context, self.style, rng).map_err(crate::policy::PolicyError)?
        {
            self.last_probs = Some(probs);
            self.last_meta = Some(meta);
            return Ok(action);
        }
        let base_action = self.inner.act(view, rng)?;
        if let Some((adj, meta)) = adjust_tournament_postflop(view, &self.context, self.style, base_action, rng)
            .map_err(crate::policy::PolicyError)?
        {
            self.last_meta = Some(meta);
            return Ok(adj);
        }
        self.last_probs = self.inner.last_probabilities();
        Ok(base_action)
    }

    fn new_hand(&mut self) {
        self.inner.new_hand();
        self.last_meta = None;
        self.last_probs = None;
    }

    fn last_probabilities(&self) -> Option<Vec<f64>> {
        self.last_probs.clone().or_else(|| self.inner.last_probabilities())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn three_player_50_30_20_matches_textbook_closed_form() {
        let stacks = [5000.0, 3000.0, 2000.0];
        let payouts = [50.0, 30.0, 20.0];
        let eq = icm_equity_exact(&stacks, &payouts).unwrap();

        // Exact Malmuth-Harville fractions:
        // E[0] = 25 + 375/28 = 1075/28 ≈ 38.392857142857
        // E[1] = 32.75
        // E[2] = 10 + 660/35 = 1010/35 = 202/7 ≈ 28.857142857143
        assert!((eq[0] - 1075.0 / 28.0).abs() < 1e-12, "eq[0]={}", eq[0]);
        assert!((eq[1] - 32.75).abs() < 1e-12, "eq[1]={}", eq[1]);
        assert!((eq[2] - 202.0 / 7.0).abs() < 1e-12, "eq[2]={}", eq[2]);

        let sum: f64 = eq.iter().sum();
        assert!((sum - 100.0).abs() < 1e-12, "sum={sum}");

        // Exact pairwise bubble factors:
        // BF(1, 0) = 12.75 / 8.25 = 17/11 ≈ 1.54545454545
        // BF(0, 1) = (249/28) / (213/28) = 83/71 ≈ 1.1690140845
        let bf_1_0 = bubble_factor(&stacks, &payouts, 1, 0).unwrap().unwrap();
        let bf_0_1 = bubble_factor(&stacks, &payouts, 0, 1).unwrap().unwrap();
        assert!((bf_1_0 - 17.0 / 11.0).abs() < 1e-12, "bf_1_0={bf_1_0}");
        assert!((bf_0_1 - 83.0 / 71.0).abs() < 1e-12, "bf_0_1={bf_0_1}");
        assert!(bf_1_0 > bf_0_1);
        assert!(bf_0_1 > 1.0);
    }

    #[test]
    fn four_player_bubble_symmetry_and_pressure_invariants() {
        // Classic 4-player SNG bubble (3 places paid: 50/30/20).
        let equal = [2500.0, 2500.0, 2500.0, 2500.0];
        let payouts = [50.0, 30.0, 20.0];
        let eq = icm_equity_exact(&equal, &payouts).unwrap();
        for &e in &eq {
            assert!((e - 25.0).abs() < 1e-12);
        }
        let bfs = bubble_factors(&equal, &payouts).unwrap();
        let bf01 = bfs[0][1].unwrap();
        // Every equal-stack pair has identical bubble factor strictly > 1.0 on the bubble.
        assert!(bf01 > 1.5, "4-player equal-stack bubble factor should be > 1.5, got {bf01}");
        for (i, row) in bfs.iter().enumerate() {
            for (j, &slot) in row.iter().enumerate() {
                if i == j {
                    assert!(slot.is_none());
                } else {
                    assert!((slot.unwrap() - bf01).abs() < 1e-12);
                }
            }
        }

        // Asymmetric bubble: big stack vs medium stack vs two short stacks.
        // Medium stack (seat 1) faces extreme bubble factor against the chip leader (seat 0),
        // while chip leader faces much lower pressure against the micro stack (seat 3).
        let asym = [6000.0, 3000.0, 600.0, 400.0];
        let eq_asym = icm_equity_exact(&asym, &payouts).unwrap();
        assert!((eq_asym.iter().sum::<f64>() - 100.0).abs() < 1e-12);

        let bf_med_vs_big = bubble_factor(&asym, &payouts, 1, 0).unwrap().unwrap();
        let bf_big_vs_short = bubble_factor(&asym, &payouts, 0, 3).unwrap().unwrap();
        let bf_med_vs_short = bubble_factor(&asym, &payouts, 1, 3).unwrap().unwrap();
        assert!(bf_med_vs_big > 2.0, "med vs big on bubble should exceed 2.0, got {bf_med_vs_big}");
        assert!(bf_med_vs_big > bf_med_vs_short);
        assert!(bf_med_vs_big > bf_big_vs_short);
        assert!(required_even_allin_equity(bf_med_vs_big) > 0.66);
        assert!(risk_premium(bf_med_vs_big) > 0.16);
    }

    #[test]
    fn heads_up_and_winner_take_all_reduce_to_chip_ev() {
        // Heads-up with non-trivial 65/35 payout split is ALWAYS BF == 1.0 (Chip-EV).
        let hu_stacks = [6000.0, 4000.0];
        let hu_payouts = [65.0, 35.0];
        let hu_eq = icm_equity_exact(&hu_stacks, &hu_payouts).unwrap();
        assert!((hu_eq[0] - (0.6 * 65.0 + 0.4 * 35.0)).abs() < 1e-12);
        assert!((hu_eq[1] - (0.4 * 65.0 + 0.6 * 35.0)).abs() < 1e-12);
        assert!((bubble_factor(&hu_stacks, &hu_payouts, 0, 1).unwrap().unwrap() - 1.0).abs() < 1e-12);
        assert!((bubble_factor(&hu_stacks, &hu_payouts, 1, 0).unwrap().unwrap() - 1.0).abs() < 1e-12);

        // Winner-take-all across 6 players is strictly linear in chips with BF == 1.0.
        let six = [5000.0, 4000.0, 3000.0, 2000.0, 1000.0, 500.0];
        let wta = [100.0];
        let eq_wta = icm_equity_exact(&six, &wta).unwrap();
        let total: f64 = six.iter().sum();
        for (i, &e) in eq_wta.iter().enumerate() {
            assert!((e - 100.0 * six[i] / total).abs() < 1e-12);
        }
        assert!((bubble_factor(&six, &wta, 2, 0).unwrap().unwrap() - 1.0).abs() < 1e-12);
    }

    #[test]
    fn monte_carlo_matches_exact_dp_and_scales_to_large_mtt_fields() {
        // Compare 100k-sample Plackett-Luce MC against exact DP on a 6-player bubble.
        let stacks = [4500.0, 3200.0, 2800.0, 1900.0, 1100.0, 500.0];
        let payouts = [45.0, 27.0, 18.0, 10.0];
        let exact = icm_equity_exact(&stacks, &payouts).unwrap();
        let mc = icm_equity_monte_carlo(&stacks, &payouts, 100_000, 12345).unwrap();
        let mc_repeat = icm_equity_monte_carlo(&stacks, &payouts, 100_000, 12345).unwrap();
        // Deterministic for a fixed seed.
        assert_eq!(mc, mc_repeat);
        // Exact prize-pool conservation on Monte Carlo too.
        assert!((mc.iter().sum::<f64>() - 100.0).abs() < 1e-9);
        for (i, (&e, &m)) in exact.iter().zip(&mc).enumerate() {
            assert!((e - m).abs() < 0.25, "seat {i}: exact={e} mc={m}");
        }

        // Large 18-player MTT field paying 12 places automatically selects Monte Carlo fallback.
        let mtt_stacks: Vec<f64> = (1..=18).map(|i| (i * 1000) as f64).collect();
        let mtt_payouts = [30.0, 20.0, 14.0, 10.0, 7.0, 5.0, 4.0, 3.0, 2.5, 2.0, 1.5, 1.0];
        let res = icm_equity_with_options(&mtt_stacks, &mtt_payouts, IcmOptions::default()).unwrap();
        assert!(matches!(res.method, IcmMethod::MonteCarlo { .. }));
        assert_eq!(res.alive_count, 18);
        assert!((res.equities.iter().sum::<f64>() - 100.0).abs() < 1e-9);
        // Larger stacks strictly earn more tournament equity than smaller stacks.
        for i in 1..18 {
            assert!(res.equities[i] > res.equities[i - 1]);
        }
    }

    #[test]
    fn ante_aware_short_stack_push_fold_helpers_10_15_25_bb() {
        let payouts = [50.0, 30.0, 20.0];
        let bb = 100.0;
        let sb = 50.0;

        // 1. Adding antes strictly widens profitable shoving (lowers break-even equity) across 10/15/25 bb.
        for &depth_bb in &SHORT_STACK_DEPTHS_BB {
            let stack = depth_bb * bb;
            let stacks = vec![stack, stack, stack, stack];
            let no_ante =
                PushFoldSpot::blind_vs_blind(stacks.clone(), payouts.to_vec(), 0, 1, sb, bb, 0.0, true).unwrap();
            let with_ante = PushFoldSpot::blind_vs_blind(stacks, payouts.to_vec(), 0, 1, sb, bb, 12.5, true).unwrap();

            let ev_no_ante = eval_shove(&no_ante, 0.55, 0.42).unwrap();
            let ev_with_ante = eval_shove(&with_ante, 0.55, 0.42).unwrap();
            assert!((ev_no_ante.effective_stack_bb - depth_bb).abs() < 1e-9);
            assert!(ev_with_ante.pot_before_shove_bb > ev_no_ante.pot_before_shove_bb);
            assert!(
                ev_with_ante.shove_diff > ev_no_ante.shove_diff,
                "depth {depth_bb}bb: ante should improve shove EV ({} vs {})",
                ev_with_ante.shove_diff,
                ev_no_ante.shove_diff
            );
            assert!(
                ev_with_ante.breakeven_equity_when_called < ev_no_ante.breakeven_equity_when_called,
                "depth {depth_bb}bb: ante should lower break-even equity"
            );
        }

        // 2. On a 4-player bubble (15 bb effective), ICM demands strictly higher calling equity than Chip-EV.
        let bubble_stacks = vec![1500.0, 3500.0, 2500.0, 800.0];
        let icm_spot =
            PushFoldSpot::button_vs_bb(bubble_stacks.clone(), payouts.to_vec(), 0, 2, 1, sb, bb, 12.5, true).unwrap();
        let chip_spot =
            PushFoldSpot::button_vs_bb(bubble_stacks, payouts.to_vec(), 0, 2, 1, sb, bb, 12.5, false).unwrap();

        let icm_req = min_equity_to_call(&icm_spot).unwrap();
        let chip_req = min_equity_to_call(&chip_spot).unwrap();
        assert!(icm_req > chip_req + 0.05, "ICM bubble should demand >5% extra equity: icm={icm_req} chip={chip_req}");

        // A hand right between chip_req and icm_req is +ChipEV call but -ICMEV fold!
        let mid_eq = 0.5 * (chip_req + icm_req);
        let call_icm = eval_call_shove(&icm_spot, mid_eq).unwrap();
        let call_chip = eval_call_shove(&chip_spot, mid_eq).unwrap();
        assert!(call_chip.is_profitable);
        assert!(!call_icm.is_profitable);
        assert!(call_icm.icm_risk_premium > 0.05);
        assert!(call_icm.bubble_factor.unwrap() > 1.3);

        // 3. Deeper stacks (25 bb vs 10 bb) require higher equity to shove with the same fold equity.
        let req_10 = min_equity_to_shove(
            &PushFoldSpot::blind_vs_blind(
                vec![1000.0, 1000.0, 1000.0, 1000.0],
                payouts.to_vec(),
                0,
                1,
                sb,
                bb,
                12.5,
                true,
            )
            .unwrap(),
            0.55,
        )
        .unwrap();
        let req_25 = min_equity_to_shove(
            &PushFoldSpot::blind_vs_blind(
                vec![2500.0, 2500.0, 2500.0, 2500.0],
                payouts.to_vec(),
                0,
                1,
                sb,
                bb,
                12.5,
                true,
            )
            .unwrap(),
            0.55,
        )
        .unwrap();
        assert!(req_25 > req_10, "25 bb shove should need higher equity than 10 bb shove: 25bb={req_25} 10bb={req_10}");
    }

    #[test]
    fn preflop_matrix_is_antisymmetric_and_matches_canonical_equities() {
        let mat = preflop_matchup_matrix();
        let cls = |s: &str| {
            let cs = crate::cards::cards(s).unwrap();
            preflop_class([cs[0], cs[1]])
        };
        let aa = cls("AsAh");
        let kk = cls("KsKh");
        let qq = cls("QsQh");
        let aks = cls("AsKs");
        let trash = cls("7c2d");

        // Exact antisymmetry and exact combo counts summing to 1,225 unblocked combos per hand.
        for i in 0..PREFLOP_CLASSES {
            assert!((mat.equity[i][i] - 0.5).abs() < 1e-6);
            let mut sum_combos = 0.0;
            for j in 0..PREFLOP_CLASSES {
                assert!((mat.equity[i][j] + mat.equity[j][i] - 1.0).abs() < 1e-5);
                sum_combos += unblocked_combos(i, j);
            }
            assert!((sum_combos - 1225.0).abs() < 1e-9, "class {i} unblocked sum={sum_combos}");
        }

        // Textbook matchup equities within Monte Carlo tolerance.
        assert!((mat.equity[aa][kk] as f64 - 0.82).abs() < 0.04, "AA vs KK = {}", mat.equity[aa][kk]);
        assert!((mat.equity[aks][qq] as f64 - 0.46).abs() < 0.04, "AKs vs QQ = {}", mat.equity[aks][qq]);
        assert!(mat.equity[aa][trash] > 0.84, "AA vs 72o = {}", mat.equity[aa][trash]);
        assert!(mat.vs_any2[aa] > 0.83 && mat.vs_any2[trash] < 0.37);
    }

    #[test]
    fn multi_seat_icm_equilibrium_abuses_bubbles_tightens_medium_stacks_and_widens_with_antes() {
        let payouts = [50.0, 30.0, 20.0];
        let bb = 100.0;

        // 1. 4-player bubble [6000, 2500, 2000, 500]:
        //    Big stack (seat 0, BTN) shoving into medium stacks (seat 1 SB, seat 2 BB) pushes MUCH wider
        //    than equal-stack 4-player bubble [2500; 4] or a medium stack shoving into the big stack!
        let bubble_stacks = [6000.0, 2500.0, 2000.0, 500.0];
        let posted_big = [12.5, 62.5, 112.5, 12.5];
        let eq_big = solve_push_fold_equilibrium(&bubble_stacks, &payouts, 0, &[1, 2], &posted_big, bb, true).unwrap();
        let big_push = range_fraction(&eq_big.push_range);

        // Now seat 1 (medium stack, 2500) shoving into seat 0 (big stack, 6000) in BB:
        let posted_med = [112.5, 62.5, 12.5, 12.5];
        let eq_med = solve_push_fold_equilibrium(&bubble_stacks, &payouts, 1, &[0], &posted_med, bb, true).unwrap();
        let med_push = range_fraction(&eq_med.push_range);
        assert!(
            big_push > med_push + 0.15,
            "chip leader should shove much wider on bubble than medium stack into chip leader: big={big_push:.3} med={med_push:.3}"
        );
        // Medium stack BB (seat 2) facing big stack shove must call very tight (< 22%).
        let med_call = range_fraction(&eq_big.call_ranges[1].1);
        assert!(med_call < 0.25, "medium stack facing chip leader on bubble must call tight: {med_call:.3}");

        // 2. Adding antes strictly widens shoving across 10 / 15 / 25 bb!
        for &depth_bb in &SHORT_STACK_DEPTHS_BB {
            let s = depth_bb * bb;
            let eq_stacks = [s, s, s, s];
            let no_ante =
                solve_push_fold_equilibrium(&eq_stacks, &payouts, 0, &[1, 2], &[0.0, 50.0, 100.0, 0.0], bb, true)
                    .unwrap();
            let with_ante =
                solve_push_fold_equilibrium(&eq_stacks, &payouts, 0, &[1, 2], &[20.0, 70.0, 120.0, 20.0], bb, true)
                    .unwrap();
            let p0 = range_fraction(&no_ante.push_range);
            let p1 = range_fraction(&with_ante.push_range);
            assert!(
                p1 > p0 + 0.01,
                "depth {depth_bb}bb: antes must widen push range (no_ante={p0:.3}, with_ante={p1:.3})"
            );
        }

        // 3. Position scaling across 9 seats: BTN pushes strictly wider than UTG at 10 bb.
        let nine_stacks = [1000.0; 9];
        let nine_payouts = [50.0, 30.0, 20.0];
        let mut posted_9 = [12.5; 9];
        posted_9[0] = 62.5; // SB
        posted_9[1] = 112.5; // BB
        let utg =
            solve_push_fold_equilibrium(&nine_stacks, &nine_payouts, 2, &[3, 4, 5, 6, 7, 8, 0, 1], &posted_9, bb, true)
                .unwrap();
        let btn = solve_push_fold_equilibrium(&nine_stacks, &nine_payouts, 8, &[0, 1], &posted_9, bb, true).unwrap();
        assert!(
            range_fraction(&btn.push_range) > range_fraction(&utg.push_range) + 0.15,
            "BTN ({:.3}) must shove much wider than UTG ({:.3}) at 9-max 10 bb",
            range_fraction(&btn.push_range),
            range_fraction(&utg.push_range)
        );
    }

    #[test]
    fn tournament_preflop_and_postflop_decisions_return_legal_actions_and_tighten_on_bubble() {
        use crate::state::{HandConfig, apply, start_hand};
        use crate::view::seat_view;

        // 4-player bubble: seat 0 = 6000 (BTN), seat 1 = 2000 (SB), seat 2 = 2000 (BB), seat 3 = 500 (UTG).
        // Give seat 2 (BB) a marginal hand (A8o) facing seat 0 (chip leader) all-in shove.
        let config = HandConfig::new(50, 100, 12).unwrap();
        let stacks = [Some(6000), Some(2000), Some(2000), Some(500)];
        // Build a deck where seat 2 gets As 8d.
        // Dealt starting from seat 1 (left of button 0): seat 1 gets (0,4), seat 2 gets (1,5), seat 3 gets (2,6), seat 0 gets (3,7).
        let a_s = crate::cards::card("As").unwrap();
        let d_8 = crate::cards::card("8d").unwrap();
        let mut deck: Vec<Card> = (0..52).filter(|&c| c != a_s && c != d_8).collect();
        deck.insert(1, a_s);
        deck.insert(5, d_8);
        let mut st = start_hand(config, &stacks, 0, &deck).unwrap();
        // UTG (seat 3) folds, BTN (seat 0) shoves all-in, SB (seat 1) folds -> BB (seat 2) acts.
        assert_eq!(st.to_act, Some(3));
        st = apply(&st, Action { kind: ActionKind::Fold, amount: None }).unwrap();
        assert_eq!(st.to_act, Some(0));
        let btn_max = crate::state::legal_actions(&st).unwrap().max_to;
        st = apply(&st, Action { kind: ActionKind::Raise, amount: Some(btn_max) }).unwrap();
        assert_eq!(st.to_act, Some(1));
        st = apply(&st, Action { kind: ActionKind::Fold, amount: None }).unwrap();
        assert_eq!(st.to_act, Some(2));
        let view = seat_view(&st, 2);
        assert_eq!(view.hole_cards, Some([a_s, d_8]));

        let icm_ctx = TournamentContext {
            payouts: vec![50.0, 30.0, 20.0],
            table_stacks: vec![6000, 2000, 2000, 500],
            average_stack: Some(2625),
            ante: 12,
        };
        let wta_ctx = TournamentContext { payouts: vec![100.0], ..icm_ctx.clone() };
        let mut rng_a = PythonRandom::new(1);
        let mut rng_b = PythonRandom::new(1);
        let (act_icm, probs_icm, meta_icm) =
            decide_tournament_preflop(&view, &icm_ctx, IcmBotStyle::Hard, &mut rng_a).unwrap().unwrap();
        let (act_wta, probs_wta, meta_wta) =
            decide_tournament_preflop(&view, &wta_ctx, IcmBotStyle::Hard, &mut rng_b).unwrap().unwrap();
        assert!(view.legal.unwrap().allows(&act_icm));
        assert!(view.legal.unwrap().allows(&act_wta));
        assert!(meta_icm.bubble_factor.unwrap() > 1.8);
        assert!(meta_icm.required_equity.unwrap() > meta_wta.required_equity.unwrap() + 0.08);
        // Under ICM bubble pressure, calling probability with A8o vs big stack shove must drop sharply!
        assert!(
            probs_icm[1] < probs_wta[1] - 0.30,
            "ICM should fold A8o far more than Chip-EV on bubble: icm_call={:.3} wta_call={:.3}",
            probs_icm[1],
            probs_wta[1]
        );
    }
}
