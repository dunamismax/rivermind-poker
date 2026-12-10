//! Range-level frequency spread and fitting algorithms for interactive node locking.
//!
//! Given a decision node's solved strategy (`prior`), per-combo reach weights, optional
//! per-action EVs and compatible opponent masses, and a target aggregate frequency vector
//! (over either the entire range or a selected subset of combos), this module computes a
//! valid action-major per-combo strategy distribution matching the target frequencies:
//!
//! - [`LockSpreadMode::Direct`] — assigns the target action frequencies directly to every
//!   selected combo.
//! - [`LockSpreadMode::Proportional`] — iterative proportional fitting (raking): multiplies
//!   each action by a common scale factor and renormalizes per combo so the solved strategy's
//!   relative hand shape is preserved while hitting the target aggregate frequencies.
//! - [`LockSpreadMode::LeastEvLoss`] — KL-regularized EV-optimal softmax fit: finds
//!   per-action Lagrange multipliers (EV prices) so combos that lose the least EV by switching
//!   move first while indifferent hands preserve their solved mixes.
//! - [`LockSpreadMode::LeastExploitable`] — best-response-guided minimax fit (executed via
//!   [`crate::query::SolutionView::fit_lock`]): runs iterative best-response dual updates
//!   against the opponent's exact max-exploit responses to minimize measured opponent
//!   exploitability subject to the target aggregate frequency constraint.
//!
//! # Attribution (Apache-2.0 §4)
//!
//! The iterative proportional fitting (`rake_to_target`) and KL-regularized least-EV-loss
//! softmax dual solver (`fit_least_loss`) algorithms are adapted from `MatthewPDingle/GTOpen`
//! at commit `5983432658429c3f7e63eff6b761b5cf194e59a3` (`crates/solver/src/fit.rs` and
//! `crates/solver/src/query.rs`), licensed under the Apache License, Version 2.0 (see
//! `licenses/GTOpen-Apache-2.0.txt`). Modified for this solver to operate over arbitrary combo
//! subsets, integrate with `engine::query::SolutionView`, and power best-response-guided
//! least-exploitable fitting.

use serde::{Deserialize, Serialize};

/// Quick-fit temperature as a fraction of the node's pot: hands whose EV gap between
/// actions is well below this keep their solved mix; larger EV gaps decide decisively.
pub const QUICK_TAU_POT: f64 = 0.0025;

/// Uniform floor mixed into the prior strategy before `fit_least_loss` so a combo that
/// originally had 0% frequency on an action can still be moved into it if its EV loss is
/// small.
const PRIOR_FLOOR: f64 = 0.02;

/// How a target aggregate frequency vector is spread across the selected combos at a node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LockSpreadMode {
    /// Set every selected combo directly to the target frequency vector.
    Direct,
    /// Iterative proportional fitting (scale existing combo frequencies proportionally).
    Proportional,
    /// Move the combos that lose the least immediate EV against the current profile.
    LeastEvLoss,
    /// Minimize the opponent's measured Max-Exploit Best Response gain while hitting target.
    LeastExploitable,
}

/// Validates and normalizes a per-action target frequency vector to sum to `1.0`.
pub fn normalize_target(freqs: &[f32], na: usize) -> Result<Vec<f32>, String> {
    if freqs.len() != na {
        return Err(format!("expected {na} action frequencies, got {}", freqs.len()));
    }
    if freqs.iter().any(|&x| !x.is_finite() || x < 0.0) {
        return Err("target frequencies must be finite and non-negative".to_string());
    }
    let sum: f64 = freqs.iter().map(|&x| x as f64).sum();
    if !sum.is_finite() || sum > 1e9 {
        return Err(format!("target frequencies sum to {sum:e}; expected values on a 0..1 scale"));
    }
    if sum <= 1e-9 {
        return Err("at least one target action frequency must be positive".to_string());
    }
    Ok(freqs.iter().map(|&x| (x as f64 / sum) as f32).collect())
}

