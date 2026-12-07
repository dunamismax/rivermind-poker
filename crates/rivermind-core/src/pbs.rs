//! A learned public-belief-state value network (P9.6, ReBeL / Student of Games
//! style), for heads-up search's depth limit.
//!
//! A turn search (`turn.rs`) stops where the turn's betting closes with chips
//! behind. There the value of the river, for every hand each player may hold,
//! depends on the public state (the board, the pot and the chips behind) and
//! on both players' beliefs: their ranges at the river's start. That pair is a
//! public belief state (PBS). The continuation leaves of `turn.rs` value it by
//! playing the blueprint's river (and three biased copies of it). This module
//! instead learns the value of the river *solved*: a small network maps a
//! river PBS to each player's expected value for its hands, as the river
//! search of `search.rs` (CFR+ over every hand, `SEARCH_RIVER`'s sizes) would
//! find it, and `TurnSolve` can query it at every leaf in place of the
//! continuations (`TurnSolve::new_with_value_net`, `search-match
//! --value-net`). It is off unless asked for, so nothing served changes.
//!
//! **Representation.** On a complete board every hand has a showdown
//! strength; its percentile among the 1,081 hands the board leaves (ties
//! sharing the midpoint) places it on [0, 1]. A range is summarized by its
//! mass on `BINS` strength bins (each hand split linearly between the two
//! nearest bin centres), normalized to mean one. The inputs are both roles'
//! bin masses, the stack-to-pot ratio (as `ln(1 + spr)` and `1 / (1 + spr)`)
//! and two board flags (a flush possible, a paired board). The outputs are,
//! for each role and bin, the expected value of a hand there in pots; a hand's
//! value is read back with the same linear split. Card removal enters only
//! through each hand's counterfactual weight (the opponent reach it does not
//! block), as `Board::fold` counts it. After the network, the two roles'
//! values are shifted by one constant so that the river is zero-sum against
//! the ranges given (DeepStack's correction, Moravčík et al., 2017).
//!
//! **Targets.** `pbs-value generate` plays the blueprint against itself to
//! the river's start, takes the ranges `blueprint_ranges` gives there (and,
//! for coverage beyond the blueprint's own lines, copies whose weights are
//! perturbed by strength bin), solves the river with `RiverSolve`, and keeps
//! every hand's best-response value against the other's solved strategy: at
//! an equilibrium, the value of each hand the range holds. Samples are
//! deterministic for their seed and settings, whatever the thread count.
//!
//! **Network.** A multilayer perceptron with ReLU hidden layers, trained by
//! Adam (optionally with decoupled weight decay) on a Huber loss over the
//! bins, each bin weighted as `Weighting` says (`Share`, by its share of the
//! counterfactual weight, matches the measure `pbs-value eval` reports), in
//! single precision, on one thread, so
//! a training run is a function of its data and settings. It is stored as
//! JSON (`NET_FORMAT`), every weight written as the shortest decimal that
//! reads back to the same `f32`.

use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cards::{Card, DECK_SIZE, rank, suit};
use crate::evaluator::{MAX_PAIR, Ranker, evaluate};
use crate::search::F;

/// The river network file's format name.
pub const NET_FORMAT: &str = "rivermind-pbs-river-value-1";
/// The legacy 1D flop-leaf network file's format name (`P9.6`).
pub const FLOP_NET_FORMAT: &str = "rivermind-pbs-flop-value-1";
/// The draw- and potential-aware flop-leaf network file's format name (`P9.6` v2).
pub const FLOP_NET_FORMAT_V2: &str = "rivermind-pbs-flop-value-2";
/// The river sample file's first eight bytes.
pub const DATA_MAGIC: &[u8; 8] = b"RMPBS001";
/// The flop-leaf sample file's first eight bytes (`P9.6`).
pub const FLOP_DATA_MAGIC: &[u8; 8] = b"RMPBSF01";
/// Strength bins per role (river & legacy flop v1).
pub const BINS: usize = 32;
/// Inputs besides the bins (river & legacy flop v1).
pub const SCALARS: usize = 4;
/// The river network's inputs and outputs.
pub const INPUTS: usize = 2 * BINS + SCALARS;
pub const OUTPUTS: usize = 2 * BINS;
/// Draw/made-hand strata per role in flop PBS v2:
/// `0` = made pair+ (no FD/SD), `1` = unpaired high card (no FD/SD),
/// `2` = straight draw (no FD), `3` = flush draw / made flush.
pub const FLOP_STRATA: usize = 4;
/// Within-stratum expected-strength bins per stratum in flop PBS v2.
pub const FLOP_STRATUM_BINS: usize = 16;
/// Total bins per role in flop PBS v2 (`4 * 16 = 64`).
pub const FLOP_BINS: usize = FLOP_STRATA * FLOP_STRATUM_BINS;
/// Non-bin scalar inputs in flop PBS v2:
/// 2 SPR scalars + 8 board-texture scalars + 4 range draw/potential summaries per role.
pub const FLOP_SCALARS: usize = 2 + 8 + 2 * 4;
/// Flop PBS v2 inputs and outputs.
pub const FLOP_INPUTS: usize = 2 * FLOP_BINS + FLOP_SCALARS;
pub const FLOP_OUTPUTS: usize = 2 * FLOP_BINS;
/// How much of a target bin's weight is spread evenly over its hands, so a
/// bin the range barely holds still has the value of holding it.
const TARGET_FLOOR: f64 = 0.02;

/// Each hand's showdown-strength percentile on a complete `board`, among
/// `hands`: the share of hands weaker, plus half the share tied with it.
pub fn strength_percentiles(board: &[Card], hands: &[[Card; 2]]) -> Vec<F> {
    assert_eq!(board.len(), 5, "a river board has five cards");
    let n = hands.len();
    let ranks: Vec<u16> =
        hands.iter().map(|h| evaluate(&[h[0], h[1], board[0], board[1], board[2], board[3], board[4]])).collect();
    let mut order: Vec<usize> = (0..n).collect();
    // Weakest first: a larger evaluator value is a weaker hand.
    order.sort_by(|&a, &b| ranks[b].cmp(&ranks[a]).then(a.cmp(&b)));
    let mut out = vec![0.0; n];
    let mut first = 0;
    for i in 1..=n {
        if i == n || ranks[order[i]] != ranks[order[first]] {
            let p = (first + i) as f64 / 2.0 / n as f64;
            for &k in &order[first..i] {
                out[k] = p as F;
            }
            first = i;
        }
    }
    out
}

/// Each hand's deterministic expected showdown-strength percentile on a 3-card
/// flop `board` among `hands`, computed by evaluating a stratified schedule of
/// `49 * 4 = 196` `(turn, river)` runouts (covering every unseen turn card four
/// times, seeded strictly from the sorted flop cards so board card order never
/// changes a bit) via [`Ranker`] and ranking the mean showdown percentiles into
/// `[0, 1]` with shared midpoints for ties.
pub fn flop_strength_percentiles(board: &[Card], hands: &[[Card; 2]]) -> Vec<F> {
    assert_eq!(board.len(), 3, "a flop board has three cards");
    let n = hands.len();
    if n == 0 {
        return Vec::new();
    }
    let mut sorted = [board[0], board[1], board[2]];
    sorted.sort_unstable();
    let seed = 0xF10B_0000_0000_0001u64 ^ ((sorted[0] as u64) << 16) ^ ((sorted[1] as u64) << 8) ^ (sorted[2] as u64);
    let mut rng = SplitMix::new(seed);
    let unseen: Vec<Card> = (0..DECK_SIZE as Card).filter(|c| !sorted.contains(c)).collect();
    let ranker = Ranker::get();

    let mut sum_pct = vec![0.0f64; n];
    let mut seen = vec![0u32; n];
    let mut active: Vec<(usize, u16)> = Vec::with_capacity(n);

    // 4 stratified rivers per unseen turn card = 196 deterministic runouts.
    for (ti, &t) in unseen.iter().enumerate() {
        let mut pool: Vec<Card> = unseen.iter().copied().filter(|&c| c != t).collect();
        for k in 0..4usize {
            let pick = k + rng.below(pool.len() - k);
            pool.swap(k, pick);
            let r = pool[k];
            let _ = ti;
            active.clear();
            for (idx, h) in hands.iter().enumerate() {
                if h[0] == t || h[1] == t || h[0] == r || h[1] == r {
                    continue;
                }
                let rk = ranker.rank7(&[h[0], h[1], sorted[0], sorted[1], sorted[2], t, r]);
                active.push((idx, rk));
            }
            let m = active.len();
            if m == 0 {
                continue;
            }
            // Weakest first: larger evaluator value is weaker.
            active.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            let mut first = 0usize;
            for i in 1..=m {
                if i == m || active[i].1 != active[first].1 {
                    let p = (first + i) as f64 / 2.0 / m as f64;
                    for &(idx, _) in &active[first..i] {
                        sum_pct[idx] += p;
                        seen[idx] += 1;
                    }
                    first = i;
                }
            }
        }
    }

    let means: Vec<f64> = (0..n).map(|i| if seen[i] > 0 { sum_pct[i] / seen[i] as f64 } else { 0.5 }).collect();
    rank_f64_percentiles(&means)
}

fn rank_f64_percentiles(vals: &[f64]) -> Vec<F> {
    let n = vals.len();
    if n == 0 {
        return Vec::new();
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| vals[a].total_cmp(&vals[b]).then(a.cmp(&b)));
    let mut out = vec![0.0 as F; n];
    let mut first = 0usize;
    for i in 1..=n {
        if i == n || (vals[order[i]] - vals[order[first]]).abs() > 1e-12 {
            let p = (first + i) as f64 / 2.0 / n as f64;
            for &k in &order[first..i] {
                out[k] = p as F;
            }
            first = i;
        }
    }
    out
}

/// Precomputed draw-, made-strength-, and next-street-potential-aware flop
/// profile for all `hands_off(board)` (`P9.6` flop PBS v2). Deterministic and
/// strictly invariant to flop card order.
#[derive(Clone, Debug)]
pub struct FlopHandProfile {
    /// Global expected showdown-strength percentile in `[0, 1]` (identical to
    /// [`flop_strength_percentiles`], kept for v1 compatibility and check-down).
    pub eq_pct: Vec<F>,
    /// Within-stratum expected showdown-strength percentile in `[0, 1]`.
    pub stratum_pct: Vec<F>,
    /// Draw/made-hand stratum per hand (`0..FLOP_STRATA`):
    /// `0` = made pair+ (no FD/SD), `1` = unpaired high card (no FD/SD),
    /// `2` = straight draw (no FD), `3` = flush draw / made flush.
    pub stratum: Vec<u8>,
    /// Per-hand flush-draw indicator (`1.0` 4-to-flush, `0.8` 5-card flush, `0.25` backdoor FD, `0.0` none).
    pub flush_draw: Vec<F>,
    /// Per-hand straight-draw indicator (`1.0` OESD/double-gutter 2+ completing ranks, `0.5` gutshot, `0.0` none).
    pub straight_draw: Vec<F>,
    /// Per-hand overcard count to the highest flop card, normalized to `[0, 1]` (`0.0`, `0.5`, `1.0`).
    pub overcards: Vec<F>,
    /// Per-hand next-street nut potential: share of stratified `(turn, river)` runouts finishing in top 15%.
    pub nut_potential: Vec<F>,
    /// Flop board-texture features:
    /// `[monotone, two_tone, paired, trips, connectedness, high_rank, mid_rank, low_rank]`.
    pub board_texture: [F; 8],
}

