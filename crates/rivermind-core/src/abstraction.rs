//! The action abstractions (P5.8): a port of
//! `rivermind/bots/blueprint/abstraction.py` (deleted at P9.3c).
//!
//! At each decision the bot chooses among fold (only when facing a bet), check
//! or call, a few bet or raise sizes and all-in. Sizes depend on the street and
//! its level: how many bets and raises it has seen, the blinds not counting.
//! Pre-flop sizes are raise-to multiples of the current bet; post-flop sizes
//! are fractions of the called pot. Sizes are exact fractions, as Python's
//! `Fraction`s are, so a size rounds to the same chips in every language.

use crate::state::{Action, ActionKind, ActionRecord, LegalActions, Street};

/// A size as numerator and denominator.
pub type Size = (i64, i64);

/// One format's betting abstraction.
#[derive(Debug)]
pub struct Abstraction {
    pub name: &'static str,
    pub seats: usize,
    /// Pre-flop raise-to multiples of the current bet, by level.
    pub preflop: &'static [&'static [Size]],
    /// Post-flop fractions of the called pot for the flop, turn and river, by level.
    pub postflop: [&'static [&'static [Size]]; 3],
    /// The depth classes in big blinds.
    pub depths: &'static [i64],
    /// Whether betting states with the same chips, players and rights are one node.
    pub merged: bool,
}

impl Abstraction {
    /// The size row for a street and level (empty when only all-in remains).
    pub fn sizes(&self, street: Street, level: usize) -> &'static [Size] {
        let rows = match street {
            Street::Preflop => self.preflop,
            s => self.postflop[s as usize - 1],
        };
        rows.get(level).copied().unwrap_or(&[])
    }
}

/// Heads-up, medium action abstraction, version 1 (P5.1).
pub const HU_M1: Abstraction = Abstraction {
    name: "hu-m1",
    seats: 2,
    preflop: &[&[(5, 2), (4, 1)], &[(3, 1), (9, 2)], &[(9, 4)]],
    postflop: [
        &[&[(1, 3), (3, 4), (5, 4)], &[(3, 4)], &[(3, 4)]],
        &[&[(1, 2), (1, 1), (3, 2)], &[(1, 1)]],
        &[&[(1, 2), (1, 1), (3, 2)], &[(1, 1)]],
    ],
    depths: &[50, 100],
    merged: false,
};

/// Six seats, small action abstraction, version 1 (P5.6).
pub const SIX_MAX_S1: Abstraction = Abstraction {
    name: "6max-s1",
    seats: 6,
    preflop: &[&[(5, 2)], &[(3, 1)], &[(9, 4)]],
    postflop: [&[&[(3, 4)], &[(1, 1)]], &[&[(3, 4)], &[(1, 1)]], &[&[(3, 4)], &[(1, 1)]]],
    depths: &[50, 100],
    merged: true,
};

/// Heads-up, medium action abstraction, version 2 (P9.13).
/// Adds 200 bb depth, `+1 BB` per pre-flop limper iso-raising, IP/OOP 3-bet
/// spread (`3×` and `4×`), 0% ghost-all-in on 4–4.5 bb raises (`2.5×` and
/// `4.5×` opens), a `2.25×` 4-bet and 5-bet for 200 bb depth, and non-all-in
/// flop, turn and river re-raises.
pub const HU_M2: Abstraction = Abstraction {
    name: "hu-m2",
    seats: 2,
    preflop: &[&[(5, 2), (9, 2)], &[(3, 1), (4, 1)], &[(9, 4)], &[(9, 4)]],
    postflop: [
        &[&[(1, 3), (3, 4), (5, 4)], &[(3, 4)], &[(3, 4)]],
        &[&[(1, 2), (1, 1), (3, 2)], &[(1, 1)], &[(3, 4)]],
        &[&[(1, 2), (1, 1), (3, 2)], &[(1, 1)], &[(3, 4)]],
    ],
    depths: &[50, 100, 200],
    merged: false,
};

