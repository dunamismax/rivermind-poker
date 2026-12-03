//! Human poker macro reference profiles, behavioral prior (`pi_human`),
//! real-player style archetype clustering, and held-out validation (P10.1).
//!
//! All feature extraction operates directly on [`SeatView`] so the trained
//! prior `pi_human(a | s)` and its archetype-conditioned variants
//! `pi_human(a | s, archetype)` can be queried identically during offline
//! validation and live `P10.2`/`P10.3` (`piKL`) bot serving with zero hidden
//! opponent information.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::cards::{rank, suit};
use crate::evaluator::{
    MAX_FLUSH, MAX_FOUR_OF_A_KIND, MAX_FULL_HOUSE, MAX_HIGH_CARD, MAX_PAIR, MAX_STRAIGHT, MAX_STRAIGHT_FLUSH,
    MAX_THREE_OF_A_KIND, MAX_TWO_PAIR, evaluate,
};
use crate::phh::{DepthBucket, PhhDecision, ReplayedHand, SeatFormat, SeatHandSummary};
use crate::pyrandom::PythonRandom;
use crate::simple::{Bot, chen_score};
use crate::state::{Action, ActionKind, Street};
use crate::view::SeatView;

/// Number of discrete human action classes predicted by `pi_human`.
pub const NUM_ACTIONS: usize = 7;

/// Discrete action + bet-sizing classes shared by `pi_human`, macro analysis, and `piKL`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(usize)]
pub enum HumanAction {
    Fold = 0,
    CheckCall = 1,
    BetSmall = 2,
    BetMedium = 3,
    BetLarge = 4,
    BetOverbet = 5,
    AllIn = 6,
}

impl HumanAction {
    pub const ALL: [HumanAction; NUM_ACTIONS] = [
        HumanAction::Fold,
        HumanAction::CheckCall,
        HumanAction::BetSmall,
        HumanAction::BetMedium,
        HumanAction::BetLarge,
        HumanAction::BetOverbet,
        HumanAction::AllIn,
    ];

    pub fn from_index(idx: usize) -> Self {
        Self::ALL[idx]
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Fold => "fold",
            Self::CheckCall => "check_call",
            Self::BetSmall => "bet_small",
            Self::BetMedium => "bet_medium",
            Self::BetLarge => "bet_large",
            Self::BetOverbet => "bet_overbet",
            Self::AllIn => "all_in",
        }
    }

    pub fn is_aggressive(self) -> bool {
        (self as usize) >= 2
    }
}

/// Canonical human cardroom style archetypes clustered from real player pools.
pub const NUM_ARCHETYPES: usize = 6;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(usize)]
pub enum Archetype {
    TagRegular = 0,
    LagAction = 1,
    TrickyTrap = 2,
    GrittyHeroCaller = 3,
    TightPassive = 4,
    LooseSplashy = 5,
}

impl Archetype {
    pub const ALL: [Archetype; NUM_ARCHETYPES] = [
        Archetype::TagRegular,
        Archetype::LagAction,
        Archetype::TrickyTrap,
        Archetype::GrittyHeroCaller,
        Archetype::TightPassive,
        Archetype::LooseSplashy,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::TagRegular => "tag_regular",
            Self::LagAction => "lag_action",
            Self::TrickyTrap => "tricky_trap",
            Self::GrittyHeroCaller => "gritty_hero_caller",
            Self::TightPassive => "tight_passive",
            Self::LooseSplashy => "loose_splashy",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::TagRegular => "TAG Regular",
            Self::LagAction => "LAG Action",
            Self::TrickyTrap => "Tricky/Trap",
            Self::GrittyHeroCaller => "Gritty Hero-Caller",
            Self::TightPassive => "Tight-Passive",
            Self::LooseSplashy => "Loose-Splashy",
        }
    }
}

/// Feature vector length produced by [`extract_features`].
pub const FEATURE_DIM: usize = 96;

/// Hidden layer width of the compact behavioral prior MLP.
pub const HIDDEN_DIM: usize = 64;

/// Histogram bucket labels for preflop opens (in big blinds).
pub const PREFLOP_OPEN_LABELS: [&str; 8] =
    ["<=2.25bb", "2.25-2.75bb", "2.75-3.25bb", "3.25-3.75bb", "3.75-4.5bb", "4.5-6.0bb", ">6.0bb", "all_in"];

/// Histogram bucket labels for preflop 3-bet multipliers (`raise_to / current_bet`).
pub const PREFLOP_3BET_LABELS: [&str; 6] = ["<=2.5x", "2.5-3.25x", "3.25-4.0x", "4.0-5.0x", ">5.0x", "all_in"];

/// Histogram bucket labels for postflop bet/raise pot fractions (`added / pot`).
pub const POSTFLOP_POT_LABELS: [&str; 7] =
    ["<=0.35x", "0.35-0.55x", "0.55-0.75x", "0.75-1.05x", "1.05-1.50x", ">1.50x", "all_in"];

/// Deterministic boolean mask of legal [`HumanAction`] classes for `view`.
pub fn legal_mask(view: &SeatView) -> [bool; NUM_ACTIONS] {
    let mut mask = [false; NUM_ACTIONS];
    let Some(legal) = view.legal else {
        mask[HumanAction::CheckCall as usize] = true;
        return mask;
    };
    mask[HumanAction::Fold as usize] = legal.can_fold;
    mask[HumanAction::CheckCall as usize] = legal.can_check || legal.call > 0;
    if legal.raise_kind.is_some() {
        mask[HumanAction::AllIn as usize] = true;
        // Non-all-in sizing classes are available if there is meaningful room below max_to.
        let non_shove_cap = legal.max_to - ((legal.max_to - view.street_bets[view.seat]) / 10).max(1);
        if legal.min_to < non_shove_cap {
            mask[HumanAction::BetSmall as usize] = true;
            mask[HumanAction::BetMedium as usize] = true;
            mask[HumanAction::BetLarge as usize] = true;
            mask[HumanAction::BetOverbet as usize] = true;
        }
    }
    mask
}