/// Flop board-texture scalars for a 3-card flop, invariant to card order:
/// `[monotone, two_tone, paired, trips, connectedness, high_rank, mid_rank, low_rank]`.
pub fn flop_board_texture(board: &[Card]) -> [F; 8] {
    assert_eq!(board.len(), 3, "a flop board has three cards");
    let mut suits = [0u8; 4];
    let mut ranks = [0u8; 13];
    let mut br = [rank(board[0]), rank(board[1]), rank(board[2])];
    br.sort_unstable();
    for &c in board {
        suits[suit(c) as usize] += 1;
        ranks[rank(c) as usize] += 1;
    }
    let max_suit = suits.into_iter().max().unwrap_or(0);
    let max_rank = ranks.into_iter().max().unwrap_or(0);
    let mut rmask = 0u16;
    for &r in &br {
        rmask |= 1u16 << (r + 1);
        if r == 12 {
            rmask |= 1u16; // wheel ace
        }
    }
    let mut connected_windows = 0u32;
    for lo in 0..=9u32 {
        if ((rmask >> lo) & 0x1f).count_ones() >= 2 {
            connected_windows += 1;
        }
    }
    [
        F::from(max_suit == 3),
        F::from(max_suit == 2),
        F::from(max_rank >= 2),
        F::from(max_rank == 3),
        connected_windows as F / 10.0,
        br[2] as F / 12.0,
        br[1] as F / 12.0,
        br[0] as F / 12.0,
    ]
}

impl FlopHandProfile {
    /// Compute the full draw- and potential-aware flop profile for `board` over
    /// `hands` in a single pass of the 196 stratified `(turn, river)` runouts.
    pub fn compute(board: &[Card], hands: &[[Card; 2]]) -> FlopHandProfile {
        assert_eq!(board.len(), 3, "a flop board has three cards");
        let n = hands.len();
        let board_texture = flop_board_texture(board);
        if n == 0 {
            return FlopHandProfile {
                eq_pct: Vec::new(),
                stratum_pct: Vec::new(),
                stratum: Vec::new(),
                flush_draw: Vec::new(),
                straight_draw: Vec::new(),
                overcards: Vec::new(),
                nut_potential: Vec::new(),
                board_texture,
            };
        }
        let mut sorted = [board[0], board[1], board[2]];
        sorted.sort_unstable();
        let seed =
            0xF10B_0000_0000_0001u64 ^ ((sorted[0] as u64) << 16) ^ ((sorted[1] as u64) << 8) ^ (sorted[2] as u64);
        let mut rng = SplitMix::new(seed);
        let unseen: Vec<Card> = (0..DECK_SIZE as Card).filter(|c| !sorted.contains(c)).collect();
        let ranker = Ranker::get();

        let mut sum_pct = vec![0.0f64; n];
        let mut nut_cnt = vec![0u32; n];
        let mut seen = vec![0u32; n];
        let mut active: Vec<(usize, u16)> = Vec::with_capacity(n);

        for &t in &unseen {
            let mut pool: Vec<Card> = unseen.iter().copied().filter(|&c| c != t).collect();
            for k in 0..4usize {
                let pick = k + rng.below(pool.len() - k);
                pool.swap(k, pick);
                let r = pool[k];
                active.clear();
                for (idx, h) in hands.iter().enumerate() {
                    if h[0] == t || h[1] == t || h[0] == r || h[1] == r {
                        continue;
                    }
                    let rk = ranker.rank7(&[h[0], h[1], sorted[0], sorted[1], sorted[2], t, r]);
                    active.push((idx, rk));
                }
                let m = active.len();
                if m == 0 {
                    continue;
                }
                active.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
                let mut first = 0usize;
                for i in 1..=m {
                    if i == m || active[i].1 != active[first].1 {
                        let p = (first + i) as f64 / 2.0 / m as f64;
                        for &(idx, _) in &active[first..i] {
                            sum_pct[idx] += p;
                            if p >= 0.85 {
                                nut_cnt[idx] += 1;
                            }
                            seen[idx] += 1;
                        }
                        first = i;
                    }
                }
            }
        }

        let means: Vec<f64> = (0..n).map(|i| if seen[i] > 0 { sum_pct[i] / seen[i] as f64 } else { 0.5 }).collect();
        let eq_pct = rank_f64_percentiles(&means);
        let nut_potential: Vec<F> =
            (0..n).map(|i| if seen[i] > 0 { (nut_cnt[i] as f64 / seen[i] as f64) as F } else { 0.0 }).collect();

        let mut bsuits = [0u8; 4];
        let mut max_br = 0u8;
        for &c in &sorted {
            bsuits[suit(c) as usize] += 1;
            max_br = max_br.max(rank(c));
        }

        let mut stratum = vec![0u8; n];
        let mut flush_draw = vec![0.0 as F; n];
        let mut straight_draw = vec![0.0 as F; n];
        let mut overcards = vec![0.0 as F; n];
        let mut by_stratum: [Vec<usize>; FLOP_STRATA] = std::array::from_fn(|_| Vec::new());

        for (i, h) in hands.iter().enumerate() {
            let mut sc = bsuits;
            sc[suit(h[0]) as usize] += 1;
            sc[suit(h[1]) as usize] += 1;
            let s0 = suit(h[0]) as usize;
            let s1 = suit(h[1]) as usize;
            let has4 = (0..4).any(|s| sc[s] == 4 && (s0 == s || s1 == s));
            let has5 = (0..4).any(|s| sc[s] >= 5 && (s0 == s || s1 == s));
            let bdfd = s0 == s1 && bsuits[s0] == 1;
            let fd = if has4 {
                1.0
            } else if has5 {
                0.8
            } else if bdfd {
                0.25
            } else {
                0.0
            };
            flush_draw[i] = fd;

            let mut mask = 0u16;
            for &c in &[h[0], h[1], sorted[0], sorted[1], sorted[2]] {
                let r = rank(c);
                mask |= 1u16 << (r + 1);
                if r == 12 {
                    mask |= 1u16;
                }
            }
            let already_straight = (0..=9).any(|lo| ((mask >> lo) & 0x1f) == 0x1f);
            let sd = if already_straight {
                0.0
            } else {
                let mut outs = 0u32;
                for add in 0..13u8 {
                    let mut m2 = mask | (1u16 << (add + 1));
                    if add == 12 {
                        m2 |= 1u16;
                    }
                    if (0..=9).any(|lo| ((m2 >> lo) & 0x1f) == 0x1f) {
                        outs += 1;
                    }
                }
                if outs >= 2 {
                    1.0
                } else if outs == 1 {
                    0.5
                } else {
                    0.0
                }
            };
            straight_draw[i] = sd;

            let oc = usize::from(rank(h[0]) > max_br) + usize::from(rank(h[1]) > max_br);
            overcards[i] = oc as F * 0.5;

            let st = if fd >= 0.75 {
                3u8
            } else if sd >= 0.5 {
                2u8
            } else {
                let rk5 = evaluate(&[h[0], h[1], sorted[0], sorted[1], sorted[2]]);
                if rk5 <= MAX_PAIR { 0u8 } else { 1u8 }
            };
            stratum[i] = st;
            by_stratum[st as usize].push(i);
        }

        // Rank expected future equity within each draw/made stratum so every
        // stratum uses all `FLOP_STRATUM_BINS` bins evenly.
        let mut stratum_pct = vec![0.0 as F; n];
        for idxs in &by_stratum {
            if idxs.is_empty() {
                continue;
            }
            let sub_means: Vec<f64> = idxs.iter().map(|&i| means[i]).collect();
            let sub_pct = rank_f64_percentiles(&sub_means);
            for (&i, p) in idxs.iter().zip(sub_pct) {
                stratum_pct[i] = p;
            }
        }

        FlopHandProfile {
            eq_pct,
            stratum_pct,
            stratum,
            flush_draw,
            straight_draw,
            overcards,
            nut_potential,
            board_texture,
        }
    }
}

/// The two flop PBS v2 bins a `(stratum, stratum_pct)` splits between, and the
/// upper bin's interpolation weight.
#[inline]
pub fn soft_bin_stratum(stratum: u8, p: F) -> (usize, usize, F) {
    let base = (stratum as usize).min(FLOP_STRATA - 1) * FLOP_STRATUM_BINS;
    let x = (p * FLOP_STRATUM_BINS as F - 0.5).clamp(0.0, (FLOP_STRATUM_BINS - 1) as F);
    let lo = (x.floor() as usize).min(FLOP_STRATUM_BINS - 1);
    let hi = (lo + 1).min(FLOP_STRATUM_BINS - 1);
    (base + lo, base + hi, x - lo as F)
}

/// Flop PBS v2 inputs (`FLOP_INPUTS = 146`): both roles' draw/potential-aware
/// 64-bin histograms (normalized to mean 1.0), 2 SPR scalars, 8 board-texture
/// scalars, and 4 range draw/potential composition summaries per role.
pub fn flop_features_v2(profile: &FlopHandProfile, ranges: [&[F]; 2], pot: F, behind: F) -> Vec<F> {
    let mut out = vec![0.0 as F; FLOP_INPUTS];
    let mut range_draws = [[0.0 as F; 4]; 2];
    for (role, range) in ranges.iter().enumerate() {
        let mass = &mut out[role * FLOP_BINS..(role + 1) * FLOP_BINS];
        let mut r_total = 0.0f64;
        let mut s_fd = 0.0f64;
        let mut s_sd = 0.0f64;
        let mut s_oc = 0.0f64;
        let mut s_nut = 0.0f64;
        for (h, &r) in range.iter().enumerate() {
            if r <= 0.0 {
                continue;
            }
            let (lo, hi, t) = soft_bin_stratum(profile.stratum[h], profile.stratum_pct[h]);
            mass[lo] += r * (1.0 - t);
            mass[hi] += r * t;
            let rf = r as f64;
            r_total += rf;
            s_fd += rf * profile.flush_draw[h] as f64;
            s_sd += rf * profile.straight_draw[h] as f64;
            s_oc += rf * profile.overcards[h] as f64;
            s_nut += rf * profile.nut_potential[h] as f64;
        }
        let total: F = mass.iter().sum();
        if total > 0.0 {
            let scale = FLOP_BINS as F / total;
            mass.iter_mut().for_each(|m| *m *= scale);
        }
        if r_total > 0.0 {
            range_draws[role] =
                [(s_fd / r_total) as F, (s_sd / r_total) as F, (s_oc / r_total) as F, (s_nut / r_total) as F];
        }
    }
    let spr = (behind / pot.max(1.0)).max(0.0);
    let mut at = 2 * FLOP_BINS;
    out[at] = (1.0 + spr).ln();
    out[at + 1] = 1.0 / (1.0 + spr);
    at += 2;
    out[at..at + 8].copy_from_slice(&profile.board_texture);
    at += 8;
    for draws in &range_draws {
        out[at..at + 4].copy_from_slice(draws);
        at += 4;
    }
    out
}