/// Computes the reach-weighted aggregate action frequencies over `0..nh`.
/// If total reach is zero, falls back to an unweighted mean over combos.
pub fn aggregate_freqs(sigma: &[f32], na: usize, nh: usize, reach: &[f32]) -> Vec<f32> {
    if nh == 0 || na == 0 {
        return vec![0.0; na];
    }
    let total: f64 = reach.iter().take(nh).map(|&r| r.max(0.0) as f64).sum();
    if total > 1e-12 {
        (0..na)
            .map(|a| {
                let s: f64 = (0..nh).map(|i| reach[i].max(0.0) as f64 * sigma[a * nh + i] as f64).sum();
                (s / total) as f32
            })
            .collect()
    } else {
        (0..na).map(|a| (0..nh).map(|i| sigma[a * nh + i] as f64).sum::<f64>() as f32 / nh as f32).collect()
    }
}

/// Iterative proportional fitting (raking): scales action probabilities in `sigma`
/// (action-major `na * nh`) by per-action multipliers so that after per-combo
/// renormalization the reach-weighted aggregate matches `target`.
///
/// Zero-target actions are driven strictly to zero. Combos whose prior mass lies entirely
/// on zeroed actions receive `target` directly so forbidden actions never leak back in.
pub fn rake_to_target(sigma: &mut [f32], na: usize, nh: usize, reach: &[f32], target: &[f32]) {
    if nh == 0 || na == 0 {
        return;
    }
    let mut m = vec![0.0f64; na];
    for a in 0..na {
        if target[a] > 1e-9 {
            m[a] = 1.0;
        }
    }

    // If total reach is effectively zero, weight all combos uniformly so raking still works.
    let reach_sum: f64 = reach.iter().take(nh).map(|&r| r.max(0.0) as f64).sum();
    let uniform_fallback = reach_sum <= 1e-12;

    for i in 0..nh {
        let mut mass = 0.0f64;
        for a in 0..na {
            if target[a] > 1e-9 {
                mass += sigma[a * nh + i].max(0.0) as f64;
            }
        }
        if mass <= 1e-12 {
            for a in 0..na {
                sigma[a * nh + i] = target[a];
            }
        }
    }

    // Check if an action has positive target but zero prior mass across all weighted combos;
    // mix a tiny floor into all combos so IPF can lift it to target.
    for a in 0..na {
        if target[a] <= 1e-9 {
            continue;
        }
        let mut action_mass = 0.0f64;
        for i in 0..nh {
            let w = if uniform_fallback { 1.0 } else { reach[i].max(0.0) as f64 };
            action_mass += w * sigma[a * nh + i].max(0.0) as f64;
        }
        if action_mass <= 1e-12 {
            for i in 0..nh {
                let mut s = 0.0f64;
                for b in 0..na {
                    if target[b] > 1e-9 {
                        let v =
                            (1.0 - PRIOR_FLOOR) * sigma[b * nh + i].max(0.0) as f64 + PRIOR_FLOOR * target[b] as f64;
                        sigma[b * nh + i] = v as f32;
                        s += v;
                    } else {
                        sigma[b * nh + i] = 0.0;
                    }
                }
                if s > 1e-12 {
                    for b in 0..na {
                        sigma[b * nh + i] = (sigma[b * nh + i] as f64 / s) as f32;
                    }
                }
            }
        }
    }

    let mut agg = vec![0.0f64; na];
    for _ in 0..400 {
        agg.fill(0.0);
        let mut total = 0.0f64;
        for i in 0..nh {
            let w = if uniform_fallback { 1.0 } else { reach[i].max(0.0) as f64 };
            if w <= 0.0 {
                continue;
            }
            let mut denom = 0.0f64;
            for a in 0..na {
                denom += m[a] * sigma[a * nh + i].max(0.0) as f64;
            }
            if denom <= 1e-12 {
                continue;
            }
            total += w;
            for a in 0..na {
                agg[a] += w * m[a] * sigma[a * nh + i].max(0.0) as f64 / denom;
            }
        }
        if total <= 1e-12 {
            break;
        }
        let mut max_err = 0.0f64;
        for a in 0..na {
            if target[a] <= 1e-9 {
                continue;
            }
            let f = agg[a] / total;
            max_err = max_err.max((f - target[a] as f64).abs());
            if f > 1e-9 {
                m[a] *= target[a] as f64 / f;
            }
        }
        let msum: f64 = m.iter().sum();
        if msum > 1e-12 {
            let scale = na as f64 / msum;
            for val in &mut m {
                *val *= scale;
            }
        }
        if max_err < 1e-5 {
            break;
        }
    }

    for i in 0..nh {
        let mut s = 0.0f64;
        for a in 0..na {
            let v = m[a] * sigma[a * nh + i].max(0.0) as f64;
            sigma[a * nh + i] = v as f32;
            s += v;
        }
        if s > 1e-12 {
            for a in 0..na {
                sigma[a * nh + i] = (sigma[a * nh + i] as f64 / s) as f32;
            }
        } else {
            for a in 0..na {
                sigma[a * nh + i] = target[a];
            }
        }
    }
}