/// Classify a concrete [`Action`] in `view` into one of the 7 [`HumanAction`] classes.
pub fn classify_action(view: &SeatView, action: Action) -> HumanAction {
    match action.kind {
        ActionKind::Fold => HumanAction::Fold,
        ActionKind::Check | ActionKind::Call => HumanAction::CheckCall,
        ActionKind::Bet | ActionKind::Raise => {
            let to = action.amount.unwrap_or(view.current_bet);
            let my_bet = view.street_bets[view.seat];
            let stack = view.stack().max(1);
            let added = (to - my_bet).max(0);
            let frac_stack = added as f64 / stack as f64;
            if added >= stack || frac_stack >= 0.85 {
                return HumanAction::AllIn;
            }
            if view.street == Street::Preflop {
                let pf_raises = view
                    .actions
                    .iter()
                    .filter(|a| a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
                    .count();
                let bb = view.config.big_blind.max(1) as f64;
                if pf_raises == 0 {
                    // Open / iso-raise sized in BB.
                    let x_bb = to as f64 / bb;
                    if x_bb <= 2.75 {
                        HumanAction::BetSmall
                    } else if x_bb <= 3.75 {
                        HumanAction::BetMedium
                    } else if x_bb <= 5.50 {
                        HumanAction::BetLarge
                    } else {
                        HumanAction::BetOverbet
                    }
                } else {
                    // 3-bet / 4-bet+ sized as multiplier of current bet.
                    let mult = to as f64 / view.current_bet.max(1) as f64;
                    if mult <= 2.75 {
                        HumanAction::BetSmall
                    } else if mult <= 3.75 {
                        HumanAction::BetMedium
                    } else if mult <= 5.00 {
                        HumanAction::BetLarge
                    } else {
                        HumanAction::BetOverbet
                    }
                }
            } else {
                // Postflop bet/raise sized relative to pot after calling.
                let to_call = (view.current_bet - my_bet).max(0);
                let eff_pot = (view.pot + to_call).max(view.config.big_blind.max(1)) as f64;
                let raise_over_call = (added - to_call).max(added) as f64;
                let pot_frac = raise_over_call / eff_pot;
                if pot_frac <= 0.42 {
                    HumanAction::BetSmall
                } else if pot_frac <= 0.70 {
                    HumanAction::BetMedium
                } else if pot_frac <= 1.05 {
                    HumanAction::BetLarge
                } else {
                    HumanAction::BetOverbet
                }
            }
        }
    }
}

/// Convert a [`HumanAction`] class into a concrete legal [`Action`] with realistic human sizing.
pub fn action_to_chips(view: &SeatView, class: HumanAction) -> Action {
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
            let target = if view.street == Street::Preflop {
                let pf_raises = view
                    .actions
                    .iter()
                    .filter(|a| a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
                    .count();
                let limpers = count_preflop_limpers(view) as f64;
                if pf_raises == 0 {
                    let base_bb = match class {
                        HumanAction::BetSmall => 2.5,
                        HumanAction::BetMedium => 3.0,
                        HumanAction::BetLarge => 4.0,
                        HumanAction::BetOverbet => 6.0,
                        _ => 3.0,
                    };
                    ((base_bb + limpers) * bb).round() as i64
                } else {
                    let ip = is_in_position(view);
                    let mult = match class {
                        HumanAction::BetSmall => 2.5,
                        HumanAction::BetMedium => {
                            if ip {
                                3.0
                            } else {
                                3.5
                            }
                        }
                        HumanAction::BetLarge => {
                            if ip {
                                3.75
                            } else {
                                4.25
                            }
                        }
                        HumanAction::BetOverbet => 5.5,
                        _ => 3.25,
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
                    HumanAction::BetOverbet => 1.30,
                    _ => 0.60,
                };
                my_bet + to_call + (eff_pot * frac).round() as i64
            };
            let clamped = target.clamp(legal.min_to, legal.max_to);
            Action { kind, amount: Some(clamped) }
        }
    }
}

/// Count preflop limpers (calls before the first preflop raise).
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

/// Whether `view.seat` acts last among remaining non-folded players postflop.
fn is_in_position(view: &SeatView) -> bool {
    // `seat_order` runs clockwise from left of button, ending with button.
    let active_last = view.seat_order.iter().rev().copied().find(|&s| !view.folded[s]);
    active_last == Some(view.seat)
}

/// Position bucket: 0=SB, 1=BB, 2=EP/UTG, 3=MP, 4=CO, 5=BTN.
fn position_bucket(view: &SeatView) -> usize {
    let n = view.seat_order.len();
    if n <= 2 {
        return if view.seat == view.button { 5 } else { 1 };
    }
    if view.seat == view.small_blind_seat {
        return 0;
    }
    if view.seat == view.big_blind_seat {
        return 1;
    }
    if view.seat == view.button {
        return 5;
    }
    // Distance clockwise from button (button is at the end of seat_order).
    let pos = view.seat_order.iter().position(|&s| s == view.seat).unwrap_or(2);
    let from_btn = n.saturating_sub(1).saturating_sub(pos);
    if from_btn == 1 {
        4 // Cutoff
    } else if from_btn == 2 {
        3 // Hijack / MP
    } else {
        2 // Early position / UTG
    }
}

/// Effective stack in big blinds relative to the deepest active opponent.
pub fn effective_stack_bb_view(view: &SeatView) -> f64 {
    let my_stack = view.stack();
    let max_opp = view.opponents().into_iter().map(|s| view.stacks[s].unwrap_or(0)).max().unwrap_or(my_stack);
    let eff = my_stack.min(max_opp).max(0);
    eff as f64 / view.config.big_blind.max(1) as f64
}

/// Fast straight-draw detector over sorted unique ranks (0..=12, ace=12).
/// Returns `(has_oesd, has_gutshot)`.
fn straight_draws(ranks: &[u8]) -> (bool, bool) {
    let mut mask = 0u16;
    for &r in ranks {
        mask |= 1u16 << r;
        if r == 12 {
            // Ace also plays low (below deuce).
            mask |= 1u16 << 13;
        }
    }
    // Check every 5-rank straight window: wheel (A,2,3,4,5) plus 2..6 through T..A.
    let mut missing_ranks = 0u16;
    for start in 0..=8u8 {
        let win = 0b11111u16 << start;
        let hit = (mask & win).count_ones();
        if hit == 4 {
            let miss = win & !mask;
            missing_ranks |= miss;
        }
    }
    // Wheel window: A (bit 12), 2 (0), 3 (1), 4 (2), 5 (3).
    let wheel = (1u16 << 12) | 0b1111u16;
    if (mask & wheel).count_ones() == 4 {
        missing_ranks |= wheel & !mask;
    }
    let completions = missing_ranks.count_ones();
    (completions >= 2, completions == 1)
}

/// Extract the fixed-length [`FEATURE_DIM`] poker feature vector directly from a [`SeatView`].
///
/// Works with either known hole cards (`view.hole_cards.is_some()`) or public-only
/// information (`view.hole_cards.is_none()`), setting feature `0` (`has_cards`)
/// accordingly. Never inspects any opponent's private cards.
pub fn extract_features(view: &SeatView) -> [f32; FEATURE_DIM] {
    let mut f = [0.0f32; FEATURE_DIM];
    let bb = view.config.big_blind.max(1) as f64;
    let legal = view.legal;
    let my_bet = view.street_bets[view.seat];
    let to_call = legal.map_or((view.current_bet - my_bet).max(0), |l| l.call);
    let pot = view.pot.max(1) as f64;
    let eff_bb = effective_stack_bb_view(view);
    let spr = (view.stack().max(0) as f64) / pot;

    // 0: has hole cards indicator
    f[0] = if view.hole_cards.is_some() { 1.0 } else { 0.0 };

    // 1..5: street one-hot
    f[1 + view.street as usize] = 1.0;

    // 5..8: seat format (HU / 6max / 9max)
    let fmt = SeatFormat::from_seats(view.seat_order.len()).unwrap_or(SeatFormat::SixMax);
    f[5 + fmt as usize] = 1.0;

    // 8..10: active opponents normalized & HU-pot flag
    let active_opps = view.opponents().len();
    f[8] = (active_opps as f32 / 8.0).clamp(0.0, 1.0);
    f[9] = if active_opps <= 1 { 1.0 } else { 0.0 };

    // 10..16: position one-hot (SB, BB, EP, MP, CO, BTN)
    f[10 + position_bucket(view)] = 1.0;
    // 16: in position postflop
    f[16] = if is_in_position(view) { 1.0 } else { 0.0 };

    // 17..23: stack depth (log scaled + 5 buckets)
    f[17] = ((eff_bb.max(1.0)).ln() / 6.0).clamp(0.0, 1.5) as f32;
    let depth_idx = if eff_bb <= 25.0 {
        0
    } else if eff_bb <= 50.0 {
        1
    } else if eff_bb <= 85.0 {
        2
    } else if eff_bb <= 135.0 {
        3
    } else {
        4
    };
    f[18 + depth_idx] = 1.0;

    // 23..28: SPR (log scaled + 4 buckets)
    f[23] = ((spr + 1.0).ln() / 4.0).clamp(0.0, 1.5) as f32;
    let spr_idx = if spr < 1.0 {
        0
    } else if spr < 3.0 {
        1
    } else if spr < 7.0 {
        2
    } else {
        3
    };
    f[24 + spr_idx] = 1.0;

    // 28..37: pot odds & facing bet geometry
    let pot_odds = if to_call > 0 { to_call as f64 / (pot + to_call as f64) } else { 0.0 };
    f[28] = pot_odds as f32;
    f[29] = if to_call > 0 { 1.0 } else { 0.0 };
    let facing_all_in = to_call > 0 && to_call >= view.stack();
    f[30] = if facing_all_in { 1.0 } else { 0.0 };
    let facing_pot_frac = if to_call > 0 { to_call as f64 / pot } else { 0.0 };
    f[31] = facing_pot_frac.min(3.0) as f32 / 3.0;
    if to_call > 0 {
        let fb = if facing_pot_frac <= 0.40 {
            0
        } else if facing_pot_frac <= 0.75 {
            1
        } else if facing_pot_frac <= 1.20 {
            2
        } else {
            3
        };
        f[32 + fb] = 1.0;
    }
    f[36] = ((to_call as f64 / bb + 1.0).ln() / 5.0).clamp(0.0, 1.5) as f32;

    // 37..51: street line & betting history
    let mut pf_raises = 0usize;
    let mut pf_aggressor: Option<usize> = None;
    for a in &view.actions {
        if a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise) {
            pf_raises += 1;
            pf_aggressor = Some(a.seat);
        }
    }
    f[37 + pf_raises.min(3)] = 1.0; // 37..41: pf raises 0, 1, 2, 3+

    let limpers = count_preflop_limpers(view);
    f[41] = if view.street == Street::Preflop && limpers == 1 { 1.0 } else { 0.0 };
    f[42] = if view.street == Street::Preflop && limpers >= 2 { 1.0 } else { 0.0 };

    let street_aggs = view.street_actions().filter(|a| matches!(a.kind, ActionKind::Bet | ActionKind::Raise)).count();
    f[43 + street_aggs.min(3)] = 1.0; // 43..47: street raises 0, 1, 2, 3+

    f[47] = if pf_aggressor == Some(view.seat) { 1.0 } else { 0.0 };
    let acted_this_street = view.street_actions().any(|a| a.seat == view.seat);
    f[48] = if acted_this_street { 1.0 } else { 0.0 };
    let prev_checked_through = if view.street != Street::Preflop {
        let prev = Street::ALL[view.street as usize - 1];
        !view.actions.iter().any(|a| a.street == prev && matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
    } else {
        false
    };
    f[49] = if prev_checked_through { 1.0 } else { 0.0 };
    f[50] = if legal.is_some_and(|l| l.raise_kind.is_some()) { 1.0 } else { 0.0 };

    // 51..61: board texture (postflop)
    if view.board.len() >= 3 {
        let mut suit_counts = [0u8; 4];
        let mut rank_counts = [0u8; 13];
        let mut b_ranks = Vec::with_capacity(5);
        for &c in &view.board {
            suit_counts[suit(c) as usize] += 1;
            let r = rank(c);
            rank_counts[r as usize] += 1;
            b_ranks.push(r);
        }
        let max_suit = suit_counts.into_iter().max().unwrap_or(0);
        let max_rank_mult = rank_counts.into_iter().max().unwrap_or(0);
        let pairs_on_board = rank_counts.iter().filter(|&&c| c >= 2).count();

        f[51] = if max_suit >= 3 { 1.0 } else { 0.0 }; // monotone / flush possible
        f[52] = if max_suit == 2 { 1.0 } else { 0.0 }; // two-tone
        f[53] = if max_suit == 1 { 1.0 } else { 0.0 }; // rainbow
        f[54] = if max_rank_mult >= 2 { 1.0 } else { 0.0 }; // paired board
        f[55] = if max_rank_mult >= 3 || pairs_on_board >= 2 { 1.0 } else { 0.0 }; // trips / two-pair board

        // Connectedness: max number of distinct board ranks in any 5-rank window.
        let mut b_mask = 0u16;
        for &r in &b_ranks {
            b_mask |= 1u16 << r;
        }
        let mut max_win = 0u32;
        for start in 0..=8u8 {
            max_win = max_win.max((b_mask & (0b11111u16 << start)).count_ones());
        }
        max_win = max_win.max((b_mask & ((1u16 << 12) | 0b1111u16)).count_ones());
        f[56] = if max_win >= 3 { 1.0 } else { 0.0 }; // wet / connected
        f[57] = if max_win >= 4 { 1.0 } else { 0.0 }; // 4-liner straight board

        let hi_b = b_ranks.iter().copied().max().unwrap_or(0);
        f[58] = if hi_b == 12 { 1.0 } else { 0.0 }; // Ace-high board
        f[59] = if hi_b == 11 { 1.0 } else { 0.0 }; // King-high board
        f[60] = hi_b as f32 / 12.0; // normalized board high rank
    }

    // 61..96: hole-card features (preflop structure, made hand, draws, blockers)
    if let Some(hole) = view.hole_cards {
        let r0 = rank(hole[0]);
        let r1 = rank(hole[1]);
        let (hi, lo) = if r0 >= r1 { (r0, r1) } else { (r1, r0) };
        let suited = suit(hole[0]) == suit(hole[1]);
        let pair = hi == lo;
        let gap = hi - lo;

        // 61..74: preflop hand features (also informative postflop)
        f[61] = if pair { 1.0 } else { 0.0 };
        f[62] = if pair && hi >= 9 { 1.0 } else { 0.0 }; // JJ+
        f[63] = if pair && (5..9).contains(&hi) { 1.0 } else { 0.0 }; // 77-TT
        f[64] = if suited { 1.0 } else { 0.0 };
        f[65] = if !pair && gap == 1 { 1.0 } else { 0.0 }; // connector
        f[66] = if !pair && gap == 2 { 1.0 } else { 0.0 }; // 1-gapper
        f[67] = hi as f32 / 12.0;
        f[68] = lo as f32 / 12.0;
        f[69] = if hi == 12 { 1.0 } else { 0.0 }; // Ace-x
        f[70] = if hi >= 8 && lo >= 8 { 1.0 } else { 0.0 }; // Broadway-broadway (T+)
        let chen = chen_score(hole);
        f[71] = ((chen + 1) as f32 / 21.0).clamp(0.0, 1.0);
        // Coarse preflop strength tiers
        f[72] = if chen >= 12 { 1.0 } else { 0.0 }; // premium (top ~5%)
        f[73] = if (9..12).contains(&chen) { 1.0 } else { 0.0 }; // strong (~5-15%)
        f[74] = if (6..9).contains(&chen) { 1.0 } else { 0.0 }; // playable (~15-35%)

        // 75..96: postflop made hand, relative pair strength, draws, and blockers
        if view.board.len() >= 3 {
            let mut all_cards = Vec::with_capacity(7);
            all_cards.extend_from_slice(&hole);
            all_cards.extend_from_slice(&view.board);
            let rank_val = evaluate(&all_cards);

            // 75..82: hand category (High Card, Pair, Two Pair, Trips/Set, Straight, Flush, FH+)
            let cat = if rank_val <= MAX_FULL_HOUSE {
                6 // FH / Quads / SF
            } else if rank_val <= MAX_FLUSH {
                5
            } else if rank_val <= MAX_STRAIGHT {
                4
            } else if rank_val <= MAX_THREE_OF_A_KIND {
                3
            } else if rank_val <= MAX_TWO_PAIR {
                2
            } else if rank_val <= MAX_PAIR {
                1
            } else {
                0
            };
            f[75 + cat] = 1.0;

            // 82: overall normalized showdown strength (1.0 = royal flush, 0.0 = worst high card)
            f[82] = 1.0 - (rank_val.saturating_sub(1) as f32 / (MAX_HIGH_CARD - 1) as f32);

            // Relative pair & kicker features
            let mut b_ranks_sorted: Vec<u8> = view.board.iter().map(|&c| rank(c)).collect();
            b_ranks_sorted.sort_unstable();
            b_ranks_sorted.dedup();
            let top_b = *b_ranks_sorted.last().unwrap_or(&0);
            let second_b = if b_ranks_sorted.len() >= 2 { b_ranks_sorted[b_ranks_sorted.len() - 2] } else { 0 };
            let hole_hits_top = r0 == top_b || r1 == top_b;
            let hole_hits_second = r0 == second_b || r1 == second_b;
            let kicker = if r0 == top_b { r1 } else { r0 };

            // 83: overpair
            f[83] = if pair && hi > top_b { 1.0 } else { 0.0 };
            // 84: top pair good kicker (J+ kicker)
            f[84] = if cat == 1 && hole_hits_top && kicker >= 9 { 1.0 } else { 0.0 };
            // 85: top pair weak kicker
            f[85] = if cat == 1 && hole_hits_top && kicker < 9 { 1.0 } else { 0.0 };
            // 86: second/middle pair (using a hole card)
            f[86] = if cat == 1 && !hole_hits_top && (hole_hits_second || (pair && hi > second_b && hi < top_b)) {
                1.0
            } else {
                0.0
            };
            // 87: pocket set (trips with pocket pair) or two-hole-card two-pair
            let board_rank_hits = view.board.iter().filter(|&&c| rank(c) == r0 || rank(c) == r1).count();
            f[87] = if (cat == 3 && pair && board_rank_hits >= 1) || (cat == 2 && !pair && board_rank_hits >= 2) {
                1.0
            } else {
                0.0
            };

            // Draws (meaningful on flop and turn)
            let mut total_suits = [0u8; 4];
            let mut board_suits = [0u8; 4];
            for &c in &view.board {
                board_suits[suit(c) as usize] += 1;
                total_suits[suit(c) as usize] += 1;
            }
            for &c in &hole {
                total_suits[suit(c) as usize] += 1;
            }
            let has_fd = view.board.len() < 5 && (0..4).any(|s| total_suits[s] == 4 && total_suits[s] > board_suits[s]);
            let has_nfd = has_fd
                && (0..4).any(|s| total_suits[s] == 4 && hole.iter().any(|&c| suit(c) == s as u8 && rank(c) == 12));
            let has_bdfd = view.board.len() == 3
                && !has_fd
                && (0..4).any(|s| total_suits[s] == 3 && total_suits[s] > board_suits[s]);

            let mut all_ranks: Vec<u8> = all_cards.iter().map(|&c| rank(c)).collect();
            all_ranks.sort_unstable();
            all_ranks.dedup();
            let (oesd, gutshot) =
                if view.board.len() < 5 && cat < 4 { straight_draws(&all_ranks) } else { (false, false) };

            // 88..92: flush draw, nut flush draw, OESD, gutshot/BDFD
            f[88] = if has_fd { 1.0 } else { 0.0 };
            f[89] = if has_nfd { 1.0 } else { 0.0 };
            f[90] = if oesd { 1.0 } else { 0.0 };
            f[91] = if gutshot || has_bdfd { 1.0 } else { 0.0 };

            // 92: overcards count normalized (0, 0.5, 1.0)
            let overcards = hole.iter().filter(|&&c| rank(c) > top_b).count();
            f[92] = overcards as f32 / 2.0;

            // 93..96: blockers (nut flush blocker, 2nd-nut flush blocker, top board-rank blocker)
            let flush_suit = (0..4).find(|&s| board_suits[s] >= 3);
            let nut_flush_blocker =
                flush_suit.is_some_and(|fs| hole.iter().any(|&c| suit(c) == fs as u8 && rank(c) == 12));
            let king_flush_blocker =
                flush_suit.is_some_and(|fs| hole.iter().any(|&c| suit(c) == fs as u8 && rank(c) == 11));
            f[93] = if nut_flush_blocker { 1.0 } else { 0.0 };
            f[94] = if king_flush_blocker { 1.0 } else { 0.0 };
            f[95] = if hole_hits_top { 1.0 } else { 0.0 };
        }
    }

    // Sanity check: keep unused constants referenced via MAX_STRAIGHT_FLUSH / MAX_FOUR_OF_A_KIND.
    let _ = (MAX_STRAIGHT_FLUSH, MAX_FOUR_OF_A_KIND);
    f
}

/// Streaming accumulator for human macro reference statistics.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct MacroAccumulator {
    pub seat_hands: u64,
    pub decisions: u64,
    pub vpip: u64,
    pub pfr: u64,
    pub limped: u64,
    pub open_shoved: u64,
    pub three_bet_opp: u64,
    pub three_bet: u64,
    pub four_bet_opp: u64,
    pub four_bet: u64,
    pub saw_flop: u64,
    pub cbet_opp: u64,
    pub cbet: u64,
    pub check_raise_opp: u64,
    pub check_raise: u64,
    pub wtsd: u64,
    pub wsd_known: u64,
    pub wsd_won: u64,
    pub postflop_bets_raises: u64,
    pub postflop_calls: u64,
    pub action_counts: [u64; NUM_ACTIONS],
    pub preflop_open_hist: [u64; 8],
    pub preflop_open_bb_sum_by_limpers: [f64; 3],
    pub preflop_open_cnt_by_limpers: [u64; 3],
    pub preflop_3bet_hist: [u64; 6],
    pub preflop_3bet_mult_ip_sum: f64,
    pub preflop_3bet_mult_ip_cnt: u64,
    pub preflop_3bet_mult_oop_sum: f64,
    pub preflop_3bet_mult_oop_cnt: u64,
    pub postflop_pot_hist: [u64; 7],
}