/// The two bins a percentile splits between, and the upper one's share.
#[inline]
pub fn soft_bin(p: F) -> (usize, usize, F) {
    let x = (p * BINS as F - 0.5).clamp(0.0, (BINS - 1) as F);
    let lo = (x.floor() as usize).min(BINS - 1);
    let hi = (lo + 1).min(BINS - 1);
    (lo, hi, x - lo as F)
}

/// Whether a flush is possible on `board`, and whether it is paired.
pub fn texture(board: &[Card]) -> [F; 2] {
    let mut suits = [0u8; 4];
    let mut ranks = [0u8; 13];
    for &c in board {
        suits[suit(c) as usize] += 1;
        ranks[rank(c) as usize] += 1;
    }
    [F::from(suits.iter().any(|&s| s >= 3)), F::from(ranks.iter().any(|&r| r >= 2))]
}

/// The network's inputs for a river PBS: both roles' ranges over the hands
/// whose percentiles are `pct`, the pot and the chips behind (the smaller
/// stack), and the board.
pub fn features(pct: &[F], ranges: [&[F]; 2], pot: F, behind: F, board: &[Card]) -> Vec<F> {
    let mut out = vec![0.0; INPUTS];
    for (role, range) in ranges.iter().enumerate() {
        let mass = &mut out[role * BINS..(role + 1) * BINS];
        for (&p, &r) in pct.iter().zip(range.iter()) {
            if r <= 0.0 {
                continue;
            }
            let (lo, hi, t) = soft_bin(p);
            mass[lo] += r * (1.0 - t);
            mass[hi] += r * t;
        }
        let total: F = mass.iter().sum();
        if total > 0.0 {
            let scale = BINS as F / total;
            mass.iter_mut().for_each(|m| *m *= scale);
        }
    }
    let spr = (behind / pot.max(1.0)).max(0.0);
    let [flush, paired] = texture(board);
    out[2 * BINS] = (1.0 + spr).ln();
    out[2 * BINS + 1] = 1.0 / (1.0 + spr);
    out[2 * BINS + 2] = flush;
    out[2 * BINS + 3] = paired;
    out
}

/// For each hand, the other range's weight on the hands that share no card
/// with it (`Board::fold`'s count), with both ranges over the same `hands`.
pub fn unblocked(hands: &[[Card; 2]], other: &[F]) -> Vec<F> {
    let total: F = other.iter().sum();
    let mut by_card = [0.0 as F; DECK_SIZE];
    for (h, &r) in hands.iter().zip(other) {
        by_card[h[0] as usize] += r;
        by_card[h[1] as usize] += r;
    }
    hands.iter().zip(other).map(|(h, &r)| total - by_card[h[0] as usize] - by_card[h[1] as usize] + r).collect()
}

/// A solved river PBS: the board, the pot and the chips behind at the river's
/// start, both roles' ranges over `hands_off(board)` and every hand's value
/// for each role, in chips over the whole hand (as the search's terminals
/// count them).
#[derive(Clone, Debug, PartialEq)]
pub struct Sample {
    pub board: [Card; 5],
    pub pot: F,
    pub behind: F,
    pub ranges: [Vec<F>; 2],
    pub values: [Vec<F>; 2],
}

impl Sample {
    /// The network's inputs, its targets (pots) and the targets' weights.
    pub fn example(&self, pct: &[F]) -> Example {
        let x = features(pct, [&self.ranges[0], &self.ranges[1]], self.pot, self.behind, &self.board);
        let mut y = vec![0.0; OUTPUTS];
        let mut m = vec![0.0; OUTPUTS];
        let n = pct.len() as f64;
        for role in 0..2 {
            let total: f64 = self.ranges[role].iter().map(|&r| r as f64).sum();
            let mut num = [0.0f64; BINS];
            let mut den = [0.0f64; BINS];
            for (h, &p) in pct.iter().enumerate() {
                let share = if total > 0.0 { self.ranges[role][h] as f64 / total } else { 0.0 };
                let w = (1.0 - TARGET_FLOOR) * share + TARGET_FLOOR / n;
                let v = self.values[role][h] as f64 / self.pot as f64;
                let (lo, hi, t) = soft_bin(p);
                let t = t as f64;
                num[lo] += w * (1.0 - t) * v;
                den[lo] += w * (1.0 - t);
                num[hi] += w * t * v;
                den[hi] += w * t;
            }
            for b in 0..BINS {
                if den[b] > 0.0 {
                    y[role * BINS + b] = (num[b] / den[b]) as F;
                    m[role * BINS + b] = 1.0;
                }
            }
        }
        Example { x, y, m }
    }

    /// `example`'s inputs and targets with its bins weighted as `weighting`
    /// says, over `hands` (`hands_off(board)`, as `pct`), and the sample's
    /// pair weight: its first role's range times the unblocked weight of the
    /// second's, summed over hands, which is how much the per-hand error of
    /// `pbs-value eval` counts the sample.
    pub fn weighted_example(&self, pct: &[F], hands: &[[Card; 2]], weighting: Weighting) -> (Example, f64) {
        let mut e = self.example(pct);
        let weight = [unblocked(hands, &self.ranges[1]), unblocked(hands, &self.ranges[0])];
        let pairs: f64 = (0..hands.len()).map(|h| self.ranges[0][h] as f64 * weight[0][h] as f64).sum();
        if weighting != Weighting::Uniform {
            for (role, (range, unblocked)) in self.ranges.iter().zip(&weight).enumerate() {
                let mut mass = [0.0f64; BINS];
                for (h, &p) in pct.iter().enumerate() {
                    let w = range[h] as f64 * unblocked[h] as f64;
                    if w <= 0.0 {
                        continue;
                    }
                    let (lo, hi, t) = soft_bin(p);
                    mass[lo] += w * (1.0 - t as f64);
                    mass[hi] += w * t as f64;
                }
                let total: f64 = mass.iter().sum();
                for (m, &b) in e.m[role * BINS..(role + 1) * BINS].iter_mut().zip(&mass) {
                    if *m > 0.0 {
                        let share = if total > 0.0 { b / total } else { 0.0 };
                        *m = ((1.0 - SHARE_FLOOR) * share * BINS as f64 + SHARE_FLOOR) as F;
                    }
                }
            }
        }
        (e, pairs)
    }

    /// Flop PBS v2 training example (`FLOP_INPUTS = 146`, `FLOP_OUTPUTS = 128`)
    /// using draw/made strata and within-stratum expected-strength percentiles.
    pub fn example_v2(&self, profile: &FlopHandProfile) -> Example {
        let x = flop_features_v2(profile, [&self.ranges[0], &self.ranges[1]], self.pot, self.behind);
        let mut y = vec![0.0; FLOP_OUTPUTS];
        let mut m = vec![0.0; FLOP_OUTPUTS];
        let n = profile.stratum.len() as f64;
        for role in 0..2 {
            let total: f64 = self.ranges[role].iter().map(|&r| r as f64).sum();
            let mut num = [0.0f64; FLOP_BINS];
            let mut den = [0.0f64; FLOP_BINS];
            for h in 0..profile.stratum.len() {
                let share = if total > 0.0 { self.ranges[role][h] as f64 / total } else { 0.0 };
                let w = (1.0 - TARGET_FLOOR) * share + TARGET_FLOOR / n;
                let v = self.values[role][h] as f64 / self.pot.max(1.0) as f64;
                let (lo, hi, t) = soft_bin_stratum(profile.stratum[h], profile.stratum_pct[h]);
                let t = t as f64;
                num[lo] += w * (1.0 - t) * v;
                den[lo] += w * (1.0 - t);
                num[hi] += w * t * v;
                den[hi] += w * t;
            }
            for b in 0..FLOP_BINS {
                if den[b] > 0.0 {
                    y[role * FLOP_BINS + b] = (num[b] / den[b]) as F;
                    m[role * FLOP_BINS + b] = 1.0;
                }
            }
        }
        Example { x, y, m }
    }

    /// Weighted flop PBS v2 training example and total unblocked pair mass.
    pub fn weighted_example_v2(
        &self,
        profile: &FlopHandProfile,
        hands: &[[Card; 2]],
        weighting: Weighting,
    ) -> (Example, f64) {
        let mut e = self.example_v2(profile);
        let weight = [unblocked(hands, &self.ranges[1]), unblocked(hands, &self.ranges[0])];
        let pairs: f64 = (0..hands.len()).map(|h| self.ranges[0][h] as f64 * weight[0][h] as f64).sum();
        if weighting != Weighting::Uniform {
            for (role, (range, unblocked)) in self.ranges.iter().zip(&weight).enumerate() {
                let mut mass = [0.0f64; FLOP_BINS];
                for h in 0..hands.len() {
                    let w = range[h] as f64 * unblocked[h] as f64;
                    if w <= 0.0 {
                        continue;
                    }
                    let (lo, hi, t) = soft_bin_stratum(profile.stratum[h], profile.stratum_pct[h]);
                    mass[lo] += w * (1.0 - t as f64);
                    mass[hi] += w * t as f64;
                }
                let total: f64 = mass.iter().sum();
                let active_bins = e.m[role * FLOP_BINS..(role + 1) * FLOP_BINS].iter().filter(|&&v| v > 0.0).count();
                let scale_bins = active_bins.max(1) as f64;
                for (m, &b) in e.m[role * FLOP_BINS..(role + 1) * FLOP_BINS].iter_mut().zip(&mass) {
                    if *m > 0.0 {
                        let share = if total > 0.0 { b / total } else { 0.0 };
                        *m = ((1.0 - SHARE_FLOOR) * share * scale_bins + SHARE_FLOOR) as F;
                    }
                }
            }
        }
        (e, pairs)
    }
}

/// How `Sample::weighted_example` weights a sample's bins in the loss.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weighting {
    /// Every bin the range reaches counts the same (the first networks).
    Uniform,
    /// Each bin counts by its share of the role's counterfactual weight (range
    /// times the opponent's unblocked weight), as the per-hand error counts its
    /// hands, with `SHARE_FLOOR` of the weight spread evenly; every sample
    /// counts the same.
    Share,
    /// As `Share`, with each sample counted by its pair weight over the
    /// training set's mean (`pbs-value train` scales it), as the per-hand error
    /// sums samples.
    Reach,
}

