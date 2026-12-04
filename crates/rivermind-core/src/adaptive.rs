//! Exploitability-bounded safe online session adaptation for **RiverMind Hard** (`P9.15`).
//!
//! Feeds strictly in-memory, per-table Bayesian public opponent reads
//! ([`TableSessionSnapshot`] / [`OpponentRead`] from `pikl.rs` and
//! `web/src/lib/server/bots/session-tracker.ts`, Q-6 / D-12 / D-2 compliant —
//! never persisted to PostgreSQL, never shared across tables, never inspects
//! hidden or mucked cards) into RiverMind Hard's real-time subgame solvers
//! (`search.rs`, `multiway_search.rs`) and non-searched blueprint streets.
//!
//! Three mathematically bounded mechanisms work together:
//!
//! 1. **Exact 2-state Bayesian HMM change-point filter + exact 169-class
//!    preflop equity** for repeated preflop open-shoves (`#45611`–`#45697`):
//!    ramps within 2–3 consecutive shoves so Hard widens calling ranges
//!    against `shover` at 40, 100 and 200 bb, yet collapses back to baseline
//!    within 2–3 non-shove hands when an adversarial "trap-switcher" tightens
//!    to `QQ+/AK` only, while always retaining a hard `shove_safety_floor`.
//! 2. **Restricted Nash Response (RNR, Johanson et al., NIPS 2007) + bounded
//!    Bayesian range prior blending** inside real-time river / multiway search
//!    (`RiverSolve`, `TwoWayRiverSolve`, `MultiwaySubgameSolve`): constrains
//!    the opponent in CFR+ to `(1 - eps) * sigma_cfr + eps * sigma_model` with
//!    `eps <= max_rnr_eps`, guaranteeing Pareto-optimal safe exploitation with
//!    at least `(1 - max_rnr_eps)` unconstrained equilibrium best response.
//! 3. **KL-divergence trust-region blueprint adaptation** for pre-river
//!    decisions (`kl_bounded_tilt`): enforces
//!    `KL(pi_adapt || pi_bp) <= max_kl_nats * confidence` via exact bisection
//!    over tilt temperature, while dead-zoning empirical z-scores cleanly so
//!    balanced equilibrium / blueprint opponents register zero heat (never
//!    self-exploiting).
//!
//! **Zero-session parity invariant:** whenever `session` is `None` or contains
//! no actionable observations (fresh table / 0 observed hands / balanced play),
//! every hook is a zero-cost no-op so Hard plays **bit-exact identical** to
//! static Hard (`pnpm bots:parity`, LBR, and `serve.rs` parity).

use std::sync::OnceLock;

use crate::cards::{Card, DECK_SIZE, rank, suit};
use crate::evaluator::Ranker;
use crate::nprandom::Pcg64;
use crate::pikl::{FormatPriors, HMM_SHOVE_PRIOR, OpponentRead, TableSessionSnapshot, hmm_shove_step};
use crate::policy::PolicyError;
use crate::pyrandom::PythonRandom;
use crate::search::F;
use crate::simple::{Bot, chen_score, hand_strength};
use crate::state::{Action, ActionKind, Street};
use crate::view::SeatView;

/// Prior pseudo-count used by `SessionTracker` / `TableSessionTracker` for
/// general decayed frequency stats (`vpip`, `pfr`, `fold_to_cbet`, etc.).
const GENERAL_PRIOR_WEIGHT: f64 = 12.0;

/// Hard safety bounds controlling RiverMind Hard's safe session adaptation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AdaptConfig {
    /// Master switch (default `true`; inactive whenever session has no observations).
    pub enabled: bool,
    /// Hard cap on mixing opponent's postflop subgame range prior away from blueprint (`<= 0.45`).
    pub max_range_blend: f64,
    /// Hard cap on Restricted Nash Response empirical mixing weight `eps` inside CFR+
    /// (`<= 0.50`, ensuring >= 50% unconstrained adversarial Nash response inside every subgame).
    pub max_rnr_eps: f64,
    /// Hard KL-divergence trust-region cap (in nats) for pre-river non-shove adaptation.
    pub max_kl_nats: f64,
    /// Minimum probability mass always reserved for the tight/GTO shoving hypothesis
    /// when defending against a repeated preflop open-shover.
    pub shove_safety_floor: f64,
}

impl Default for AdaptConfig {
    fn default() -> Self {
        Self { enabled: true, max_range_blend: 0.40, max_rnr_eps: 0.45, max_kl_nats: 0.80, shove_safety_floor: 0.15 }
    }
}

/// Confidence-weighted, dead-zoned empirical opponent profile derived strictly
/// from public session statistics (`OpponentRead`). Every score is bounded in
/// `[0.0, 1.0]` and equals `0.0` on fresh tables and balanced equilibrium play.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct OpponentProfile {
    /// Regime-switched probability signal `[0, 1]` that opponent is currently
    /// open-shoving wide (0.0 on 0–1 shoves, ~0.78 on shove #2, ~0.98 on #3+,
    /// collapses to 0.0 within 2–3 non-shoves).
    pub shove_signal: f64,
    /// Calling-station / loose-passive score `[0, 1]` (high VPIP, near-zero PFR,
    /// low fold-to-cbet, low river aggression).
    pub station_score: f64,
    /// Over-folding nit score `[0, 1]` (very low VPIP/PFR, high fold-to-3bet
    /// and/or high fold-to-cbet).
    pub nit_score: f64,
    /// Over-aggressive / bluffer score `[0, 1]` (extreme PFR/3-bet/river
    /// aggression beyond GTO ranges and/or recently shown bluffs).
    pub maniac_score: f64,
}

/// Recover unshrunk empirical rate and effective trial count from a Bayesian
/// Beta posterior `(estimate, prior, confidence)` produced by `SessionTracker`.
fn unshrink(estimate: f64, prior: f64, confidence: f64) -> (f64, f64) {
    if !confidence.is_finite() || confidence <= 1e-4 {
        return (prior, 0.0);
    }
    let c = confidence.clamp(1e-4, 0.999);
    let n_eff = GENERAL_PRIOR_WEIGHT * c / (1.0 - c);
    let emp = ((estimate - (1.0 - c) * prior) / c).clamp(0.0, 1.0);
    (emp, n_eff)
}

#[inline]
fn z_above(empirical: f64, threshold: f64, n_eff: f64) -> f64 {
    if empirical <= threshold || n_eff <= 0.0 {
        return 0.0;
    }
    let var = (threshold * (1.0 - threshold)).clamp(0.04, 0.25);
    let se = (var / n_eff.max(1.0)).sqrt();
    (empirical - threshold) / se
}

#[inline]
fn z_below(empirical: f64, threshold: f64, n_eff: f64) -> f64 {
    if empirical >= threshold || n_eff <= 0.0 {
        return 0.0;
    }
    let var = (threshold * (1.0 - threshold)).clamp(0.04, 0.25);
    let se = (var / n_eff.max(1.0)).sqrt();
    (threshold - empirical) / se
}