impl MacroAccumulator {
    pub fn record_seat_summary(&mut self, s: &SeatHandSummary) {
        self.seat_hands += 1;
        if s.vpip {
            self.vpip += 1;
        }
        if s.pfr {
            self.pfr += 1;
        }
        if s.limped {
            self.limped += 1;
        }
        if s.open_shoved {
            self.open_shoved += 1;
        }
        if s.three_bet_opp {
            self.three_bet_opp += 1;
        }
        if s.three_bet {
            self.three_bet += 1;
        }
        if s.four_bet_opp {
            self.four_bet_opp += 1;
        }
        if s.four_bet {
            self.four_bet += 1;
        }
        if s.saw_flop {
            self.saw_flop += 1;
        }
        if s.cbet_opp {
            self.cbet_opp += 1;
        }
        if s.cbet {
            self.cbet += 1;
        }
        if s.check_raise_opp {
            self.check_raise_opp += 1;
        }
        if s.check_raise {
            self.check_raise += 1;
        }
        if s.went_to_showdown {
            self.wtsd += 1;
        }
        if let Some(won) = s.won_at_showdown {
            self.wsd_known += 1;
            if won {
                self.wsd_won += 1;
            }
        }
        self.postflop_bets_raises += u64::from(s.postflop_bets_raises);
        self.postflop_calls += u64::from(s.postflop_calls);
    }

    pub fn record_decision(&mut self, d: &PhhDecision) {
        self.decisions += 1;
        let cls = classify_action(&d.view, d.action);
        self.action_counts[cls as usize] += 1;

        if matches!(d.action.kind, ActionKind::Bet | ActionKind::Raise) {
            let to = d.action.amount.unwrap_or(d.view.current_bet);
            let bb = d.view.config.big_blind.max(1) as f64;
            if d.view.street == Street::Preflop {
                if d.preflop_raises_before == 0 {
                    let x_bb = to as f64 / bb;
                    let bucket = if d.all_in {
                        7
                    } else if x_bb <= 2.25 {
                        0
                    } else if x_bb <= 2.75 {
                        1
                    } else if x_bb <= 3.25 {
                        2
                    } else if x_bb <= 3.75 {
                        3
                    } else if x_bb <= 4.50 {
                        4
                    } else if x_bb <= 6.00 {
                        5
                    } else {
                        6
                    };
                    self.preflop_open_hist[bucket] += 1;
                    if !d.all_in && x_bb <= 12.0 {
                        let li = (d.preflop_limpers as usize).min(2);
                        self.preflop_open_bb_sum_by_limpers[li] += x_bb;
                        self.preflop_open_cnt_by_limpers[li] += 1;
                    }
                } else if d.preflop_raises_before == 1 {
                    let mult = to as f64 / d.view.current_bet.max(1) as f64;
                    let bucket = if d.all_in {
                        5
                    } else if mult <= 2.50 {
                        0
                    } else if mult <= 3.25 {
                        1
                    } else if mult <= 4.00 {
                        2
                    } else if mult <= 5.00 {
                        3
                    } else {
                        4
                    };
                    self.preflop_3bet_hist[bucket] += 1;
                    if !d.all_in && mult <= 10.0 {
                        if is_in_position(&d.view) {
                            self.preflop_3bet_mult_ip_sum += mult;
                            self.preflop_3bet_mult_ip_cnt += 1;
                        } else {
                            self.preflop_3bet_mult_oop_sum += mult;
                            self.preflop_3bet_mult_oop_cnt += 1;
                        }
                    }
                }
            } else {
                let added = (to - d.view.street_bets[d.seat]).max(0);
                let pot_frac = added as f64 / d.pot_before.max(1) as f64;
                let bucket = if d.all_in {
                    6
                } else if pot_frac <= 0.35 {
                    0
                } else if pot_frac <= 0.55 {
                    1
                } else if pot_frac <= 0.75 {
                    2
                } else if pot_frac <= 1.05 {
                    3
                } else if pot_frac <= 1.50 {
                    4
                } else {
                    5
                };
                self.postflop_pot_hist[bucket] += 1;
            }
        }
    }