impl Weighting {
    pub fn parse(s: &str) -> Result<Weighting, String> {
        match s {
            "uniform" => Ok(Weighting::Uniform),
            "share" => Ok(Weighting::Share),
            "reach" => Ok(Weighting::Reach),
            _ => Err(format!("unknown weighting {s} (uniform, share or reach)")),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Weighting::Uniform => "uniform",
            Weighting::Share => "share",
            Weighting::Reach => "reach",
        }
    }
}

/// The share of a bin's loss weight that `Weighting::Share` spreads evenly.
const SHARE_FLOOR: f64 = 0.05;

/// One training example.
#[derive(Clone, Debug)]
pub struct Example {
    pub x: Vec<F>,
    pub y: Vec<F>,
    pub m: Vec<F>,
}

fn put_f32s(out: &mut impl Write, xs: &[F]) -> std::io::Result<()> {
    for x in xs {
        out.write_all(&x.to_le_bytes())?;
    }
    Ok(())
}

fn get_f32s(input: &mut impl Read, n: usize) -> std::io::Result<Vec<F>> {
    let mut bytes = vec![0u8; 4 * n];
    input.read_exact(&mut bytes)?;
    Ok(bytes.as_chunks::<4>().0.iter().map(|c| F::from_le_bytes(*c)).collect())
}

/// Append samples to a sample file (`DATA_MAGIC`, then each sample: the board,
/// the hand count as a little-endian `u16`, the pot and the chips behind, then
/// the two ranges and the two roles' values, all little-endian `f32`).
pub fn write_samples(path: &Path, samples: &[Sample], create: bool) -> std::io::Result<()> {
    let file =
        if create { std::fs::File::create(path)? } else { std::fs::OpenOptions::new().append(true).open(path)? };
    let mut out = BufWriter::new(file);
    if create {
        out.write_all(DATA_MAGIC)?;
    }
    for s in samples {
        out.write_all(&s.board)?;
        out.write_all(&(s.ranges[0].len() as u16).to_le_bytes())?;
        put_f32s(&mut out, &[s.pot, s.behind])?;
        for v in s.ranges.iter().chain(&s.values) {
            put_f32s(&mut out, v)?;
        }
    }
    out.flush()
}

/// Every sample in a sample file.
pub fn read_samples(path: &Path) -> std::io::Result<Vec<Sample>> {
    let mut input = BufReader::new(std::fs::File::open(path)?);
    let mut magic = [0u8; 8];
    input.read_exact(&mut magic)?;
    if &magic != DATA_MAGIC {
        return Err(std::io::Error::other(format!("{} is not a PBS sample file", path.display())));
    }
    let mut out = Vec::new();
    loop {
        let mut board = [0u8; 5];
        match input.read_exact(&mut board) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e),
        }
        let mut n = [0u8; 2];
        input.read_exact(&mut n)?;
        let n = u16::from_le_bytes(n) as usize;
        let pb = get_f32s(&mut input, 2)?;
        let r0 = get_f32s(&mut input, n)?;
        let r1 = get_f32s(&mut input, n)?;
        let v0 = get_f32s(&mut input, n)?;
        let v1 = get_f32s(&mut input, n)?;
        out.push(Sample { board, pot: pb[0], behind: pb[1], ranges: [r0, r1], values: [v0, v1] });
    }
    Ok(out)
}

/// Whether a sample file starts with `FLOP_DATA_MAGIC`.
pub fn is_flop_sample_file(path: &Path) -> std::io::Result<bool> {
    let mut file = std::fs::File::open(path)?;
    let mut magic = [0u8; 8];
    file.read_exact(&mut magic)?;
    Ok(&magic == FLOP_DATA_MAGIC)
}

/// A solved flop-leaf PBS (`P9.6`): 3-card flop board, pot and chips behind
/// entering the turn, both roles' ranges over `hands_off(board)` (1,176 hands),
/// and each hand's counterfactual value in chips over the whole hand.
#[derive(Clone, Debug, PartialEq)]
pub struct FlopSample {
    pub board: [Card; 3],
    pub pot: F,
    pub behind: F,
    pub ranges: [Vec<F>; 2],
    pub values: [Vec<F>; 2],
}

impl FlopSample {
    /// The network's inputs, targets (pots), and bin masks for this flop PBS.
    pub fn example(&self, pct: &[F]) -> Example {
        let x = features(pct, [&self.ranges[0], &self.ranges[1]], self.pot, self.behind, &self.board);
        let mut y = vec![0.0; OUTPUTS];
        let mut m = vec![0.0; OUTPUTS];
        let n = pct.len() as f64;
        for role in 0..2 {
            let total: f64 = self.ranges[role].iter().map(|&r| r as f64).sum();
            let mut num = [0.0f64; BINS];
            let mut den = [0.0f64; BINS];
            for (h, &p) in pct.iter().enumerate() {
                let share = if total > 0.0 { self.ranges[role][h] as f64 / total } else { 0.0 };
                let w = (1.0 - TARGET_FLOOR) * share + TARGET_FLOOR / n;
                let v = self.values[role][h] as f64 / self.pot.max(1.0) as f64;
                let (lo, hi, t) = soft_bin(p);
                let t = t as f64;
                num[lo] += w * (1.0 - t) * v;
                den[lo] += w * (1.0 - t);
                num[hi] += w * t * v;
                den[hi] += w * t;
            }
            for b in 0..BINS {
                if den[b] > 0.0 {
                    y[role * BINS + b] = (num[b] / den[b]) as F;
                    m[role * BINS + b] = 1.0;
                }
            }
        }
        Example { x, y, m }
    }

    /// Weighted training example and total unblocked pair mass for this flop PBS.
    pub fn weighted_example(&self, pct: &[F], hands: &[[Card; 2]], weighting: Weighting) -> (Example, f64) {
        let mut e = self.example(pct);
        let weight = [unblocked(hands, &self.ranges[1]), unblocked(hands, &self.ranges[0])];
        let pairs: f64 = (0..hands.len()).map(|h| self.ranges[0][h] as f64 * weight[0][h] as f64).sum();
        if weighting != Weighting::Uniform {
            for (role, (range, unblocked)) in self.ranges.iter().zip(&weight).enumerate() {
                let mut mass = [0.0f64; BINS];
                for (h, &p) in pct.iter().enumerate() {
                    let w = range[h] as f64 * unblocked[h] as f64;
                    if w <= 0.0 {
                        continue;
                    }
                    let (lo, hi, t) = soft_bin(p);
                    mass[lo] += w * (1.0 - t as f64);
                    mass[hi] += w * t as f64;
                }
                let total: f64 = mass.iter().sum();
                for (m, &b) in e.m[role * BINS..(role + 1) * BINS].iter_mut().zip(&mass) {
                    if *m > 0.0 {
                        let share = if total > 0.0 { b / total } else { 0.0 };
                        *m = ((1.0 - SHARE_FLOOR) * share * BINS as f64 + SHARE_FLOOR) as F;
                    }
                }
            }
        }
        (e, pairs)
    }

    /// Flop PBS v2 training example (`FLOP_INPUTS = 146`, `FLOP_OUTPUTS = 128`)
    /// using draw/made strata and within-stratum expected-strength percentiles.
    pub fn example_v2(&self, profile: &FlopHandProfile) -> Example {
        let x = flop_features_v2(profile, [&self.ranges[0], &self.ranges[1]], self.pot, self.behind);
        let mut y = vec![0.0; FLOP_OUTPUTS];
        let mut m = vec![0.0; FLOP_OUTPUTS];
        let n = profile.stratum.len() as f64;
        for role in 0..2 {
            let total: f64 = self.ranges[role].iter().map(|&r| r as f64).sum();
            let mut num = [0.0f64; FLOP_BINS];
            let mut den = [0.0f64; FLOP_BINS];
            for h in 0..profile.stratum.len() {
                let share = if total > 0.0 { self.ranges[role][h] as f64 / total } else { 0.0 };
                let w = (1.0 - TARGET_FLOOR) * share + TARGET_FLOOR / n;
                let v = self.values[role][h] as f64 / self.pot.max(1.0) as f64;
                let (lo, hi, t) = soft_bin_stratum(profile.stratum[h], profile.stratum_pct[h]);
                let t = t as f64;
                num[lo] += w * (1.0 - t) * v;
                den[lo] += w * (1.0 - t);
                num[hi] += w * t * v;
                den[hi] += w * t;
            }
            for b in 0..FLOP_BINS {
                if den[b] > 0.0 {
                    y[role * FLOP_BINS + b] = (num[b] / den[b]) as F;
                    m[role * FLOP_BINS + b] = 1.0;
                }
            }
        }
        Example { x, y, m }
    }

    /// Weighted flop PBS v2 training example and total unblocked pair mass.
    pub fn weighted_example_v2(
        &self,
        profile: &FlopHandProfile,
        hands: &[[Card; 2]],
        weighting: Weighting,
    ) -> (Example, f64) {
        let mut e = self.example_v2(profile);
        let weight = [unblocked(hands, &self.ranges[1]), unblocked(hands, &self.ranges[0])];
        let pairs: f64 = (0..hands.len()).map(|h| self.ranges[0][h] as f64 * weight[0][h] as f64).sum();
        if weighting != Weighting::Uniform {
            for (role, (range, unblocked)) in self.ranges.iter().zip(&weight).enumerate() {
                let mut mass = [0.0f64; FLOP_BINS];
                for h in 0..hands.len() {
                    let w = range[h] as f64 * unblocked[h] as f64;
                    if w <= 0.0 {
                        continue;
                    }
                    let (lo, hi, t) = soft_bin_stratum(profile.stratum[h], profile.stratum_pct[h]);
                    mass[lo] += w * (1.0 - t as f64);
                    mass[hi] += w * t as f64;
                }
                let total: f64 = mass.iter().sum();
                let active_bins = e.m[role * FLOP_BINS..(role + 1) * FLOP_BINS].iter().filter(|&&v| v > 0.0).count();
                let scale_bins = active_bins.max(1) as f64;
                for (m, &b) in e.m[role * FLOP_BINS..(role + 1) * FLOP_BINS].iter_mut().zip(&mass) {
                    if *m > 0.0 {
                        let share = if total > 0.0 { b / total } else { 0.0 };
                        *m = ((1.0 - SHARE_FLOOR) * share * scale_bins + SHARE_FLOOR) as F;
                    }
                }
            }
        }
        (e, pairs)
    }
}

