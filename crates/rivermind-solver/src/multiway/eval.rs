//! Exact `O(52 * (N + M + K))` card-removal terminal evaluators for three-player NLHE.
//!
//! Built directly on the exact three-range inclusion-exclusion derivation verified in
//! `engine/examples/multiway_spike.rs`:
//!
//! For hero seat `p` holding `(a, b)` and opponents `(q, r) = other_seats(p)`:
//! ```text
//! X[i][j] = D_q[i] * D_r[j]
//!           - sum_{x != a, b} beta_q[i][x] * beta_r[j][x]
//!           + Same[i][j]
//! ```
//! where classes `i, j ∈ {0 = below hero rank, 1 = tied with hero rank, 2 = above hero rank}`,
//! `D_q[i]` is `q`'s class-`i` reach disjoint from `(a, b)`, `beta_q[i][x]` is `q`'s class-`i`
//! reach containing card `x` and disjoint from `(a, b)`, and `Same[i][j]` (`0` unless `i == j`)
//! restores the identical-combo mass double-subtracted by the card-overlap sum.
//!
//! Uses flat `52 × 52` row-major reach matrices so every card-overlap loop scans contiguous
//! cache lines across `0..lo`, `(lo+1)..hi`, `(hi+1)..52` with zero branches and zero
//! floating-point cancellation.

use crate::cards::{Card, NUM_CARDS};
use crate::range::{combo_index, NUM_COMBOS};
use crate::terminal::hand_rank;

use super::tree::{other_seats, NUM_PLAYERS};

const MAT_LEN: usize = NUM_CARDS * NUM_CARDS;

/// One live hole-card combo belonging to a seat on the root board.
#[derive(Debug, Clone, Copy)]
pub struct MultiwayHand {
    /// Lower card index (`0..52`, `c0 < c1`).
    pub c0: Card,
    /// Higher card index (`0..52`).
    pub c1: Card,
    /// Two-bit card mask `(1 << c0) | (1 << c1)`.
    pub mask: u64,
    /// Root range weight in `(0.0, 1.0]`.
    pub weight: f32,
    /// Canonical `0..1326` combo index.
    pub combo_idx: u16,
}

/// One seat's live hand paired with its 7-card rank on a specific 5-card river board.
#[derive(Debug, Clone, Copy)]
pub struct RankedMwHand {
    /// Index into that seat's root `hands[seat]` vector.
    pub hand_idx: u16,
    /// First hole card.
    pub c0: u8,
    /// Second hole card.
    pub c1: u8,
    /// 7-card hand rank (`evaluator::eval7`, higher is stronger).
    pub rank: u32,
}

/// One combo present in both opponents' ranges `(q, r)` for a given hero seat `p`.
#[derive(Debug, Clone, Copy)]
pub struct SharedCombo {
    /// Index into `hands[q]`.
    pub q_idx: u16,
    /// Index into `hands[r]`.
    pub r_idx: u16,
    /// First hole card.
    pub c0: u8,
    /// Second hole card.
    pub c1: u8,
    /// 7-card hand rank on this river board.
    pub rank: u32,
}

/// Precomputed rank-sorted hands and shared-combo lists for one complete 5-card board.
#[derive(Debug, Clone)]
pub struct MultiwayRiverRanks {
    /// Each seat's live (non-board-blocked) hands sorted ascending by 7-card rank.
    pub sorted: [Vec<RankedMwHand>; NUM_PLAYERS],
    /// For hero seat `p`, combos held by both `q` and `r` (non-board-blocked), sorted by rank.
    pub shared: [Vec<SharedCombo>; NUM_PLAYERS],
}

impl MultiwayRiverRanks {
    /// Precompute exact 7-card hand strengths and shared-combo lists for a 5-card board.
    pub fn new(board: &[Card; 5], hands: &[Vec<MultiwayHand>; NUM_PLAYERS]) -> Self {
        let mut board_mask = 0u64;
        for &c in board {
            board_mask |= 1u64 << c;
        }
        let mut sorted: [Vec<RankedMwHand>; NUM_PLAYERS] = Default::default();
        let mut combo_to_hand: [Vec<u16>; NUM_PLAYERS] = std::array::from_fn(|_| vec![u16::MAX; NUM_COMBOS]);
        let mut ranks: [Vec<u32>; NUM_PLAYERS] = Default::default();

        for p in 0..NUM_PLAYERS {
            let mut list = Vec::with_capacity(hands[p].len());
            let mut rvec = vec![0u32; hands[p].len()];
            for (idx, h) in hands[p].iter().enumerate() {
                if h.mask & board_mask != 0 {
                    continue;
                }
                let rk = hand_rank(board, (h.c0, h.c1));
                rvec[idx] = rk;
                combo_to_hand[p][h.combo_idx as usize] = idx as u16;
                list.push(RankedMwHand { hand_idx: idx as u16, c0: h.c0, c1: h.c1, rank: rk });
            }
            list.sort_unstable_by_key(|x| (x.rank, x.hand_idx));
            sorted[p] = list;
            ranks[p] = rvec;
        }

        let mut shared: [Vec<SharedCombo>; NUM_PLAYERS] = Default::default();
        for (p, slot) in shared.iter_mut().enumerate() {
            let (q, r) = other_seats(p);
            let mut s = Vec::new();
            for (q_idx, hq) in hands[q].iter().enumerate() {
                if hq.mask & board_mask != 0 {
                    continue;
                }
                let r_idx = combo_to_hand[r][hq.combo_idx as usize];
                if r_idx != u16::MAX {
                    s.push(SharedCombo { q_idx: q_idx as u16, r_idx, c0: hq.c0, c1: hq.c1, rank: ranks[q][q_idx] });
                }
            }
            s.sort_unstable_by_key(|x| (x.rank, x.q_idx));
            *slot = s;
        }

        Self { sorted, shared }
    }