    pub fn merge(&mut self, other: &MacroAccumulator) {
        self.seat_hands += other.seat_hands;
        self.decisions += other.decisions;
        self.vpip += other.vpip;
        self.pfr += other.pfr;
        self.limped += other.limped;
        self.open_shoved += other.open_shoved;
        self.three_bet_opp += other.three_bet_opp;
        self.three_bet += other.three_bet;
        self.four_bet_opp += other.four_bet_opp;
        self.four_bet += other.four_bet;
        self.saw_flop += other.saw_flop;
        self.cbet_opp += other.cbet_opp;
        self.cbet += other.cbet;
        self.check_raise_opp += other.check_raise_opp;
        self.check_raise += other.check_raise;
        self.wtsd += other.wtsd;
        self.wsd_known += other.wsd_known;
        self.wsd_won += other.wsd_won;
        self.postflop_bets_raises += other.postflop_bets_raises;
        self.postflop_calls += other.postflop_calls;
        for i in 0..NUM_ACTIONS {
            self.action_counts[i] += other.action_counts[i];
        }
        for i in 0..8 {
            self.preflop_open_hist[i] += other.preflop_open_hist[i];
        }
        for i in 0..3 {
            self.preflop_open_bb_sum_by_limpers[i] += other.preflop_open_bb_sum_by_limpers[i];
            self.preflop_open_cnt_by_limpers[i] += other.preflop_open_cnt_by_limpers[i];
        }
        for i in 0..6 {
            self.preflop_3bet_hist[i] += other.preflop_3bet_hist[i];
        }
        self.preflop_3bet_mult_ip_sum += other.preflop_3bet_mult_ip_sum;
        self.preflop_3bet_mult_ip_cnt += other.preflop_3bet_mult_ip_cnt;
        self.preflop_3bet_mult_oop_sum += other.preflop_3bet_mult_oop_sum;
        self.preflop_3bet_mult_oop_cnt += other.preflop_3bet_mult_oop_cnt;
        for i in 0..7 {
            self.postflop_pot_hist[i] += other.postflop_pot_hist[i];
        }
    }

    pub fn finalize(&self) -> MacroProfile {
        let pct = |n: u64, d: u64| if d > 0 { 100.0 * n as f64 / d as f64 } else { 0.0 };
        let norm_hist = |counts: &[u64]| -> Vec<f64> {
            let total: u64 = counts.iter().sum();
            if total == 0 { vec![0.0; counts.len()] } else { counts.iter().map(|&c| c as f64 / total as f64).collect() }
        };
        let mut open_bb_by_limpers = [0.0; 3];
        for (i, slot) in open_bb_by_limpers.iter_mut().enumerate() {
            if self.preflop_open_cnt_by_limpers[i] > 0 {
                *slot = self.preflop_open_bb_sum_by_limpers[i] / self.preflop_open_cnt_by_limpers[i] as f64;
            }
        }
        MacroProfile {
            seat_hands: self.seat_hands,
            decisions: self.decisions,
            vpip_pct: pct(self.vpip, self.seat_hands),
            pfr_pct: pct(self.pfr, self.seat_hands),
            limp_pct: pct(self.limped, self.seat_hands),
            open_shove_pct: pct(self.open_shoved, self.seat_hands),
            three_bet_pct: pct(self.three_bet, self.three_bet_opp),
            four_bet_pct: pct(self.four_bet, self.four_bet_opp),
            cbet_pct: pct(self.cbet, self.cbet_opp),
            check_raise_pct: pct(self.check_raise, self.check_raise_opp),
            wtsd_pct: pct(self.wtsd, self.saw_flop),
            wsd_pct: pct(self.wsd_won, self.wsd_known),
            aggression_factor: if self.postflop_calls > 0 {
                self.postflop_bets_raises as f64 / self.postflop_calls as f64
            } else {
                0.0
            },
            mean_open_bb_0_limpers: open_bb_by_limpers[0],
            mean_open_bb_1_limper: open_bb_by_limpers[1],
            mean_open_bb_2plus_limpers: open_bb_by_limpers[2],
            mean_3bet_mult_ip: if self.preflop_3bet_mult_ip_cnt > 0 {
                self.preflop_3bet_mult_ip_sum / self.preflop_3bet_mult_ip_cnt as f64
            } else {
                0.0
            },
            mean_3bet_mult_oop: if self.preflop_3bet_mult_oop_cnt > 0 {
                self.preflop_3bet_mult_oop_sum / self.preflop_3bet_mult_oop_cnt as f64
            } else {
                0.0
            },
            action_dist: norm_hist(&self.action_counts),
            preflop_open_hist: norm_hist(&self.preflop_open_hist),
            preflop_3bet_hist: norm_hist(&self.preflop_3bet_hist),
            postflop_pot_hist: norm_hist(&self.postflop_pot_hist),
        }
    }
}

/// Finalized macro benchmark profile for one slice (e.g., `6max_100bb`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MacroProfile {
    pub seat_hands: u64,
    pub decisions: u64,
    pub vpip_pct: f64,
    pub pfr_pct: f64,
    pub limp_pct: f64,
    pub open_shove_pct: f64,
    pub three_bet_pct: f64,
    pub four_bet_pct: f64,
    pub cbet_pct: f64,
    pub check_raise_pct: f64,
    pub wtsd_pct: f64,
    pub wsd_pct: f64,
    pub aggression_factor: f64,
    pub mean_open_bb_0_limpers: f64,
    pub mean_open_bb_1_limper: f64,
    pub mean_open_bb_2plus_limpers: f64,
    pub mean_3bet_mult_ip: f64,
    pub mean_3bet_mult_oop: f64,
    pub action_dist: Vec<f64>,
    pub preflop_open_hist: Vec<f64>,
    pub preflop_3bet_hist: Vec<f64>,
    pub postflop_pot_hist: Vec<f64>,
}

/// Corpus-wide macro profile table stratified by seat format and stack depth.
#[derive(Clone, Debug, Default)]
pub struct CorpusProfiler {
    pub total_hands: u64,
    pub overall: MacroAccumulator,
    pub by_format: [MacroAccumulator; 3],
    pub by_cell: [[MacroAccumulator; 3]; 3],
}

impl CorpusProfiler {
    pub fn record_hand(&mut self, hand: &ReplayedHand) {
        self.total_hands += 1;
        let fi = hand.format as usize;
        let di = hand.depth_bucket as usize;
        for s in &hand.seat_summaries {
            self.overall.record_seat_summary(s);
            self.by_format[fi].record_seat_summary(s);
            self.by_cell[fi][di].record_seat_summary(s);
        }
        for d in &hand.decisions {
            self.overall.record_decision(d);
            self.by_format[fi].record_decision(d);
            self.by_cell[fi][di].record_decision(d);
        }
    }

    pub fn merge(&mut self, other: &CorpusProfiler) {
        self.total_hands += other.total_hands;
        self.overall.merge(&other.overall);
        for fi in 0..3 {
            self.by_format[fi].merge(&other.by_format[fi]);
            for di in 0..3 {
                self.by_cell[fi][di].merge(&other.by_cell[fi][di]);
            }
        }
    }

    pub fn finalize(&self) -> CorpusProfileReport {
        let mut cells = BTreeMap::new();
        for fmt in SeatFormat::ALL {
            cells.insert(fmt.name().to_string(), self.by_format[fmt as usize].finalize());
            for depth in DepthBucket::ALL {
                let key = format!("{}_{}", fmt.name(), depth.name());
                cells.insert(key, self.by_cell[fmt as usize][depth as usize].finalize());
            }
        }
        CorpusProfileReport { total_hands: self.total_hands, overall: self.overall.finalize(), slices: cells }
    }
}

/// Serializable corpus macro profile report.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CorpusProfileReport {
    pub total_hands: u64,
    pub overall: MacroProfile,
    pub slices: BTreeMap<String, MacroProfile>,
}

/// Compact per-player macro accumulator used for clustering real human style archetypes.
#[derive(Clone, Debug, Default)]
pub struct PlayerStatAccum {
    pub hands: u32,
    pub vpip: u32,
    pub pfr: u32,
    pub limp: u32,
    pub three_bet_opp: u32,
    pub three_bet: u32,
    pub saw_flop: u32,
    pub cbet_opp: u32,
    pub cbet: u32,
    pub wtsd: u32,
    pub post_agg: u32,
    pub post_call: u32,
}

impl PlayerStatAccum {
    pub fn record(&mut self, s: &SeatHandSummary) {
        self.hands += 1;
        if s.vpip {
            self.vpip += 1;
        }
        if s.pfr {
            self.pfr += 1;
        }
        if s.limped {
            self.limp += 1;
        }
        if s.three_bet_opp {
            self.three_bet_opp += 1;
        }
        if s.three_bet {
            self.three_bet += 1;
        }
        if s.saw_flop {
            self.saw_flop += 1;
        }
        if s.cbet_opp {
            self.cbet_opp += 1;
        }
        if s.cbet {
            self.cbet += 1;
        }
        if s.went_to_showdown {
            self.wtsd += 1;
        }
        self.post_agg += s.postflop_bets_raises;
        self.post_call += s.postflop_calls;
    }

    /// 7-D behavioral stat vector: `[vpip, pfr, limp, 3bet, cbet, wtsd, af_capped]`.
    pub fn stat_vec(&self) -> [f64; 7] {
        let h = self.hands.max(1) as f64;
        let vpip = self.vpip as f64 / h;
        let pfr = self.pfr as f64 / h;
        let limp = self.limp as f64 / h;
        let three_bet = if self.three_bet_opp >= 3 { self.three_bet as f64 / self.three_bet_opp as f64 } else { 0.06 };
        let cbet = if self.cbet_opp >= 3 { self.cbet as f64 / self.cbet_opp as f64 } else { 0.55 };
        let wtsd = if self.saw_flop >= 5 { self.wtsd as f64 / self.saw_flop as f64 } else { 0.27 };
        let af = (self.post_agg as f64 / (self.post_call as f64 + 1.0)).min(6.0);
        [vpip, pfr, limp, three_bet, cbet, wtsd, af]
    }
}

/// Summary of one clustered real-human style archetype.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArchetypeCentroid {
    pub archetype: Archetype,
    pub label: String,
    pub player_count: usize,
    pub share_pct: f64,
    pub vpip_pct: f64,
    pub pfr_pct: f64,
    pub limp_pct: f64,
    pub three_bet_pct: f64,
    pub cbet_pct: f64,
    pub wtsd_pct: f64,
    pub aggression_factor: f64,
    /// Standardized centroid used to classify players into this archetype.
    pub norm_centroid: [f64; 7],
}

/// Fitted archetype clustering model (standardization params + 6 semantic centroids).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArchetypeClusters {
    pub mean: [f64; 7],
    pub std: [f64; 7],
    pub centroids: Vec<ArchetypeCentroid>,
}

impl ArchetypeClusters {
    /// Classify a player's 7-D stat vector to the closest semantic archetype.
    pub fn classify(&self, raw: [f64; 7]) -> Archetype {
        let mut z = [0.0; 7];
        for i in 0..7 {
            z[i] = (raw[i] - self.mean[i]) / self.std[i].max(1e-6);
        }
        let mut best_arch = Archetype::TagRegular;
        let mut best_dist = f64::INFINITY;
        for c in &self.centroids {
            let d: f64 = (0..7).map(|i| (z[i] - c.norm_centroid[i]).powi(2)).sum();
            if d < best_dist {
                best_dist = d;
                best_arch = c.archetype;
            }
        }
        best_arch
    }
}

/// Deterministically split a player ID into train (`false`) or held-out test (`true`)
/// using SHA-256 so train and test sets have strictly disjoint players and hands.
pub fn is_held_out_player(player: &str, test_fraction_pct: u32) -> bool {
    let mut hasher = Sha256::new();
    hasher.update(b"rivermind-p10-split-v1:");
    hasher.update(player.as_bytes());
    let digest = hasher.finalize();
    let bucket = u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]) % 100;
    bucket < test_fraction_pct
}

