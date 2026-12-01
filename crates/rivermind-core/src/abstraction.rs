//! The action abstractions (P5.8): a port of
//! `rivermind/bots/blueprint/abstraction.py`, which is the reference.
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

/// A size leaving less than this share of the called pot behind becomes all-in.
pub const ALL_IN_BEHIND: Size = (1, 5);

pub fn abstraction_named(name: &str) -> Option<&'static Abstraction> {
    [&HU_M1, &SIX_MAX_S1].into_iter().find(|a| a.name == name)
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
    let (p, q) = (size.0 as i128, size.1 as i128);
    // x = n / q; floor(x + 1/2) = floor((2n + q) / 2q).
    let n = if street == Street::Preflop {
        p * current_bet as i128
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
    let mut seen: Vec<i64> = Vec::new();
    for (i, &size) in abstraction.sizes(street, level).iter().enumerate() {
        let to = size_to_chips(street, size, pot, current_bet, owed).max(legal.min_to);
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
    found.push(AbstractAction { token: "a".into(), action: Action { kind, amount: Some(legal.max_to) } });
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
        assert!(abstraction_named("nope").is_none());
        assert!(HU_M1.sizes(Street::River, 2).is_empty());
    }
}