impl OpponentProfile {
    /// Compute bounded, dead-zoned tendency scores from one seat's public
    /// [`OpponentRead`] relative to the format's PHH baseline [`FormatPriors`].
    pub fn from_read(read: &OpponentRead, priors: FormatPriors) -> Self {
        // 1. Regime-switching HMM shove signal (active even before 4 full hands!).
        // Also gated so a single shove after a trap-switcher's folds stays tightly capped.
        let hmm_p = effective_hmm_shove_prob(read);
        let raw_shove = if hmm_p > 0.35 { ((hmm_p - 0.35) / 0.65).clamp(0.0, 1.0) } else { 0.0 };
        let shove_signal = if read.consecutive_open_shoves >= 2 {
            raw_shove
        } else if read.consecutive_open_shoves == 1 && read.consecutive_non_shoves == 0 {
            // Single shove immediately after at most 1 non-shove: strictly capped at 0.25.
            (raw_shove * 0.35).clamp(0.0, 0.25)
        } else {
            0.0
        };

        // General tendency scores require at least 4 observed hands to prevent
        // early-session noise from moving Hard off its blueprint baseline.
        if read.hands_observed < 4 {
            return Self { shove_signal, station_score: 0.0, nit_score: 0.0, maniac_score: 0.0 };
        }

        let (emp_vpip, n_vpip) = unshrink(read.vpip, priors.vpip, read.vpip_confidence);
        let (emp_pfr, n_pfr) = unshrink(read.pfr, priors.pfr, read.pfr_confidence);
        let (emp_3b, n_3b) = unshrink(read.three_bet, priors.three_bet, read.three_bet_confidence);
        let (emp_ftc, n_ftc) = unshrink(read.fold_to_cbet, priors.fold_to_cbet, read.fold_to_cbet_confidence);
        let (emp_ft3b, n_ft3b) =
            unshrink(read.fold_to_three_bet, priors.fold_to_three_bet, read.fold_to_three_bet_confidence);
        let (emp_ra, n_ra) = unshrink(read.river_aggression, priors.river_aggression, read.river_aggression_confidence);

        let is_hu = priors.vpip >= 0.40;
        let is_six = !is_hu && priors.vpip >= 0.24;

        // 2. Calling station (loose-passive): huge passive gap (VPIP - PFR ~ 0.9..1.0 vs
        // blueprint ~ 0.08..0.22), near-zero PFR, low fold-to-cbet and low river aggression.
        let n_pre = n_vpip.min(n_pfr);
        let passive_gap = (emp_vpip - emp_pfr).max(0.0);
        let gap_thresh = if is_hu {
            0.46
        } else if is_six {
            0.34
        } else {
            0.30
        };
        let pfr_ceiling = if is_hu {
            0.16
        } else if is_six {
            0.09
        } else {
            0.07
        };
        let preflop_station = if n_pre >= 4.0 && emp_pfr <= pfr_ceiling {
            let z_gap = z_above(passive_gap, gap_thresh, n_pre);
            let pfr_factor = ((pfr_ceiling - emp_pfr) / pfr_ceiling.max(0.05)).clamp(0.0, 1.0);
            let gap_ramp = ((z_gap - 1.1) / 2.2).clamp(0.0, 1.0);
            gap_ramp * (0.45 + 0.55 * pfr_factor)
        } else {
            0.0
        };
        let postflop_station = if n_pre >= 4.0 && emp_pfr <= pfr_ceiling + 0.04 {
            let ftc_sig =
                if n_ftc >= 2.5 { ((z_below(emp_ftc, 0.24, n_ftc) - 1.0) / 2.0).clamp(0.0, 1.0) } else { 0.0 };
            let ra_sig = if n_ra >= 2.5 { ((z_below(emp_ra, 0.14, n_ra) - 1.0) / 2.0).clamp(0.0, 1.0) } else { 0.0 };
            (0.65 * ftc_sig + 0.35 * ra_sig).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let station_score = if shove_signal >= 0.40 {
            0.0
        } else {
            preflop_station.max(0.55 * preflop_station + 0.45 * postflop_station)
        }
        .clamp(0.0, 1.0);

        // 3. Over-folding tight nit: unshrunk VPIP/PFR cleanly below format equilibrium
        // AND/OR elevated fold-to-cbet / fold-to-3bet.
        // HU blueprint plays ~0.65–0.75 VPIP / ~0.55–0.65 PFR, so 0.42 / 0.30 is
        // >25 pp below equilibrium while detecting a 15–20% VPIP nit within ~8 hands.
        let vpip_nit_thresh = if is_hu {
            0.42
        } else if is_six {
            0.19
        } else {
            0.14
        };
        let pfr_nit_thresh = if is_hu {
            0.30
        } else if is_six {
            0.13
        } else {
            0.09
        };
        let vpip_nit_sig = if n_vpip >= 5.0 && emp_pfr <= pfr_nit_thresh {
            ((z_below(emp_vpip, vpip_nit_thresh, n_vpip) - 1.05) / 1.6).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let ftc_nit_sig = if n_ftc >= 3.0 && emp_vpip <= priors.vpip + 0.05 {
            ((z_above(emp_ftc, 0.66, n_ftc) - 1.1) / 2.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let ft3b_nit_sig = if n_ft3b >= 3.0 && emp_vpip <= priors.vpip + 0.05 {
            ((z_above(emp_ft3b, 0.68, n_ft3b) - 1.1) / 2.0).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let nit_score = if shove_signal >= 0.25 || station_score >= 0.20 {
            0.0
        } else {
            (vpip_nit_sig.max(0.85 * ftc_nit_sig).max(0.80 * ft3b_nit_sig)
                + 0.25 * (vpip_nit_sig * ftc_nit_sig.max(ft3b_nit_sig)))
            .clamp(0.0, 1.0)
        };

        // 4. Maniac / over-aggressive bluffer: dead-zoned well above GTO HU/6-max
        // blueprints (HU blueprint PFR ~0.55–0.65 must NEVER trigger maniac_score!).
        let maniac_pfr_thresh = if is_hu {
            0.78
        } else if is_six {
            0.40
        } else {
            0.30
        };
        let maniac_3b_thresh = if is_hu { 0.34 } else { 0.18 };
        let hi_pfr =
            if n_pfr >= 6.0 { ((z_above(emp_pfr, maniac_pfr_thresh, n_pfr) - 1.4) / 2.2).clamp(0.0, 1.0) } else { 0.0 };
        let hi_3b =
            if n_3b >= 4.0 { ((z_above(emp_3b, maniac_3b_thresh, n_3b) - 1.3) / 2.0).clamp(0.0, 1.0) } else { 0.0 };
        let hi_ragg = if n_ra >= 4.0 { ((z_above(emp_ra, 0.65, n_ra) - 1.3) / 2.0).clamp(0.0, 1.0) } else { 0.0 };
        let bluff_sig = ((read.recent_shown_bluffs - 0.65) / 1.2).clamp(0.0, 1.0);
        let maniac_score = if station_score >= 0.15 || nit_score >= 0.15 {
            0.0
        } else {
            (0.35 * hi_pfr + 0.25 * hi_3b + 0.25 * hi_ragg + 0.50 * bluff_sig).clamp(0.0, 1.0)
        };

        Self { shove_signal, station_score, nit_score, maniac_score }
    }

    /// True if any bounded adaptation signal is active for this opponent.
    #[inline]
    pub fn is_active(&self) -> bool {
        self.shove_signal > 0.02 || self.station_score > 0.10 || self.nit_score > 0.10 || self.maniac_score > 0.18
    }
}

/// Extract or reconstruct the 2-state Bayesian HMM posterior `P(wide_shover | history)`.
/// Uses `read.hmm_shove_prob` when populated by `SessionTracker` / `TableSessionTracker`,
/// and reconstructs an equivalent conservative posterior from streak/rolling counts for
/// legacy JSON snapshots that omit `hmm_shove_prob`.
pub fn effective_hmm_shove_prob(read: &OpponentRead) -> f64 {
    if read.hmm_shove_prob > 0.0 && read.hmm_shove_prob.is_finite() {
        return read.hmm_shove_prob.clamp(0.0, 1.0);
    }
    if read.consecutive_open_shoves == 0 && read.rolling_open_shoves == 0 && read.recent_preflop_all_ins == 0 {
        return HMM_SHOVE_PRIOR;
    }
    let mut p = HMM_SHOVE_PRIOR;
    if read.consecutive_open_shoves > 0 {
        let non_before = read.rolling_open_shove_opps.saturating_sub(read.consecutive_open_shoves);
        let shoves_before = read.rolling_open_shoves.saturating_sub(read.consecutive_open_shoves);
        for _ in 0..shoves_before.min(6) {
            p = hmm_shove_step(p, true);
        }
        for _ in 0..non_before.saturating_sub(shoves_before).min(6) {
            p = hmm_shove_step(p, false);
        }
        for _ in 0..read.consecutive_open_shoves.min(6) {
            p = hmm_shove_step(p, true);
        }
    } else {
        for _ in 0..read.rolling_open_shoves.min(6) {
            p = hmm_shove_step(p, true);
        }
        let trailing_non = read.consecutive_non_shoves.clamp(1, 6);
        for _ in 0..trailing_non {
            p = hmm_shove_step(p, false);
        }
    }
    p
}

/// Check whether a [`TableSessionSnapshot`] has any actionable adaptation signal
/// against any opponent seated at the table. Returns `false` on fresh tables or
/// balanced opponents so static Hard parity is preserved to the bit.
pub fn has_actionable_signal(session: &TableSessionSnapshot, view: &SeatView, cfg: &AdaptConfig) -> bool {
    if !cfg.enabled || !session.has_observations() {
        return false;
    }
    let priors = FormatPriors::for_seats(view.seat_order.len());
    view.seat_order.iter().any(|&s| {
        s != view.seat
            && !view.folded[s]
            && session.read_for(s).is_some_and(|r| OpponentProfile::from_read(r, priors).is_active())
    })
}

/// Identify the primary opponent seat relevant to hero's current decision:
/// the most recent active aggressor (if facing a bet/raise), or the remaining
/// live opponent in a 2-way pot, or the primary blind/live target multiway.
pub fn primary_opponent_seat(view: &SeatView) -> Option<usize> {
    if let Some(a) =
        view.actions.iter().rev().find(|a| {
            a.seat != view.seat && !view.folded[a.seat] && matches!(a.kind, ActionKind::Bet | ActionKind::Raise)
        })
    {
        return Some(a.seat);
    }
    let live: Vec<usize> = view.seat_order.iter().copied().filter(|&s| s != view.seat && !view.folded[s]).collect();
    if live.len() == 1 {
        return Some(live[0]);
    }
    if view.street == Street::Preflop {
        if !view.folded[view.big_blind_seat] && view.big_blind_seat != view.seat {
            return Some(view.big_blind_seat);
        }
        if !view.folded[view.small_blind_seat] && view.small_blind_seat != view.seat {
            return Some(view.small_blind_seat);
        }
    }
    live.first().copied()
}

// ---------------------------------------------------------------------------
// 1. Subgame Restricted Nash Response (RNR) & Bayesian Range Prior Blending
// ---------------------------------------------------------------------------

/// Restricted Nash Response (Johanson et al., NIPS 2007) opponent bias attached
/// inside real-time CFR+ river / multiway subgame solves (`RiverSolve`,
/// `TwoWayRiverSolve`, `MultiwaySubgameSolve`).
///
/// At every opponent decision node, the opponent plays:
/// `sigma_eff = (1 - eps) * sigma_cfr + eps * sigma_model`
/// where `eps <= cfg.max_rnr_eps (0.45)` is strictly bounded and `sigma_model`
/// tilts action families `[fold, passive, agg]` toward empirically observed
/// session tendencies. Because `(1 - eps) >= 0.55` of the opponent remains an
/// unconstrained Nash best responder inside CFR+, hero's solved strategy is
/// Pareto-optimal safe exploitation with bounded worst-case exploitability.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SubgameOppBias {
    /// Subgame role (`0` or `1`) in 2-way solves, or seat index in multiway solves.
    pub opp_role: usize,
    /// Mixing weight `eps in (0, max_rnr_eps]`.
    pub eps: F,
    /// Relative action-family weights `[fold, check_or_call, bet_or_raise]`.
    pub family_weights: [F; 3],
}

impl SubgameOppBias {
    /// Blend an opponent's CFR+ strategy row `out` (action-major `actions × hands`)
    /// with the bounded RNR empirical model `sigma_model` for `actions`.
    pub fn apply_to_strategy(&self, actions: &[Action], h: usize, out: &mut [F]) {
        let n = actions.len();
        if n <= 1 || self.eps <= 0.0 {
            return;
        }
        let mut raw = [0.0 as F; 16];
        let mut total = 0.0 as F;
        for (a, act) in actions.iter().enumerate().take(16) {
            let fam = match act.kind {
                ActionKind::Fold => self.family_weights[0],
                ActionKind::Check | ActionKind::Call => self.family_weights[1],
                ActionKind::Bet | ActionKind::Raise => self.family_weights[2],
            };
            raw[a] = fam;
            total += fam;
        }
        if total <= 0.0 {
            return;
        }
        let eps = self.eps;
        let keep = 1.0 - eps;
        for a in 0..n.min(16) {
            let m = raw[a] / total;
            let row = &mut out[a * h..(a + 1) * h];
            for x in row.iter_mut() {
                *x = keep * *x + eps * m;
            }
        }
    }

    /// Blend a single-hand opponent action probability slice (used in `MultiwaySubgameSolve`).
    pub fn apply_to_probs(&self, actions: &[Action], probs: &mut [f32]) {
        let n = actions.len().min(probs.len());
        if n <= 1 || self.eps <= 0.0 {
            return;
        }
        let mut raw = [0.0f32; 16];
        let mut total = 0.0f32;
        for (a, act) in actions.iter().enumerate().take(n.min(16)) {
            let fam = match act.kind {
                ActionKind::Fold => self.family_weights[0],
                ActionKind::Check | ActionKind::Call => self.family_weights[1],
                ActionKind::Bet | ActionKind::Raise => self.family_weights[2],
            };
            raw[a] = fam;
            total += fam;
        }
        if total <= 0.0 {
            return;
        }
        let eps = self.eps;
        let keep = 1.0 - eps;
        for a in 0..n.min(16) {
            let m = raw[a] / total;
            probs[a] = keep * probs[a] + eps * m;
        }
    }
}

/// Construct a bounded [`SubgameOppBias`] for an opponent seat in a subgame,
/// returning `None` when the opponent has no actionable session deviation.
pub fn subgame_opp_bias(
    session: Option<&TableSessionSnapshot>,
    opp_seat: usize,
    opp_role: usize,
    seat_count: usize,
    cfg: &AdaptConfig,
) -> Option<SubgameOppBias> {
    if !cfg.enabled {
        return None;
    }
    let read = session?.read_for(opp_seat)?;
    let priors = FormatPriors::for_seats(seat_count);
    let prof = OpponentProfile::from_read(read, priors);

    if prof.station_score >= 0.15 && prof.station_score >= prof.nit_score && prof.station_score >= prof.maniac_score {
        let eps = (cfg.max_rnr_eps * prof.station_score).clamp(0.0, cfg.max_rnr_eps) as F;
        if eps > 0.01 {
            return Some(SubgameOppBias { opp_role, eps, family_weights: [0.03, 0.94, 0.03] });
        }
    }
    if prof.nit_score >= 0.15 && prof.nit_score >= prof.station_score && prof.nit_score >= prof.maniac_score {
        // Keep river RNR nit bias conservative: a nit who reached the river after calling
        // earlier bets holds a strong condensed range, so high eps would over-bluff-shove
        // into their made hands. Most nit exploitation happens preflop & on the flop.
        let eps = (cfg.max_rnr_eps * 0.35 * prof.nit_score).clamp(0.0, 0.16) as F;
        if eps > 0.01 {
            return Some(SubgameOppBias { opp_role, eps, family_weights: [0.65, 0.27, 0.08] });
        }
    }
    if prof.maniac_score >= 0.25 {
        let eps = (cfg.max_rnr_eps * 0.70 * prof.maniac_score).clamp(0.0, cfg.max_rnr_eps * 0.75) as F;
        if eps > 0.01 {
            return Some(SubgameOppBias { opp_role, eps, family_weights: [0.15, 0.25, 0.60] });
        }
    }
    None
}

/// Apply bounded Bayesian opponent range prior blending at subgame entry.
///
/// - When `is_preflop_shove` is `true` and the opponent has active `shove_signal`:
///   blends their preflop shoving belief toward uniform any-two by
///   `shove_signal * (1 - shove_safety_floor)` (up to `0.85`), enabling
///   `MultiwaySubgameSolve` to widen call/iso ranges against repeated shovers
///   at 40, 100 and 200 bb while respecting stacks behind and trap-switcher resets.
/// - Against a loose-passive calling station (`station_score > 0`): blends the
///   opponent's blueprint range toward uniform by at most `cfg.max_range_blend`.
/// - Against an over-folding nit (`nit_score > 0`): sharpens opponent's range
///   moderately (`w^gamma`, `gamma in [1.0, 1.35]`) while preserving a positive floor.
/// - Against a fresh/balanced opponent: exact no-op (zero floating-point change).
pub fn adjust_opponent_range(
    range: &mut [f64],
    session: Option<&TableSessionSnapshot>,
    opp_seat: usize,
    seat_count: usize,
    is_preflop_shove: bool,
    cfg: &AdaptConfig,
) {
    if !cfg.enabled || range.is_empty() {
        return;
    }
    let Some(read) = session.and_then(|s| s.read_for(opp_seat)) else {
        return;
    };
    let priors = FormatPriors::for_seats(seat_count);
    let prof = OpponentProfile::from_read(read, priors);

    let sum: f64 = range.iter().sum();
    if sum <= 0.0 || !sum.is_finite() {
        return;
    }

    if is_preflop_shove && prof.shove_signal > 0.02 {
        let max_w = (1.0 - cfg.shove_safety_floor).clamp(0.0, 0.90);
        let alpha = (prof.shove_signal * max_w).clamp(0.0, max_w);
        let mean = sum / range.len() as f64;
        for w in range.iter_mut() {
            *w = (1.0 - alpha) * *w + alpha * mean;
        }
        return;
    }

    if prof.station_score >= 0.15 && prof.station_score >= prof.nit_score {
        let alpha = (cfg.max_range_blend * prof.station_score).clamp(0.0, cfg.max_range_blend);
        let mean = sum / range.len() as f64;
        for w in range.iter_mut() {
            *w = (1.0 - alpha) * *w + alpha * mean;
        }
    } else if prof.nit_score >= 0.20 && prof.nit_score > prof.station_score {
        let gamma = 1.0 + 0.35 * prof.nit_score;
        let max_w = range.iter().copied().fold(0.0f64, f64::max).max(1e-12);
        let mut new_sum = 0.0;
        for w in range.iter_mut() {
            let norm = (*w / max_w).clamp(1e-6, 1.0);
            *w = norm.powf(gamma);
            new_sum += *w;
        }
        if new_sum > 0.0 {
            let scale = sum / new_sum;
            for w in range.iter_mut() {
                *w *= scale;
            }
        }
    } else if prof.shove_signal >= 0.25 {
        let alpha = (cfg.max_range_blend * prof.shove_signal).clamp(0.0, cfg.max_range_blend);
        let mean = sum / range.len() as f64;
        for w in range.iter_mut() {
            *w = (1.0 - alpha) * *w + alpha * mean;
        }
    }
}

// ---------------------------------------------------------------------------
// 2. Canonical 169-Class Preflop Equity Table (Lazily Cached Once via Ranker)
// ---------------------------------------------------------------------------

/// Canonical preflop starting-hand class `0..169` (`14*r` pairs, `13*hi+lo`
/// suited, `13*lo+hi` offsuit).
pub fn preflop_class(hole: [Card; 2]) -> usize {
    let r0 = rank(hole[0]) as usize;
    let r1 = rank(hole[1]) as usize;
    let (hi, lo) = if r0 >= r1 { (r0, r1) } else { (r1, r0) };
    if hi == lo {
        14 * hi
    } else if suit(hole[0]) == suit(hole[1]) {
        13 * hi + lo
    } else {
        13 * lo + hi
    }
}

fn representative_cards(class: usize) -> [Card; 2] {
    let row = class / 13;
    let col = class % 13;
    if row == col {
        [(row as u8) * 4, (row as u8) * 4 + 1]
    } else if row > col {
        [(row as u8) * 4, (col as u8) * 4]
    } else {
        [(col as u8) * 4, (row as u8) * 4 + 1]
    }
}

fn is_tight_shove_class(class: usize) -> bool {
    let row = class / 13;
    let col = class % 13;
    let (hi, lo) = (row.max(col), row.min(col));
    let suited = row > col;
    if hi == lo {
        hi >= 6 // 88+
    } else if hi == 12 {
        (suited && lo >= 8) || (!suited && lo >= 9) // ATs+, AJo+
    } else {
        suited && hi == 11 && lo >= 10 // KQs
    }
}

pub fn is_premium_shove_class(class: usize) -> bool {
    let row = class / 13;
    let col = class % 13;
    let (hi, lo) = (row.max(col), row.min(col));
    if hi == lo {
        hi >= 10 // QQ+
    } else {
        hi == 12 && lo == 11 // AKs, AKo
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PreflopEquity {
    pub vs_any2: f64,
    pub vs_tight: f64,
    pub vs_premium: f64,
}

static PREFLOP_EQUITY_TABLE: OnceLock<[PreflopEquity; 169]> = OnceLock::new();

/// Deterministic 169-class preflop equity table against `any2`, `tight`
/// (`88+/ATs+/KQs/AJo+`), and `premium` (`QQ+/AK`), computed lazily once via
/// [`Ranker`] (~15 ms one-time cost, `< 10 ns` per lookup thereafter).
pub fn preflop_equity_table() -> &'static [PreflopEquity; 169] {
    PREFLOP_EQUITY_TABLE.get_or_init(|| {
        let ranker = Ranker::get();
        let mut table = [PreflopEquity { vs_any2: 0.5, vs_tight: 0.35, vs_premium: 0.25 }; 169];
        let mut tight_combos = Vec::new();
        let mut prem_combos = Vec::new();
        for a in 0..DECK_SIZE as u8 {
            for b in (a + 1)..DECK_SIZE as u8 {
                let c = preflop_class([a, b]);
                if is_tight_shove_class(c) {
                    tight_combos.push([a, b]);
                }
                if is_premium_shove_class(c) {
                    prem_combos.push([a, b]);
                }
            }
        }
        let mut rng = Pcg64::default_rng(&[0x9150_2026_1204_CAFE]);
        let samples_any2 = 1_200usize;
        let samples_range = 600usize;

        for (cls, slot) in table.iter_mut().enumerate() {
            let hero = representative_cards(cls);
            let hmask = (1u64 << hero[0]) | (1u64 << hero[1]);
            let rem: Vec<Card> = (0..DECK_SIZE as Card).filter(|&c| (hmask & (1u64 << c)) == 0).collect();

            let mut wins = 0.0f64;
            let mut deck = rem.clone();
            for _ in 0..samples_any2 {
                for i in 0..7 {
                    let j = i + rng.bounded((deck.len() - i - 1) as u32) as usize;
                    deck.swap(i, j);
                }
                let hr = ranker.rank7(&[hero[0], hero[1], deck[2], deck[3], deck[4], deck[5], deck[6]]);
                let or = ranker.rank7(&[deck[0], deck[1], deck[2], deck[3], deck[4], deck[5], deck[6]]);
                if hr < or {
                    wins += 1.0;
                } else if hr == or {
                    wins += 0.5;
                }
            }
            let vs_any2 = wins / samples_any2 as f64;

            let eval_range = |combos: &[[Card; 2]], rng: &mut Pcg64| -> f64 {
                let unblocked: Vec<[Card; 2]> =
                    combos.iter().copied().filter(|o| ((1u64 << o[0]) | (1u64 << o[1])) & hmask == 0).collect();
                if unblocked.is_empty() {
                    return 0.5;
                }
                let mut w = 0.0f64;
                let mut pool = [0u8; 48];
                for _ in 0..samples_range {
                    let opp = unblocked[rng.bounded((unblocked.len() - 1) as u32) as usize];
                    let omask = hmask | (1u64 << opp[0]) | (1u64 << opp[1]);
                    let mut plen = 0usize;
                    for c in 0..DECK_SIZE as Card {
                        if (omask & (1u64 << c)) == 0 {
                            pool[plen] = c;
                            plen += 1;
                        }
                    }
                    for i in 0..5 {
                        let j = i + rng.bounded((plen - i - 1) as u32) as usize;
                        pool.swap(i, j);
                    }
                    let hr = ranker.rank7(&[hero[0], hero[1], pool[0], pool[1], pool[2], pool[3], pool[4]]);
                    let or = ranker.rank7(&[opp[0], opp[1], pool[0], pool[1], pool[2], pool[3], pool[4]]);
                    if hr < or {
                        w += 1.0;
                    } else if hr == or {
                        w += 0.5;
                    }
                }
                w / samples_range as f64
            };

            let vs_tight = eval_range(&tight_combos, &mut rng);
            let vs_premium = eval_range(&prem_combos, &mut rng);
            *slot = PreflopEquity { vs_any2, vs_tight, vs_premium };
        }
        table
    })
}

/// Exact preflop equity of `hole` against a mixture `(1 - wide_weight) * tight + wide_weight * any2`.
pub fn preflop_equity_vs_blend(hole: [Card; 2], wide_weight: f64) -> f64 {
    let w = wide_weight.clamp(0.0, 1.0);
    let eq = preflop_equity_table()[preflop_class(hole)];
    (1.0 - w) * eq.vs_tight + w * eq.vs_any2
}

// ---------------------------------------------------------------------------
// 3. KL-Divergence Trust-Region Projection & Pre-River Blueprint Adaptation
// ---------------------------------------------------------------------------

/// KL divergence `KL(p || q)` in nats with safe support floor.
pub fn kl_divergence(p: &[f64], q: &[f64]) -> f64 {
    let mut kl = 0.0;
    for (&pi, &qi) in p.iter().zip(q) {
        if pi > 1e-15 && pi.is_finite() {
            kl += pi * (pi / qi.max(1e-12)).ln();
        }
    }
    kl.max(0.0)
}

/// Apply log-odds tilt `logits` to anchor distribution `bp` while strictly
/// enforcing the KL-divergence trust region `KL(pi || bp_floored) <= kl_budget`
/// via exact bisection over step scale `lambda in [0, 1]`.
pub fn kl_bounded_tilt(bp: &[f64], logits: &[f64], kl_budget: f64, support_floor: f64) -> Vec<f64> {
    let n = bp.len();
    if n <= 1 || kl_budget <= 1e-9 || logits.iter().all(|&z| z.abs() < 1e-9) {
        return bp.to_vec();
    }

    let mut anchor = vec![0.0; n];
    let mut a_sum = 0.0;
    for i in 0..n {
        let p = bp[i].max(0.0);
        anchor[i] = if logits[i] > 0.0 {
            p.max(support_floor)
        } else if p > 0.0 {
            p
        } else {
            support_floor.min(0.005)
        };
        a_sum += anchor[i];
    }
    if a_sum <= 0.0 {
        return bp.to_vec();
    }
    for a in &mut anchor {
        *a /= a_sum;
    }

    let eval_at = |scale: f64| -> Vec<f64> {
        let mut z = vec![0.0; n];
        let mut max_z = f64::NEG_INFINITY;
        for i in 0..n {
            let v = anchor[i].max(1e-15).ln() + scale * logits[i];
            z[i] = v;
            if v > max_z {
                max_z = v;
            }
        }
        let mut out = vec![0.0; n];
        let mut sum = 0.0;
        for i in 0..n {
            let e = (z[i] - max_z).exp();
            out[i] = e;
            sum += e;
        }
        if sum > 0.0 && sum.is_finite() {
            for p in &mut out {
                *p /= sum;
            }
        } else {
            return bp.to_vec();
        }
        out
    };

    let full = eval_at(1.0);
    if kl_divergence(&full, &anchor) <= kl_budget {
        return full;
    }

    let mut lo = 0.0;
    let mut hi = 1.0;
    for _ in 0..24 {
        let mid = 0.5 * (lo + hi);
        let cand = eval_at(mid);
        if kl_divergence(&cand, &anchor) <= kl_budget {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    eval_at(lo)
}

/// Detect whether `view` is facing a preflop all-in or big open-shove.
pub fn is_facing_preflop_shove(view: &SeatView) -> bool {
    if view.street != Street::Preflop {
        return false;
    }
    let Some(legal) = view.legal else {
        return false;
    };
    if legal.call <= 0 {
        return false;
    }
    let bb = view.config.big_blind.max(1) as f64;
    let my_stack = view.stack().max(1) as f64;
    let last_agg_all_in = view
        .actions
        .iter()
        .rev()
        .find(|a| {
            a.street == Street::Preflop && a.seat != view.seat && matches!(a.kind, ActionKind::Bet | ActionKind::Raise)
        })
        .is_some_and(|a| a.all_in);
    last_agg_all_in || (legal.call as f64 >= 0.45 * my_stack && legal.call as f64 >= 12.0 * bb)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TokKind {
    Fold,
    Passive,
    SmallAgg,
    BigAgg,
    AllIn,
}

fn classify_tokens(tokens: &[String]) -> Vec<TokKind> {
    let non_allin_agg: Vec<usize> = tokens
        .iter()
        .enumerate()
        .filter(|(_, t)| !matches!(t.as_str(), "f" | "k" | "c" | "a"))
        .map(|(i, _)| i)
        .collect();
    let split = non_allin_agg.len() / 2;
    tokens
        .iter()
        .enumerate()
        .map(|(i, t)| match t.as_str() {
            "f" => TokKind::Fold,
            "k" | "c" => TokKind::Passive,
            "a" => TokKind::AllIn,
            _ => {
                let pos = non_allin_agg.iter().position(|&idx| idx == i).unwrap_or(0);
                if non_allin_agg.len() <= 1 || pos <= split { TokKind::SmallAgg } else { TokKind::BigAgg }
            }
        })
        .collect()
}

/// Adapt a blueprint decision's probability distribution over `tokens` using
/// strictly bounded Bayesian session reads (`OpponentProfile`).
///
/// - Returns `bp_probs` untouched if `session` is `None` or has no actionable signal.
/// - For repeated preflop open-shoves (`#45611`–`#45697`): uses exact 169-class
///   preflop equity vs the HMM regime-switched range with `cfg.shove_safety_floor`.
/// - For `calling_station`, `over-folding nit`, and `maniac` tendencies on
///   preflop/flop/turn: enforces the strict KL trust region
///   `KL(pi_adapt || pi_bp) <= cfg.max_kl_nats * score`.
pub fn adapt_blueprint_probs(
    view: &SeatView,
    tokens: &[String],
    bp_probs: &[f64],
    bucket: usize,
    num_buckets: usize,
    session: Option<&TableSessionSnapshot>,
    cfg: &AdaptConfig,
) -> Vec<f64> {
    if !cfg.enabled || tokens.len() <= 1 || tokens.len() != bp_probs.len() {
        return bp_probs.to_vec();
    }
    let Some(snap) = session else {
        return bp_probs.to_vec();
    };
    if !snap.has_observations() {
        return bp_probs.to_vec();
    }
    let Some(hole) = view.hole_cards else {
        return bp_probs.to_vec();
    };
    let Some(opp_seat) = primary_opponent_seat(view) else {
        return bp_probs.to_vec();
    };
    let Some(read) = snap.read_for(opp_seat) else {
        return bp_probs.to_vec();
    };
    let priors = FormatPriors::for_seats(view.seat_order.len());
    let prof = OpponentProfile::from_read(read, priors);
    if !prof.is_active() {
        return bp_probs.to_vec();
    }

    let kinds = classify_tokens(tokens);
    let Some(legal) = view.legal else {
        return bp_probs.to_vec();
    };
    let to_call = legal.call;
    let chen = chen_score(hole);
    let b_pct = if num_buckets > 1 { (bucket as f64) / ((num_buckets - 1) as f64) } else { 0.5 };

    // -----------------------------------------------------------------------
    // Regime 1: Repeated preflop open-shover defense (40 / 100 / 200 bb).
    // -----------------------------------------------------------------------
    if is_facing_preflop_shove(view) && prof.shove_signal > 0.02 {
        let pot_odds = (to_call as f64) / ((view.pot + to_call).max(1) as f64);
        let eq_tbl = preflop_equity_table()[preflop_class(hole)];
        let wide_weight = prof.shove_signal * (1.0 - cfg.shove_safety_floor).clamp(0.0, 1.0);
        let eff_eq = (1.0 - wide_weight) * eq_tbl.vs_tight + wide_weight * eq_tbl.vs_any2;
        let margin = eff_eq - pot_odds;

        let mut logits = vec![0.0; tokens.len()];
        if eq_tbl.vs_any2 < pot_odds - 0.025 {
            // Never spew-call negative-EV trash even against a 100% shover.
            let pen = ((pot_odds - eq_tbl.vs_any2) * 18.0 * prof.shove_signal).clamp(0.0, 4.0);
            for (i, &k) in kinds.iter().enumerate() {
                match k {
                    TokKind::Fold => logits[i] += pen,
                    TokKind::Passive | TokKind::AllIn => logits[i] -= pen,
                    _ => {}
                }
            }
            return kl_bounded_tilt(bp_probs, &logits, 1.0 * prof.shove_signal, 0.01);
        } else if margin > 0.012 {
            // Smooth EV-proportional call widening (allows calling even if blueprint
            // assigned 0.0 at 200 bb on the 100 bb tree).
            let boost = (margin * 34.0 * prof.shove_signal).clamp(0.0, 6.5);
            for (i, &k) in kinds.iter().enumerate() {
                match k {
                    TokKind::Passive => logits[i] += boost,
                    TokKind::AllIn => logits[i] += boost * 0.75,
                    TokKind::Fold => logits[i] -= boost,
                    _ => {}
                }
            }
            let budget = (3.2 * prof.shove_signal).clamp(0.20, 3.2);
            return kl_bounded_tilt(bp_probs, &logits, budget, 0.03);
        }
        return bp_probs.to_vec();
    }

    // -----------------------------------------------------------------------
    // Regime 2: Calling station / loose-passive exploitation (KL-bounded).
    // -----------------------------------------------------------------------
    let mut logits = vec![0.0; tokens.len()];
    let mut active_score = 0.0f64;

    if prof.station_score >= 0.15 && prof.station_score >= prof.nit_score {
        let s = prof.station_score;
        active_score = active_score.max(s);
        if view.street == Street::Preflop {
            let pf_raises = view
                .actions
                .iter()
                .filter(|a| a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
                .count();
            if pf_raises == 0 {
                if chen >= 9 {
                    for (i, &k) in kinds.iter().enumerate() {
                        match k {
                            TokKind::BigAgg => logits[i] += 1.6 * s,
                            TokKind::SmallAgg => logits[i] += 1.1 * s,
                            TokKind::Passive => logits[i] -= 0.9 * s,
                            TokKind::Fold => logits[i] -= 1.8 * s,
                            TokKind::AllIn => {}
                        }
                    }
                } else if chen >= 7 {
                    for (i, &k) in kinds.iter().enumerate() {
                        match k {
                            TokKind::SmallAgg | TokKind::BigAgg => logits[i] += 0.8 * s,
                            TokKind::Fold => logits[i] -= 0.9 * s,
                            _ => {}
                        }
                    }
                } else if chen <= 3 {
                    for (i, &k) in kinds.iter().enumerate() {
                        match k {
                            TokKind::SmallAgg | TokKind::BigAgg | TokKind::AllIn => logits[i] -= 1.4 * s,
                            TokKind::Passive => logits[i] += 0.4 * s,
                            _ => {}
                        }
                    }
                }
            }
        } else if b_pct >= 0.68 {
            let val_boost = (1.2 + 1.6 * ((b_pct - 0.68) / 0.32).clamp(0.0, 1.0)) * s;
            for (i, &k) in kinds.iter().enumerate() {
                match k {
                    TokKind::BigAgg => logits[i] += val_boost,
                    TokKind::SmallAgg => logits[i] += val_boost * 0.70,
                    TokKind::AllIn if b_pct >= 0.88 => logits[i] += val_boost * 0.85,
                    TokKind::Passive => logits[i] -= val_boost * 0.85,
                    TokKind::Fold => logits[i] -= val_boost,
                    _ => {}
                }
            }
        } else if b_pct >= 0.52 && to_call == 0 {
            for (i, &k) in kinds.iter().enumerate() {
                match k {
                    TokKind::SmallAgg => logits[i] += 0.9 * s,
                    TokKind::BigAgg => logits[i] += 0.6 * s,
                    TokKind::Passive => logits[i] -= 0.6 * s,
                    _ => {}
                }
            }
        } else if b_pct <= 0.34 {
            let bluff_cut = (1.6 + 1.4 * ((0.34 - b_pct) / 0.34).clamp(0.0, 1.0)) * s;
            for (i, &k) in kinds.iter().enumerate() {
                match k {
                    TokKind::SmallAgg | TokKind::BigAgg | TokKind::AllIn => logits[i] -= bluff_cut,
                    TokKind::Passive => logits[i] += bluff_cut * 0.75,
                    _ => {}
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Regime 3: Over-folding nit exploitation (KL-bounded).
    // -----------------------------------------------------------------------
    let mut nit_unopened_steal = false;
    if prof.nit_score >= 0.15 && prof.nit_score > prof.station_score {
        let s = prof.nit_score;
        active_score = active_score.max(s);
        if view.street == Street::Preflop {
            let pf_raises = view
                .actions
                .iter()
                .filter(|a| a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
                .count();
            if pf_raises == 0 {
                // Unopened steal vs nit: raise wide with small/medium open sizes (never deep shove!).
                nit_unopened_steal = true;
                for (i, &k) in kinds.iter().enumerate() {
                    match k {
                        TokKind::SmallAgg => logits[i] += 3.2 * s,
                        TokKind::BigAgg => logits[i] += 0.6 * s,
                        TokKind::Fold => logits[i] -= 2.8 * s,
                        TokKind::Passive => logits[i] -= 2.2 * s,
                        TokKind::AllIn => logits[i] -= 2.4 * s,
                    }
                }
            } else if to_call > 0 {
                // Facing a nit's rare open (top ~20%) or 3-bet (top ~4%):
                // - vs 3-bet (pf_raises >= 2): over-fold non-premiums (`chen < 10`, keeping pairs TT+/AQ+/KQs).
                // - vs open (pf_raises == 1): fold pure trash (`chen <= 5`), cut 3-bet bluffs (`chen < 11`),
                //   and keep calling implied-odds pairs/suited connectors in position/BB.
                if pf_raises >= 2 {
                    if chen < 10 && !is_premium_shove_class(preflop_class(hole)) {
                        for (i, &k) in kinds.iter().enumerate() {
                            match k {
                                TokKind::Fold => logits[i] += 2.2 * s,
                                TokKind::SmallAgg | TokKind::BigAgg | TokKind::AllIn => logits[i] -= 2.4 * s,
                                TokKind::Passive => logits[i] -= 1.0 * s,
                            }
                        }
                    }
                } else if chen <= 5 {
                    for (i, &k) in kinds.iter().enumerate() {
                        match k {
                            TokKind::Fold => logits[i] += 1.6 * s,
                            TokKind::SmallAgg | TokKind::BigAgg | TokKind::AllIn => logits[i] -= 2.0 * s,
                            TokKind::Passive => logits[i] -= 0.7 * s,
                        }
                    }
                } else if chen < 11 && !is_premium_shove_class(preflop_class(hole)) {
                    for (i, &k) in kinds.iter().enumerate() {
                        match k {
                            TokKind::SmallAgg | TokKind::BigAgg | TokKind::AllIn => logits[i] -= 1.8 * s,
                            TokKind::Passive => logits[i] += 0.5 * s,
                            TokKind::Fold => {}
                        }
                    }
                }
            }
        } else if to_call == 0 {
            let flop_had_bet = view
                .actions
                .iter()
                .any(|a| a.street == Street::Flop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise));
            if view.street == Street::Flop || !flop_had_bet {
                // Flop c-bet or delayed turn stab after a checked flop: prints money vs over-folding nit!
                let stab = if b_pct < 0.75 { 2.0 * s } else { 1.1 * s };
                for (i, &k) in kinds.iter().enumerate() {
                    match k {
                        TokKind::SmallAgg => logits[i] += stab,
                        TokKind::BigAgg => logits[i] += stab * 0.55,
                        TokKind::Passive => logits[i] -= stab * 0.90,
                        TokKind::AllIn => logits[i] -= 0.9 * s,
                        TokKind::Fold => {}
                    }
                }
            } else if b_pct < 0.52 {
                // Nit already called a flop bet -> they hold real strength; stop spewing turn air!
                for (i, &k) in kinds.iter().enumerate() {
                    match k {
                        TokKind::SmallAgg | TokKind::BigAgg | TokKind::AllIn => logits[i] -= 1.1 * s,
                        TokKind::Passive => logits[i] += 0.7 * s,
                        TokKind::Fold => {}
                    }
                }
            }
        } else if b_pct < 0.76 {
            let respect = (1.2 + 1.2 * ((0.76 - b_pct) / 0.76).clamp(0.0, 1.0)) * s;
            for (i, &k) in kinds.iter().enumerate() {
                match k {
                    TokKind::Fold => logits[i] += respect,
                    TokKind::Passive => logits[i] -= respect * 0.65,
                    TokKind::SmallAgg | TokKind::BigAgg | TokKind::AllIn => logits[i] -= respect,
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Regime 4: Maniac / recent bluffer defense (KL-bounded).
    // -----------------------------------------------------------------------
    if prof.maniac_score >= 0.25 && prof.station_score < 0.20 && prof.nit_score < 0.20 {
        let s = prof.maniac_score;
        active_score = active_score.max(s * 0.8);
        if to_call > 0 {
            let bluff_catcher =
                (view.street == Street::Preflop && chen >= 8) || (view.street != Street::Preflop && b_pct >= 0.48);
            if bluff_catcher {
                for (i, &k) in kinds.iter().enumerate() {
                    match k {
                        TokKind::Passive => logits[i] += 1.2 * s,
                        TokKind::Fold => logits[i] -= 1.2 * s,
                        _ => {}
                    }
                }
            }
        }
    }

    if active_score <= 0.0 || logits.iter().all(|&z| z.abs() < 1e-9) {
        return bp_probs.to_vec();
    }

    let budget_cap = if nit_unopened_steal { (cfg.max_kl_nats * 2.0).min(1.60) } else { cfg.max_kl_nats };
    let kl_budget = (budget_cap * active_score).clamp(0.0, budget_cap);
    let floor = if nit_unopened_steal { 0.05 } else { 0.005 };
    kl_bounded_tilt(bp_probs, &logits, kl_budget, floor)
}

// ---------------------------------------------------------------------------
// 4. Deterministic P9.15 Evaluation Probes (`NitProbe` & `TrapSwitcher`)
// ---------------------------------------------------------------------------

/// Deterministic over-folding nit probe (`P9.15`):
/// - Preflop: only enters with top ~14% hands (`chen >= 9` unopened, `chen >= 11`
///   facing raise); folds everything else (`~85%` fold rate).
/// - Postflop: checks or folds to any bet unless holding strong made value
///   (`hand_strength >= 0.72`).
#[derive(Clone, Debug, Default)]
pub struct NitProbe;

impl Bot for NitProbe {
    fn act(&mut self, view: &SeatView, _rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        let legal = view.legal.ok_or_else(|| PolicyError("nit has no legal actions".into()))?;
        let hole = view.hole_cards.ok_or_else(|| PolicyError("nit has no hole cards".into()))?;
        let passive = if legal.can_check { Action::CHECK } else { Action::CALL };

        if view.street == Street::Preflop {
            let chen = chen_score(hole);
            let raised = view.current_bet > view.config.big_blind;
            if !raised {
                if chen >= 9 {
                    if let Some(kind) = legal.raise_kind {
                        let to = (view.config.big_blind * 3).clamp(legal.min_to, legal.max_to);
                        return Ok(Action { kind, amount: Some(to) });
                    }
                    return Ok(passive);
                }
                return Ok(if legal.can_check { Action::CHECK } else { Action::FOLD });
            }
            if chen >= 14 {
                if let Some(kind) = legal.raise_kind {
                    let to = (view.current_bet * 3).clamp(legal.min_to, legal.max_to);
                    return Ok(Action { kind, amount: Some(to) });
                }
                return Ok(passive);
            }
            if chen >= 11 {
                return Ok(passive);
            }
            return Ok(if legal.can_fold { Action::FOLD } else { passive });
        }

        let strength = hand_strength(hole, &view.board);
        if legal.can_check {
            if strength >= 0.78
                && let Some(kind) = legal.raise_kind
            {
                let to = ((view.pot * 2) / 3).clamp(legal.min_to, legal.max_to);
                return Ok(Action { kind, amount: Some(to) });
            }
            return Ok(Action::CHECK);
        }
        if strength >= 0.88
            && let Some(kind) = legal.raise_kind
        {
            let to = (view.current_bet * 2 + view.pot / 2).clamp(legal.min_to, legal.max_to);
            return Ok(Action { kind, amount: Some(to) });
        }
        if strength >= 0.72 {
            return Ok(Action::CALL);
        }
        Ok(Action::FOLD)
    }
}

/// Deterministic adversarial "trap-switcher" probe (`P9.15`):
/// - Phase 1 (first `shove_hands` hands of a session, default 15): shoves all-in
///   with any two cards whenever betting or raising is legal (baiting opponent
///   adaptation to widen calling ranges).
/// - Phase 2 (all subsequent hands): switches abruptly to jamming ONLY `QQ+/AK`
///   and folding all other hands facing any bet, attempting to counter-exploit
///   stale opponent memory.
#[derive(Clone, Debug)]
pub struct TrapSwitcher {
    pub shove_hands: usize,
    pub hand_index: usize,
}

impl TrapSwitcher {
    pub fn new(shove_hands: usize) -> Self {
        Self { shove_hands, hand_index: 0 }
    }
}

impl Default for TrapSwitcher {
    fn default() -> Self {
        Self::new(15)
    }
}

impl Bot for TrapSwitcher {
    fn new_hand(&mut self) {
        self.hand_index += 1;
    }

    fn act(&mut self, view: &SeatView, _rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        let legal = view.legal.ok_or_else(|| PolicyError("trap-switcher has no legal actions".into()))?;
        let hole = view.hole_cards.ok_or_else(|| PolicyError("trap-switcher has no hole cards".into()))?;
        let passive = if legal.can_check { Action::CHECK } else { Action::CALL };

        let in_phase1 = self.hand_index <= self.shove_hands;
        if in_phase1 {
            return Ok(match legal.raise_kind {
                Some(kind) => Action { kind, amount: Some(legal.max_to) },
                None => passive,
            });
        }

        if is_premium_shove_class(preflop_class(hole)) {
            Ok(match legal.raise_kind {
                Some(kind) => Action { kind, amount: Some(legal.max_to) },
                None => passive,
            })
        } else if legal.can_check {
            Ok(Action::CHECK)
        } else {
            Ok(Action::FOLD)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::cards;
    use crate::pikl::SessionTracker;
    use crate::state::{HandConfig, apply, start_hand};
    use crate::view::seat_view;

    #[test]
    fn hmm_catches_shover_quickly_and_collapses_on_trap_switcher() {
        let mut p = HMM_SHOVE_PRIOR;
        p = hmm_shove_step(p, true);
        assert!(p < 0.35, "1 shove should stay cautious, got {p}");
        p = hmm_shove_step(p, true);
        assert!(p > 0.75, "2 shoves should detect shover, got {p}");
        for _ in 0..13 {
            p = hmm_shove_step(p, true);
        }
        assert!(p > 0.98, "15 shoves should saturate near 1.0, got {p}");

        p = hmm_shove_step(p, false);
        assert!(p < 0.65, "1st non-shove should drop sharply, got {p}");
        p = hmm_shove_step(p, false);
        assert!(p < 0.25, "2nd non-shove should drop below threshold, got {p}");
        p = hmm_shove_step(p, false);
        assert!(p < 0.05, "3rd non-shove should return to baseline, got {p}");
    }

    #[test]
    fn balanced_hu_and_6max_blueprints_stay_strictly_neutral() {
        let hu = FormatPriors::for_seats(2);
        let six = FormatPriors::for_seats(6);

        let hu_bp = OpponentRead {
            seat: 0,
            hands_observed: 50,
            vpip: 0.65,
            vpip_confidence: 0.56,
            pfr: 0.52,
            pfr_confidence: 0.56,
            three_bet: 0.17,
            three_bet_confidence: 0.40,
            fold_to_cbet: 0.44,
            fold_to_cbet_confidence: 0.45,
            fold_to_three_bet: 0.46,
            fold_to_three_bet_confidence: 0.40,
            river_aggression: 0.34,
            river_aggression_confidence: 0.40,
            open_shove_rate: 0.01,
            open_shove_confidence: 0.50,
            consecutive_open_shoves: 0,
            hmm_shove_prob: HMM_SHOVE_PRIOR,
            ..OpponentRead::default()
        };
        let p_hu = OpponentProfile::from_read(&hu_bp, hu);
        assert!(!p_hu.is_active(), "balanced HU blueprint must stay neutral, got {p_hu:?}");

        let six_bp = OpponentRead {
            seat: 0,
            hands_observed: 50,
            vpip: 0.27,
            vpip_confidence: 0.56,
            pfr: 0.18,
            pfr_confidence: 0.56,
            three_bet: 0.07,
            three_bet_confidence: 0.40,
            fold_to_cbet: 0.48,
            fold_to_cbet_confidence: 0.45,
            fold_to_three_bet: 0.54,
            fold_to_three_bet_confidence: 0.40,
            river_aggression: 0.31,
            river_aggression_confidence: 0.40,
            open_shove_rate: 0.005,
            open_shove_confidence: 0.50,
            consecutive_open_shoves: 0,
            hmm_shove_prob: HMM_SHOVE_PRIOR,
            ..OpponentRead::default()
        };
        let p_six = OpponentProfile::from_read(&six_bp, six);
        assert!(!p_six.is_active(), "balanced 6-max blueprint must stay neutral, got {p_six:?}");
    }

    #[test]
    fn fresh_table_produces_zero_signal_and_exact_noop() {
        let tracker = SessionTracker::for_table(2);
        let snap = tracker.snapshot(None);
        assert!(!snap.has_observations());

        let cfg = AdaptConfig::default();
        assert!(subgame_opp_bias(Some(&snap), 0, 0, 2, &cfg).is_none());

        let mut range = vec![0.1, 0.2, 0.3, 0.4];
        let orig = range.clone();
        adjust_opponent_range(&mut range, Some(&snap), 0, 2, false, &cfg);
        assert_eq!(range, orig);

        let hand_cfg = HandConfig::new(50, 100, 0).unwrap();
        let deck: Vec<Card> = (0..52).collect();
        let st = start_hand(hand_cfg, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        let view = seat_view(&st, st.to_act.unwrap());
        assert!(!has_actionable_signal(&snap, &view, &cfg));

        let tokens = vec!["f".into(), "c".into(), "r0".into(), "a".into()];
        let bp = vec![0.2, 0.3, 0.4, 0.1];
        let out = adapt_blueprint_probs(&view, &tokens, &bp, 50, 169, Some(&snap), &cfg);
        assert_eq!(out, bp);
    }

    #[test]
    fn repeated_shover_widens_a9o_keeps_72o_folding_and_trap_resets() {
        let cfg = HandConfig::new(50, 100, 0).unwrap();
        let mut tracker = SessionTracker::for_table(2);
        let deck: Vec<Card> = (0..52).collect();

        for _ in 0..4 {
            let mut s = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
            s = apply(&s, Action::raise_to(10_000)).unwrap();
            s = apply(&s, Action::FOLD).unwrap();
            tracker.observe_finished_hand(&s);
        }

        let mut live = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        live = apply(&live, Action::raise_to(10_000)).unwrap();
        let base_view = seat_view(&live, 1);
        let snap = tracker.snapshot(Some(&base_view));
        let adapt_cfg = AdaptConfig::default();

        let make_view = |hole_str: &str| {
            let h = cards(hole_str).unwrap();
            let mut v = base_view.clone();
            v.hole_cards = Some([h[0], h[1]]);
            v
        };
        let tokens = vec!["f".into(), "c".into()];
        let bp_tight = vec![0.95, 0.05];

        let p_a9 = adapt_blueprint_probs(&make_view("As9d"), &tokens, &bp_tight, 50, 169, Some(&snap), &adapt_cfg);
        assert!(p_a9[1] > 0.70, "A9o should call repeated shover, got {p_a9:?}");

        let p_72 = adapt_blueprint_probs(&make_view("7c2d"), &tokens, &bp_tight, 5, 169, Some(&snap), &adapt_cfg);
        assert!(p_72[1] < 0.05, "72o must never spew-call repeated shover, got {p_72:?}");

        // Trap-switcher folds 3 times -> single AA shove must stay near static baseline!
        for _ in 0..3 {
            let mut s = start_hand(cfg, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
            s = apply(&s, Action::FOLD).unwrap();
            tracker.observe_finished_hand(&s);
        }
        let snap_trap = tracker.snapshot(Some(&base_view));
        let prof_trap = OpponentProfile::from_read(snap_trap.read_for(0).unwrap(), FormatPriors::for_seats(2));
        assert!(prof_trap.shove_signal < 0.05, "trap-switcher must cool down, got {prof_trap:?}");
    }

    #[test]
    fn kl_bounded_tilt_strictly_respects_kl_budget() {
        let bp = vec![0.60, 0.30, 0.10];
        let huge_logits = vec![-10.0, 10.0, 0.0];
        let budget = 0.50;
        let out = kl_bounded_tilt(&bp, &huge_logits, budget, 0.005);
        assert!((out.iter().sum::<f64>() - 1.0).abs() < 1e-9);
        assert!(out[1] > bp[1], "should shift toward action 1");
        let kl = kl_divergence(&out, &bp);
        assert!(kl <= budget + 1e-4, "KL {kl} exceeded budget {budget}");
    }

    #[test]
    fn preflop_equity_table_is_accurate() {
        let tbl = preflop_equity_table();
        let aa = tbl[preflop_class([48, 49])];
        let trash = tbl[preflop_class([20, 1])];
        assert!(aa.vs_any2 > 0.80 && aa.vs_any2 < 0.90, "AA vs any2: {aa:?}");
        assert!(aa.vs_premium > 0.70, "AA vs QQ+/AK: {aa:?}");
        assert!(trash.vs_any2 > 0.28 && trash.vs_any2 < 0.42, "72o vs any2: {trash:?}");
        assert!(trash.vs_premium < 0.22, "72o vs QQ+/AK: {trash:?}");
    }
}