/// Six seats, playtest-hardened action abstraction, version 2 (P9.13).
/// Adds 200 bb depth, two pre-flop open sizes (`2.5×`, `4.5×` -> 0% ghost
/// all-in on 4–4.5 bb raises) plus `+1 BB` per limper iso-raising, position-
/// aware 3-bets (`3×` IP, `4×` OOP) with a `2.25×` 4-bet, and a non-all-in
/// post-flop re-raise (`3/4` pot) in heads-up pots (bet + raise 3-way).
pub const SIX_MAX_S2: Abstraction = Abstraction {
    name: "6max-s2",
    seats: 6,
    preflop: &[&[(5, 2), (9, 2)], &[(3, 1)], &[(9, 4)]],
    postflop: [
        &[&[(3, 4)], &[(1, 1)], &[(3, 4)]],
        &[&[(3, 4)], &[(1, 1)], &[(3, 4)]],
        &[&[(3, 4)], &[(1, 1)], &[(3, 4)]],
    ],
    depths: &[50, 100, 200],
    merged: true,
};

/// Nine seats, native merged action abstraction, version 2 (P9.13).
/// Retires `9max-o1`'s bolted-on early table: all 9 seats train natively in
/// one merged graph across 50, 100 and 200 bb with two open sizes (`2.5×`,
/// `4.5×`) plus `+1 BB` per limper iso-raising, position-aware 3-bets (`3×`
/// IP, `4×` OOP), a `2.25×` 4-bet, and non-all-in post-flop re-raises in
/// heads-up pots (bet + raise 3-way, all-in 4-way, plus pre-flop iso-shove
/// over any number of limpers).
pub const NINE_MAX_S2: Abstraction = Abstraction {
    name: "9max-s2",
    seats: 9,
    preflop: &[&[(5, 2), (9, 2)], &[(3, 1)], &[(9, 4)]],
    postflop: [
        &[&[(3, 4)], &[(1, 1)], &[(3, 4)]],
        &[&[(3, 4)], &[(1, 1)], &[(3, 4)]],
        &[&[(3, 4)], &[(1, 1)], &[(3, 4)]],
    ],
    depths: &[50, 100, 200],
    merged: true,
};

/// Extra context-dependent sizing rules for v2+ abstractions (P9.13).
/// Legacy abstractions (`hu-m1`, `6max-s1`, search subtrees) use `LEGACY`,
/// leaving `abstract_actions` bit-for-bit unchanged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SizingRules {
    /// Extra big blinds added per pre-flop limper at level 0 (`1` for `+1 BB/limper`).
    pub limper_bb: i64,
    /// When non-empty and the acting seat is out of position against the pre-flop
    /// opener (level 1), these sizes replace `preflop[1]`.
    pub oop_three_bet: &'static [Size],
    /// When `Some(n)` and `live_players >= n` on a post-flop street, use
    /// `multiway_postflop` instead of `postflop` to avoid combinatorial blow-up
    /// in deep multiway pots while keeping full re-raise wars heads-up.
    pub multiway_postflop_cap: Option<usize>,
    /// Post-flop size rows by level when `live_players >= multiway_postflop_cap`.
    pub multiway_postflop: &'static [&'static [Size]],
    /// When `Some(n)` and `limpers >= n` at pre-flop level 0, keep only the
    /// first iso-raise size (still `+1 BB` per limper) to curb multi-limp fan-out.
    pub single_iso_from_limpers: Option<usize>,
    /// When `Some(n)` and `live_players >= n` on a post-flop street, drop
    /// non-all-in post-flop bets/raises (keeping check/call and all-in if allowed).
    pub postflop_all_in_only_from: Option<usize>,
    /// When `Some(n)` and `preflop_active >= n` (non-folded seats that have
    /// already acted pre-flop), drop non-all-in pre-flop raises.
    pub preflop_raise_cap_active: Option<usize>,
    /// When `Some(n)` and `preflop_active > n`, drop pre-flop all-ins except
    /// at level 0 when `preflop_limp_all_in` is true.
    pub preflop_all_in_max_active: Option<usize>,
    /// Keep pre-flop all-in legal at level 0 regardless of `preflop_active`
    /// (lets late seats shove over multi-limper pots in 9-max).
    pub preflop_limp_all_in: bool,
    /// When `Some(n)` and `live_players > n` on a post-flop street, omit
    /// post-flop all-in as well (keeps 5..9-way post-flop graphs tractable).
    pub postflop_all_in_max_live: Option<usize>,
}

