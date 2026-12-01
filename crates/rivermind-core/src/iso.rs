//! Suit isomorphism and set indexes for the card tables: the parts of
//! `rivermind/bots/cards/iso.py` a bucket lookup needs.
//!
//! A suit permutation `g` (one of the 24 in `PERMS`, in Python's
//! `itertools.permutations(range(4))` order) maps a card of suit `s` to suit
//! `PERMS[g][s]`. Sets of cards are indexed by their colexicographic rank,
//! `sum C(c_i, i+1)` over the sorted cards; a pair `a < b` is `C(b, 2) + a`.

use crate::cards::Card;

/// The 1,326 hole-card pairs.
pub const PAIRS: usize = 1326;

/// Every permutation of the four suits, in lexicographic order.
pub const PERMS: [[u8; 4]; 24] = {
    let mut out = [[0u8; 4]; 24];
    let mut n = 0;
    let mut a = 0;
    while a < 4 {
        let mut b = 0;
        while b < 4 {
            let mut c = 0;
            while c < 4 {
                if a != b && a != c && b != c {
                    out[n] = [a, b, c, 6 - a - b - c];
                    n += 1;
                }
                c += 1;
            }
            b += 1;
        }
        a += 1;
    }
    out
};

/// `n` choose `k`, for the small numbers a set rank needs.
pub fn comb(n: u64, k: u64) -> u64 {
    if k > n {
        return 0;
    }
    let mut out = 1u64;
    for i in 0..k {
        out = out * (n - i) / (i + 1);
    }
    out
}

/// Colexicographic rank of a set of distinct cards.
pub fn set_rank(cards: &[Card]) -> usize {
    let mut sorted = cards.to_vec();
    sorted.sort_unstable();
    sorted.iter().enumerate().map(|(i, &c)| comb(u64::from(c), i as u64 + 1) as usize).sum()
}

/// Index of the hole-card pair `{a, b}`, from 0 to 1,325.
pub fn pair_index(a: Card, b: Card) -> usize {
    assert_ne!(a, b, "a pair needs two different cards");
    let (lo, hi) = if a < b { (a as usize, b as usize) } else { (b as usize, a as usize) };
    hi * (hi - 1) / 2 + lo
}

/// The card with its suit mapped by `PERMS[g]`.
pub fn permute_card(card: Card, g: usize) -> Card {
    (card & !3) | PERMS[g][(card & 3) as usize]
}

/// The two cards of each pair index, lower card first.
pub fn pair_cards() -> Vec<[Card; 2]> {
    let mut out = vec![[0, 0]; PAIRS];
    for b in 1..52u8 {
        for a in 0..b {
            out[pair_index(a, b)] = [a, b];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perms_and_ranks() {
        assert_eq!(PERMS[0], [0, 1, 2, 3]);
        assert_eq!(PERMS[1], [0, 1, 3, 2]);
        assert_eq!(PERMS[23], [3, 2, 1, 0]);
        assert_eq!(pair_index(0, 1), 0);
        assert_eq!(pair_index(51, 50), PAIRS - 1);
        assert_eq!(set_rank(&[2, 0, 1]), 0);
        assert_eq!(set_rank(&[49, 50, 51]), comb(52, 3) as usize - 1);
        assert_eq!(set_rank(&[47, 48, 49, 50, 51]), 2_598_960 - 1);
    }
}
