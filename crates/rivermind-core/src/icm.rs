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

use serde::{Deserialize, Serialize};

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

        // 3 & 4. All-in showdown: both players risk up to `eff = min(start_h, start_v)` total.
        let eff = self.stacks[h].min(self.stacks[v]);
        let h_extra = (eff - self.hero_posted).max(0.0).min(base[h]);
        let v_extra = (eff - self.villain_posted).max(0.0).min(base[v]);
        let matched_pot = pot_now + h_extra + v_extra;

        let mut s_call_base = base;
        s_call_base[h] = (s_call_base[h] - h_extra).max(0.0);
        s_call_base[v] = (s_call_base[v] - v_extra).max(0.0);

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
}