impl SizingRules {
    pub const LEGACY: SizingRules = SizingRules {
        limper_bb: 0,
        oop_three_bet: &[],
        multiway_postflop_cap: None,
        multiway_postflop: &[],
        single_iso_from_limpers: None,
        postflop_all_in_only_from: None,
        preflop_raise_cap_active: None,
        preflop_all_in_max_active: None,
        preflop_limp_all_in: false,
        postflop_all_in_max_live: None,
    };

    pub const fn is_legacy(&self) -> bool {
        self.limper_bb == 0
            && self.oop_three_bet.is_empty()
            && self.multiway_postflop_cap.is_none()
            && self.single_iso_from_limpers.is_none()
            && self.postflop_all_in_only_from.is_none()
            && self.preflop_raise_cap_active.is_none()
            && self.preflop_all_in_max_active.is_none()
            && !self.preflop_limp_all_in
            && self.postflop_all_in_max_live.is_none()
    }
}

const OOP_THREE_BET_4X: &[Size] = &[(4, 1)];
const MULTIWAY_BET_RAISE: &[&[Size]] = &[&[(3, 4)], &[(1, 1)]];

impl Abstraction {
    /// Context-dependent sizing rules for this abstraction (`LEGACY` for v1).
    pub fn rules(&self) -> SizingRules {
        match self.name {
            "hu-m2" => SizingRules { limper_bb: 1, ..SizingRules::LEGACY },
            "6max-s2" => SizingRules {
                limper_bb: 1,
                oop_three_bet: OOP_THREE_BET_4X,
                multiway_postflop_cap: Some(3),
                multiway_postflop: MULTIWAY_BET_RAISE,
                single_iso_from_limpers: Some(2),
                postflop_all_in_only_from: Some(4),
                ..SizingRules::LEGACY
            },
            "9max-s2" => SizingRules {
                limper_bb: 1,
                oop_three_bet: OOP_THREE_BET_4X,
                multiway_postflop_cap: Some(3),
                multiway_postflop: MULTIWAY_BET_RAISE,
                single_iso_from_limpers: Some(1),
                postflop_all_in_only_from: Some(4),
                preflop_raise_cap_active: Some(3),
                preflop_all_in_max_active: Some(2),
                preflop_limp_all_in: true,
                postflop_all_in_max_live: Some(4),
            },
            _ => SizingRules::LEGACY,
        }
    }
}

/// Public hand context that v2+ abstractions read when choosing bet sizes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActionContext {
    /// Number of pre-flop limpers (`Call` actions at pre-flop level 0).
    pub limpers: usize,
    /// True at pre-flop level 1 when the acting seat acts before the opener post-flop.
    pub oop_three_bet: bool,
    /// Number of non-folded players currently in the hand (`0` when unknown/legacy).
    pub live_players: usize,
    /// Number of non-folded seats that have already taken a pre-flop action.
    pub preflop_active: usize,
}