/// Write or append flop-leaf PBS samples (`FLOP_DATA_MAGIC`).
pub fn write_flop_samples(path: &Path, samples: &[FlopSample], create: bool) -> std::io::Result<()> {
    let file =
        if create { std::fs::File::create(path)? } else { std::fs::OpenOptions::new().append(true).open(path)? };
    let mut out = BufWriter::new(file);
    if create {
        out.write_all(FLOP_DATA_MAGIC)?;
    }
    for s in samples {
        out.write_all(&s.board)?;
        out.write_all(&(s.ranges[0].len() as u16).to_le_bytes())?;
        put_f32s(&mut out, &[s.pot, s.behind])?;
        for v in s.ranges.iter().chain(&s.values) {
            put_f32s(&mut out, v)?;
        }
    }
    out.flush()
}

/// Read all flop-leaf PBS samples from a `FLOP_DATA_MAGIC` file.
pub fn read_flop_samples(path: &Path) -> std::io::Result<Vec<FlopSample>> {
    let mut input = BufReader::new(std::fs::File::open(path)?);
    let mut magic = [0u8; 8];
    input.read_exact(&mut magic)?;
    if &magic != FLOP_DATA_MAGIC {
        return Err(std::io::Error::other(format!("{} is not a flop PBS sample file", path.display())));
    }
    let mut out = Vec::new();
    loop {
        let mut board = [0u8; 3];
        match input.read_exact(&mut board) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e),
        }
        let mut n = [0u8; 2];
        input.read_exact(&mut n)?;
        let n = u16::from_le_bytes(n) as usize;
        let pb = get_f32s(&mut input, 2)?;
        let r0 = get_f32s(&mut input, n)?;
        let r1 = get_f32s(&mut input, n)?;
        let v0 = get_f32s(&mut input, n)?;
        let v1 = get_f32s(&mut input, n)?;
        out.push(FlopSample { board, pot: pb[0], behind: pb[1], ranges: [r0, r1], values: [v0, v1] });
    }
    Ok(out)
}

/// A dense layer: `outputs × inputs` weights, row by row, and the biases.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Layer {
    pub inputs: usize,
    pub outputs: usize,
    pub weights: Vec<F>,
    pub biases: Vec<F>,
}

impl Layer {
    fn apply(&self, x: &[F], out: &mut Vec<F>) {
        out.clear();
        for o in 0..self.outputs {
            let row = &self.weights[o * self.inputs..(o + 1) * self.inputs];
            let mut acc = self.biases[o];
            for (w, v) in row.iter().zip(x) {
                acc += w * v;
            }
            out.push(acc);
        }
    }
}

/// The value network: ReLU between layers, none after the last.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct ValueNet {
    pub format: String,
    pub bins: usize,
    pub layers: Vec<Layer>,
    /// How it was trained and on what, as `pbs-value train` records it.
    #[serde(default)]
    pub trained: serde_json::Value,
}

/// A small deterministic generator for initial weights and shuffles
/// (SplitMix64), apart from the game's own generators.
#[derive(Clone, Debug)]
pub struct SplitMix(u64);

impl SplitMix {
    pub fn new(seed: u64) -> SplitMix {
        SplitMix(seed)
    }

    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform on [0, 1).
    pub fn uniform(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Standard normal (Box-Muller).
    pub fn normal(&mut self) -> f64 {
        let u = self.uniform().max(1e-300);
        let v = self.uniform();
        (-2.0 * u.ln()).sqrt() * (2.0 * std::f64::consts::PI * v).cos()
    }

    pub fn below(&mut self, n: usize) -> usize {
        (self.uniform() * n as f64) as usize
    }
}

/// How `ValueNet::train` trains.
#[derive(Clone, Copy, Debug)]
pub struct TrainSettings {
    pub epochs: usize,
    pub batch: usize,
    pub learning_rate: f64,
    /// The learning rate falls linearly to this share of itself by the last epoch.
    pub final_rate: f64,
    pub huber: F,
    /// Decoupled weight decay (AdamW) on the weights, not the biases, per step at the full rate.
    pub weight_decay: f64,
    pub seed: u64,
}

impl Default for TrainSettings {
    fn default() -> TrainSettings {
        TrainSettings {
            epochs: 60,
            batch: 64,
            learning_rate: 1e-3,
            final_rate: 0.05,
            huber: 1.0,
            weight_decay: 0.0,
            seed: 0,
        }
    }
}

impl ValueNet {
    fn new_shaped(format: &str, bins: usize, inputs: usize, outputs: usize, hidden: &[usize], seed: u64) -> ValueNet {
        let mut rng = SplitMix::new(seed);
        let mut sizes = vec![inputs];
        sizes.extend_from_slice(hidden);
        sizes.push(outputs);
        let layers = sizes
            .windows(2)
            .map(|w| {
                let scale = (2.0 / w[0] as f64).sqrt();
                Layer {
                    inputs: w[0],
                    outputs: w[1],
                    weights: (0..w[0] * w[1]).map(|_| (rng.normal() * scale) as F).collect(),
                    biases: vec![0.0; w[1]],
                }
            })
            .collect();
        ValueNet { format: format.into(), bins, layers, trained: serde_json::Value::Null }
    }

    /// A fresh river PBS network with these hidden widths, He-initialized from `seed`.
    pub fn new(hidden: &[usize], seed: u64) -> ValueNet {
        Self::new_shaped(NET_FORMAT, BINS, INPUTS, OUTPUTS, hidden, seed)
    }

    /// A fresh draw- and potential-aware flop-leaf PBS value network
    /// (`FLOP_NET_FORMAT_V2`), He-initialized from `seed`.
    pub fn new_flop(hidden: &[usize], seed: u64) -> ValueNet {
        Self::new_shaped(FLOP_NET_FORMAT_V2, FLOP_BINS, FLOP_INPUTS, FLOP_OUTPUTS, hidden, seed)
    }

    /// A fresh legacy 1D flop-leaf PBS value network (`FLOP_NET_FORMAT`),
    /// kept for backwards-compatible baselines and ablation tests.
    pub fn new_flop_v1(hidden: &[usize], seed: u64) -> ValueNet {
        Self::new_shaped(FLOP_NET_FORMAT, BINS, INPUTS, OUTPUTS, hidden, seed)
    }

    /// True if this network is a flop-leaf PBS value network (v1 or v2).
    pub fn is_flop(&self) -> bool {
        self.format == FLOP_NET_FORMAT || self.format == FLOP_NET_FORMAT_V2
    }

    /// True if this network uses the draw- and potential-aware flop PBS v2 representation.
    pub fn is_flop_v2(&self) -> bool {
        self.format == FLOP_NET_FORMAT_V2
    }

    pub fn parameters(&self) -> usize {
        self.layers.iter().map(|l| l.weights.len() + l.biases.len()).sum()
    }

    fn validate_shapes(path: &Path, net: &ValueNet) -> Result<(), String> {
        let (want_bins, want_inputs, want_outputs) = if net.format == FLOP_NET_FORMAT_V2 {
            (FLOP_BINS, FLOP_INPUTS, FLOP_OUTPUTS)
        } else {
            (BINS, INPUTS, OUTPUTS)
        };
        if net.bins != want_bins {
            return Err(format!("{} does not have {want_bins} bins", path.display()));
        }
        let mut width = want_inputs;
        for l in &net.layers {
            if l.inputs != width || l.weights.len() != l.inputs * l.outputs || l.biases.len() != l.outputs {
                return Err(format!("{}: a layer's shape is wrong", path.display()));
            }
            width = l.outputs;
        }
        if width != want_outputs || net.layers.is_empty() {
            return Err(format!("{}: the network does not end in {want_outputs} outputs", path.display()));
        }
        Ok(())
    }

    /// Read a river PBS value network file, checking its format and shapes.
    pub fn load(path: &Path) -> Result<ValueNet, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let net: ValueNet = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if net.format != NET_FORMAT {
            return Err(format!("{} is not a {NET_FORMAT} network with {BINS} bins", path.display()));
        }
        Self::validate_shapes(path, &net)?;
        Ok(net)
    }