/// Least-EV-loss strategy at one node hitting `target` via KL-regularized softmax duality.
///
/// - `prior`: action-major prior strategy (`na * nh`).
/// - `evs`: action-major per-action EVs in chips (`na * nh`); non-finite entries denote
///   combos with zero compatible opponent mass.
/// - `valid`: card-removal-adjusted compatible opponent mass per combo (`nh`).
/// - `reach`: player's reach weight per combo (`nh`).
/// - `target`: normalized target aggregate frequencies (`na`), summing to 1.
/// - `tau`: softmax temperature in chips (typically [`QUICK_TAU_POT`] `* pot`).
///
/// Returns `(sigma, prices)` where `sigma` is the action-major strategy (`na * nh`) and
/// `prices` are the dual Lagrange multipliers per action.
#[allow(clippy::too_many_arguments)]
pub fn fit_least_loss(
    prior: &[f32],
    evs: &[f64],
    valid: &[f64],
    reach: &[f32],
    target: &[f32],
    tau: f64,
    na: usize,
    nh: usize,
) -> (Vec<f32>, Vec<f64>) {
    if nh == 0 || na == 0 {
        return (Vec::new(), vec![0.0; na]);
    }
    let active: Vec<bool> = target.iter().map(|&t| t > 1e-9).collect();
    let n_active = active.iter().filter(|&&a| a).count().max(1);
    let tau = tau.max(1e-9);

    let reach_sum: f64 = reach.iter().take(nh).map(|&r| r.max(0.0) as f64).sum();
    let uniform_fallback = reach_sum <= 1e-12;
    let eff_reach: Vec<f64> = (0..nh).map(|i| if uniform_fallback { 1.0 } else { reach[i].max(0.0) as f64 }).collect();
    let rsum: f64 = eff_reach.iter().sum();

    // Per-combo EV weight relative to the reach-weighted mean.
    let (mut wn, mut wd) = (0.0f64, 0.0f64);
    for i in 0..nh {
        if valid[i] > 0.0 {
            wn += eff_reach[i] * valid[i];
            wd += eff_reach[i];
        }
    }
    let wbar = if wd > 0.0 && wn > 0.0 { wn / wd } else { 1.0 };
    let w: Vec<f64> = (0..nh).map(|i| (valid[i] / wbar).max(1e-6)).collect();

    // Log base weights: log(prior_floored) + (ev - best_ev) / tau.
    let mut lb = vec![f64::NEG_INFINITY; na * nh];
    for i in 0..nh {
        let mut best = f64::NEG_INFINITY;
        for a in 0..na {
            if active[a] && evs[a * nh + i].is_finite() {
                best = best.max(evs[a * nh + i]);
            }
        }
        let mut psum = 0.0f64;
        for a in 0..na {
            if active[a] {
                psum += prior[a * nh + i].max(0.0) as f64;
            }
        }
        for a in 0..na {
            if !active[a] {
                continue;
            }
            let p = if psum > 1e-12 { prior[a * nh + i].max(0.0) as f64 / psum } else { 1.0 / n_active as f64 };
            let p = (1.0 - PRIOR_FLOOR) * p + PRIOR_FLOOR / n_active as f64;
            let ev = evs[a * nh + i];
            let gap = if ev.is_finite() && best.is_finite() { ev - best } else { 0.0 };
            lb[a * nh + i] = p.ln() + gap / tau;
        }
    }

    let strategy = |lam: &[f64], out: &mut [f64]| {
        for i in 0..nh {
            let k = 1.0 / (w[i] * tau);
            let mut m = f64::NEG_INFINITY;
            for a in 0..na {
                if active[a] {
                    m = m.max(lb[a * nh + i] + lam[a] * k);
                }
            }
            let mut s = 0.0f64;
            for a in 0..na {
                let v = if active[a] { (lb[a * nh + i] + lam[a] * k - m).exp() } else { 0.0 };
                out[a * nh + i] = v;
                s += v;
            }
            for a in 0..na {
                out[a * nh + i] /= s;
            }
        }
    };

    let freq_of = |lam: &[f64], a: usize, buf: &mut [f64]| -> f64 {
        strategy(lam, buf);
        let mut f = 0.0f64;
        for i in 0..nh {
            f += eff_reach[i] * buf[a * nh + i];
        }
        f / rsum
    };

    let mut lam = vec![0.0f64; na];
    let mut buf = vec![0.0f64; na * nh];
    if rsum > 1e-12 && n_active > 1 {
        let first = active.iter().position(|&a| a).unwrap_or(0);
        let others: Vec<usize> = (0..na).filter(|&a| active[a] && a != first).collect();
        for _cycle in 0..60 {
            for &a in &others {
                let t = target[a] as f64;
                let mut lo = lam[a] - tau;
                let mut hi = lam[a] + tau;
                let mut probe = lam.clone();
                for _ in 0..80 {
                    probe[a] = lo;
                    if freq_of(&probe, a, &mut buf) <= t {
                        break;
                    }
                    lo -= (hi - lo) * 2.0;
                }
                for _ in 0..80 {
                    probe[a] = hi;
                    if freq_of(&probe, a, &mut buf) >= t {
                        break;
                    }
                    hi += (hi - lo) * 2.0;
                }
                for _ in 0..60 {
                    let mid = 0.5 * (lo + hi);
                    probe[a] = mid;
                    if freq_of(&probe, a, &mut buf) < t {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                lam[a] = 0.5 * (lo + hi);
            }
            let mut err = 0.0f64;
            strategy(&lam, &mut buf);
            for &a in &others {
                let mut f = 0.0f64;
                for i in 0..nh {
                    f += eff_reach[i] * buf[a * nh + i];
                }
                err = err.max((f / rsum - target[a] as f64).abs());
            }
            if err < 1e-7 || others.len() == 1 {
                break;
            }
        }
    }

    strategy(&lam, &mut buf);
    let mut sigma: Vec<f32> = buf.iter().map(|&v| v as f32).collect();
    let eff_reach_f32: Vec<f32> = eff_reach.iter().map(|&r| r as f32).collect();
    rake_to_target(&mut sigma, na, nh, &eff_reach_f32, target);
    (sigma, lam)
}

/// Applies `Direct`, `Proportional`, or `LeastEvLoss` fitting across a selected subset of
/// combos (`selected_slots`), leaving unselected combos equal to `base_strategy`.
#[allow(clippy::too_many_arguments)]
pub fn apply_subset_fit(
    base_strategy: &[f32],
    evs: &[f64],
    valid: &[f64],
    reach: &[f32],
    target: &[f32],
    selected_slots: &[usize],
    mode: LockSpreadMode,
    tau: f64,
    na: usize,
    nh: usize,
) -> Vec<f32> {
    let mut out = base_strategy.to_vec();
    let k = selected_slots.len();
    if k == 0 || na == 0 || nh == 0 {
        return out;
    }

    match mode {
        LockSpreadMode::Direct => {
            for &slot in selected_slots {
                for a in 0..na {
                    out[a * nh + slot] = target[a];
                }
            }
        }
        LockSpreadMode::Proportional => {
            let mut sub_sigma = vec![0.0f32; na * k];
            let mut sub_reach = vec![0.0f32; k];
            for (j, &slot) in selected_slots.iter().enumerate() {
                sub_reach[j] = reach[slot];
                for a in 0..na {
                    sub_sigma[a * k + j] = base_strategy[a * nh + slot];
                }
            }
            rake_to_target(&mut sub_sigma, na, k, &sub_reach, target);
            for (j, &slot) in selected_slots.iter().enumerate() {
                for a in 0..na {
                    out[a * nh + slot] = sub_sigma[a * k + j];
                }
            }
        }
        LockSpreadMode::LeastEvLoss | LockSpreadMode::LeastExploitable => {
            let mut sub_prior = vec![0.0f32; na * k];
            let mut sub_evs = vec![0.0f64; na * k];
            let mut sub_valid = vec![0.0f64; k];
            let mut sub_reach = vec![0.0f32; k];
            for (j, &slot) in selected_slots.iter().enumerate() {
                sub_valid[j] = valid[slot];
                sub_reach[j] = reach[slot];
                for a in 0..na {
                    sub_prior[a * k + j] = base_strategy[a * nh + slot];
                    sub_evs[a * k + j] = evs[a * nh + slot];
                }
            }
            let (sub_sigma, _) = fit_least_loss(&sub_prior, &sub_evs, &sub_valid, &sub_reach, target, tau, na, k);
            for (j, &slot) in selected_slots.iter().enumerate() {
                for a in 0..na {
                    out[a * nh + slot] = sub_sigma[a * k + j];
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rake_to_target_hits_aggregate_and_preserves_zero_targets() {
        // 3 combos, 3 actions (fold, call, raise).
        let mut sigma = vec![
            0.2, 0.5, 0.8, // action 0
            0.5, 0.3, 0.2, // action 1
            0.3, 0.2, 0.0, // action 2
        ];
        let reach = [1.0, 2.0, 1.0];
        let target = [0.0, 0.7, 0.3];
        rake_to_target(&mut sigma, 3, 3, &reach, &target);

        let agg = aggregate_freqs(&sigma, 3, 3, &reach);
        assert!(agg[0].abs() < 1e-6, "zero target must stay zero: {agg:?}");
        assert!((agg[1] - 0.7).abs() < 1e-3, "action 1 mismatch: {agg:?}");
        assert!((agg[2] - 0.3).abs() < 1e-3, "action 2 mismatch: {agg:?}");
        for i in 0..3 {
            let s: f32 = (0..3).map(|a| sigma[a * 3 + i]).sum();
            assert!((s - 1.0).abs() < 1e-5, "combo {i} column sum {s}");
        }
    }

    #[test]
    fn fit_least_loss_moves_cheapest_ev_combos_first() {
        // 4 combos, 2 actions (check=0, bet=1).
        // Combo 0 prefers bet (+2.0 vs 0.0), combo 1 slightly prefers bet (+0.1 vs 0.0),
        // combo 2 slightly prefers check (0.0 vs -0.1), combo 3 strongly prefers check (0.0 vs -3.0).
        let prior = vec![0.5; 8];
        let evs = vec![
            0.0, 0.0, 0.0, 0.0, // check EV
            2.0, 0.1, -0.1, -3.0, // bet EV
        ];
        let valid = [1.0, 1.0, 1.0, 1.0];
        let reach = [1.0, 1.0, 1.0, 1.0];
        let target = [0.25, 0.75]; // want 75% bet across the 4 combos -> combos 0, 1, 2 bet; combo 3 checks!

        let (sigma, _) = fit_least_loss(&prior, &evs, &valid, &reach, &target, 0.02, 2, 4);
        let agg = aggregate_freqs(&sigma, 2, 4, &reach);
        assert!((agg[0] - 0.25).abs() < 1e-3, "check agg: {agg:?}");
        assert!((agg[1] - 0.75).abs() < 1e-3, "bet agg: {agg:?}");
        // Combo 0 (highest bet EV) must bet more than combo 3 (worst bet EV).
        assert!(sigma[4] > 0.99, "combo 0 bet freq {}", sigma[4]);
        assert!(sigma[7] < 0.01, "combo 3 bet freq {}", sigma[7]);
    }
}