    /// Approximate heap bytes occupied by this river-board table.
    pub fn approx_bytes(&self) -> u64 {
        let s: usize = self.sorted.iter().map(|v| v.len() * std::mem::size_of::<RankedMwHand>()).sum();
        let sh: usize = self.shared.iter().map(|v| v.len() * std::mem::size_of::<SharedCombo>()).sum();
        (s + sh) as u64
    }
}

/// Reusable zero-allocation scratch workspace for three-player terminal evaluations.
///
/// One `MultiwayScratch` per worker thread eliminates all heap allocations inside CFR
/// and best-response terminal sweeps.
pub struct MultiwayScratch {
    q_all: [f64; MAT_LEN],
    q_bel: [f64; MAT_LEN],
    q_tie: [f64; MAT_LEN],
    r_all: [f64; MAT_LEN],
    r_bel: [f64; MAT_LEN],
    r_tie: [f64; MAT_LEN],
}

impl Default for MultiwayScratch {
    fn default() -> Self {
        Self::new()
    }
}

impl MultiwayScratch {
    /// Allocate a zeroed terminal scratch workspace (`~130 KiB`).
    pub fn new() -> Self {
        Self {
            q_all: [0.0; MAT_LEN],
            q_bel: [0.0; MAT_LEN],
            q_tie: [0.0; MAT_LEN],
            r_all: [0.0; MAT_LEN],
            r_bel: [0.0; MAT_LEN],
            r_tie: [0.0; MAT_LEN],
        }
    }
}

/// Exact root mutually-compatible triple mass across three live hand ranges.
pub fn root_triple_mass(hands: &[Vec<MultiwayHand>; NUM_PLAYERS]) -> f64 {
    let w0: Vec<f32> = hands[0].iter().map(|h| h.weight).collect();
    let w1: Vec<f32> = hands[1].iter().map(|h| h.weight).collect();
    let w2: Vec<f32> = hands[2].iter().map(|h| h.weight).collect();
    let mut compat = vec![0.0f32; hands[0].len()];
    let mut scratch = MultiwayScratch::new();
    let shared_0 = build_root_shared(&hands[1], &hands[2]);
    fold_cfv_exact(&hands[0], &hands[1], &hands[2], &shared_0, &w1, &w2, 1.0, &mut scratch, &mut compat);
    w0.iter().zip(compat.iter()).map(|(&w, &m)| w as f64 * m as f64).sum()
}

/// Build the root shared-combo list between two opponent hand vectors (for fold terminals).
pub fn build_root_shared(hq: &[MultiwayHand], hr: &[MultiwayHand]) -> Vec<(u16, u16, u8, u8)> {
    let mut r_map = vec![u16::MAX; NUM_COMBOS];
    for (idx, h) in hr.iter().enumerate() {
        r_map[h.combo_idx as usize] = idx as u16;
    }
    let mut out = Vec::new();
    for (q_idx, h) in hq.iter().enumerate() {
        let r_idx = r_map[h.combo_idx as usize];
        if r_idx != u16::MAX {
            out.push((q_idx as u16, r_idx, h.c0, h.c1));
        }
    }
    out
}