    /// Read a flop-leaf PBS value network file (v1 or v2), checking its format and shapes.
    pub fn load_flop(path: &Path) -> Result<ValueNet, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let net: ValueNet = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if !net.is_flop() {
            return Err(format!("{} is not a {FLOP_NET_FORMAT_V2} or {FLOP_NET_FORMAT} network", path.display()));
        }
        Self::validate_shapes(path, &net)?;
        Ok(net)
    }

    /// Read either a river or flop-leaf (v1 or v2) PBS value network file, checking its format and shapes.
    pub fn load_any(path: &Path) -> Result<ValueNet, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let net: ValueNet = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if net.format != NET_FORMAT && !net.is_flop() {
            return Err(format!(
                "{} is not a {NET_FORMAT}, {FLOP_NET_FORMAT}, or {FLOP_NET_FORMAT_V2} network",
                path.display()
            ));
        }
        Self::validate_shapes(path, &net)?;
        Ok(net)
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let text = serde_json::to_string(self).map_err(|e| e.to_string())?;
        std::fs::write(path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))
    }

    /// The outputs for one input.
    pub fn forward(&self, x: &[F]) -> Vec<F> {
        let mut a = x.to_vec();
        let mut z = Vec::new();
        for (i, layer) in self.layers.iter().enumerate() {
            layer.apply(&a, &mut z);
            if i + 1 < self.layers.len() {
                z.iter_mut().for_each(|v| *v = v.max(0.0));
            }
            std::mem::swap(&mut a, &mut z);
        }
        a
    }

    /// Mean Huber loss over the weighted outputs of `data`.
    pub fn loss(&self, data: &[Example], huber: F) -> f64 {
        let (mut sum, mut count) = (0.0f64, 0.0f64);
        for e in data {
            let out = self.forward(&e.x);
            for ((o, y), m) in out.iter().zip(&e.y).zip(&e.m) {
                if *m > 0.0 {
                    sum += huber_loss(o - y, huber) as f64 * *m as f64;
                    count += *m as f64;
                }
            }
        }
        if count > 0.0 { sum / count } else { 0.0 }
    }

    /// Train on `data` with Adam; `log` hears each epoch's mean training loss.
    pub fn train(&mut self, data: &[Example], settings: TrainSettings, mut log: impl FnMut(usize, f64)) {
        let mut rng = SplitMix::new(settings.seed ^ 0x5eed_0000_0000_0001);
        let shapes: Vec<(usize, usize)> = self.layers.iter().map(|l| (l.weights.len(), l.biases.len())).collect();
        let zeros =
            || -> Vec<(Vec<f32>, Vec<f32>)> { shapes.iter().map(|&(w, b)| (vec![0.0; w], vec![0.0; b])).collect() };
        let (mut m1, mut m2, mut grad) = (zeros(), zeros(), zeros());
        let (beta1, beta2, eps) = (0.9f64, 0.999f64, 1e-8f64);
        let mut step = 0i32;
        let mut order: Vec<usize> = (0..data.len()).collect();
        let layers = self.layers.len();
        let mut acts: Vec<Vec<F>> = vec![Vec::new(); layers + 1];
        for epoch in 0..settings.epochs {
            for i in (1..order.len()).rev() {
                let j = rng.below(i + 1);
                order.swap(i, j);
            }
            let progress = if settings.epochs > 1 { epoch as f64 / (settings.epochs - 1) as f64 } else { 0.0 };
            let rate = settings.learning_rate * (1.0 - progress * (1.0 - settings.final_rate));
            let (mut epoch_loss, mut epoch_count) = (0.0f64, 0.0f64);
            for batch in order.chunks(settings.batch.max(1)) {
                grad.iter_mut().for_each(|(w, b)| {
                    w.iter_mut().for_each(|x| *x = 0.0);
                    b.iter_mut().for_each(|x| *x = 0.0);
                });
                let weight: f64 = batch.iter().map(|&k| data[k].m.iter().map(|&m| m as f64).sum::<f64>()).sum();
                if weight <= 0.0 {
                    continue;
                }
                let per = (1.0 / weight) as F;
                for &k in batch {
                    let e = &data[k];
                    acts[0].clear();
                    acts[0].extend_from_slice(&e.x);
                    for l in 0..layers {
                        let (before, after) = acts.split_at_mut(l + 1);
                        self.layers[l].apply(&before[l], &mut after[0]);
                        if l + 1 < layers {
                            after[0].iter_mut().for_each(|v| *v = v.max(0.0));
                        }
                    }
                    // The loss's gradient at the outputs.
                    let mut delta: Vec<F> = acts[layers]
                        .iter()
                        .zip(&e.y)
                        .zip(&e.m)
                        .map(|((o, y), m)| {
                            let d = o - y;
                            if *m > 0.0 {
                                epoch_loss += huber_loss(d, settings.huber) as f64 * *m as f64;
                                epoch_count += *m as f64;
                            }
                            huber_grad(d, settings.huber) * m * per
                        })
                        .collect();
                    for l in (0..layers).rev() {
                        let layer = &self.layers[l];
                        let input = &acts[l];
                        let (gw, gb) = &mut grad[l];
                        for (o, &d) in delta.iter().enumerate() {
                            if d == 0.0 {
                                continue;
                            }
                            gb[o] += d;
                            let row = &mut gw[o * layer.inputs..(o + 1) * layer.inputs];
                            for (g, &a) in row.iter_mut().zip(input) {
                                *g += d * a;
                            }
                        }
                        if l > 0 {
                            let mut back = vec![0.0 as F; layer.inputs];
                            for (o, &d) in delta.iter().enumerate() {
                                if d == 0.0 {
                                    continue;
                                }
                                let row = &layer.weights[o * layer.inputs..(o + 1) * layer.inputs];
                                for (b, &w) in back.iter_mut().zip(row) {
                                    *b += d * w;
                                }
                            }
                            for (b, &a) in back.iter_mut().zip(input) {
                                if a <= 0.0 {
                                    *b = 0.0;
                                }
                            }
                            delta = back;
                        }
                    }
                }
                step += 1;
                let c1 = 1.0 - beta1.powi(step);
                let c2 = 1.0 - beta2.powi(step);
                for (l, layer) in self.layers.iter_mut().enumerate() {
                    let (gw, gb) = &grad[l];
                    let (mw, mb) = &mut m1[l];
                    let (vw, vb) = &mut m2[l];
                    for (decay, (params, (g, (m, v)))) in [
                        (settings.weight_decay, (&mut layer.weights, (gw, (mw, vw)))),
                        (0.0, (&mut layer.biases, (gb, (mb, vb)))),
                    ] {
                        for i in 0..params.len() {
                            if decay > 0.0 {
                                params[i] -= (rate * decay * params[i] as f64) as F;
                            }
                            let gi = g[i] as f64;
                            let mi = beta1 * m[i] as f64 + (1.0 - beta1) * gi;
                            let vi = beta2 * v[i] as f64 + (1.0 - beta2) * gi * gi;
                            m[i] = mi as f32;
                            v[i] = vi as f32;
                            params[i] -= (rate * (mi / c1) / ((vi / c2).sqrt() + eps)) as F;
                        }
                    }
                }
            }
            log(epoch, if epoch_count > 0.0 { epoch_loss / epoch_count } else { 0.0 });
        }
    }

    /// Each role's values in pots for each bin of a river PBS.
    pub fn bin_values(&self, pct: &[F], ranges: [&[F]; 2], pot: F, behind: F, board: &[Card]) -> Vec<F> {
        self.forward(&features(pct, ranges, pot, behind, board))
    }

    /// Each role's expected value in chips for every hand of `hands` (with
    /// percentiles `pct`) at a river PBS, shifted so that the river is zero
    /// sum against `ranges`, and each hand's counterfactual weight (the other
    /// range's unblocked weight). The counterfactual value the search adds at
    /// a leaf is their product.
    pub fn river_values(
        &self,
        hands: &[[Card; 2]],
        pct: &[F],
        ranges: [&[F]; 2],
        pot: F,
        behind: F,
        board: &[Card],
    ) -> ([Vec<F>; 2], [Vec<F>; 2]) {
        let bins = self.bin_values(pct, ranges, pot, behind, board);
        let read = |role: usize| -> Vec<F> {
            pct.iter()
                .map(|&p| {
                    let (lo, hi, t) = soft_bin(p);
                    bins[role * BINS + lo] * (1.0 - t) + bins[role * BINS + hi] * t
                })
                .collect()
        };
        let mut ev = [read(0), read(1)];
        let weight = [unblocked(hands, ranges[1]), unblocked(hands, ranges[0])];
        let mut total = 0.0f64;
        let mut pairs = 0.0f64;
        for role in 0..2 {
            for h in 0..hands.len() {
                let w = ranges[role][h] as f64 * weight[role][h] as f64;
                total += w * ev[role][h] as f64;
                if role == 0 {
                    pairs += w;
                }
            }
        }
        let shift = if pairs > 0.0 { (total / (2.0 * pairs)) as F } else { 0.0 };
        for e in ev.iter_mut() {
            e.iter_mut().for_each(|v| *v = (*v - shift) * pot);
        }
        (ev, weight)
    }

    /// Each role's expected value in chips for every hand of `hands` at a
    /// flop-leaf PBS (`board.len() == 3`), supporting both legacy 1D v1 and
    /// draw/potential-aware v2 flop networks via a precomputed [`FlopHandProfile`],
    /// shifted by DeepStack's zero-sum correction so the two roles' weighted
    /// counterfactual values cancel identically.
    pub fn flop_values_from_profile(
        &self,
        hands: &[[Card; 2]],
        profile: &FlopHandProfile,
        ranges: [&[F]; 2],
        pot: F,
        behind: F,
        board: &[Card],
    ) -> ([Vec<F>; 2], [Vec<F>; 2]) {
        if !self.is_flop_v2() {
            return self.river_values(hands, &profile.eq_pct, ranges, pot, behind, board);
        }
        let bins = self.forward(&flop_features_v2(profile, ranges, pot, behind));
        let read = |role: usize| -> Vec<F> {
            (0..hands.len())
                .map(|h| {
                    let (lo, hi, t) = soft_bin_stratum(profile.stratum[h], profile.stratum_pct[h]);
                    bins[role * FLOP_BINS + lo] * (1.0 - t) + bins[role * FLOP_BINS + hi] * t
                })
                .collect()
        };
        let mut ev = [read(0), read(1)];
        let weight = [unblocked(hands, ranges[1]), unblocked(hands, ranges[0])];
        let mut total = 0.0f64;
        let mut pairs = 0.0f64;
        for role in 0..2 {
            for h in 0..hands.len() {
                let w = ranges[role][h] as f64 * weight[role][h] as f64;
                total += w * ev[role][h] as f64;
                if role == 0 {
                    pairs += w;
                }
            }
        }
        let shift = if pairs > 0.0 { (total / (2.0 * pairs)) as F } else { 0.0 };
        for e in ev.iter_mut() {
            e.iter_mut().for_each(|v| *v = (*v - shift) * pot);
        }
        (ev, weight)
    }

    /// Each role's expected value in chips for every hand of `hands` at a
    /// flop-leaf PBS (`board.len() == 3`), dispatching automatically for both v1
    /// and v2 flop networks. Prefer [`ValueNet::flop_values_from_profile`] when
    /// querying the same board repeatedly (such as inside `FlopSolve`).
    pub fn flop_values(
        &self,
        hands: &[[Card; 2]],
        pct: &[F],
        ranges: [&[F]; 2],
        pot: F,
        behind: F,
        board: &[Card],
    ) -> ([Vec<F>; 2], [Vec<F>; 2]) {
        if self.is_flop_v2() {
            let profile = FlopHandProfile::compute(board, hands);
            self.flop_values_from_profile(hands, &profile, ranges, pot, behind, board)
        } else {
            self.river_values(hands, pct, ranges, pot, behind, board)
        }
    }
}

#[inline]
fn huber_loss(d: F, delta: F) -> F {
    let a = d.abs();
    if a <= delta { 0.5 * d * d } else { delta * (a - 0.5 * delta) }
}

#[inline]
fn huber_grad(d: F, delta: F) -> F {
    d.clamp(-delta, delta)
}