/// Deterministic k-means++ clustering of real players into the 6 canonical archetypes.
pub fn cluster_players(players: &HashMap<String, PlayerStatAccum>, min_hands: u32, seed: u64) -> ArchetypeClusters {
    // Collect qualifying players in deterministic sorted order.
    let mut names: Vec<&String> = players.iter().filter(|(_, s)| s.hands >= min_hands).map(|(k, _)| k).collect();
    names.sort();

    let vecs: Vec<[f64; 7]> = names.iter().map(|k| players[*k].stat_vec()).collect();
    if vecs.len() < NUM_ARCHETYPES {
        // Fallback canonical archetypes if corpus sample has very few qualifying players.
        let defaults: [(Archetype, [f64; 7]); NUM_ARCHETYPES] = [
            (Archetype::TagRegular, [0.22, 0.18, 0.02, 0.08, 0.62, 0.27, 2.8]),
            (Archetype::LagAction, [0.34, 0.27, 0.04, 0.12, 0.68, 0.29, 3.4]),
            (Archetype::TrickyTrap, [0.25, 0.16, 0.05, 0.07, 0.45, 0.30, 2.5]),
            (Archetype::GrittyHeroCaller, [0.28, 0.14, 0.08, 0.05, 0.50, 0.38, 1.4]),
            (Archetype::TightPassive, [0.15, 0.09, 0.05, 0.03, 0.45, 0.24, 1.3]),
            (Archetype::LooseSplashy, [0.46, 0.14, 0.24, 0.05, 0.52, 0.34, 1.5]),
        ];
        let mean = [0.28, 0.16, 0.08, 0.07, 0.54, 0.30, 2.15];
        let std = [0.10, 0.06, 0.07, 0.03, 0.10, 0.05, 0.80];
        let centroids = defaults
            .into_iter()
            .map(|(arch, v)| {
                let mut z = [0.0; 7];
                for i in 0..7 {
                    z[i] = (v[i] - mean[i]) / std[i];
                }
                ArchetypeCentroid {
                    archetype: arch,
                    label: arch.label().to_string(),
                    player_count: 0,
                    share_pct: 100.0 / NUM_ARCHETYPES as f64,
                    vpip_pct: v[0] * 100.0,
                    pfr_pct: v[1] * 100.0,
                    limp_pct: v[2] * 100.0,
                    three_bet_pct: v[3] * 100.0,
                    cbet_pct: v[4] * 100.0,
                    wtsd_pct: v[5] * 100.0,
                    aggression_factor: v[6],
                    norm_centroid: z,
                }
            })
            .collect();
        return ArchetypeClusters { mean, std, centroids };
    }

    let n = vecs.len() as f64;
    let mut mean = [0.0; 7];
    for v in &vecs {
        for i in 0..7 {
            mean[i] += v[i];
        }
    }
    for m in &mut mean {
        *m /= n;
    }
    let mut std = [0.0; 7];
    for v in &vecs {
        for i in 0..7 {
            let d = v[i] - mean[i];
            std[i] += d * d;
        }
    }
    for s in &mut std {
        *s = (*s / n).sqrt().max(1e-4);
    }

    let zs: Vec<[f64; 7]> = vecs
        .iter()
        .map(|v| {
            let mut z = [0.0; 7];
            for i in 0..7 {
                z[i] = (v[i] - mean[i]) / std[i];
            }
            z
        })
        .collect();

    // Deterministic k-means++ initialization using SplitMix64.
    let mut rng = SplitMix64::new(seed);
    let mut centers = Vec::with_capacity(NUM_ARCHETYPES);
    centers.push(zs[(rng.next_u64() as usize) % zs.len()]);
    let mut min_d2 = vec![f64::INFINITY; zs.len()];
    for _ in 1..NUM_ARCHETYPES {
        let last = *centers.last().unwrap();
        let mut total = 0.0;
        for (idx, z) in zs.iter().enumerate() {
            let d2: f64 = (0..7).map(|i| (z[i] - last[i]).powi(2)).sum();
            if d2 < min_d2[idx] {
                min_d2[idx] = d2;
            }
            total += min_d2[idx];
        }
        let target = rng.next_f64() * total;
        let mut acc = 0.0;
        let mut pick = zs.len() - 1;
        for (idx, &d2) in min_d2.iter().enumerate() {
            acc += d2;
            if acc >= target {
                pick = idx;
                break;
            }
        }
        centers.push(zs[pick]);
    }

    // Lloyd iterations.
    let mut assign = vec![0usize; zs.len()];
    for _ in 0..40 {
        let mut changed = false;
        for (idx, z) in zs.iter().enumerate() {
            let mut best = 0;
            let mut best_d = f64::INFINITY;
            for (c_idx, c) in centers.iter().enumerate() {
                let d: f64 = (0..7).map(|i| (z[i] - c[i]).powi(2)).sum();
                if d < best_d {
                    best_d = d;
                    best = c_idx;
                }
            }
            if assign[idx] != best {
                assign[idx] = best;
                changed = true;
            }
        }
        let mut sums = [[0.0; 7]; NUM_ARCHETYPES];
        let mut counts = [0usize; NUM_ARCHETYPES];
        for (idx, &c) in assign.iter().enumerate() {
            counts[c] += 1;
            for i in 0..7 {
                sums[c][i] += zs[idx][i];
            }
        }
        for c in 0..NUM_ARCHETYPES {
            if counts[c] > 0 {
                for i in 0..7 {
                    centers[c][i] = sums[c][i] / counts[c] as f64;
                }
            }
        }
        if !changed {
            break;
        }
    }

    // Compute raw cluster stats.
    let mut raw_means = [[0.0; 7]; NUM_ARCHETYPES];
    let mut counts = [0usize; NUM_ARCHETYPES];
    for (idx, &c) in assign.iter().enumerate() {
        counts[c] += 1;
        for i in 0..7 {
            raw_means[c][i] += vecs[idx][i];
        }
    }
    for (c, row) in raw_means.iter_mut().enumerate() {
        if counts[c] > 0 {
            for val in row.iter_mut() {
                *val /= counts[c] as f64;
            }
        }
    }

    // Assign each cluster uniquely to one of the 6 semantic archetypes using greedy
    // semantic scoring so labels are stable and interpretable across runs:
    // 1. LooseSplashy: highest (vpip + 2*limp - pfr)
    // 2. LagAction: highest (pfr + 2*three_bet + 0.1*af + 0.5*vpip)
    // 3. TightPassive: lowest (vpip + pfr + 0.15*af)
    // 4. GrittyHeroCaller: highest (wtsd - 0.15*af)
    // 5. TagRegular: highest (pfr/(vpip+0.01) + cbet + 0.1*af)
    // 6. TrickyTrap: remaining cluster
    let mut unused: Vec<usize> = (0..NUM_ARCHETYPES).collect();
    let pick_max = |unused: &mut Vec<usize>, score: &dyn Fn(usize) -> f64| -> usize {
        let pos = unused
            .iter()
            .enumerate()
            .max_by(|&(_, &a), &(_, &b)| score(a).total_cmp(&score(b)))
            .map(|(i, _)| i)
            .unwrap_or(0);
        unused.remove(pos)
    };

    let c_splashy = pick_max(&mut unused, &|c| raw_means[c][0] + 2.0 * raw_means[c][2] - raw_means[c][1]);
    let c_lag = pick_max(&mut unused, &|c| {
        raw_means[c][1] + 2.0 * raw_means[c][3] + 0.08 * raw_means[c][6] + 0.4 * raw_means[c][0]
    });
    let c_nit = pick_max(&mut unused, &|c| -(raw_means[c][0] + raw_means[c][1] + 0.12 * raw_means[c][6]));
    let c_caller = pick_max(&mut unused, &|c| raw_means[c][5] - 0.10 * raw_means[c][6]);
    let c_tag = pick_max(&mut unused, &|c| {
        raw_means[c][1] / (raw_means[c][0] + 0.01) + raw_means[c][4] + 0.08 * raw_means[c][6]
    });
    let c_tricky = unused.remove(0);

    let mapping = [
        (Archetype::TagRegular, c_tag),
        (Archetype::LagAction, c_lag),
        (Archetype::TrickyTrap, c_tricky),
        (Archetype::GrittyHeroCaller, c_caller),
        (Archetype::TightPassive, c_nit),
        (Archetype::LooseSplashy, c_splashy),
    ];

    let total_players = zs.len().max(1) as f64;
    let centroids = mapping
        .into_iter()
        .map(|(arch, c)| ArchetypeCentroid {
            archetype: arch,
            label: arch.label().to_string(),
            player_count: counts[c],
            share_pct: 100.0 * counts[c] as f64 / total_players,
            vpip_pct: raw_means[c][0] * 100.0,
            pfr_pct: raw_means[c][1] * 100.0,
            limp_pct: raw_means[c][2] * 100.0,
            three_bet_pct: raw_means[c][3] * 100.0,
            cbet_pct: raw_means[c][4] * 100.0,
            wtsd_pct: raw_means[c][5] * 100.0,
            aggression_factor: raw_means[c][6],
            norm_centroid: centers[c],
        })
        .collect();

    ArchetypeClusters { mean, std, centroids }
}

/// Compact 2-layer MLP + linear residual human behavioral prior `pi_human(a | s)`
/// with per-archetype hidden & output conditioning (`P10.1`, `P10.2`, `P10.3`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HumanPriorModel {
    pub format_version: u32,
    pub feature_dim: usize,
    pub hidden_dim: usize,
    pub num_actions: usize,
    /// `W1`: `hidden_dim * feature_dim`, row-major.
    pub w1: Vec<f32>,
    /// `b1`: `hidden_dim`.
    pub b1: Vec<f32>,
    /// `W2`: `num_actions * hidden_dim`, row-major.
    pub w2: Vec<f32>,
    /// `b2`: `num_actions`.
    pub b2: Vec<f32>,
    /// Direct residual linear head `W_lin`: `num_actions * feature_dim`, row-major.
    pub w_lin: Vec<f32>,
    /// Per-archetype hidden bias shifts (`NUM_ARCHETYPES` × `hidden_dim`).
    pub arch_hidden: Vec<Vec<f32>>,
    /// Per-archetype output logit shifts (`NUM_ARCHETYPES` × `num_actions`).
    pub arch_out: Vec<Vec<f32>>,
    /// Archetype cluster definitions learned from real human player pools.
    pub clusters: ArchetypeClusters,
    /// Training provenance metadata (no individual hands or player IDs).
    pub metadata: PriorMetadata,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PriorMetadata {
    pub source_corpus: String,
    pub train_examples: u64,
    pub test_examples: u64,
    pub epochs: usize,
    pub seed: u64,
}

/// One labeled training/evaluation example for `pi_human`.
#[derive(Clone, Debug)]
pub struct PriorExample {
    pub features: [f32; FEATURE_DIM],
    pub legal: [bool; NUM_ACTIONS],
    pub label: usize,
    pub archetype: Option<usize>,
    pub weight: f32,
}

/// Training hyperparameters for [`HumanPriorModel::train`].
#[derive(Clone, Debug)]
pub struct TrainConfig {
    pub epochs: usize,
    pub batch_size: usize,
    pub lr: f32,
    pub weight_decay: f32,
    pub arch_epochs: usize,
    pub seed: u64,
}