/// Exact fold / constant-payoff terminal CFV for hero seat `p`:
/// `out[i] = amount * M_all(h_i)` for every hero combo `h_i`, using exact 3-way card removal.
#[allow(clippy::too_many_arguments)]
pub fn fold_cfv_exact(
    hero: &[MultiwayHand],
    hq: &[MultiwayHand],
    hr: &[MultiwayHand],
    shared_qr: &[(u16, u16, u8, u8)],
    reach_q: &[f32],
    reach_r: &[f32],
    amount: f64,
    scratch: &mut MultiwayScratch,
    out: &mut [f32],
) {
    if amount == 0.0 {
        out.fill(0.0);
        return;
    }

    let mut tq = 0.0f64;
    let mut sq = [0.0f64; NUM_CARDS];
    for (j, h) in hq.iter().enumerate() {
        let w = reach_q[j] as f64;
        if w != 0.0 {
            let (a, b) = (h.c0 as usize, h.c1 as usize);
            scratch.q_all[a * NUM_CARDS + b] = w;
            scratch.q_all[b * NUM_CARDS + a] = w;
            tq += w;
            sq[a] += w;
            sq[b] += w;
        }
    }
    if tq == 0.0 {
        clear_matrix_from_hands(&mut scratch.q_all, hq);
        out.fill(0.0);
        return;
    }

    let mut tr = 0.0f64;
    let mut sr = [0.0f64; NUM_CARDS];
    for (j, h) in hr.iter().enumerate() {
        let w = reach_r[j] as f64;
        if w != 0.0 {
            let (a, b) = (h.c0 as usize, h.c1 as usize);
            scratch.r_all[a * NUM_CARDS + b] = w;
            scratch.r_all[b * NUM_CARDS + a] = w;
            tr += w;
            sr[a] += w;
            sr[b] += w;
        }
    }
    if tr == 0.0 {
        clear_matrix_from_hands(&mut scratch.q_all, hq);
        clear_matrix_from_hands(&mut scratch.r_all, hr);
        out.fill(0.0);
        return;
    }

    let mut same_tot = 0.0f64;
    let mut same_card = [0.0f64; NUM_CARDS];
    for &(qi, ri, c0, c1) in shared_qr {
        let w = reach_q[qi as usize] as f64 * reach_r[ri as usize] as f64;
        if w != 0.0 {
            same_tot += w;
            same_card[c0 as usize] += w;
            same_card[c1 as usize] += w;
        }
    }

    let pq = &scratch.q_all;
    let pr = &scratch.r_all;
    for (i, h) in hero.iter().enumerate() {
        let (a, b) = (h.c0 as usize, h.c1 as usize);
        let qa = &pq[a * NUM_CARDS..a * NUM_CARDS + NUM_CARDS];
        let qb = &pq[b * NUM_CARDS..b * NUM_CARDS + NUM_CARDS];
        let ra = &pr[a * NUM_CARDS..a * NUM_CARDS + NUM_CARDS];
        let rb = &pr[b * NUM_CARDS..b * NUM_CARDS + NUM_CARDS];

        let dq = tq - sq[a] - sq[b] + qa[b];
        let dr = tr - sr[a] - sr[b] + ra[b];
        let same = same_tot - same_card[a] - same_card[b] + qa[b] * ra[b];

        // a < b always holds for MultiwayHand, so split into 3 branchless contiguous spans.
        let mut ov = 0.0f64;
        for x in 0..a {
            ov += (sq[x] - qa[x] - qb[x]) * (sr[x] - ra[x] - rb[x]);
        }
        for x in (a + 1)..b {
            ov += (sq[x] - qa[x] - qb[x]) * (sr[x] - ra[x] - rb[x]);
        }
        for x in (b + 1)..NUM_CARDS {
            ov += (sq[x] - qa[x] - qb[x]) * (sr[x] - ra[x] - rb[x]);
        }
        out[i] = (amount * (dq * dr - ov + same)) as f32;
    }

    clear_matrix_from_hands(&mut scratch.q_all, hq);
    clear_matrix_from_hands(&mut scratch.r_all, hr);
}

