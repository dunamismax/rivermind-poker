//! Hand ranking for five to seven cards (rule 10): a port of
//! `rivermind/engine/evaluator.py`.
//!
//! Adapted from the Deuces evaluator by Will Drevo (MIT licence, see
//! `licenses/Deuces.txt`), a variant of Cactus Kev's algorithm. Ranks run from
//! 1 (a royal flush) to 7462 (7-5-4-3-2 offsuit), lower is better, and match
//! the Python evaluator exactly: the tables are built in the same order, keyed
//! on the product of the cards' rank primes.

use std::collections::HashMap;
use std::sync::OnceLock;

use crate::cards::Card;

const PRIMES: [u64; 13] = [2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41];

pub const MAX_STRAIGHT_FLUSH: u16 = 10;
pub const MAX_FOUR_OF_A_KIND: u16 = 166;
pub const MAX_FULL_HOUSE: u16 = 322;
pub const MAX_FLUSH: u16 = 1599;
pub const MAX_STRAIGHT: u16 = 1609;
pub const MAX_THREE_OF_A_KIND: u16 = 2467;
pub const MAX_TWO_PAIR: u16 = 3325;
pub const MAX_PAIR: u16 = 6185;
pub const MAX_HIGH_CARD: u16 = 7462;

pub const CLASS_NAMES: [&str; 9] = [
    "Straight Flush",
    "Four of a Kind",
    "Full House",
    "Flush",
    "Straight",
    "Three of a Kind",
    "Two Pair",
    "Pair",
    "High Card",
];
const CLASS_LIMITS: [u16; 9] = [
    MAX_STRAIGHT_FLUSH,
    MAX_FOUR_OF_A_KIND,
    MAX_FULL_HOUSE,
    MAX_FLUSH,
    MAX_STRAIGHT,
    MAX_THREE_OF_A_KIND,
    MAX_TWO_PAIR,
    MAX_PAIR,
    MAX_HIGH_CARD,
];

struct Tables {
    flush: HashMap<u64, u16>,
    unsuited: HashMap<u64, u16>,
}

/// Every `k`-element combination of `items`, in Python's `itertools.combinations` order.
pub fn combinations<T: Copy>(items: &[T], k: usize) -> Vec<Vec<T>> {
    let n = items.len();
    let mut out = Vec::new();
    if k > n {
        return out;
    }
    let mut idx: Vec<usize> = (0..k).collect();
    loop {
        out.push(idx.iter().map(|&i| items[i]).collect());
        // The rightmost index that can still move, or none left.
        let mut i = k;
        loop {
            if i == 0 {
                return out;
            }
            i -= 1;
            if idx[i] != i + n - k {
                break;
            }
        }
        idx[i] += 1;
        for j in i + 1..k {
            idx[j] = idx[j - 1] + 1;
        }
    }
}

fn key(ranks: &[u8]) -> u64 {
    ranks.iter().map(|&r| PRIMES[r as usize]).product()
}

fn build_tables() -> Tables {
    let desc: Vec<u8> = (0..13u8).rev().collect();
    let mut straights: Vec<Vec<u8>> = (4..=12u8).rev().map(|top| (0..5).map(|i| top - i).collect()).collect();
    straights.push(vec![3, 2, 1, 0, 12]);
    let straight_sets: Vec<u64> = straights.iter().map(|s| key(s)).collect();
    let highs: Vec<Vec<u8>> = combinations(&desc, 5).into_iter().filter(|c| !straight_sets.contains(&key(c))).collect();

    let mut flush = HashMap::new();
    let mut unsuited = HashMap::new();
    let mut value: u16 = 1;
    let mut add = |table: &mut HashMap<u64, u16>, ranks: &[u8]| {
        table.insert(key(ranks), value);
        value += 1;
    };
    for s in &straights {
        add(&mut flush, s);
    }
    for &quad in &desc {
        for &kicker in &desc {
            if kicker != quad {
                add(&mut unsuited, &[quad, quad, quad, quad, kicker]);
            }
        }
    }
    for &trips in &desc {
        for &pair in &desc {
            if pair != trips {
                add(&mut unsuited, &[trips, trips, trips, pair, pair]);
            }
        }
    }
    for c in &highs {
        add(&mut flush, c);
    }
    for s in &straights {
        add(&mut unsuited, s);
    }
    for &trips in &desc {
        let others: Vec<u8> = desc.iter().copied().filter(|&r| r != trips).collect();
        for kickers in combinations(&others, 2) {
            add(&mut unsuited, &[trips, trips, trips, kickers[0], kickers[1]]);
        }
    }
    for pairs in combinations(&desc, 2) {
        for &kicker in &desc {
            if !pairs.contains(&kicker) {
                add(&mut unsuited, &[pairs[0], pairs[1], pairs[0], pairs[1], kicker]);
            }
        }
    }
    for &pair in &desc {
        let others: Vec<u8> = desc.iter().copied().filter(|&r| r != pair).collect();
        for kickers in combinations(&others, 3) {
            add(&mut unsuited, &[pair, pair, kickers[0], kickers[1], kickers[2]]);
        }
    }
    for c in &highs {
        add(&mut unsuited, c);
    }
    assert_eq!(value - 1, MAX_HIGH_CARD);
    Tables { flush, unsuited }
}