/// Derive `ActionContext` from public hand fields shared by `HandState` and `SeatView`.
pub fn action_context(
    actions: &[ActionRecord],
    seat_order: &[usize],
    folded: &[bool],
    seat: usize,
    street: Street,
) -> ActionContext {
    let live_players = seat_order.iter().filter(|&&s| !folded[s]).count();
    if street != Street::Preflop {
        return ActionContext { limpers: 0, oop_three_bet: false, live_players, preflop_active: 0 };
    }
    let preflop_active = seat_order
        .iter()
        .filter(|&&s| !folded[s] && actions.iter().any(|a| a.street == Street::Preflop && a.seat == s))
        .count();
    let level = street_level(actions, Street::Preflop);
    let limpers = if level == 0 {
        actions.iter().filter(|a| a.street == Street::Preflop && a.kind == ActionKind::Call).count()
    } else {
        0
    };
    let oop_three_bet = if level == 1 {
        let opener = actions
            .iter()
            .rev()
            .find(|a| a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
            .map(|a| a.seat);
        match (opener, seat_order.iter().position(|&s| s == seat)) {
            (Some(r), Some(me_pos)) => seat_order.iter().position(|&s| s == r).is_some_and(|r_pos| me_pos < r_pos),
            _ => false,
        }
    } else {
        false
    };
    ActionContext { limpers, oop_three_bet, live_players, preflop_active }
}

/// A size leaving less than this share of the called pot behind becomes all-in.
pub const ALL_IN_BEHIND: Size = (1, 5);

pub fn abstraction_named(name: &str) -> Option<&'static Abstraction> {
    [&HU_M1, &SIX_MAX_S1, &HU_M2, &SIX_MAX_S2, &NINE_MAX_S2].into_iter().find(|a| a.name == name)
}

/// One choice at an abstract node: its token and the engine action it plays.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AbstractAction {
    /// `f`, `k`, `c`, `b<i>` or `r<i>` (a size's index in its row) or `a`.
    pub token: String,
    pub action: Action,
}

/// Bets and raises made so far on `street`; the blinds are posts, not actions.
pub fn street_level(actions: &[ActionRecord], street: Street) -> usize {
    actions.iter().filter(|a| a.street == street && matches!(a.kind, ActionKind::Bet | ActionKind::Raise)).count()
}

/// `round_chips(size_to(...))`: the raise-to total a size asks for, whole
/// chips with halves rounded up (`floor(x + 1/2)`).
pub fn size_to_chips(street: Street, size: Size, pot: i64, current_bet: i64, owed: i64) -> i64 {
    size_to_chips_with_extra_bb(street, size, pot, current_bet, owed, 0)
}

/// Like [`size_to_chips`], adding `extra_bb * current_bet` on pre-flop opens
/// (used for `+1 BB` per limper iso-raising at pre-flop level 0).
pub fn size_to_chips_with_extra_bb(
    street: Street,
    size: Size,
    pot: i64,
    current_bet: i64,
    owed: i64,
    extra_bb: i64,
) -> i64 {
    let (p, q) = (size.0 as i128, size.1 as i128);
    // x = n / q; floor(x + 1/2) = floor((2n + q) / 2q).
    let n = if street == Street::Preflop {
        (p + q * extra_bb as i128) * current_bet as i128
    } else {
        q * current_bet as i128 + p * (pot + owed) as i128
    };
    (2 * n + q).div_euclid(2 * q) as i64
}

/// The node's actions in their fixed order: fold, check or call, sizes
/// ascending, all-in. `pot` counts every chip put in so far and `street_bets`
/// is indexed by seat; a raise is judged against the seat with the most in.
pub fn abstract_actions(
    legal: &LegalActions,
    street: Street,
    level: usize,
    pot: i64,
    current_bet: i64,
    street_bets: &[i64],
    abstraction: &Abstraction,
) -> Vec<AbstractAction> {
    abstract_actions_in(legal, street, level, pot, current_bet, street_bets, abstraction, ActionContext::default())
}