impl Default for TrainConfig {
    fn default() -> Self {
        Self { epochs: 20, batch_size: 256, lr: 3e-3, weight_decay: 2e-4, arch_epochs: 12, seed: 20261203 }
    }
}

impl HumanPriorModel {
    /// Deterministic He/Xavier initialization.
    pub fn new(clusters: ArchetypeClusters, seed: u64) -> Self {
        let mut rng = SplitMix64::new(seed);
        let scale1 = (2.0 / FEATURE_DIM as f64).sqrt() as f32;
        let scale2 = (1.0 / HIDDEN_DIM as f64).sqrt() as f32;
        let scale_lin = (0.5 / FEATURE_DIM as f64).sqrt() as f32;

        let w1 = (0..HIDDEN_DIM * FEATURE_DIM).map(|_| rng.next_normal() as f32 * scale1).collect();
        let b1 = vec![0.0; HIDDEN_DIM];
        let w2 = (0..NUM_ACTIONS * HIDDEN_DIM).map(|_| rng.next_normal() as f32 * scale2).collect();
        let b2 = vec![0.0; NUM_ACTIONS];
        let w_lin = (0..NUM_ACTIONS * FEATURE_DIM).map(|_| rng.next_normal() as f32 * scale_lin).collect();
        let arch_hidden = vec![vec![0.0; HIDDEN_DIM]; NUM_ARCHETYPES];
        let arch_out = vec![vec![0.0; NUM_ACTIONS]; NUM_ARCHETYPES];

        Self {
            format_version: 1,
            feature_dim: FEATURE_DIM,
            hidden_dim: HIDDEN_DIM,
            num_actions: NUM_ACTIONS,
            w1,
            b1,
            w2,
            b2,
            w_lin,
            arch_hidden,
            arch_out,
            clusters,
            metadata: PriorMetadata::default(),
        }
    }

    /// Forward pass producing masked probabilities over the 7 [`HumanAction`] classes.
    pub fn predict_features(
        &self,
        x: &[f32; FEATURE_DIM],
        legal: &[bool; NUM_ACTIONS],
        archetype: Option<Archetype>,
    ) -> [f64; NUM_ACTIONS] {
        let arch_idx = archetype.map(|a| a as usize);
        let (hidden, logits) = self.forward_raw(x, arch_idx);
        let _ = hidden;
        masked_softmax(&logits, legal)
    }

    /// Query `pi_human(a | s)` directly from a [`SeatView`].
    pub fn predict(&self, view: &SeatView, archetype: Option<Archetype>) -> [f64; NUM_ACTIONS] {
        let x = extract_features(view);
        let legal = legal_mask(view);
        self.predict_features(&x, &legal, archetype)
    }

    fn forward_raw(&self, x: &[f32; FEATURE_DIM], arch_idx: Option<usize>) -> ([f32; HIDDEN_DIM], [f32; NUM_ACTIONS]) {
        let mut h = [0.0f32; HIDDEN_DIM];
        let arch_h = arch_idx.map(|i| &self.arch_hidden[i]);
        for j in 0..HIDDEN_DIM {
            let mut sum = self.b1[j];
            if let Some(ah) = arch_h {
                sum += ah[j];
            }
            let row = &self.w1[j * FEATURE_DIM..(j + 1) * FEATURE_DIM];
            for i in 0..FEATURE_DIM {
                sum += row[i] * x[i];
            }
            // LeakyReLU(0.05) prevents dead hidden units while staying ultra-fast.
            h[j] = if sum > 0.0 { sum } else { 0.05 * sum };
        }
        let mut logits = [0.0f32; NUM_ACTIONS];
        let arch_o = arch_idx.map(|i| &self.arch_out[i]);
        for a in 0..NUM_ACTIONS {
            let mut sum = self.b2[a];
            if let Some(ao) = arch_o {
                sum += ao[a];
            }
            let w2_row = &self.w2[a * HIDDEN_DIM..(a + 1) * HIDDEN_DIM];
            for j in 0..HIDDEN_DIM {
                sum += w2_row[j] * h[j];
            }
            let wl_row = &self.w_lin[a * FEATURE_DIM..(a + 1) * FEATURE_DIM];
            for i in 0..FEATURE_DIM {
                sum += wl_row[i] * x[i];
            }
            logits[a] = sum;
        }
        (h, logits)
    }

    /// Deterministically train the base behavioral prior and archetype offsets with AdamW.
    pub fn train(
        train_data: &[PriorExample],
        clusters: ArchetypeClusters,
        cfg: &TrainConfig,
        source_corpus: &str,
    ) -> Self {
        let mut model = Self::new(clusters, cfg.seed);
        if train_data.is_empty() {
            return model;
        }

        // Phase 1: Train base weights (W1, b1, W2, b2, W_lin) across all training examples.
        let mut adam_w1 = AdamState::new(model.w1.len());
        let mut adam_b1 = AdamState::new(model.b1.len());
        let mut adam_w2 = AdamState::new(model.w2.len());
        let mut adam_b2 = AdamState::new(model.b2.len());
        let mut adam_wl = AdamState::new(model.w_lin.len());

        let mut g_w1 = vec![0.0f32; model.w1.len()];
        let mut g_b1 = vec![0.0f32; model.b1.len()];
        let mut g_w2 = vec![0.0f32; model.w2.len()];
        let mut g_b2 = vec![0.0f32; model.b2.len()];
        let mut g_wl = vec![0.0f32; model.w_lin.len()];

        let mut order: Vec<usize> = (0..train_data.len()).collect();
        let mut rng = SplitMix64::new(cfg.seed ^ 0x9e37_79b9_7f4a_7c15);
        let mut step = 0u32;

        for epoch in 0..cfg.epochs {
            shuffle(&mut order, &mut rng);
            let cos = 0.5 * (1.0 + (std::f64::consts::PI * epoch as f64 / cfg.epochs.max(1) as f64).cos());
            let lr = (cfg.lr as f64 * (0.1 + 0.9 * cos)) as f32;

            for chunk in order.chunks(cfg.batch_size) {
                g_w1.fill(0.0);
                g_b1.fill(0.0);
                g_w2.fill(0.0);
                g_b2.fill(0.0);
                g_wl.fill(0.0);

                let mut w_sum = 0.0f32;
                for &idx in chunk {
                    let ex = &train_data[idx];
                    let (h, logits) = model.forward_raw(&ex.features, None);
                    let probs = masked_softmax(&logits, &ex.legal);
                    let w = ex.weight;
                    w_sum += w;

                    let mut d_logits = [0.0f32; NUM_ACTIONS];
                    for a in 0..NUM_ACTIONS {
                        if ex.legal[a] {
                            let target = if a == ex.label { 1.0 } else { 0.0 };
                            d_logits[a] = (probs[a] as f32 - target) * w;
                        }
                    }

                    let mut d_h = [0.0f32; HIDDEN_DIM];
                    for a in 0..NUM_ACTIONS {
                        let dl = d_logits[a];
                        if dl == 0.0 {
                            continue;
                        }
                        g_b2[a] += dl;
                        let w2_row = &model.w2[a * HIDDEN_DIM..(a + 1) * HIDDEN_DIM];
                        let gw2_row = &mut g_w2[a * HIDDEN_DIM..(a + 1) * HIDDEN_DIM];
                        for j in 0..HIDDEN_DIM {
                            gw2_row[j] += dl * h[j];
                            d_h[j] += dl * w2_row[j];
                        }
                        let gwl_row = &mut g_wl[a * FEATURE_DIM..(a + 1) * FEATURE_DIM];
                        for (gwl, &xi) in gwl_row.iter_mut().zip(&ex.features) {
                            if xi != 0.0 {
                                *gwl += dl * xi;
                            }
                        }
                    }

                    for j in 0..HIDDEN_DIM {
                        let act_grad = if h[j] > 0.0 { 1.0 } else { 0.05 };
                        let dh = d_h[j] * act_grad;
                        g_b1[j] += dh;
                        let gw1_row = &mut g_w1[j * FEATURE_DIM..(j + 1) * FEATURE_DIM];
                        for (gw1, &xi) in gw1_row.iter_mut().zip(&ex.features) {
                            if xi != 0.0 {
                                *gw1 += dh * xi;
                            }
                        }
                    }
                }

                let inv = 1.0 / w_sum.max(1e-6);
                step += 1;
                adam_w1.step(&mut model.w1, &g_w1, inv, lr, cfg.weight_decay, step);
                adam_b1.step(&mut model.b1, &g_b1, inv, lr, 0.0, step);
                adam_w2.step(&mut model.w2, &g_w2, inv, lr, cfg.weight_decay, step);
                adam_b2.step(&mut model.b2, &g_b2, inv, lr, 0.0, step);
                adam_wl.step(&mut model.w_lin, &g_wl, inv, lr, cfg.weight_decay, step);
            }
        }

        // Phase 2: Train archetype-conditioned shifts on archetype-labeled examples
        // (freezing base weights so the base prior remains unperturbed).
        let arch_examples: Vec<usize> =
            train_data.iter().enumerate().filter(|(_, e)| e.archetype.is_some()).map(|(i, _)| i).collect();
        if !arch_examples.is_empty() && cfg.arch_epochs > 0 {
            let mut adam_ah: Vec<AdamState> = (0..NUM_ARCHETYPES).map(|_| AdamState::new(HIDDEN_DIM)).collect();
            let mut adam_ao: Vec<AdamState> = (0..NUM_ARCHETYPES).map(|_| AdamState::new(NUM_ACTIONS)).collect();
            let mut g_ah = vec![vec![0.0f32; HIDDEN_DIM]; NUM_ARCHETYPES];
            let mut g_ao = vec![vec![0.0f32; NUM_ACTIONS]; NUM_ARCHETYPES];
            let mut a_order = arch_examples;
            let mut a_step = 0u32;

            for epoch in 0..cfg.arch_epochs {
                shuffle(&mut a_order, &mut rng);
                let cos = 0.5 * (1.0 + (std::f64::consts::PI * epoch as f64 / cfg.arch_epochs.max(1) as f64).cos());
                let lr = (cfg.lr as f64 * 0.6 * (0.1 + 0.9 * cos)) as f32;
                for chunk in a_order.chunks(cfg.batch_size) {
                    for k in 0..NUM_ARCHETYPES {
                        g_ah[k].fill(0.0);
                        g_ao[k].fill(0.0);
                    }
                    let mut w_counts = [0.0f32; NUM_ARCHETYPES];
                    for &idx in chunk {
                        let ex = &train_data[idx];
                        let k = ex.archetype.unwrap();
                        let (h, logits) = model.forward_raw(&ex.features, Some(k));
                        let probs = masked_softmax(&logits, &ex.legal);
                        let w = ex.weight;
                        w_counts[k] += w;
                        let mut d_h = [0.0f32; HIDDEN_DIM];
                        for a in 0..NUM_ACTIONS {
                            if ex.legal[a] {
                                let target = if a == ex.label { 1.0 } else { 0.0 };
                                let dl = (probs[a] as f32 - target) * w;
                                g_ao[k][a] += dl;
                                let w2_row = &model.w2[a * HIDDEN_DIM..(a + 1) * HIDDEN_DIM];
                                for j in 0..HIDDEN_DIM {
                                    d_h[j] += dl * w2_row[j];
                                }
                            }
                        }
                        for j in 0..HIDDEN_DIM {
                            let act_grad = if h[j] > 0.0 { 1.0 } else { 0.05 };
                            g_ah[k][j] += d_h[j] * act_grad;
                        }
                    }
                    a_step += 1;
                    for k in 0..NUM_ARCHETYPES {
                        if w_counts[k] > 0.0 {
                            let inv = 1.0 / w_counts[k];
                            adam_ah[k].step(&mut model.arch_hidden[k], &g_ah[k], inv, lr, 1e-3, a_step);
                            adam_ao[k].step(&mut model.arch_out[k], &g_ao[k], inv, lr, 1e-3, a_step);
                        }
                    }
                }
            }
        }

        // Ensure every archetype has clean, distinct, well-calibrated behavioral shifts even
        // when one archetype had sparse full-info examples, by anchoring empty archetypes to
        // their real HandHQ cluster centroid log-odds relative to the population mean.
        model.calibrate_sparse_archetypes(train_data);

        model.metadata = PriorMetadata {
            source_corpus: source_corpus.to_string(),
            train_examples: train_data.len() as u64,
            test_examples: 0,
            epochs: cfg.epochs,
            seed: cfg.seed,
        };
        model
    }