/// The value of checking the river down, for each hand of `hands` against the
/// other range, in chips over the whole hand: half the pot times the other's
/// unblocked weight it beats less the weight it loses to, over that weight.
/// The naive leaf value a learned one must beat.
pub fn check_down_values(hands: &[[Card; 2]], pct: &[F], other: &[F], pot: F) -> Vec<F> {
    let n = hands.len();
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&a, &b| pct[a].total_cmp(&pct[b]).then(a.cmp(&b)));
    let mut out = vec![0.0; n];
    for i in 0..n {
        let (mut won, mut lost, mut all) = (0.0f64, 0.0f64, 0.0f64);
        let h = hands[i];
        for j in 0..n {
            let o = hands[j];
            if o[0] == h[0] || o[0] == h[1] || o[1] == h[0] || o[1] == h[1] {
                continue;
            }
            let w = other[j] as f64;
            all += w;
            if pct[j] < pct[i] {
                won += w;
            } else if pct[j] > pct[i] {
                lost += w;
            }
        }
        out[i] = if all > 0.0 { (0.5 * pot as f64 * (won - lost) / all) as F } else { 0.0 };
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::cards;
    use crate::search::{RiverSolve, SEARCH_RIVER, hands_off};
    use crate::state::{HandConfig, Street, apply, start_hand};

    fn board() -> Vec<Card> {
        cards("AhKd7c4s2h").unwrap()
    }

    #[test]
    fn percentiles_order_hands_and_share_ties() {
        let board = board();
        let hands = hands_off(&board);
        let pct = strength_percentiles(&board, &hands);
        let find = |t: &str| {
            let c = cards(t).unwrap();
            hands.iter().position(|h| (h[0] == c[0] && h[1] == c[1]) || (h[0] == c[1] && h[1] == c[0])).unwrap()
        };
        assert!(pct[find("AsAd")] > pct[find("KsKh")]);
        assert!(pct[find("KsKh")] > pct[find("Qs3d")]);
        // Two hands of the same strength share a percentile.
        assert_eq!(pct[find("QsJd")], pct[find("QhJd")]);
        assert!(pct.iter().all(|&p| (0.0..=1.0).contains(&p)));
        let mean: f64 = pct.iter().map(|&p| p as f64).sum::<f64>() / pct.len() as f64;
        assert!((mean - 0.5).abs() < 1e-6, "{mean}");
    }

    #[test]
    fn soft_bins_split_mass_and_read_it_back() {
        for p in [0.0, 0.01, 0.3, 0.5, 0.77, 0.999, 1.0] {
            let (lo, hi, t) = soft_bin(p);
            assert!(lo <= hi && hi < BINS && (0.0..=1.0).contains(&t), "{p}");
        }
        // A linear function of the bin centres is read back exactly inside them.
        let centre = |b: usize| (b as F + 0.5) / BINS as F;
        for p in [0.2, 0.41, 0.6] {
            let (lo, hi, t) = soft_bin(p);
            let read = centre(lo) * (1.0 - t) + centre(hi) * t;
            assert!((read - p).abs() < 1e-6);
        }
    }

    #[test]
    fn features_normalize_ranges_and_record_the_spot() {
        let board = board();
        let hands = hands_off(&board);
        let pct = strength_percentiles(&board, &hands);
        let ones = vec![1.0; hands.len()];
        let half: Vec<F> = pct.iter().map(|&p| if p > 0.5 { 1.0 } else { 0.0 }).collect();
        let x = features(&pct, [&ones, &half], 1000.0, 3000.0, &board);
        assert_eq!(x.len(), INPUTS);
        for role in 0..2 {
            let mean: F = x[role * BINS..(role + 1) * BINS].iter().sum::<F>() / BINS as F;
            assert!((mean - 1.0).abs() < 1e-4);
        }
        assert!(x[BINS..BINS + BINS / 2 - 1].iter().all(|&m| m == 0.0), "the upper half's range is empty below");
        assert!((x[2 * BINS] - (4.0f32).ln()).abs() < 1e-6);
        assert!((x[2 * BINS + 1] - 0.25).abs() < 1e-6);
        assert_eq!(&x[2 * BINS + 2..], &[0.0, 0.0]);
        assert_eq!(texture(&cards("AhKh7h4s4d").unwrap()), [1.0, 1.0]);
    }

    /// Share weighting counts a bin by its share of the counterfactual weight,
    /// above an even floor; uniform weighting is `example`'s.
    #[test]
    fn weighted_examples_count_bins_by_their_share() {
        let board = board();
        let hands = hands_off(&board);
        let pct = strength_percentiles(&board, &hands);
        let n = hands.len();
        let s = Sample {
            board: [board[0], board[1], board[2], board[3], board[4]],
            pot: 400.0,
            behind: 800.0,
            ranges: [pct.iter().map(|&p| if p > 0.75 { 4.0 } else { 0.5 }).collect(), vec![1.0; n]],
            values: [vec![10.0; n], vec![-10.0; n]],
        };
        let (uniform, pairs) = s.weighted_example(&pct, &hands, Weighting::Uniform);
        assert_eq!(uniform.m, s.example(&pct).m);
        let other = unblocked(&hands, &s.ranges[1]);
        let want: f64 = (0..n).map(|h| s.ranges[0][h] as f64 * other[h] as f64).sum();
        assert!((pairs - want).abs() <= 1e-6 * want, "{pairs} {want}");
        let (share, _) = s.weighted_example(&pct, &hands, Weighting::Share);
        assert_eq!(share.y, uniform.y);
        for role in 0..2 {
            let m = &share.m[role * BINS..(role + 1) * BINS];
            assert!(m.iter().all(|&w| w >= SHARE_FLOOR as F - 1e-6));
            let total: F = m.iter().sum();
            assert!((total - BINS as F).abs() < 1e-3, "{total}");
        }
        // The first role's strong bins carry eight times the weak bins' range.
        assert!(share.m[BINS - 2] > 4.0 * share.m[2], "{:?}", &share.m[..BINS]);
        assert!(share.m[2 * BINS - 2] < 2.0 * share.m[BINS + 2]);
        assert_eq!(Weighting::parse("share"), Ok(Weighting::Share));
        assert!(Weighting::parse("nope").is_err());
    }

    #[test]
    fn unblocked_weight_is_the_folds_count() {
        let board = board();
        let hands = hands_off(&board);
        let other: Vec<F> = (0..hands.len()).map(|i| ((i * 7) % 5) as F).collect();
        let fast = unblocked(&hands, &other);
        for (i, h) in hands.iter().enumerate().step_by(37) {
            let slow: F = hands
                .iter()
                .zip(&other)
                .filter(|(o, _)| !o.contains(&h[0]) && !o.contains(&h[1]))
                .map(|(_, &r)| r)
                .sum();
            assert!((fast[i] - slow).abs() < 1e-3, "{i}: {} {slow}", fast[i]);
        }
    }

    #[test]
    fn samples_round_trip_through_their_file() {
        let dir = std::env::temp_dir().join(format!("pbs-samples-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("s.pbs");
        let n = 5;
        let s = |k: u8| Sample {
            board: [k, k + 1, k + 2, k + 3, k + 4],
            pot: 100.0 + k as F,
            behind: 50.5,
            ranges: [vec![0.25; n], (0..n).map(|i| i as F).collect()],
            values: [vec![-1.5; n], (0..n).map(|i| 2.0 * i as F).collect()],
        };
        write_samples(&path, &[s(1)], true).unwrap();
        write_samples(&path, &[s(9)], false).unwrap();
        assert_eq!(read_samples(&path).unwrap(), vec![s(1), s(9)]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A network learns a smooth function of its inputs, deterministically,
    /// and reads back through its file to the bit.
    #[test]
    fn a_network_learns_and_round_trips() {
        let mut rng = SplitMix::new(7);
        let data: Vec<Example> = (0..400)
            .map(|_| {
                let x: Vec<F> = (0..INPUTS).map(|_| rng.uniform() as F).collect();
                let s: F = x[..BINS].iter().sum::<F>() / BINS as F;
                let y: Vec<F> = (0..OUTPUTS).map(|o| s * (o as F / OUTPUTS as F) - x[2 * BINS]).collect();
                Example { x, y, m: vec![1.0; OUTPUTS] }
            })
            .collect();
        let train = |seed| {
            let mut net = ValueNet::new(&[32], seed);
            let before = net.loss(&data, 1.0);
            net.train(&data, TrainSettings { epochs: 40, batch: 16, ..TrainSettings::default() }, |_, _| {});
            (before, net)
        };
        let (before, net) = train(3);
        let after = net.loss(&data, 1.0);
        assert!(after < before / 20.0, "{before} -> {after}");
        assert_eq!(train(3).1, net, "training is deterministic");
        let dir = std::env::temp_dir().join(format!("pbs-net-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("net.json");
        net.save(&path).unwrap();
        assert_eq!(ValueNet::load(&path).unwrap(), net);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// The zero-sum shift makes the two roles' weighted values cancel, and a
    /// solve's hand values are its best responses (their weighted sum is twice
    /// the exploitability).
    #[test]
    fn river_values_are_zero_sum_and_hand_values_are_best_responses() {
        let config = HandConfig::new(50, 100, 0).unwrap();
        let deck: Vec<Card> = (0..52u8).rev().collect();
        let mut state = start_hand(config, &[Some(1000), Some(1000)], 0, &deck).unwrap();
        while state.street != Street::River {
            let legal = crate::state::legal_actions(&state).unwrap();
            let a = if legal.can_check { crate::state::Action::CHECK } else { crate::state::Action::CALL };
            state = apply(&state, a).unwrap();
        }
        let board = state.board.clone();
        let hands = hands_off(&board);
        let pct = strength_percentiles(&board, &hands);
        let r0: Vec<F> = pct.iter().map(|&p| 0.2 + p).collect();
        let r1: Vec<F> = pct.iter().map(|&p| 1.2 - p).collect();
        let net = ValueNet::new(&[16], 1);
        let (ev, w) = net.river_values(&hands, &pct, [&r0, &r1], 400.0, 1000.0, &board);
        let weighted = |ev: &[Vec<F>; 2], w: &[Vec<F>; 2]| -> f64 {
            (0..2)
                .map(|role| {
                    let r = if role == 0 { &r0 } else { &r1 };
                    (0..hands.len()).map(|h| r[h] as f64 * w[role][h] as f64 * ev[role][h] as f64).sum::<f64>()
                })
                .sum()
        };
        let pairs: f64 = (0..hands.len()).map(|h| r0[h] as f64 * w[0][h] as f64).sum();
        assert!(weighted(&ev, &w).abs() / (pairs * 400.0) < 1e-4);

        // Checking down is zero-sum too.
        let down = [check_down_values(&hands, &pct, &r1, 400.0), check_down_values(&hands, &pct, &r0, 400.0)];
        assert!(weighted(&down, &w).abs() / (pairs * 400.0) < 1e-4);

        let ranges = [r0.iter().map(|&x| x as f64).collect(), r1.iter().map(|&x| x as f64).collect()];
        let mut solve = RiverSolve::new(&state, &[], &SEARCH_RIVER, ranges, hands.clone(), None).unwrap();
        solve.run(30, None);
        let values = [solve.hand_values(0), solve.hand_values(1)];
        let gained = weighted(&values, &w) / 2.0 / pairs;
        let exploitability = solve.exploitability();
        assert!(exploitability > 0.0);
        assert!((gained - exploitability).abs() < 1e-3 * (1.0 + exploitability.abs()), "{gained} {exploitability}");
    }

    #[test]
    fn flop_percentiles_samples_and_value_net_conserve_zero_sum_and_symmetry() {
        let flop = cards("AhKd7c").unwrap();
        let flop_perm = cards("7cAhKd").unwrap();
        let hands = hands_off(&flop);
        assert_eq!(hands.len(), 1_176);

        let pct = flop_strength_percentiles(&flop, &hands);
        let pct_perm = flop_strength_percentiles(&flop_perm, &hands);
        // Order-invariant, bounded in [0, 1], mean 0.5, top set > top pair > air.
        assert_eq!(pct, pct_perm);
        assert!(pct.iter().all(|&p| p.is_finite() && (0.0..=1.0).contains(&p)));
        let mean: f64 = pct.iter().map(|&p| p as f64).sum::<f64>() / pct.len() as f64;
        assert!((mean - 0.5).abs() < 1e-5, "{mean}");
        let find = |t: &str| {
            let c = cards(t).unwrap();
            hands.iter().position(|h| (h[0] == c[0] && h[1] == c[1]) || (h[0] == c[1] && h[1] == c[0])).unwrap()
        };
        assert!(pct[find("AsAd")] > pct[find("AsQc")]);
        assert!(pct[find("AsQc")] > pct[find("3s2d")]);

        // FlopSample round-trip and format separation between river and flop nets.
        let dir = std::env::temp_dir().join(format!("pbs-flop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let spath = dir.join("flop.pbs");
        let r0: Vec<F> = pct.iter().map(|&p| 0.3 + p).collect();
        let r1: Vec<F> = pct.iter().map(|&p| 1.3 - p).collect();
        let fs = FlopSample {
            board: [flop[0], flop[1], flop[2]],
            pot: 300.0,
            behind: 900.0,
            ranges: [r0.clone(), r1.clone()],
            values: [vec![12.0; hands.len()], vec![-12.0; hands.len()]],
        };
        write_flop_samples(&spath, std::slice::from_ref(&fs), true).unwrap();
        assert!(is_flop_sample_file(&spath).unwrap());
        assert_eq!(read_flop_samples(&spath).unwrap(), vec![fs]);

        let net = ValueNet::new_flop(&[16], 11);
        assert!(net.is_flop());
        let npath = dir.join("flop-net.json");
        net.save(&npath).unwrap();
        assert_eq!(ValueNet::load_flop(&npath).unwrap(), net);
        assert_eq!(ValueNet::load_any(&npath).unwrap(), net);
        assert!(ValueNet::load(&npath).is_err(), "river loader must reject flop net");

        // Zero-sum conservation and finite values on flop_values.
        let (ev, w) = net.flop_values(&hands, &pct, [&r0, &r1], 300.0, 900.0, &flop);
        assert!(ev[0].iter().all(|v| v.is_finite()) && ev[1].iter().all(|v| v.is_finite()));
        let weighted: f64 = (0..2)
            .map(|role| {
                let r = if role == 0 { &r0 } else { &r1 };
                (0..hands.len()).map(|h| r[h] as f64 * w[role][h] as f64 * ev[role][h] as f64).sum::<f64>()
            })
            .sum();
        let pairs: f64 = (0..hands.len()).map(|h| r0[h] as f64 * w[0][h] as f64).sum();
        assert!(weighted.abs() / (pairs * 300.0) < 1e-4, "zero-sum residual {weighted}");

        // Symmetric network + identical ranges yield strictly symmetric values (ev[0] == ev[1] == 0).
        let mut sym = ValueNet::new_flop(&[8], 5);
        for layer in &mut sym.layers {
            layer.weights.fill(0.0);
            layer.biases.fill(0.25);
        }
        let (sym_ev, _) = sym.flop_values(&hands, &pct, [&r0, &r0], 300.0, 900.0, &flop);
        for (&v0, &v1) in sym_ev[0].iter().zip(&sym_ev[1]) {
            assert!((v0 - v1).abs() < 1e-5);
            assert!(v0.abs() < 1e-4);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn flop_v2_profile_separates_draws_and_made_hands_and_preserves_v1_compat() {
        // Two-tone connected flop: 6s 7c 9s.
        let flop = cards("6s7c9s").unwrap();
        let flop_perm = cards("9s6s7c").unwrap();
        let hands = hands_off(&flop);
        let prof = FlopHandProfile::compute(&flop, &hands);
        let prof_perm = FlopHandProfile::compute(&flop_perm, &hands);

        // Strictly order-invariant across board permutations, and eq_pct matches legacy flop_strength_percentiles.
        assert_eq!(prof.eq_pct, prof_perm.eq_pct);
        assert_eq!(prof.stratum, prof_perm.stratum);
        assert_eq!(prof.stratum_pct, prof_perm.stratum_pct);
        assert_eq!(prof.board_texture, prof_perm.board_texture);
        assert_eq!(prof.eq_pct, flop_strength_percentiles(&flop, &hands));

        // Board texture recognizes two-tone, non-monotone, non-paired, connected board.
        assert_eq!(prof.board_texture[0], 0.0); // monotone
        assert_eq!(prof.board_texture[1], 1.0); // two_tone
        assert_eq!(prof.board_texture[2], 0.0); // paired
        assert_eq!(prof.board_texture[3], 0.0); // trips
        assert!(prof.board_texture[4] > 0.3, "6-7-9 should be connected: {}", prof.board_texture[4]);

        let find = |t: &str| {
            let c = cards(t).unwrap();
            hands.iter().position(|h| (h[0] == c[0] && h[1] == c[1]) || (h[0] == c[1] && h[1] == c[0])).unwrap()
        };
        // Stratum separation: overpair -> 0 (made), AKo -> 1 (high card), Q8o -> 2 (straight draw), As5s -> 3 (flush draw).
        assert_eq!(prof.stratum[find("QcQd")], 0);
        assert_eq!(prof.stratum[find("AhKd")], 1);
        assert_eq!(prof.stratum[find("Qd8c")], 2);
        assert_eq!(prof.stratum[find("As5s")], 3);
        assert_eq!(prof.stratum[find("As7s")], 3);
        assert_eq!(prof.flush_draw[find("As5s")], 1.0);
        assert_eq!(prof.straight_draw[find("Qd8c")], 1.0);
        assert_eq!(prof.overcards[find("AhKd")], 1.0);
        assert!(prof.nut_potential[find("As5s")] > prof.nut_potential[find("QcQd")]);

        // Flop v2 separates hands with similar global eq_pct (As5s FD vs QcQd overpair) into distinct bins!
        let (lo_fd, hi_fd, _) = soft_bin_stratum(prof.stratum[find("As5s")], prof.stratum_pct[find("As5s")]);
        let (lo_qq, hi_qq, _) = soft_bin_stratum(prof.stratum[find("QcQd")], prof.stratum_pct[find("QcQd")]);
        assert!(hi_qq < lo_fd || hi_fd < lo_qq, "FD and overpair must occupy disjoint flop v2 bins");

        // Rainbow flop has empty flush-draw stratum and masks it cleanly in example_v2.
        let rainbow = cards("Ah7d2c").unwrap();
        let rhands = hands_off(&rainbow);
        let rprof = FlopHandProfile::compute(&rainbow, &rhands);
        assert_eq!(rprof.board_texture[0], 0.0);
        assert_eq!(rprof.board_texture[1], 0.0);
        assert!(rprof.stratum.iter().all(|&s| s != 3), "rainbow flop has no 4-to-flush draws");
        let rsample = FlopSample {
            board: [rainbow[0], rainbow[1], rainbow[2]],
            pot: 200.0,
            behind: 1000.0,
            ranges: [vec![1.0; rhands.len()], vec![1.0; rhands.len()]],
            values: [vec![0.0; rhands.len()], vec![0.0; rhands.len()]],
        };
        let rex = rsample.example_v2(&rprof);
        assert_eq!(rex.x.len(), FLOP_INPUTS);
        assert_eq!(rex.y.len(), FLOP_OUTPUTS);
        assert!(
            rex.m[3 * FLOP_STRATUM_BINS..FLOP_BINS].iter().all(|&v| v == 0.0),
            "empty flush-draw stratum must be masked out"
        );

        // Both v2 and legacy v1 flop nets round-trip through load_flop/load_any, while river load rejects both.
        let dir = std::env::temp_dir().join(format!("pbs-flop-v2-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let net_v2 = ValueNet::new_flop(&[16], 17);
        let net_v1 = ValueNet::new_flop_v1(&[16], 19);
        assert!(net_v2.is_flop() && net_v2.is_flop_v2());
        assert!(net_v1.is_flop() && !net_v1.is_flop_v2());
        let p2 = dir.join("flop-v2.json");
        let p1 = dir.join("flop-v1.json");
        net_v2.save(&p2).unwrap();
        net_v1.save(&p1).unwrap();
        assert_eq!(ValueNet::load_flop(&p2).unwrap(), net_v2);
        assert_eq!(ValueNet::load_flop(&p1).unwrap(), net_v1);
        assert_eq!(ValueNet::load_any(&p2).unwrap(), net_v2);
        assert_eq!(ValueNet::load_any(&p1).unwrap(), net_v1);
        assert!(ValueNet::load(&p2).is_err());
        assert!(ValueNet::load(&p1).is_err());

        // Flop v2 zero-sum conservation and deterministic training drop.
        let r0: Vec<F> = prof.eq_pct.iter().map(|&p| 0.2 + p).collect();
        let r1: Vec<F> = prof.eq_pct.iter().map(|&p| 1.2 - p).collect();
        let (ev, w) = net_v2.flop_values_from_profile(&hands, &prof, [&r0, &r1], 400.0, 1200.0, &flop);
        let weighted: f64 = (0..2)
            .map(|role| {
                let r = if role == 0 { &r0 } else { &r1 };
                (0..hands.len()).map(|h| r[h] as f64 * w[role][h] as f64 * ev[role][h] as f64).sum::<f64>()
            })
            .sum();
        let pairs: f64 = (0..hands.len()).map(|h| r0[h] as f64 * w[0][h] as f64).sum();
        assert!(weighted.abs() / (pairs * 400.0) < 1e-4, "v2 zero-sum residual {weighted}");

        // Synthetic draw-vs-made target: flush draws worth +0.5 pots, overpairs -0.5 pots at same eq.
        // Flop v2 target-bin floor must be sharply lower than legacy v1 1D floor.
        let synthetic_vals: Vec<F> = (0..hands.len())
            .map(|h| match prof.stratum[h] {
                3 => 200.0,
                2 => 80.0,
                0 => -120.0,
                _ => -40.0,
            })
            .collect();
        let neg_vals: Vec<F> = synthetic_vals.iter().map(|&v| -v).collect();
        let synth = FlopSample {
            board: [flop[0], flop[1], flop[2]],
            pot: 400.0,
            behind: 1200.0,
            ranges: [vec![1.0; hands.len()], vec![1.0; hands.len()]],
            values: [synthetic_vals, neg_vals],
        };
        let ex_v1 = synth.example(&prof.eq_pct);
        let ex_v2 = synth.example_v2(&prof);
        let mut err_v1 = 0.0f64;
        let mut err_v2 = 0.0f64;
        for h in 0..hands.len() {
            let truth = synth.values[0][h] as f64 / 400.0;
            let (lo1, hi1, t1) = soft_bin(prof.eq_pct[h]);
            let p1 = ex_v1.y[lo1] as f64 * (1.0 - t1 as f64) + ex_v1.y[hi1] as f64 * t1 as f64;
            let (lo2, hi2, t2) = soft_bin_stratum(prof.stratum[h], prof.stratum_pct[h]);
            let p2 = ex_v2.y[lo2] as f64 * (1.0 - t2 as f64) + ex_v2.y[hi2] as f64 * t2 as f64;
            err_v1 += (p1 - truth).abs();
            err_v2 += (p2 - truth).abs();
        }
        assert!(err_v2 < err_v1 / 10.0, "v2 floor ({err_v2}) must crush v1 floor ({err_v1}) on draw-vs-made targets");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