/// Like [`abstract_actions`], applying `abstraction.rules()` to `ctx`
/// (limper-adjusted iso-raises, IP/OOP 3-bets, and multiway post-flop caps).
/// Identical to [`abstract_actions`] for legacy abstractions (`hu-m1`, `6max-s1`).
#[allow(clippy::too_many_arguments)]
pub fn abstract_actions_in(
    legal: &LegalActions,
    street: Street,
    level: usize,
    pot: i64,
    current_bet: i64,
    street_bets: &[i64],
    abstraction: &Abstraction,
    ctx: ActionContext,
) -> Vec<AbstractAction> {
    let seat = legal.seat;
    let mut found = Vec::new();
    if legal.can_fold {
        found.push(AbstractAction { token: "f".into(), action: Action::FOLD });
    }
    if legal.can_check {
        found.push(AbstractAction { token: "k".into(), action: Action::CHECK });
    } else if legal.call > 0 {
        found.push(AbstractAction { token: "c".into(), action: Action::CALL });
    }
    let Some(kind) = legal.raise_kind else {
        return found;
    };
    let letter = if kind == ActionKind::Bet { 'b' } else { 'r' };
    let owed = current_bet - street_bets[seat];
    let other = street_bets.iter().enumerate().filter(|&(s, _)| s != seat).map(|(_, &b)| b).max().unwrap_or(0);
    let rules = abstraction.rules();
    let row: &[Size] = if street == Street::Preflop {
        if rules.preflop_raise_cap_active.is_some_and(|n| ctx.preflop_active >= n) {
            &[]
        } else if level == 1 && ctx.oop_three_bet && !rules.oop_three_bet.is_empty() {
            rules.oop_three_bet
        } else {
            let base = abstraction.sizes(street, level);
            if level == 0 && rules.single_iso_from_limpers.is_some_and(|n| ctx.limpers >= n) && !base.is_empty() {
                &base[..1]
            } else {
                base
            }
        }
    } else if rules.postflop_all_in_only_from.is_some_and(|n| ctx.live_players >= n) {
        &[]
    } else if rules.multiway_postflop_cap.is_some_and(|n| ctx.live_players >= n) {
        rules.multiway_postflop.get(level).copied().unwrap_or(&[])
    } else {
        abstraction.sizes(street, level)
    };
    let extra_bb = if street == Street::Preflop && level == 0 { rules.limper_bb * ctx.limpers as i64 } else { 0 };
    let mut seen: Vec<i64> = Vec::new();
    for (i, &size) in row.iter().enumerate() {
        let to = size_to_chips_with_extra_bb(street, size, pot, current_bet, owed, extra_bb).max(legal.min_to);
        if to >= legal.max_to || seen.contains(&to) {
            continue;
        }
        // The pot once this raise is called, and what the raiser would have behind.
        let called_pot = pot - street_bets[seat] - other + 2 * to;
        if (legal.max_to - to) * ALL_IN_BEHIND.1 < ALL_IN_BEHIND.0 * called_pot {
            continue; // all-in, added below, takes its place
        }
        seen.push(to);
        found.push(AbstractAction { token: format!("{letter}{i}"), action: Action { kind, amount: Some(to) } });
    }
    let allow_all_in = if street == Street::Preflop {
        rules.preflop_all_in_max_active.is_none_or(|n| ctx.preflop_active <= n)
            || (rules.preflop_limp_all_in && level == 0)
    } else {
        rules.postflop_all_in_max_live.is_none_or(|n| ctx.live_players <= n)
    };
    if allow_all_in {
        found.push(AbstractAction { token: "a".into(), action: Action { kind, amount: Some(legal.max_to) } });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_halves_up() {
        // 5/2 × 100 = 250; 1/3 of (300 + 0) on top of 0 = 100; 1/3 × 301 = 100.33 → 100; 1/2 × 301 = 150.5 → 151.
        assert_eq!(size_to_chips(Street::Preflop, (5, 2), 150, 100, 50), 250);
        assert_eq!(size_to_chips(Street::Flop, (1, 3), 300, 0, 0), 100);
        assert_eq!(size_to_chips(Street::Flop, (1, 3), 301, 0, 0), 100);
        assert_eq!(size_to_chips(Street::Turn, (1, 2), 301, 0, 0), 151);
        assert_eq!(size_to_chips(Street::Preflop, (9, 4), 0, 3, 0), 7); // 6.75
    }

    #[test]
    fn names_both_abstractions() {
        assert_eq!(abstraction_named("hu-m1").unwrap().seats, 2);
        assert!(abstraction_named("6max-s1").unwrap().merged);
        assert_eq!(abstraction_named("hu-m2").unwrap().depths, &[50, 100, 200]);
        assert_eq!(abstraction_named("6max-s2").unwrap().depths, &[50, 100, 200]);
        assert_eq!(abstraction_named("9max-s2").unwrap().seats, 9);
        assert_eq!(abstraction_named("9max-s2").unwrap().depths, &[50, 100, 200]);
        assert!(abstraction_named("nope").is_none());
        assert!(HU_M1.sizes(Street::River, 2).is_empty());
        assert!(HU_M1.rules().is_legacy() && SIX_MAX_S1.rules().is_legacy());
    }

    #[test]
    fn v2_abstractions_cover_200bb_opens_limpers_ip_oop_3bets_and_postflop_reraises() {
        use crate::state::{HandConfig, apply, legal_actions, start_hand};
        let deck: Vec<u8> = (0..52).collect();
        let cfg = HandConfig::new(100, 200, 0).unwrap();

        // 1. 6-max and 9-max pre-flop: >=2 opens (2.5x=500, 4.5x=900 -> 0% ghost-all-in on 4-4.5bb),
        //    +1 BB/limper iso-raise (700 over 1 limp, 900 over 2 limps), and IP 3x vs OOP 4x 3-bets.
        for abs in [&SIX_MAX_S2, &NINE_MAX_S2] {
            let state = start_hand(cfg, &vec![Some(20_000); abs.seats], 0, &deck).unwrap();
            let seat = state.to_act.unwrap();
            let legal = legal_actions(&state).unwrap();
            let ctx = action_context(&state.actions, &state.seat_order(), &state.folded, seat, Street::Preflop);
            let open_opts = abstract_actions_in(
                &legal,
                Street::Preflop,
                0,
                state.pot(),
                state.current_bet,
                &state.street_bets,
                abs,
                ctx,
            );
            let open_amounts: Vec<i64> =
                open_opts.iter().filter(|a| a.token.starts_with('r')).filter_map(|a| a.action.amount).collect();
            assert_eq!(open_amounts, [500, 900], "{} unopened 100/200 opens", abs.name);

            // 1 limper -> +1 BB iso-raise (700 instead of bare 500).
            let after_limp1 = apply(&state, Action::CALL).unwrap();
            let s1 = after_limp1.to_act.unwrap();
            let ctx1 = action_context(
                &after_limp1.actions,
                &after_limp1.seat_order(),
                &after_limp1.folded,
                s1,
                Street::Preflop,
            );
            assert_eq!(ctx1.limpers, 1);
            let iso1 = abstract_actions_in(
                &legal_actions(&after_limp1).unwrap(),
                Street::Preflop,
                0,
                after_limp1.pot(),
                after_limp1.current_bet,
                &after_limp1.street_bets,
                abs,
                ctx1,
            );
            assert_eq!(iso1.iter().find(|a| a.token == "r0").unwrap().action.amount, Some(700));

            // 2 limpers -> +2 BB iso-raise (900).
            let after_limp2 = apply(&after_limp1, Action::CALL).unwrap();
            let s2 = after_limp2.to_act.unwrap();
            let ctx2 = action_context(
                &after_limp2.actions,
                &after_limp2.seat_order(),
                &after_limp2.folded,
                s2,
                Street::Preflop,
            );
            assert_eq!(ctx2.limpers, 2);
            let iso2 = abstract_actions_in(
                &legal_actions(&after_limp2).unwrap(),
                Street::Preflop,
                0,
                after_limp2.pot(),
                after_limp2.current_bet,
                &after_limp2.street_bets,
                abs,
                ctx2,
            );
            assert_eq!(iso2.iter().find(|a| a.token == "r0").unwrap().action.amount, Some(900));

            // UTG opens 500 -> next seat (IP) gets 3x=1500 3-bet; folded to BB (OOP) gets 4x=2000 3-bet.
            let opened = apply(&state, Action::raise_to(500)).unwrap();
            let ip_seat = opened.to_act.unwrap();
            let ip_ctx =
                action_context(&opened.actions, &opened.seat_order(), &opened.folded, ip_seat, Street::Preflop);
            assert!(!ip_ctx.oop_three_bet);
            let ip_3b = abstract_actions_in(
                &legal_actions(&opened).unwrap(),
                Street::Preflop,
                1,
                opened.pot(),
                opened.current_bet,
                &opened.street_bets,
                abs,
                ip_ctx,
            );
            assert_eq!(ip_3b.iter().find(|a| a.token == "r0").unwrap().action.amount, Some(1_500));

            let mut to_bb = opened.clone();
            while to_bb.to_act != Some(to_bb.big_blind_seat) {
                to_bb = apply(&to_bb, Action::FOLD).unwrap();
            }
            let bb = to_bb.big_blind_seat;
            let oop_ctx = action_context(&to_bb.actions, &to_bb.seat_order(), &to_bb.folded, bb, Street::Preflop);
            assert!(oop_ctx.oop_three_bet);
            let oop_3b = abstract_actions_in(
                &legal_actions(&to_bb).unwrap(),
                Street::Preflop,
                1,
                to_bb.pot(),
                to_bb.current_bet,
                &to_bb.street_bets,
                abs,
                oop_ctx,
            );
            assert_eq!(oop_3b.iter().find(|a| a.token == "r0").unwrap().action.amount, Some(2_000));

            // Non-all-in 4-bet over the 2000 3-bet (2.25x = 4500) at 100 bb.
            let three_bet = apply(&to_bb, Action::raise_to(2_000)).unwrap();
            let four_ctx = action_context(
                &three_bet.actions,
                &three_bet.seat_order(),
                &three_bet.folded,
                three_bet.to_act.unwrap(),
                Street::Preflop,
            );
            let four_b = abstract_actions_in(
                &legal_actions(&three_bet).unwrap(),
                Street::Preflop,
                2,
                three_bet.pot(),
                three_bet.current_bet,
                &three_bet.street_bets,
                abs,
                four_ctx,
            );
            assert_eq!(four_b.iter().find(|a| a.token == "r0").unwrap().action.amount, Some(4_500));

            // Heads-up post-flop re-raise (level 2) has a non-all-in r0 on flop, turn and river.
            let called = apply(&to_bb, Action::CALL).unwrap();
            assert_eq!(called.street, Street::Flop);
            let b = apply(&called, Action::bet(800)).unwrap();
            let r = apply(&b, Action::raise_to(2_400)).unwrap();
            let rr_ctx = action_context(&r.actions, &r.seat_order(), &r.folded, r.to_act.unwrap(), Street::Flop);
            assert_eq!(rr_ctx.live_players, 2);
            let rr = abstract_actions_in(
                &legal_actions(&r).unwrap(),
                Street::Flop,
                2,
                r.pot(),
                r.current_bet,
                &r.street_bets,
                abs,
                rr_ctx,
            );
            assert!(rr.iter().any(|a| a.token == "r0"), "{} must offer non-all-in post-flop re-raise", abs.name);
        }

        // 2. HU_M2: BB iso-raise over SB limp adds +1 BB (3.5x = 700, 5.5x = 1100 at 100/200).
        let hu = start_hand(cfg, &[Some(20_000), Some(20_000)], 0, &deck).unwrap();
        let sb_limp = apply(&hu, Action::CALL).unwrap();
        let bb_ctx = action_context(
            &sb_limp.actions,
            &sb_limp.seat_order(),
            &sb_limp.folded,
            sb_limp.to_act.unwrap(),
            Street::Preflop,
        );
        assert_eq!(bb_ctx.limpers, 1);
        let hu_iso = abstract_actions_in(
            &legal_actions(&sb_limp).unwrap(),
            Street::Preflop,
            0,
            sb_limp.pot(),
            sb_limp.current_bet,
            &sb_limp.street_bets,
            &HU_M2,
            bb_ctx,
        );
        let hu_iso_amts: Vec<i64> =
            hu_iso.iter().filter(|a| a.token.starts_with('r')).filter_map(|a| a.action.amount).collect();
        assert_eq!(hu_iso_amts, [700, 1_100]);
    }
}