    fn calibrate_sparse_archetypes(&mut self, train_data: &[PriorExample]) {
        let mut arch_counts = [0usize; NUM_ARCHETYPES];
        for ex in train_data {
            if let Some(k) = ex.archetype {
                arch_counts[k] += 1;
            }
        }
        let pop_vpip = self.clusters.mean[0].max(0.05);
        let pop_pfr = self.clusters.mean[1].max(0.03);
        let pop_af = self.clusters.mean[6].max(0.5);
        for c in &self.clusters.centroids {
            let k = c.archetype as usize;
            if arch_counts[k] >= 100 {
                continue;
            }
            let vpip_ratio = ((c.vpip_pct / 100.0).max(0.05) / pop_vpip).ln() as f32;
            let pfr_ratio = ((c.pfr_pct / 100.0).max(0.03) / pop_pfr).ln() as f32;
            let af_ratio = (c.aggression_factor.max(0.4) / pop_af).ln() as f32;
            // Apply bounded log-odds shifts (fold vs call vs raise) matching cluster macro profile.
            self.arch_out[k][HumanAction::Fold as usize] = (-0.6 * vpip_ratio).clamp(-0.7, 0.7);
            self.arch_out[k][HumanAction::CheckCall as usize] = (0.35 * vpip_ratio - 0.25 * af_ratio).clamp(-0.6, 0.6);
            let agg_shift = (0.45 * pfr_ratio + 0.35 * af_ratio).clamp(-0.7, 0.7);
            for cls in [HumanAction::BetSmall, HumanAction::BetMedium, HumanAction::BetLarge, HumanAction::BetOverbet] {
                self.arch_out[k][cls as usize] = agg_shift;
            }
            self.arch_out[k][HumanAction::AllIn as usize] = (0.5 * agg_shift).clamp(-0.5, 0.5);
        }
    }

    pub fn save_json(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create_dir_all {}: {e}", parent.display()))?;
        }
        let data = serde_json::to_string_pretty(self).map_err(|e| format!("serialize model: {e}"))?;
        fs::write(path, data).map_err(|e| format!("write {}: {e}", path.display()))
    }

    pub fn load_json(path: &Path) -> Result<Self, String> {
        let data = fs::read_to_string(path).map_err(|e| format!("read {}: {e}", path.display()))?;
        serde_json::from_str(&data).map_err(|e| format!("parse {}: {e}", path.display()))
    }
}

/// Held-out validation metrics comparing a policy/prior against real human decisions.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct EvalMetrics {
    pub label: String,
    pub decisions: u64,
    pub mean_nll: f64,
    pub perplexity: f64,
    pub top1_accuracy_pct: f64,
    pub preflop_nll: f64,
    pub preflop_top1_pct: f64,
    pub postflop_nll: f64,
    pub postflop_top1_pct: f64,
    pub coarse_3class_top1_pct: f64,
    pub action_js_divergence: f64,
    pub sizing_js_divergence: f64,
    pub predicted_action_dist: Vec<f64>,
    pub empirical_action_dist: Vec<f64>,
}

/// Compute Jensen-Shannon divergence (natural log, bounded in `[0, ln 2]`) between two distributions.
pub fn js_divergence(p: &[f64], q: &[f64]) -> f64 {
    assert_eq!(p.len(), q.len());
    let sum_p: f64 = p.iter().sum();
    let sum_q: f64 = q.iter().sum();
    if sum_p <= 0.0 || sum_q <= 0.0 {
        return 0.0;
    }
    let eps = 1e-12;
    let mut kl_pm = 0.0;
    let mut kl_qm = 0.0;
    for (&pi_raw, &qi_raw) in p.iter().zip(q.iter()) {
        let pi = (pi_raw / sum_p).max(0.0);
        let qi = (qi_raw / sum_q).max(0.0);
        let mi = 0.5 * (pi + qi);
        if pi > eps {
            kl_pm += pi * (pi / mi.max(eps)).ln();
        }
        if qi > eps {
            kl_qm += qi * (qi / mi.max(eps)).ln();
        }
    }
    0.5 * (kl_pm + kl_qm)
}

fn coarse_class(a: usize) -> usize {
    if a == 0 {
        0 // Fold
    } else if a == 1 {
        1 // CheckCall
    } else {
        2 // Bet/Raise/AllIn
    }
}

/// Accumulate evaluation metrics from `(predicted_probs, true_label, is_preflop)` tuples.
pub fn score_predictions(label: &str, rows: &[([f64; NUM_ACTIONS], usize, bool)]) -> EvalMetrics {
    let n = rows.len() as f64;
    if rows.is_empty() {
        return EvalMetrics {
            label: label.to_string(),
            decisions: 0,
            mean_nll: 0.0,
            perplexity: 1.0,
            top1_accuracy_pct: 0.0,
            preflop_nll: 0.0,
            preflop_top1_pct: 0.0,
            postflop_nll: 0.0,
            postflop_top1_pct: 0.0,
            coarse_3class_top1_pct: 0.0,
            action_js_divergence: 0.0,
            sizing_js_divergence: 0.0,
            predicted_action_dist: vec![0.0; NUM_ACTIONS],
            empirical_action_dist: vec![0.0; NUM_ACTIONS],
        };
    }

    let mut nll_sum = 0.0;
    let mut top1 = 0u64;
    let mut coarse_top1 = 0u64;
    let mut pf_n = 0u64;
    let mut pf_nll = 0.0;
    let mut pf_top1 = 0u64;
    let mut post_n = 0u64;
    let mut post_nll = 0.0;
    let mut post_top1 = 0u64;

    let mut pred_hist = [0.0f64; NUM_ACTIONS];
    let mut emp_hist = [0.0f64; NUM_ACTIONS];

    for &(probs, truth, is_pf) in rows {
        let p = probs[truth].clamp(1e-6, 1.0);
        let loss = -p.ln();
        nll_sum += loss;

        let argmax = probs.iter().enumerate().max_by(|(_, a), (_, b)| a.total_cmp(b)).map(|(i, _)| i).unwrap_or(1);
        if argmax == truth {
            top1 += 1;
        }
        // Coarse 3-class prediction by summing probabilities over Fold / CheckCall / Agg.
        let c_probs = [probs[0], probs[1], probs[2..].iter().sum()];
        let c_argmax = c_probs.iter().enumerate().max_by(|(_, a), (_, b)| a.total_cmp(b)).map(|(i, _)| i).unwrap_or(1);
        if c_argmax == coarse_class(truth) {
            coarse_top1 += 1;
        }

        if is_pf {
            pf_n += 1;
            pf_nll += loss;
            if argmax == truth {
                pf_top1 += 1;
            }
        } else {
            post_n += 1;
            post_nll += loss;
            if argmax == truth {
                post_top1 += 1;
            }
        }

        for i in 0..NUM_ACTIONS {
            pred_hist[i] += probs[i];
        }
        emp_hist[truth] += 1.0;
    }

    for i in 0..NUM_ACTIONS {
        pred_hist[i] /= n;
        emp_hist[i] /= n;
    }

    let mean_nll = nll_sum / n;
    EvalMetrics {
        label: label.to_string(),
        decisions: rows.len() as u64,
        mean_nll,
        perplexity: mean_nll.exp(),
        top1_accuracy_pct: 100.0 * top1 as f64 / n,
        preflop_nll: if pf_n > 0 { pf_nll / pf_n as f64 } else { 0.0 },
        preflop_top1_pct: if pf_n > 0 { 100.0 * pf_top1 as f64 / pf_n as f64 } else { 0.0 },
        postflop_nll: if post_n > 0 { post_nll / post_n as f64 } else { 0.0 },
        postflop_top1_pct: if post_n > 0 { 100.0 * post_top1 as f64 / post_n as f64 } else { 0.0 },
        coarse_3class_top1_pct: 100.0 * coarse_top1 as f64 / n,
        action_js_divergence: js_divergence(&pred_hist, &emp_hist),
        sizing_js_divergence: js_divergence(&pred_hist[2..], &emp_hist[2..]),
        predicted_action_dist: pred_hist.to_vec(),
        empirical_action_dist: emp_hist.to_vec(),
    }
}

/// Evaluate [`HumanPriorModel`] on a held-out list of [`PhhDecision`]s.
pub fn evaluate_model(
    model: &HumanPriorModel,
    decisions: &[PhhDecision],
    use_archetype: Option<&HashMap<String, Archetype>>,
    label: &str,
) -> EvalMetrics {
    let rows: Vec<_> = decisions
        .iter()
        .map(|d| {
            let arch = use_archetype.and_then(|m| m.get(&d.player).copied());
            let probs = model.predict(&d.view, arch);
            let truth = classify_action(&d.view, d.action) as usize;
            (probs, truth, d.view.street == Street::Preflop)
        })
        .collect();
    score_predictions(label, &rows)
}

/// Evaluate a uniform-over-legal-actions baseline on the same held-out decisions.
pub fn evaluate_uniform_baseline(decisions: &[PhhDecision], label: &str) -> EvalMetrics {
    let rows: Vec<_> = decisions
        .iter()
        .map(|d| {
            let mask = legal_mask(&d.view);
            let count = mask.iter().filter(|&&m| m).count().max(1) as f64;
            let mut probs = [0.0; NUM_ACTIONS];
            for i in 0..NUM_ACTIONS {
                if mask[i] {
                    probs[i] = 1.0 / count;
                }
            }
            let truth = classify_action(&d.view, d.action) as usize;
            (probs, truth, d.view.street == Street::Preflop)
        })
        .collect();
    score_predictions(label, &rows)
}