/// Exact terminal CFV dispatcher for three-player NLHE.
///
/// Automatically picks the fastest exact specialization:
/// 1. Constant payoff across `(cq, cr)` (fold terminals or folded hero): single-lane `fold_cfv_exact`.
/// 2. Two-way showdown (one opponent folded, so payoff ignores that opponent's rank): 1-rank-sweep fast path.
/// 3. Full three-way showdown (including arbitrary side pots and ties): 3×3 exact rank-sorted sweep.
#[allow(clippy::too_many_arguments)]
pub fn terminal_cfv_exact(
    p: usize,
    hands: &[Vec<MultiwayHand>; NUM_PLAYERS],
    root_shared: &[Vec<(u16, u16, u8, u8)>; NUM_PLAYERS],
    river_ranks: Option<&MultiwayRiverRanks>,
    reach: [&[f32]; NUM_PLAYERS],
    pay: &[[f64; 3]; 3],
    scratch: &mut MultiwayScratch,
    out: &mut [f32],
) {
    let (q, r) = other_seats(p);

    // Check if payoff is constant across all 9 cells (fold terminal or hero folded).
    let base = pay[0][0];
    let is_const = pay.iter().all(|row| row.iter().all(|&v| (v - base).abs() <= 1e-12));
    if is_const || river_ranks.is_none() {
        fold_cfv_exact(&hands[p], &hands[q], &hands[r], &root_shared[p], reach[q], reach[r], base, scratch, out);
        return;
    }

    let rr = river_ranks.expect("river ranks required for showdown");

    // Check if payoff depends only on q (r folded or not contending in hero's layers).
    let ignores_r =
        (0..3).all(|cq| (pay[cq][0] - pay[cq][1]).abs() <= 1e-12 && (pay[cq][0] - pay[cq][2]).abs() <= 1e-12);
    if ignores_r {
        let pay_q = [pay[0][0], pay[1][0], pay[2][0]];
        showdown_2live_1blocker(
            &rr.sorted[p],
            &rr.sorted[q],
            &rr.sorted[r],
            &rr.shared[p],
            false,
            reach[q],
            reach[r],
            pay_q,
            scratch,
            out,
        );
        return;
    }

    // Check if payoff depends only on r (q folded or not contending in hero's layers).
    let ignores_q =
        (0..3).all(|cr| (pay[0][cr] - pay[1][cr]).abs() <= 1e-12 && (pay[0][cr] - pay[2][cr]).abs() <= 1e-12);
    if ignores_q {
        let pay_r = [pay[0][0], pay[0][1], pay[0][2]];
        showdown_2live_1blocker(
            &rr.sorted[p],
            &rr.sorted[r],
            &rr.sorted[q],
            &rr.shared[p],
            true,
            reach[r],
            reach[q],
            pay_r,
            scratch,
            out,
        );
        return;
    }

    // Full 3-way showdown (main pot + optional side pots).
    showdown_3live(&rr.sorted[p], &rr.sorted[q], &rr.sorted[r], &rr.shared[p], reach[q], reach[r], pay, scratch, out);
}