fn tables() -> &'static Tables {
    static TABLES: OnceLock<Tables> = OnceLock::new();
    TABLES.get_or_init(build_tables)
}

fn best_of(primes: &[u64], table: &HashMap<u64, u16>) -> u16 {
    let n = primes.len();
    let mut best = u16::MAX;
    for a in 0..n {
        for b in a + 1..n {
            for c in b + 1..n {
                for d in c + 1..n {
                    for e in d + 1..n {
                        let value = table[&(primes[a] * primes[b] * primes[c] * primes[d] * primes[e])];
                        best = best.min(value);
                    }
                }
            }
        }
    }
    best
}

/// Rank the best five-card hand from five to seven cards; lower is better.
pub fn evaluate(cards: &[Card]) -> u16 {
    assert!((5..=7).contains(&cards.len()), "evaluate takes five to seven cards");
    let t = tables();
    let mut counts = [0u8; 4];
    for &c in cards {
        counts[(c & 3) as usize] += 1;
    }
    for s in 0..4u8 {
        if counts[s as usize] >= 5 {
            let suited: Vec<u64> = cards.iter().filter(|&&c| c & 3 == s).map(|&c| PRIMES[(c >> 2) as usize]).collect();
            return best_of(&suited, &t.flush);
        }
    }
    let primes: Vec<u64> = cards.iter().map(|&c| PRIMES[(c >> 2) as usize]).collect();
    best_of(&primes, &t.unsuited)
}

/// Hand class from 1 (straight flush) to 9 (high card).
pub fn rank_class(value: u16) -> usize {
    CLASS_LIMITS.iter().position(|&limit| value <= limit).map(|i| i + 1).expect("not a hand rank")
}

/// Name of the hand class, such as `"Two Pair"`.
pub fn describe(value: u16) -> &'static str {
    CLASS_NAMES[rank_class(value) - 1]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::cards;

    fn ev(text: &str) -> u16 {
        evaluate(&cards(text).unwrap())
    }

    #[test]
    fn combinations_match_python() {
        let c = combinations(&[0, 1, 2, 3], 2);
        assert_eq!(c, vec![vec![0, 1], vec![0, 2], vec![0, 3], vec![1, 2], vec![1, 3], vec![2, 3]]);
        assert_eq!(combinations(&[0u8; 52], 5).len(), 2_598_960);
    }

    #[test]
    fn known_ranks() {
        assert_eq!(ev("As Ks Qs Js Ts"), 1);
        assert_eq!(ev("7d 5c 4h 3s 2c"), MAX_HIGH_CARD);
        assert_eq!(ev("5s 4s 3s 2s As"), MAX_STRAIGHT_FLUSH);
        assert_eq!(describe(ev("Ah Ad Kc Ks 2d 2h 3c")), "Two Pair");
        assert_eq!(describe(ev("Ah Ad Ac Ks Kd 2h 3c")), "Full House");
        assert_eq!(describe(ev("2h 7h 9h Jh Kh Kd Kc")), "Flush");
    }
}