/// Estimate an arbitrary [`Bot`] (such as a CFR blueprint!) action-class distribution on
/// held-out human decisions via Monte Carlo sampling with gentle smoothing (`smooth_eps`)
/// over legal classes so zero-mass off-tree actions do not yield infinite cross-entropy.
pub fn evaluate_bot_baseline<B: Bot>(
    bot: &mut B,
    decisions: &[PhhDecision],
    samples_per_decision: usize,
    smooth_eps: f64,
    seed: u64,
    label: &str,
) -> EvalMetrics {
    let mut rng = PythonRandom::new(seed);
    let mut rows = Vec::with_capacity(decisions.len());
    for d in decisions {
        let mask = legal_mask(&d.view);
        let legal_cnt = mask.iter().filter(|&&m| m).count().max(1) as f64;
        let mut counts = [0u32; NUM_ACTIONS];
        let mut valid_samples = 0u32;
        for _ in 0..samples_per_decision.max(1) {
            bot.new_hand();
            if let Ok(act) = bot.act(&d.view, &mut rng) {
                let cls = classify_action(&d.view, act) as usize;
                counts[cls] += 1;
                valid_samples += 1;
            }
        }
        let mut probs = [0.0; NUM_ACTIONS];
        if valid_samples == 0 {
            for i in 0..NUM_ACTIONS {
                if mask[i] {
                    probs[i] = 1.0 / legal_cnt;
                }
            }
        } else {
            let s = valid_samples as f64;
            let mut total = 0.0;
            for i in 0..NUM_ACTIONS {
                if mask[i] || counts[i] > 0 {
                    probs[i] = (1.0 - smooth_eps) * (counts[i] as f64 / s) + smooth_eps / legal_cnt;
                    total += probs[i];
                }
            }
            if total > 0.0 {
                for p in &mut probs {
                    *p /= total;
                }
            }
        }
        let truth = classify_action(&d.view, d.action) as usize;
        rows.push((probs, truth, d.view.street == Street::Preflop));
    }
    score_predictions(label, &rows)
}

fn masked_softmax(logits: &[f32; NUM_ACTIONS], legal: &[bool; NUM_ACTIONS]) -> [f64; NUM_ACTIONS] {
    let mut max_v = f64::NEG_INFINITY;
    for i in 0..NUM_ACTIONS {
        if legal[i] && (logits[i] as f64) > max_v {
            max_v = logits[i] as f64;
        }
    }
    if !max_v.is_finite() {
        let mut out = [0.0; NUM_ACTIONS];
        out[HumanAction::CheckCall as usize] = 1.0;
        return out;
    }
    let mut exps = [0.0f64; NUM_ACTIONS];
    let mut sum = 0.0;
    for i in 0..NUM_ACTIONS {
        if legal[i] {
            let e = ((logits[i] as f64) - max_v).exp();
            exps[i] = e;
            sum += e;
        }
    }
    if sum <= 0.0 {
        let mut out = [0.0; NUM_ACTIONS];
        out[HumanAction::CheckCall as usize] = 1.0;
        return out;
    }
    for e in &mut exps {
        *e /= sum;
    }
    exps
}

struct AdamState {
    m: Vec<f32>,
    v: Vec<f32>,
}

impl AdamState {
    fn new(len: usize) -> Self {
        Self { m: vec![0.0; len], v: vec![0.0; len] }
    }

    fn step(&mut self, params: &mut [f32], grads: &[f32], inv_weight: f32, lr: f32, wd: f32, t: u32) {
        let b1 = 0.9f32;
        let b2 = 0.999f32;
        let eps = 1e-8f32;
        let bc1 = 1.0 - b1.powi(t as i32);
        let bc2 = 1.0 - b2.powi(t as i32);
        for i in 0..params.len() {
            let g = grads[i] * inv_weight;
            self.m[i] = b1 * self.m[i] + (1.0 - b1) * g;
            self.v[i] = b2 * self.v[i] + (1.0 - b2) * g * g;
            let m_hat = self.m[i] / bc1;
            let v_hat = self.v[i] / bc2;
            params[i] -= lr * (m_hat / (v_hat.sqrt() + eps) + wd * params[i]);
        }
    }
}

struct SplitMix64(u64);

impl SplitMix64 {
    fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    fn next_f64(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / ((1u64 << 53) as f64))
    }

    fn next_normal(&mut self) -> f64 {
        let u1 = self.next_f64().max(1e-12);
        let u2 = self.next_f64();
        (-2.0 * u1.ln()).sqrt() * (2.0 * std::f64::consts::PI * u2).cos()
    }
}

fn shuffle(slice: &mut [usize], rng: &mut SplitMix64) {
    for i in (1..slice.len()).rev() {
        let j = (rng.next_u64() as usize) % (i + 1);
        slice.swap(i, j);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::phh::{parse_phh_str, replay_hand};

    const SAMPLE_HAND: &str = r#"
variant = 'NT'
ante_trimming_status = true
antes = [0, 0, 0, 0, 0, 0]
blinds_or_straddles = [50, 100, 0, 0, 0, 0]
min_bet = 100
starting_stacks = [10000, 10000, 10000, 10000, 10000, 10000]
actions = [
    'd dh p1 AsKs', 'd dh p2 Qc3s', 'd dh p3 9c9s',
    'd dh p4 8h2d', 'd dh p5 KdQs', 'd dh p6 8d3c',
    'p3 cbr 250', 'p4 f', 'p5 cbr 800', 'p6 f', 'p1 cc', 'p2 f', 'p3 cc',
    'd db 9hTsJs',
    'p1 cc', 'p3 cc', 'p5 cbr 1200', 'p1 cc', 'p3 cc',
    'd db 2s',
    'p1 cc', 'p3 cc', 'p5 cc',
    'd db 4c',
    'p1 cbr 2500', 'p3 f', 'p5 cc',
    'p1 sm AsKs', 'p5 sm KdQs'
]
players = ['Alice', 'Bob', 'Carol', 'Dave', 'Erin', 'Frank']
finishing_stacks = [16550, 9900, 8000, 10000, 5550, 10000]
"#;

    #[test]
    fn extracts_features_draws_blockers_and_sizing_cleanly() {
        let raw = parse_phh_str(SAMPLE_HAND).unwrap();
        let hand = replay_hand(&raw, &[]).unwrap();

        // Carol's preflop open to 250 (2.5bb) -> BetSmall
        let open = &hand.decisions[0];
        assert_eq!(classify_action(&open.view, open.action), HumanAction::BetSmall);

        // Alice on flop (9h Ts Js) holding As Ks: has nut flush draw + backdoor/straight draw + overcards!
        let alice_flop = hand.decisions.iter().find(|d| d.player == "Alice" && d.view.street == Street::Flop).unwrap();
        let feat = extract_features(&alice_flop.view);
        assert_eq!(feat[0], 1.0, "has hole cards");
        assert_eq!(feat[88], 1.0, "flush draw");
        assert_eq!(feat[89], 1.0, "nut flush draw");
        assert_eq!(feat[92], 1.0, "two overcards to J-high flop");

        // Alice on turn (9h Ts Js 2s) holding As Ks: completed nut flush!
        let alice_turn = hand.decisions.iter().find(|d| d.player == "Alice" && d.view.street == Street::Turn).unwrap();
        let feat_t = extract_features(&alice_turn.view);
        assert_eq!(feat_t[75 + 5], 1.0, "made flush");
        assert_eq!(feat_t[93], 1.0, "nut flush blocker / Ace of flush suit");

        // action_to_chips always yields a legal action.
        for d in &hand.decisions {
            let mask = legal_mask(&d.view);
            let legal = d.view.legal.unwrap();
            for cls in HumanAction::ALL {
                if mask[cls as usize] {
                    let act = action_to_chips(&d.view, cls);
                    assert!(legal.allows(&act), "class {:?} produced illegal {:?} for {:?}", cls, act, legal);
                }
            }
        }
    }

    #[test]
    fn trains_deterministic_prior_that_beats_uniform() {
        let raw = parse_phh_str(SAMPLE_HAND).unwrap();
        let hand = replay_hand(&raw, &[]).unwrap();
        let mut profiler = CorpusProfiler::default();
        profiler.record_hand(&hand);
        let report = profiler.finalize();
        assert_eq!(report.total_hands, 1);
        assert!(report.overall.vpip_pct > 0.0);

        // Build synthetic repeated dataset from hand decisions to verify deterministic convergence.
        let mut examples = Vec::new();
        for _ in 0..8 {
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
        let clusters = cluster_players(&HashMap::new(), 50, 42);
        let cfg = TrainConfig { epochs: 15, batch_size: 16, lr: 1e-2, weight_decay: 1e-4, arch_epochs: 5, seed: 7 };
        let m1 = HumanPriorModel::train(&examples, clusters.clone(), &cfg, "unit-test");
        let m2 = HumanPriorModel::train(&examples, clusters, &cfg, "unit-test");
        assert_eq!(m1.w1, m2.w1, "training must be byte-for-byte deterministic");
        assert_eq!(m1.w2, m2.w2);

        let prior_eval = evaluate_model(&m1, &hand.decisions, None, "prior");
        let unif_eval = evaluate_uniform_baseline(&hand.decisions, "uniform");
        assert!(
            prior_eval.mean_nll < unif_eval.mean_nll,
            "trained prior NLL {} should beat uniform {}",
            prior_eval.mean_nll,
            unif_eval.mean_nll
        );
        assert!(prior_eval.action_js_divergence < unif_eval.action_js_divergence);
    }

    #[test]
    fn clusters_synthetic_player_pool_into_six_distinct_archetypes() {
        let mut players = HashMap::new();
        let templates = [
            ("tag", 22, 18, 2, 8, 65, 27, 30, 10),
            ("lag", 36, 29, 4, 13, 72, 29, 36, 10),
            ("tricky", 25, 14, 5, 7, 42, 31, 25, 10),
            ("caller", 29, 13, 8, 4, 48, 42, 12, 15),
            ("nit", 13, 8, 4, 3, 44, 22, 11, 12),
            ("splashy", 48, 13, 28, 4, 50, 35, 14, 15),
        ];
        for (prefix, vpip, pfr, limp, tb, cb, wtsd, pa, pc) in templates {
            for i in 0..5 {
                players.insert(
                    format!("{prefix}_{i}"),
                    PlayerStatAccum {
                        hands: 100,
                        vpip: vpip + (i % 2),
                        pfr,
                        limp,
                        three_bet_opp: 100,
                        three_bet: tb,
                        saw_flop: 100,
                        cbet_opp: 100,
                        cbet: cb,
                        wtsd,
                        post_agg: pa,
                        post_call: pc,
                    },
                );
            }
        }
        let clusters = cluster_players(&players, 50, 123);
        assert_eq!(clusters.centroids.len(), NUM_ARCHETYPES);
        assert_eq!(clusters.classify(players["nit_0"].stat_vec()), Archetype::TightPassive);
        assert_eq!(clusters.classify(players["splashy_0"].stat_vec()), Archetype::LooseSplashy);
        assert_eq!(clusters.classify(players["lag_0"].stat_vec()), Archetype::LagAction);
        assert_eq!(clusters.classify(players["caller_0"].stat_vec()), Archetype::GrittyHeroCaller);
    }

    #[test]
    fn js_divergence_properties() {
        let p = [0.5, 0.3, 0.2];
        assert!(js_divergence(&p, &p).abs() < 1e-12);
        let q = [0.0, 0.0, 1.0];
        let d = js_divergence(&p, &q);
        assert!(d > 0.0 && d <= std::f64::consts::LN_2 + 1e-9);
    }
}