/// Exact showdown where hero faces ONE live opponent `live_opp` (`pay_live[0..3]` for
/// weaker/tied/stronger) while the third seat `dead_opp` is folded (contributes card removal only).
#[allow(clippy::too_many_arguments)]
fn showdown_2live_1blocker(
    hero: &[RankedMwHand],
    live_list: &[RankedMwHand],
    dead_list: &[RankedMwHand],
    shared: &[SharedCombo],
    swap_shared_roles: bool,
    reach_live: &[f32],
    reach_dead: &[f32],
    pay_live: [f64; 3],
    scratch: &mut MultiwayScratch,
    out: &mut [f32],
) {
    out.fill(0.0);

    // Populate static ALL lane for live opponent (q_all) and dead opponent (r_all).
    let mut t_l_all = 0.0f64;
    let mut c_l_all = [0.0f64; NUM_CARDS];
    for h in live_list {
        let w = reach_live[h.hand_idx as usize] as f64;
        if w != 0.0 {
            let (a, b) = (h.c0 as usize, h.c1 as usize);
            scratch.q_all[a * NUM_CARDS + b] = w;
            scratch.q_all[b * NUM_CARDS + a] = w;
            t_l_all += w;
            c_l_all[a] += w;
            c_l_all[b] += w;
        }
    }
    if t_l_all == 0.0 {
        clear_matrix_from_ranked(&mut scratch.q_all, live_list);
        return;
    }

    let mut t_d = 0.0f64;
    let mut c_d = [0.0f64; NUM_CARDS];
    for h in dead_list {
        let w = reach_dead[h.hand_idx as usize] as f64;
        if w != 0.0 {
            let (a, b) = (h.c0 as usize, h.c1 as usize);
            scratch.r_all[a * NUM_CARDS + b] = w;
            scratch.r_all[b * NUM_CARDS + a] = w;
            t_d += w;
            c_d[a] += w;
            c_d[b] += w;
        }
    }
    if t_d == 0.0 {
        clear_matrix_from_ranked(&mut scratch.q_all, live_list);
        clear_matrix_from_ranked(&mut scratch.r_all, dead_list);
        return;
    }

    // Shared combos across ALL (with dead_opp static).
    let mut s_tot = [0.0f64; 3]; // 0 = ALL, 1 = BEL, 2 = TIE
    let mut s_card = [[0.0f64; NUM_CARDS]; 3];
    for sc in shared {
        let (li, di) = if swap_shared_roles {
            (sc.r_idx as usize, sc.q_idx as usize)
        } else {
            (sc.q_idx as usize, sc.r_idx as usize)
        };
        let w = reach_live[li] as f64 * reach_dead[di] as f64;
        if w != 0.0 {
            s_tot[0] += w;
            s_card[0][sc.c0 as usize] += w;
            s_card[0][sc.c1 as usize] += w;
        }
    }

    let mut t_l_bel = 0.0f64;
    let mut c_l_bel = [0.0f64; NUM_CARDS];
    let mut l_cur = 0usize;
    let mut s_cur = 0usize;

    let mut hi = 0usize;
    while hi < hero.len() {
        let rk = hero[hi].rank;
        let mut hj = hi + 1;
        while hj < hero.len() && hero[hj].rank == rk {
            hj += 1;
        }

        // Advance BEL for live_opp and shared.
        while l_cur < live_list.len() && live_list[l_cur].rank < rk {
            let it = live_list[l_cur];
            let w = reach_live[it.hand_idx as usize] as f64;
            if w != 0.0 {
                let (a, b) = (it.c0 as usize, it.c1 as usize);
                t_l_bel += w;
                c_l_bel[a] += w;
                c_l_bel[b] += w;
                scratch.q_bel[a * NUM_CARDS + b] = w;
                scratch.q_bel[b * NUM_CARDS + a] = w;
            }
            l_cur += 1;
        }
        while s_cur < shared.len() && shared[s_cur].rank < rk {
            let sc = shared[s_cur];
            let (li, di) = if swap_shared_roles {
                (sc.r_idx as usize, sc.q_idx as usize)
            } else {
                (sc.q_idx as usize, sc.r_idx as usize)
            };
            let w = reach_live[li] as f64 * reach_dead[di] as f64;
            if w != 0.0 {
                s_tot[1] += w;
                s_card[1][sc.c0 as usize] += w;
                s_card[1][sc.c1 as usize] += w;
            }
            s_cur += 1;
        }

        // Build TIE group.
        let l_tie_lo = l_cur;
        let mut t_l_tie = 0.0f64;
        let mut c_l_tie = [0.0f64; NUM_CARDS];
        let mut lj = l_cur;
        while lj < live_list.len() && live_list[lj].rank == rk {
            let it = live_list[lj];
            let w = reach_live[it.hand_idx as usize] as f64;
            if w != 0.0 {
                let (a, b) = (it.c0 as usize, it.c1 as usize);
                t_l_tie += w;
                c_l_tie[a] += w;
                c_l_tie[b] += w;
                scratch.q_tie[a * NUM_CARDS + b] = w;
                scratch.q_tie[b * NUM_CARDS + a] = w;
            }
            lj += 1;
        }
        let l_tie_hi = lj;

        s_tot[2] = 0.0;
        let s_tie_lo = s_cur;
        let mut sj = s_cur;
        while sj < shared.len() && shared[sj].rank == rk {
            let sc = shared[sj];
            let (li, di) = if swap_shared_roles {
                (sc.r_idx as usize, sc.q_idx as usize)
            } else {
                (sc.q_idx as usize, sc.r_idx as usize)
            };
            let w = reach_live[li] as f64 * reach_dead[di] as f64;
            if w != 0.0 {
                s_tot[2] += w;
                s_card[2][sc.c0 as usize] += w;
                s_card[2][sc.c1 as usize] += w;
            }
            sj += 1;
        }
        let s_tie_hi = sj;

        let p0 = pay_live[0];
        let p1 = pay_live[1];
        let p2 = pay_live[2];

        for hh in &hero[hi..hj] {
            let (a, b) = (hh.c0 as usize, hh.c1 as usize);
            let ra = a * NUM_CARDS;
            let rb = b * NUM_CARDS;

            let qaa = &scratch.q_all[ra..ra + NUM_CARDS];
            let qab = &scratch.q_all[rb..rb + NUM_CARDS];
            let qba = &scratch.q_bel[ra..ra + NUM_CARDS];
            let qbb = &scratch.q_bel[rb..rb + NUM_CARDS];
            let qta = &scratch.q_tie[ra..ra + NUM_CARDS];
            let qtb = &scratch.q_tie[rb..rb + NUM_CARDS];

            let da = &scratch.r_all[ra..ra + NUM_CARDS];
            let db = &scratch.r_all[rb..rb + NUM_CARDS];

            let dl0 = t_l_bel - c_l_bel[a] - c_l_bel[b] + qba[b];
            let dl1 = t_l_tie - c_l_tie[a] - c_l_tie[b] + qta[b];
            let dl_all = t_l_all - c_l_all[a] - c_l_all[b] + qaa[b];
            let dl2 = dl_all - dl0 - dl1;
            let dd = t_d - c_d[a] - c_d[b] + da[b];

            let same0 = s_tot[1] - s_card[1][a] - s_card[1][b] + qba[b] * da[b];
            let same1 = s_tot[2] - s_card[2][a] - s_card[2][b] + qta[b] * da[b];
            let same_all = s_tot[0] - s_card[0][a] - s_card[0][b] + qaa[b] * da[b];
            let same2 = same_all - same0 - same1;

            let mut ov_ev = 0.0f64;
            macro_rules! sweep_span {
                ($range:expr) => {
                    for x in $range {
                        let b0 = c_l_bel[x] - qba[x] - qbb[x];
                        let b1 = c_l_tie[x] - qta[x] - qtb[x];
                        let b2 = (c_l_all[x] - qaa[x] - qab[x]) - b0 - b1;
                        let bd = c_d[x] - da[x] - db[x];
                        ov_ev += (p0 * b0 + p1 * b1 + p2 * b2) * bd;
                    }
                };
            }
            sweep_span!(0..a);
            sweep_span!((a + 1)..b);
            sweep_span!((b + 1)..NUM_CARDS);

            let ev = (p0 * dl0 + p1 * dl1 + p2 * dl2) * dd - ov_ev + (p0 * same0 + p1 * same1 + p2 * same2);
            out[hh.hand_idx as usize] = ev as f32;
        }

        // Clear TIE group entries only.
        for it in &live_list[l_tie_lo..l_tie_hi] {
            let (a, b) = (it.c0 as usize, it.c1 as usize);
            scratch.q_tie[a * NUM_CARDS + b] = 0.0;
            scratch.q_tie[b * NUM_CARDS + a] = 0.0;
        }
        for sc in &shared[s_tie_lo..s_tie_hi] {
            s_card[2][sc.c0 as usize] = 0.0;
            s_card[2][sc.c1 as usize] = 0.0;
        }
        hi = hj;
    }

    clear_matrix_from_ranked(&mut scratch.q_all, live_list);
    clear_matrix_from_ranked(&mut scratch.q_bel, live_list);
    clear_matrix_from_ranked(&mut scratch.r_all, dead_list);
}

/// Full three-way exact showdown sweep (all three seats live, supporting arbitrary side pots).
#[allow(clippy::too_many_arguments)]
fn showdown_3live(
    hero: &[RankedMwHand],
    q_list: &[RankedMwHand],
    r_list: &[RankedMwHand],
    shared: &[SharedCombo],
    reach_q: &[f32],
    reach_r: &[f32],
    pay: &[[f64; 3]; 3],
    scratch: &mut MultiwayScratch,
    out: &mut [f32],
) {
    out.fill(0.0);

    let mut tq_all = 0.0f64;
    let mut cq_all = [0.0f64; NUM_CARDS];
    for h in q_list {
        let w = reach_q[h.hand_idx as usize] as f64;
        if w != 0.0 {
            let (a, b) = (h.c0 as usize, h.c1 as usize);
            scratch.q_all[a * NUM_CARDS + b] = w;
            scratch.q_all[b * NUM_CARDS + a] = w;
            tq_all += w;
            cq_all[a] += w;
            cq_all[b] += w;
        }
    }
    if tq_all == 0.0 {
        clear_matrix_from_ranked(&mut scratch.q_all, q_list);
        return;
    }

    let mut tr_all = 0.0f64;
    let mut cr_all = [0.0f64; NUM_CARDS];
    for h in r_list {
        let w = reach_r[h.hand_idx as usize] as f64;
        if w != 0.0 {
            let (a, b) = (h.c0 as usize, h.c1 as usize);
            scratch.r_all[a * NUM_CARDS + b] = w;
            scratch.r_all[b * NUM_CARDS + a] = w;
            tr_all += w;
            cr_all[a] += w;
            cr_all[b] += w;
        }
    }
    if tr_all == 0.0 {
        clear_matrix_from_ranked(&mut scratch.q_all, q_list);
        clear_matrix_from_ranked(&mut scratch.r_all, r_list);
        return;
    }

    let mut s_tot = [0.0f64; 3]; // 0 = ALL, 1 = BEL, 2 = TIE
    let mut s_card = [[0.0f64; NUM_CARDS]; 3];
    for sc in shared {
        let w = reach_q[sc.q_idx as usize] as f64 * reach_r[sc.r_idx as usize] as f64;
        if w != 0.0 {
            s_tot[0] += w;
            s_card[0][sc.c0 as usize] += w;
            s_card[0][sc.c1 as usize] += w;
        }
    }

    let mut tq_bel = 0.0f64;
    let mut cq_bel = [0.0f64; NUM_CARDS];
    let mut tr_bel = 0.0f64;
    let mut cr_bel = [0.0f64; NUM_CARDS];

    let mut q_cur = 0usize;
    let mut r_cur = 0usize;
    let mut s_cur = 0usize;

    let mut hi = 0usize;
    while hi < hero.len() {
        let rk = hero[hi].rank;
        let mut hj = hi + 1;
        while hj < hero.len() && hero[hj].rank == rk {
            hj += 1;
        }

        while q_cur < q_list.len() && q_list[q_cur].rank < rk {
            let it = q_list[q_cur];
            let w = reach_q[it.hand_idx as usize] as f64;
            if w != 0.0 {
                let (a, b) = (it.c0 as usize, it.c1 as usize);
                tq_bel += w;
                cq_bel[a] += w;
                cq_bel[b] += w;
                scratch.q_bel[a * NUM_CARDS + b] = w;
                scratch.q_bel[b * NUM_CARDS + a] = w;
            }
            q_cur += 1;
        }
        while r_cur < r_list.len() && r_list[r_cur].rank < rk {
            let it = r_list[r_cur];
            let w = reach_r[it.hand_idx as usize] as f64;
            if w != 0.0 {
                let (a, b) = (it.c0 as usize, it.c1 as usize);
                tr_bel += w;
                cr_bel[a] += w;
                cr_bel[b] += w;
                scratch.r_bel[a * NUM_CARDS + b] = w;
                scratch.r_bel[b * NUM_CARDS + a] = w;
            }
            r_cur += 1;
        }
        while s_cur < shared.len() && shared[s_cur].rank < rk {
            let sc = shared[s_cur];
            let w = reach_q[sc.q_idx as usize] as f64 * reach_r[sc.r_idx as usize] as f64;
            if w != 0.0 {
                s_tot[1] += w;
                s_card[1][sc.c0 as usize] += w;
                s_card[1][sc.c1 as usize] += w;
            }
            s_cur += 1;
        }

        let q_tie_lo = q_cur;
        let mut tq_tie = 0.0f64;
        let mut cq_tie = [0.0f64; NUM_CARDS];
        let mut qj = q_cur;
        while qj < q_list.len() && q_list[qj].rank == rk {
            let it = q_list[qj];
            let w = reach_q[it.hand_idx as usize] as f64;
            if w != 0.0 {
                let (a, b) = (it.c0 as usize, it.c1 as usize);
                tq_tie += w;
                cq_tie[a] += w;
                cq_tie[b] += w;
                scratch.q_tie[a * NUM_CARDS + b] = w;
                scratch.q_tie[b * NUM_CARDS + a] = w;
            }
            qj += 1;
        }
        let q_tie_hi = qj;

        let r_tie_lo = r_cur;
        let mut tr_tie = 0.0f64;
        let mut cr_tie = [0.0f64; NUM_CARDS];
        let mut rj = r_cur;
        while rj < r_list.len() && r_list[rj].rank == rk {
            let it = r_list[rj];
            let w = reach_r[it.hand_idx as usize] as f64;
            if w != 0.0 {
                let (a, b) = (it.c0 as usize, it.c1 as usize);
                tr_tie += w;
                cr_tie[a] += w;
                cr_tie[b] += w;
                scratch.r_tie[a * NUM_CARDS + b] = w;
                scratch.r_tie[b * NUM_CARDS + a] = w;
            }
            rj += 1;
        }
        let r_tie_hi = rj;

        s_tot[2] = 0.0;
        let s_tie_lo = s_cur;
        let mut sj = s_cur;
        while sj < shared.len() && shared[sj].rank == rk {
            let sc = shared[sj];
            let w = reach_q[sc.q_idx as usize] as f64 * reach_r[sc.r_idx as usize] as f64;
            if w != 0.0 {
                s_tot[2] += w;
                s_card[2][sc.c0 as usize] += w;
                s_card[2][sc.c1 as usize] += w;
            }
            sj += 1;
        }
        let s_tie_hi = sj;

        let p00 = pay[0][0];
        let p01 = pay[0][1];
        let p02 = pay[0][2];
        let p10 = pay[1][0];
        let p11 = pay[1][1];
        let p12 = pay[1][2];
        let p20 = pay[2][0];
        let p21 = pay[2][1];
        let p22 = pay[2][2];

        for hh in &hero[hi..hj] {
            let (a, b) = (hh.c0 as usize, hh.c1 as usize);
            let ra = a * NUM_CARDS;
            let rb = b * NUM_CARDS;

            let qaa = &scratch.q_all[ra..ra + NUM_CARDS];
            let qab = &scratch.q_all[rb..rb + NUM_CARDS];
            let qba = &scratch.q_bel[ra..ra + NUM_CARDS];
            let qbb = &scratch.q_bel[rb..rb + NUM_CARDS];
            let qta = &scratch.q_tie[ra..ra + NUM_CARDS];
            let qtb = &scratch.q_tie[rb..rb + NUM_CARDS];

            let raa = &scratch.r_all[ra..ra + NUM_CARDS];
            let rab = &scratch.r_all[rb..rb + NUM_CARDS];
            let rba = &scratch.r_bel[ra..ra + NUM_CARDS];
            let rbb = &scratch.r_bel[rb..rb + NUM_CARDS];
            let rta = &scratch.r_tie[ra..ra + NUM_CARDS];
            let rtb = &scratch.r_tie[rb..rb + NUM_CARDS];

            let dq0 = tq_bel - cq_bel[a] - cq_bel[b] + qba[b];
            let dq1 = tq_tie - cq_tie[a] - cq_tie[b] + qta[b];
            let dq2 = (tq_all - cq_all[a] - cq_all[b] + qaa[b]) - dq0 - dq1;

            let dr0 = tr_bel - cr_bel[a] - cr_bel[b] + rba[b];
            let dr1 = tr_tie - cr_tie[a] - cr_tie[b] + rta[b];
            let dr2 = (tr_all - cr_all[a] - cr_all[b] + raa[b]) - dr0 - dr1;

            let same0 = s_tot[1] - s_card[1][a] - s_card[1][b] + qba[b] * rba[b];
            let same1 = s_tot[2] - s_card[2][a] - s_card[2][b] + qta[b] * rta[b];
            let same2 = (s_tot[0] - s_card[0][a] - s_card[0][b] + qaa[b] * raa[b]) - same0 - same1;

            let mut ov_ev = 0.0f64;
            macro_rules! sweep_span {
                ($range:expr) => {
                    for x in $range {
                        let qb0 = cq_bel[x] - qba[x] - qbb[x];
                        let qb1 = cq_tie[x] - qta[x] - qtb[x];
                        let qb2 = (cq_all[x] - qaa[x] - qab[x]) - qb0 - qb1;

                        let rb0 = cr_bel[x] - rba[x] - rbb[x];
                        let rb1 = cr_tie[x] - rta[x] - rtb[x];
                        let rb2 = (cr_all[x] - raa[x] - rab[x]) - rb0 - rb1;

                        let c0 = p00 * rb0 + p01 * rb1 + p02 * rb2;
                        let c1 = p10 * rb0 + p11 * rb1 + p12 * rb2;
                        let c2 = p20 * rb0 + p21 * rb1 + p22 * rb2;
                        ov_ev += qb0 * c0 + qb1 * c1 + qb2 * c2;
                    }
                };
            }
            sweep_span!(0..a);
            sweep_span!((a + 1)..b);
            sweep_span!((b + 1)..NUM_CARDS);

            let indep = dq0 * (p00 * dr0 + p01 * dr1 + p02 * dr2)
                + dq1 * (p10 * dr0 + p11 * dr1 + p12 * dr2)
                + dq2 * (p20 * dr0 + p21 * dr1 + p22 * dr2);
            let diag_same = p00 * same0 + p11 * same1 + p22 * same2;
            out[hh.hand_idx as usize] = (indep - ov_ev + diag_same) as f32;
        }

        for it in &q_list[q_tie_lo..q_tie_hi] {
            let (a, b) = (it.c0 as usize, it.c1 as usize);
            scratch.q_tie[a * NUM_CARDS + b] = 0.0;
            scratch.q_tie[b * NUM_CARDS + a] = 0.0;
        }
        for it in &r_list[r_tie_lo..r_tie_hi] {
            let (a, b) = (it.c0 as usize, it.c1 as usize);
            scratch.r_tie[a * NUM_CARDS + b] = 0.0;
            scratch.r_tie[b * NUM_CARDS + a] = 0.0;
        }
        for sc in &shared[s_tie_lo..s_tie_hi] {
            s_card[2][sc.c0 as usize] = 0.0;
            s_card[2][sc.c1 as usize] = 0.0;
        }
        hi = hj;
    }

    clear_matrix_from_ranked(&mut scratch.q_all, q_list);
    clear_matrix_from_ranked(&mut scratch.q_bel, q_list);
    clear_matrix_from_ranked(&mut scratch.r_all, r_list);
    clear_matrix_from_ranked(&mut scratch.r_bel, r_list);
}

#[inline]
fn clear_matrix_from_hands(mat: &mut [f64; MAT_LEN], hands: &[MultiwayHand]) {
    for h in hands {
        let (a, b) = (h.c0 as usize, h.c1 as usize);
        mat[a * NUM_CARDS + b] = 0.0;
        mat[b * NUM_CARDS + a] = 0.0;
    }
}

#[inline]
fn clear_matrix_from_ranked(mat: &mut [f64; MAT_LEN], list: &[RankedMwHand]) {
    for h in list {
        let (a, b) = (h.c0 as usize, h.c1 as usize);
        mat[a * NUM_CARDS + b] = 0.0;
        mat[b * NUM_CARDS + a] = 0.0;
    }
}

/// Helper to build a `MultiwayHand` from `(c0, c1, weight)` ensuring `c0 < c1`.
pub fn make_hand(c0: Card, c1: Card, weight: f32) -> MultiwayHand {
    let (lo, hi) = if c0 < c1 { (c0, c1) } else { (c1, c0) };
    MultiwayHand { c0: lo, c1: hi, mask: (1u64 << lo) | (1u64 << hi), weight, combo_idx: combo_index(lo, hi) as u16 }
}
