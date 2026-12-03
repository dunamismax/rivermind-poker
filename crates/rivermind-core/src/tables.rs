//! Card tables built in Rust (P9.3c): `tables build` and `verify`, ported
//! from the deleted `rivermind/bots/cards/build.py` and `equity.py`, writing
//! the same files byte for byte ([docs/bots.md](../../../docs/bots.md#card-abstraction)).
//!
//! A table set is a directory of NumPy files and a `manifest.json`:
//!
//! - `preflop.npy`: the 169 lossless classes, one `uint16` per hole pair.
//! - `{flop,turn,river}_board_class.npy` and `..._board_perm.npy`: for each
//!   board by its colexicographic rank, its class and the suit permutation
//!   that maps it onto the class's representative; `..._class_keys.npy`, each
//!   class's canonical key ([`BoardIndex`]).
//! - `{flop,turn,river}.npy`: a `uint16` bucket for each board class and hole
//!   pair ([`INVALID`] where a card collides), numbered from the lowest mean
//!   equity up.
//! - `{flop,turn,river}_centroids.npy`: the cluster centres, for reference.
//!
//! The stages are Python's: board indexes; exact river equities for every
//! river board class; river buckets by one-dimensional k-means over the
//! 1,981 possible equities; turn and flop equity histograms gathered from the
//! river equities; and k-means on the histograms' cumulative sums. Every
//! random choice is NumPy's, drawn from `Settings::seed` as Python drew it,
//! and every floating-point sum is added in NumPy's order (its pairwise sums,
//! `bincount`'s and `cumsum`'s running sums), so a set's files do not depend
//! on the language or the thread count. The one sum NumPy hands to the BLAS,
//! the nearest-centre search's dot products, is Accelerate's on this Mac: a
//! fused multiply-add per feature, in order ([`nearest`]).

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use serde_json::Value;

use crate::cards::Card;
use crate::dict;
use crate::evaluator::Ranker;
use crate::export::numpy_pairwise_sum;
use crate::iso::{PAIRS, PERMS, comb, pair_cards, pair_index};
use crate::nprandom::Pcg64;
use crate::pyjson::Py;
use crate::train::{file_hashes, write_npy, write_npy_shaped};

pub const FORMAT: i64 = 1;
pub const KIND: &str = "rivermind-card-tables";
pub const STREETS: [&str; 3] = ["flop", "turn", "river"];
/// Equity histogram bins on the flop and turn.
pub const BINS: usize = 50;
/// A river equity's denominator: twice the 990 opponent hands on a river board.
pub const EQUITY_SCALE: u32 = 1980;
/// Stored for a pair that shares a card with the board.
pub const INVALID: u16 = 0xFFFF;
/// A cumulative histogram less its last bin (always 1).
const FEATURES: usize = BINS - 1;
/// Board classes per work item, as Python's `CHUNK`.
const CHUNK: usize = 64;

fn board_size(street: &str) -> usize {
    match street {
        "flop" => 3,
        "turn" => 4,
        _ => 5,
    }
}

/// Card-abstraction clustering method.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Method {
    /// Legacy distribution-aware L2 k-means on 50-bin river-equity CDFs (`hu-m1`, `c200`).
    #[default]
    EquityHistogram,
    /// Potential-aware Earth Mover's Distance (Ganzfried & Sandholm, 2014; P9.13):
    /// exact 1D EMD over adaptive river clusters on the turn, and exact optimal-transport
    /// EMD over turn meta-cluster histograms on the flop.
    PotentialAwareEmd,
}

impl Method {
    pub fn name(self) -> &'static str {
        match self {
            Method::EquityHistogram => "equity",
            Method::PotentialAwareEmd => "emd",
        }
    }

    pub fn named(name: &str) -> Result<Method, String> {
        match name {
            "equity" => Ok(Method::EquityHistogram),
            "emd" => Ok(Method::PotentialAwareEmd),
            other => Err(format!("unknown method {other:?}; use equity or emd")),
        }
    }
}

/// Default river meta-clusters for 1D-EMD turn histograms (`Method::PotentialAwareEmd`).
pub const EMD_RIVER_CLUSTERS: usize = 50;
/// Default turn meta-clusters for potential-aware flop EMD histograms (`Method::PotentialAwareEmd`).
pub const EMD_TURN_CLUSTERS: usize = 32;

/// A build's settings, recorded in its manifest (Python's `Settings`).
#[derive(Clone, Debug)]
pub struct Settings {
    pub abstraction: String,
    pub flop_buckets: usize,
    pub turn_buckets: usize,
    pub river_buckets: usize,
    pub seed: u64,
    /// Points (hand classes) k-means is fitted on for the flop and turn; every point is then assigned.
    pub sample: usize,
    pub max_iter: usize,
    pub tol: f64,
    /// Only the first `limit` classes of each street (tests only).
    pub limit: Option<usize>,
    /// Clustering method (`EquityHistogram` by default, keeping `hu-m1`/`c200` byte-identical).
    pub method: Method,
    /// Number of ordered river equity clusters used by `Method::PotentialAwareEmd` on the turn.
    pub emd_river_clusters: usize,
    /// Number of turn meta-clusters used by `Method::PotentialAwareEmd` on the flop.
    pub emd_turn_clusters: usize,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            abstraction: "hu-m1".into(),
            flop_buckets: 1000,
            turn_buckets: 1000,
            river_buckets: 1000,
            seed: 0,
            sample: 500_000,
            max_iter: 300,
            tol: 1e-4,
            limit: None,
            method: Method::EquityHistogram,
            emd_river_clusters: EMD_RIVER_CLUSTERS,
            emd_turn_clusters: EMD_TURN_CLUSTERS,
        }
    }
}

impl Settings {
    pub fn buckets(&self, street: &str) -> usize {
        match street {
            "flop" => self.flop_buckets,
            "turn" => self.turn_buckets,
            _ => self.river_buckets,
        }
    }

    pub fn check(&self) -> Result<(), String> {
        for street in STREETS {
            if !(1..usize::from(INVALID)).contains(&self.buckets(street)) {
                return Err(format!("{street}_buckets must be between 1 and {}", INVALID - 1));
            }
        }
        if self.sample < 1 || self.max_iter < 1 || self.tol < 0.0 {
            return Err("sample and max_iter must be positive and tol not negative".into());
        }
        if self.limit == Some(0) {
            return Err("limit must be positive".into());
        }
        if self.method == Method::PotentialAwareEmd
            && (!(2..=255).contains(&self.emd_river_clusters) || !(2..=255).contains(&self.emd_turn_clusters))
        {
            return Err("emd_river_clusters and emd_turn_clusters must be between 2 and 255".into());
        }
        Ok(())
    }

    fn document(&self) -> Py {
        let mut entries = vec![
            ("abstraction".into(), Py::Str(self.abstraction.clone())),
            ("flop_buckets".into(), Py::Int(self.flop_buckets as i64)),
            ("turn_buckets".into(), Py::Int(self.turn_buckets as i64)),
            ("river_buckets".into(), Py::Int(self.river_buckets as i64)),
            ("seed".into(), Py::Int(self.seed as i64)),
            ("sample".into(), Py::Int(self.sample as i64)),
            ("max_iter".into(), Py::Int(self.max_iter as i64)),
            ("tol".into(), Py::Float(self.tol)),
            ("limit".into(), self.limit.map_or(Py::Null, |n| Py::Int(n as i64))),
        ];
        if self.method != Method::EquityHistogram {
            entries.push(("method".into(), Py::Str(self.method.name().into())));
            entries.push(("emd_river_clusters".into(), Py::Int(self.emd_river_clusters as i64)));
            entries.push(("emd_turn_clusters".into(), Py::Int(self.emd_turn_clusters as i64)));
        }
        Py::Dict(entries)
    }
}

// ---------------------------------------------------------------------------
// Board indexes (`iso.BoardIndex`)

/// Every board of one size, mapped to its class and the permutation that
/// canonicalizes it. A board's key is its four suit planes (13-bit rank
/// masks) packed as `plane[0] | plane[1] << 13 | ...`; the permutation that
/// makes the key smallest names the canonical board, and the first such
/// permutation in `PERMS` order is the one stored. Class ids follow the keys
/// in ascending order.
pub struct BoardIndex {
    pub size: usize,
    /// Each board's class, by the board's colexicographic rank.
    pub board_class: Vec<i32>,
    pub board_perm: Vec<u8>,
    /// Each class's canonical key, ascending.
    pub class_keys: Vec<i64>,
}

impl BoardIndex {
    pub fn build(size: usize) -> BoardIndex {
        assert!((3..=5).contains(&size), "boards have 3, 4 or 5 cards");
        let total = comb(52, size as u64) as usize;
        let mut keys = vec![0i64; total];
        let mut perms = vec![0u8; total];
        let mut c: Vec<usize> = (0..size).collect();
        loop {
            let rank: usize = c.iter().enumerate().map(|(i, &x)| comb(x as u64, i as u64 + 1) as usize).sum();
            let mut planes = [0i64; 4];
            for &card in &c {
                planes[card & 3] |= 1 << (card >> 2);
            }
            let (key, perm) = canonical(&planes);
            keys[rank] = key;
            perms[rank] = perm;
            // The next set in lexicographic order.
            let mut i = size;
            while i > 0 && c[i - 1] == 52 - size + i - 1 {
                i -= 1;
            }
            if i == 0 {
                break;
            }
            c[i - 1] += 1;
            for j in i..size {
                c[j] = c[j - 1] + 1;
            }
        }
        let mut class_keys = keys.clone();
        class_keys.sort_unstable();
        class_keys.dedup();
        let board_class =
            keys.iter().map(|k| class_keys.binary_search(k).expect("a key of its own list") as i32).collect();
        BoardIndex { size, board_class, board_perm: perms, class_keys }
    }

    pub fn len(&self) -> usize {
        self.class_keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.class_keys.is_empty()
    }

    /// Boards in each class (24 divided by the size of the board's suit symmetry group).
    pub fn orbit(&self) -> Vec<i64> {
        let mut out = vec![0i64; self.len()];
        for &c in &self.board_class {
            out[c as usize] += 1;
        }
        out
    }

    /// The canonical board of a class, its cards ascending.
    pub fn representative(&self, cls: usize) -> Vec<Card> {
        cards_of_key(self.class_keys[cls])
    }

    /// The class and permutation of a board given by its colexicographic rank.
    fn at(&self, rank: usize) -> (usize, usize) {
        (self.board_class[rank] as usize, self.board_perm[rank] as usize)
    }
}

fn canonical(planes: &[i64; 4]) -> (i64, u8) {
    let mut best = (i64::MAX, 0u8);
    for (g, perm) in PERMS.iter().enumerate() {
        let key = (0..4).fold(0i64, |k, s| k | planes[s] << (13 * perm[s] as i64));
        if key < best.0 {
            best = (key, g as u8);
        }
    }
    best
}

/// The sorted cards of a canonical key.
pub fn cards_of_key(key: i64) -> Vec<Card> {
    let mut out: Vec<Card> = (0..4)
        .flat_map(|s| {
            let plane = (key >> (13 * s)) & 0x1FFF;
            (0..13).filter(move |r| plane >> r & 1 == 1).map(move |r| (4 * r + s) as Card)
        })
        .collect();
    out.sort_unstable();
    out
}

fn colex(sorted: &[Card]) -> usize {
    sorted.iter().enumerate().map(|(i, &c)| comb(u64::from(c), i as u64 + 1) as usize).sum()
}

fn mask(cards: &[Card]) -> u64 {
    cards.iter().fold(0, |m, &c| m | 1 << c)
}

/// One of the 169 lossless pre-flop classes.
pub fn preflop_class(a: Card, b: Card) -> u16 {
    let (r1, r2) = ((a >> 2).max(b >> 2) as u16, (a >> 2).min(b >> 2) as u16);
    if r1 == r2 {
        14 * r1
    } else if a & 3 == b & 3 {
        13 * r1 + r2
    } else {
        13 * r2 + r1
    }
}

/// `permuted[g][p]`: pair `p` with its suits mapped by `PERMS[g]`.
fn permuted_pairs() -> Vec<[u16; PAIRS]> {
    let cards = pair_cards();
    PERMS
        .iter()
        .map(|perm| {
            let mut row = [0u16; PAIRS];
            for (p, &[a, b]) in cards.iter().enumerate() {
                let map = |c: Card| (c & !3) | perm[(c & 3) as usize];
                row[p] = pair_index(map(a), map(b)) as u16;
            }
            row
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Exact equities (`equity.py`)

/// The 1,081 pairs of positions among 47 unseen cards, and the 46 pairs holding each position.
struct Positions {
    pairs: Vec<(usize, usize)>,
    holding: Vec<[usize; 46]>,
}

impl Positions {
    fn new() -> Positions {
        let mut pairs = Vec::with_capacity(1081);
        let mut holding = vec![[0usize; 46]; 47];
        let mut fill = [0usize; 47];
        for x in 0..47 {
            for y in x + 1..47 {
                let i = pairs.len();
                pairs.push((x, y));
                holding[x][fill[x]] = i;
                fill[x] += 1;
                holding[y][fill[y]] = i;
                fill[y] += 1;
            }
        }
        Positions { pairs, holding }
    }
}

/// Equity numerators of every hole pair on a five-card board (out of
/// [`EQUITY_SCALE`]: two for each opponent hand beaten, one for each tie),
/// [`INVALID`] where a card collides.
fn river_equity(board: &[Card], positions: &Positions, out: &mut [u16]) {
    let ranker = Ranker::get();
    let taken = mask(board);
    let rest: Vec<Card> = (0..52).filter(|&c| taken >> c & 1 == 0).collect();
    let mut hand = [0, 0, board[0], board[1], board[2], board[3], board[4]];
    let ranks: Vec<u16> = positions
        .pairs
        .iter()
        .map(|&(x, y)| {
            hand[0] = rest[x];
            hand[1] = rest[y];
            ranker.rank7(&hand)
        })
        .collect();
    // Lower ranks are better: count, among all pairs and among those holding each card, the worse and the equal.
    let mut all = ranks.clone();
    all.sort_unstable();
    let rows: Vec<[u16; 46]> = positions
        .holding
        .iter()
        .map(|held| {
            let mut row = held.map(|i| ranks[i]);
            row.sort_unstable();
            row
        })
        .collect();
    let counts = |sorted: &[u16], r: u16| {
        let below = sorted.partition_point(|&v| v < r);
        let upto = sorted.partition_point(|&v| v <= r);
        ((sorted.len() - upto) as i32, (upto - below) as i32)
    };
    out.fill(INVALID);
    for (i, &(x, y)) in positions.pairs.iter().enumerate() {
        let r = ranks[i];
        let (worse_all, equal_all) = counts(&all, r);
        let (worse_a, equal_a) = counts(&rows[x], r);
        let (worse_b, equal_b) = counts(&rows[y], r);
        let wins = worse_all - worse_a - worse_b;
        let ties = equal_all - equal_a - equal_b + 1;
        out[pair_index(rest[x], rest[y])] = (2 * wins + ties) as u16;
    }
}

/// The same numerator by enumerating every opponent hand; for tests.
pub fn river_equity_brute(hole: [Card; 2], board: &[Card]) -> u32 {
    let seen = mask(board) | mask(&hole);
    let mut hand = [hole[0], hole[1], board[0], board[1], board[2], board[3], board[4]];
    let mine = Ranker::get().rank7(&hand);
    let rest: Vec<Card> = (0..52).filter(|&c| seen >> c & 1 == 0).collect();
    let mut total = 0;
    for (i, &x) in rest.iter().enumerate() {
        for &y in &rest[i + 1..] {
            hand[0] = x;
            hand[1] = y;
            let theirs = Ranker::get().rank7(&hand);
            total += if mine < theirs {
                2
            } else if mine == theirs {
                1
            } else {
                0
            };
        }
    }
    total
}

fn equity_bin(numerator: u16) -> usize {
    usize::from(numerator) * BINS / (EQUITY_SCALE as usize + 1)
}

/// A histogram count: `u8` on the turn (at most 46 runouts), `u16` on the flop (1,081).
trait Count: Copy + Default + Send + Sync {
    fn add_one(&mut self);
    fn value(self) -> f32;
}

impl Count for u8 {
    fn add_one(&mut self) {
        *self += 1;
    }
    fn value(self) -> f32 {
        f32::from(self)
    }
}

impl Count for u16 {
    fn add_one(&mut self) {
        *self += 1;
    }
    fn value(self) -> f32 {
        f32::from(self)
    }
}

/// Equity histograms of every hole pair on a flop or turn board, `PAIRS × BINS`
/// counts; pairs that collide with the board keep an all-zero row. Each
/// finished board's equities are read through the river index, with the hole
/// cards mapped by the same suit permutation.
fn histograms<T: Count>(
    board: &[Card],
    river: &BoardIndex,
    equity: &[u16],
    permuted: &[[u16; PAIRS]],
    pair_masks: &[u64],
    out: &mut [T],
) {
    out.fill(T::default());
    let taken = mask(board);
    let rest: Vec<Card> = (0..52).filter(|&c| taken >> c & 1 == 0).collect();
    let mut finished = [0 as Card; 5];
    finished[..board.len()].copy_from_slice(board);
    let mut each = |extra: &[Card]| {
        finished[board.len()..].copy_from_slice(extra);
        let mut sorted = finished;
        sorted.sort_unstable();
        let (cls, perm) = river.at(colex(&sorted));
        let row = &equity[cls * PAIRS..(cls + 1) * PAIRS];
        let map = &permuted[perm];
        let blocked = taken | mask(extra);
        for p in 0..PAIRS {
            if pair_masks[p] & blocked == 0 {
                out[p * BINS + equity_bin(row[map[p] as usize])].add_one();
            }
        }
    };
    if board.len() == 4 {
        for &c in &rest {
            each(&[c]);
        }
    } else {
        for (i, &a) in rest.iter().enumerate() {
            for &b in &rest[i + 1..] {
                each(&[a, b]);
            }
        }
    }
}

/// A histogram's features: its cumulative sums over its total, in `float32`
/// as Python's `_features`, without the last bin (always 1).
fn features<T: Count>(hist: &[T], out: &mut [f64]) {
    let total = hist.iter().fold(0f32, |t, &h| t + h.value()); // whole numbers: exact in any order
    let mut cum = 0f32;
    for b in 0..FEATURES {
        cum += hist[b].value();
        out[b] = f64::from(cum / total);
    }
}

// ---------------------------------------------------------------------------
// NumPy's sums and draws

/// `a.sum()` of a contiguous `float64` array: the reduction's identity, 0,
/// plus NumPy's pairwise sum.
fn np_sum(a: &[f64]) -> f64 {
    0.0 + numpy_pairwise_sum(a)
}

/// `Generator.choice(n, p=p)`: the running sum of `p`, divided by its last
/// value, searched (to the right) for one uniform draw.
fn choice_p(rng: &mut Pcg64, p: &[f64]) -> usize {
    let mut cdf = Vec::with_capacity(p.len());
    let mut acc = 0.0;
    for (i, &v) in p.iter().enumerate() {
        acc = if i == 0 { v } else { acc + v };
        cdf.push(acc);
    }
    let last = cdf[cdf.len() - 1];
    let u = rng.random();
    cdf.partition_point(|&c| c / last <= u)
}

// ---------------------------------------------------------------------------
// Weighted k-means (`build._kmeans`)

/// Points in rows of `dim` values.
struct Points<'a> {
    x: &'a [f64],
    dim: usize,
}

impl Points<'_> {
    fn len(&self) -> usize {
        self.x.len() / self.dim
    }

    fn row(&self, i: usize) -> &[f64] {
        &self.x[i * self.dim..(i + 1) * self.dim]
    }
}

/// `((a - b) ** 2).sum()` over one row, as NumPy adds it.
fn row_distance(a: &[f64], b: &[f64], scratch: &mut [f64]) -> f64 {
    for ((s, &x), &y) in scratch.iter_mut().zip(a).zip(b) {
        let d = x - y;
        *s = d * d;
    }
    np_sum(&scratch[..a.len()])
}

/// The index of the nearest centre to each point, the first of equals, as
/// Python's `_nearest` finds it: `norms - (2 x) @ centersᵀ`, the norms summed
/// by NumPy and each dot product by Accelerate's `dgemm`, one fused
/// multiply-add per feature in order.
fn nearest(points: &[f64], dim: usize, centers: &[f64], threads: usize) -> Vec<u32> {
    let k = centers.len() / dim;
    let mut scratch = vec![0.0; dim];
    let norms: Vec<f64> = (0..k)
        .map(|j| {
            let c = &centers[j * dim..(j + 1) * dim];
            for (s, &v) in scratch.iter_mut().zip(c) {
                *s = v * v;
            }
            np_sum(&scratch)
        })
        .collect();
    // Centres transposed and padded to whole tiles of TILE.
    const TILE: usize = 8;
    let width = k.div_ceil(TILE) * TILE;
    let mut ct = vec![0.0; dim * width];
    for j in 0..k {
        for b in 0..dim {
            ct[b * width + j] = centers[j * dim + b];
        }
    }
    let n = points.len() / dim;
    let mut out = vec![0u32; n];
    parallel_chunks(&mut out, 256, threads, |start, labels| {
        const GROUP: usize = 4;
        let mut twice = [[0.0f64; FEATURES]; GROUP];
        for (g, group) in labels.chunks_mut(GROUP).enumerate() {
            let first = start + g * GROUP;
            let m = group.len();
            for (q, t) in twice.iter_mut().enumerate().take(m) {
                let row = &points[(first + q) * dim..(first + q + 1) * dim];
                for (tb, &v) in t.iter_mut().zip(row) {
                    *tb = 2.0 * v;
                }
            }
            let mut best = [(f64::INFINITY, 0u32); GROUP];
            for tile in 0..width / TILE {
                let j0 = tile * TILE;
                let mut acc = [[0.0f64; TILE]; GROUP];
                for b in 0..dim {
                    let c: &[f64; TILE] = ct[b * width + j0..b * width + j0 + TILE].try_into().unwrap();
                    for q in 0..GROUP {
                        let s = twice[q][b];
                        for t in 0..TILE {
                            acc[q][t] = s.mul_add(c[t], acc[q][t]);
                        }
                    }
                }
                for (q, bq) in best.iter_mut().enumerate().take(m) {
                    for t in 0..TILE.min(k - j0) {
                        let d = norms[j0 + t] - acc[q][t];
                        if d < bq.0 {
                            *bq = (d, (j0 + t) as u32);
                        }
                    }
                }
            }
            for (label, b) in group.iter_mut().zip(best) {
                *label = b.1;
            }
        }
    });
    out
}

/// Weighted k-means, deterministic for a seed: k-means++ seeding, then
/// Lloyd's iterations, every draw and sum Python's. Returns the centres (`k`
/// rows of `dim`) and each point's label.
fn kmeans(
    points: Points,
    weights: &[f64],
    k: usize,
    settings: &Settings,
    salt: u64,
    threads: usize,
) -> (Vec<f64>, Vec<u32>) {
    let mut rng = Pcg64::default_rng(&[settings.seed, salt]);
    let (n, dim) = (points.len(), points.dim);
    let x = points.x;
    let mut centers = vec![0.0; k * dim];
    let total_weight = np_sum(weights);
    let p: Vec<f64> = weights.iter().map(|w| w / total_weight).collect();
    let pick = choice_p(&mut rng, &p);
    centers[..dim].copy_from_slice(points.row(pick));
    let mut closest = vec![0.0; n];
    distances_into(&points, &centers[..dim], &mut closest, threads, false);
    let mut mass = vec![0.0; n];
    for j in 1..k {
        for ((m, w), c) in mass.iter_mut().zip(weights).zip(&closest) {
            *m = w * c;
        }
        let total = np_sum(&mass);
        let pick = if total > 0.0 {
            for m in mass.iter_mut() {
                *m /= total;
            }
            choice_p(&mut rng, &mass)
        } else {
            rng.bounded((n - 1) as u32) as usize
        };
        centers[j * dim..(j + 1) * dim].copy_from_slice(points.row(pick));
        distances_into(&points, &centers[j * dim..(j + 1) * dim], &mut closest, threads, true);
    }
    let spread = spread(&points, weights, total_weight);
    let mut labels = nearest(x, dim, &centers, threads);
    let mut scratch = vec![0.0; dim];
    for _ in 0..settings.max_iter {
        let mut mass = vec![0.0; k];
        for (&l, &w) in labels.iter().zip(weights) {
            mass[l as usize] += w;
        }
        let mut moved = vec![0.0; k * dim];
        for b in 0..dim {
            for (i, (&l, &w)) in labels.iter().zip(weights).enumerate() {
                moved[l as usize * dim + b] += w * x[i * dim + b];
            }
        }
        let empty: Vec<usize> = (0..k).filter(|&j| mass[j] == 0.0).collect();
        for j in 0..k {
            if mass[j] != 0.0 {
                for v in &mut moved[j * dim..(j + 1) * dim] {
                    *v /= mass[j];
                }
            }
        }
        if !empty.is_empty() {
            // Restart each empty cluster at the point farthest from its centre, farthest first.
            let far_value: Vec<f64> = (0..n)
                .map(|i| {
                    let l = labels[i] as usize;
                    -(weights[i] * row_distance(points.row(i), &centers[l * dim..(l + 1) * dim], &mut scratch))
                })
                .collect();
            let mut far: Vec<usize> = (0..n).collect();
            far.sort_by(|&a, &b| far_value[a].partial_cmp(&far_value[b]).expect("no NaN"));
            for (slot, &j) in empty.iter().enumerate() {
                moved[j * dim..(j + 1) * dim].copy_from_slice(points.row(far[slot]));
            }
        }
        let squares: Vec<f64> = moved.iter().zip(&centers).map(|(m, c)| (m - c) * (m - c)).collect();
        let shift = np_sum(&squares);
        centers = moved;
        let new_labels = nearest(x, dim, &centers, threads);
        let done = new_labels == labels || shift <= settings.tol * spread;
        labels = new_labels;
        if done {
            break;
        }
    }
    (centers, labels)
}

/// Each point's distance to `center` (`((x - c) ** 2).sum(axis=1)`), or the
/// smaller of that and what `out` holds when `min` is set.
fn distances_into(points: &Points, center: &[f64], out: &mut [f64], threads: usize, min: bool) {
    let dim = points.dim;
    parallel_chunks(out, 4096, threads, |start, chunk| {
        let mut scratch = vec![0.0; dim];
        for (q, o) in chunk.iter_mut().enumerate() {
            let d = row_distance(points.row(start + q), center, &mut scratch);
            *o = if min { o.min(d) } else { d };
        }
    });
}

/// `(w[:, None] * (x - np.average(x, axis=0, weights=w)) ** 2).sum() / w.sum()`.
fn spread(points: &Points, weights: &[f64], total_weight: f64) -> f64 {
    let (n, dim) = (points.len(), points.dim);
    let average: Vec<f64> = if dim == 1 {
        // A column of one: NumPy's pairwise sum over the points.
        let products: Vec<f64> = points.x.iter().zip(weights).map(|(x, w)| x * w).collect();
        vec![np_sum(&products) / total_weight]
    } else {
        // Wider rows: each column added point by point.
        let mut sums = vec![0.0; dim];
        for (i, &w) in weights.iter().enumerate() {
            for (s, &v) in sums.iter_mut().zip(points.row(i)) {
                *s += v * w;
            }
        }
        sums.iter().map(|s| s / total_weight).collect()
    };
    let mut terms = Vec::with_capacity(n * dim);
    for (i, &w) in weights.iter().enumerate() {
        for (&v, &a) in points.row(i).iter().zip(&average) {
            let d = v - a;
            terms.push(w * (d * d));
        }
    }
    np_sum(&terms) / total_weight
}

/// `order[label]` numbers clusters from the lowest mean up, ties by label.
fn renumber(means: &[f64]) -> Vec<u16> {
    let mut ranked: Vec<usize> = (0..means.len()).collect();
    ranked.sort_by(|&a, &b| means[a].partial_cmp(&means[b]).expect("no NaN").then(a.cmp(&b)));
    let mut order = vec![0u16; means.len()];
    for (new, &old) in ranked.iter().enumerate() {
        order[old] = new as u16;
    }
    order
}

/// Run `work(first index, chunk)` over `chunk`-sized pieces of `out` on `threads` threads.
fn parallel_chunks<T: Send>(out: &mut [T], chunk: usize, threads: usize, work: impl Fn(usize, &mut [T]) + Sync) {
    let pieces = Mutex::new(out.chunks_mut(chunk).enumerate());
    std::thread::scope(|scope| {
        for _ in 0..threads.max(1) {
            scope.spawn(|| {
                loop {
                    let next = pieces.lock().expect("no thread panicked").next();
                    match next {
                        Some((i, piece)) => work(i * chunk, piece),
                        None => break,
                    }
                }
            });
        }
    });
}

// ---------------------------------------------------------------------------
// Potential-aware Earth Mover's Distance (Ganzfried & Sandholm, 2014; P9.13)

/// Reusable per-thread buffers for [`emd_exact_with_scratch`], eliminating
/// heap allocations inside tight k-means loops.
struct EmdScratch {
    src_idx: Vec<usize>,
    supply: Vec<f64>,
    snk_idx: Vec<usize>,
    demand: Vec<f64>,
    pi: Vec<f64>,
    flow: Vec<f64>,
    d_arr: Vec<f64>,
    parent: Vec<usize>,
    settled: Vec<bool>,
}

impl EmdScratch {
    fn new(m: usize) -> EmdScratch {
        EmdScratch {
            src_idx: Vec::with_capacity(m),
            supply: Vec::with_capacity(m),
            snk_idx: Vec::with_capacity(m),
            demand: Vec::with_capacity(m),
            pi: Vec::with_capacity(m),
            flow: Vec::with_capacity(m * m / 4 + 1),
            d_arr: Vec::with_capacity(m),
            parent: Vec::with_capacity(m),
            settled: Vec::with_capacity(m),
        }
    }
}

/// Exact optimal-transport Earth Mover's Distance between two discrete
/// distributions `p` and `q` over `m` states with symmetric ground metric
/// `dist` (`m × m`, row-major). Uses mass cancellation followed by exact
/// successive shortest augmenting paths with Johnson dual potentials.
pub fn emd_exact(p: &[f64], q: &[f64], dist: &[f64], m: usize) -> f64 {
    let mut scratch = EmdScratch::new(m);
    emd_exact_with_scratch(p, q, dist, m, &mut scratch)
}

fn emd_exact_with_scratch(p: &[f64], q: &[f64], dist: &[f64], m: usize, s: &mut EmdScratch) -> f64 {
    debug_assert_eq!(p.len(), m);
    debug_assert_eq!(q.len(), m);
    debug_assert_eq!(dist.len(), m * m);
    s.src_idx.clear();
    s.supply.clear();
    s.snk_idx.clear();
    s.demand.clear();
    let mut total_s = 0.0;
    let mut total_d = 0.0;
    for i in 0..m {
        let diff = p[i] - q[i];
        if diff > 1e-15 {
            s.src_idx.push(i);
            s.supply.push(diff);
            total_s += diff;
        } else if diff < -1e-15 {
            s.snk_idx.push(i);
            s.demand.push(-diff);
            total_d += -diff;
        }
    }
    let (ns, nt) = (s.src_idx.len(), s.snk_idx.len());
    if ns == 0 || nt == 0 || total_s <= 1e-15 || total_d <= 1e-15 {
        return 0.0;
    }
    // Match total demand to total supply to eliminate 1e-16 normalization drift.
    let scale = total_s / total_d;
    for d in &mut s.demand {
        *d *= scale;
    }
    if ns == 1 {
        let row = s.src_idx[0] * m;
        return s.snk_idx.iter().zip(&s.demand).map(|(&j, &d)| d * dist[row + j]).sum();
    }
    if nt == 1 {
        let j = s.snk_idx[0];
        return s.src_idx.iter().zip(&s.supply).map(|(&i, &sup)| sup * dist[i * m + j]).sum();
    }
    let n = ns + nt;
    s.pi.clear();
    s.pi.resize(n, 0.0);
    for v in 0..nt {
        let j = s.snk_idx[v];
        let mut lo = f64::INFINITY;
        for &i in &s.src_idx {
            let c = dist[i * m + j];
            if c < lo {
                lo = c;
            }
        }
        s.pi[ns + v] = lo;
    }
    s.flow.clear();
    s.flow.resize(ns * nt, 0.0);
    s.d_arr.resize(n, 0.0);
    s.parent.resize(n, usize::MAX);
    s.settled.resize(n, false);
    let mut rem_supply = total_s;
    let max_steps = (ns + nt) * 8 + 32;
    for _ in 0..max_steps {
        if rem_supply <= 1e-12 {
            break;
        }
        s.d_arr[..n].fill(f64::INFINITY);
        s.parent[..n].fill(usize::MAX);
        s.settled[..n].fill(false);
        for (u, &sup) in s.supply.iter().enumerate() {
            if sup > 1e-12 {
                s.d_arr[u] = 0.0;
            }
        }
        let mut target = usize::MAX;
        let mut target_dist = f64::INFINITY;
        for _ in 0..n {
            let mut best = usize::MAX;
            let mut best_d = f64::INFINITY;
            for x in 0..n {
                if !s.settled[x] && s.d_arr[x] < best_d {
                    best_d = s.d_arr[x];
                    best = x;
                }
            }
            if best == usize::MAX {
                break;
            }
            s.settled[best] = true;
            if best >= ns && s.demand[best - ns] > 1e-12 {
                target = best;
                target_dist = best_d;
                break;
            }
            if best < ns {
                let row = s.src_idx[best] * m;
                let pi_u = s.pi[best];
                for v in 0..nt {
                    let y = ns + v;
                    if s.settled[y] {
                        continue;
                    }
                    let rc = (dist[row + s.snk_idx[v]] + pi_u - s.pi[y]).max(0.0);
                    let cand = best_d + rc;
                    if cand < s.d_arr[y] {
                        s.d_arr[y] = cand;
                        s.parent[y] = best;
                    }
                }
            } else {
                let v = best - ns;
                let j = s.snk_idx[v];
                let pi_v = s.pi[best];
                for u in 0..ns {
                    if s.settled[u] || s.flow[u * nt + v] <= 1e-14 {
                        continue;
                    }
                    let rc = (-dist[s.src_idx[u] * m + j] + pi_v - s.pi[u]).max(0.0);
                    let cand = best_d + rc;
                    if cand < s.d_arr[u] {
                        s.d_arr[u] = cand;
                        s.parent[u] = best;
                    }
                }
            }
        }
        if target == usize::MAX {
            break;
        }
        for x in 0..n {
            s.pi[x] += s.d_arr[x].min(target_dist);
        }
        // Trace back from `target` to its source to find the bottleneck capacity.
        let mut delta = s.demand[target - ns];
        let mut cur = target;
        while s.parent[cur] != usize::MAX {
            let prev = s.parent[cur];
            if prev >= ns {
                let f = s.flow[cur * nt + (prev - ns)];
                if f < delta {
                    delta = f;
                }
            }
            cur = prev;
        }
        let src_u = cur;
        if s.supply[src_u] < delta {
            delta = s.supply[src_u];
        }
        if delta <= 1e-15 {
            break;
        }
        cur = target;
        while s.parent[cur] != usize::MAX {
            let prev = s.parent[cur];
            if prev < ns {
                s.flow[prev * nt + (cur - ns)] += delta;
            } else {
                s.flow[cur * nt + (prev - ns)] -= delta;
            }
            cur = prev;
        }
        s.supply[src_u] -= delta;
        s.demand[target - ns] -= delta;
        rem_supply -= delta;
    }
    let mut cost = 0.0;
    for (u, &i) in s.src_idx.iter().enumerate() {
        let row = i * m;
        for (v, &j) in s.snk_idx.iter().enumerate() {
            let f = s.flow[u * nt + v];
            if f > 0.0 {
                cost += f * dist[row + j];
            }
        }
    }
    cost
}

/// Exact L1 distance between two equal-length vectors.
#[inline]
fn l1_distance(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(&x, &y)| (x - y).abs()).sum()
}

/// Exact 1D-EMD weighted CDF features for a histogram over ordered river
/// clusters `c_0 < c_1 < ... < c_{m-1}`: `v[b] = (c[b+1] - c[b]) * F(b)`.
fn weighted_cdf_features(hist: &[u8], gaps: &[f64], out: &mut [f64]) {
    let total: u32 = hist.iter().map(|&h| u32::from(h)).sum();
    let inv = 1.0 / f64::from(total);
    let mut cum = 0u32;
    for (b, (&gap, slot)) in gaps.iter().zip(out.iter_mut()).enumerate() {
        cum += u32::from(hist[b]);
        *slot = gap * (f64::from(cum) * inv);
    }
}

/// Mean equity of a 1D-EMD weighted CDF vector: `c_last - sum_b v[b]`.
#[inline]
fn weighted_cdf_mean(v: &[f64], c_last: f64) -> f64 {
    c_last - v.iter().sum::<f64>()
}

/// Exact L1 nearest-centroid assignment with mean-equity lower-bound pruning
/// (`|mu(p) - mu(c)| <= ||v(p) - v(c)||_1`), breaking ties by lowest index.
fn nearest_l1(points: &[f64], dim: usize, centers: &[f64], c_last: f64, threads: usize) -> Vec<u32> {
    let n = points.len() / dim;
    let k = centers.len() / dim;
    let c_means: Vec<f64> = (0..k).map(|j| weighted_cdf_mean(&centers[j * dim..(j + 1) * dim], c_last)).collect();
    let mut order: Vec<usize> = (0..k).collect();
    order.sort_by(|&a, &b| c_means[a].partial_cmp(&c_means[b]).expect("no NaN").then(a.cmp(&b)));
    let sorted_means: Vec<f64> = order.iter().map(|&j| c_means[j]).collect();
    let mut out = vec![0u32; n];
    parallel_chunks(&mut out, 512, threads, |start, labels| {
        for (q, label) in labels.iter_mut().enumerate() {
            let p = &points[(start + q) * dim..(start + q + 1) * dim];
            let pm = weighted_cdf_mean(p, c_last);
            let pos = sorted_means.partition_point(|&m| m < pm);
            let init_pos = if pos == k {
                k - 1
            } else if pos == 0 || (sorted_means[pos] - pm) <= (pm - sorted_means[pos - 1]) {
                pos
            } else {
                pos - 1
            };
            let mut best_j = order[init_pos];
            let mut best_d = l1_distance(p, &centers[best_j * dim..(best_j + 1) * dim]);
            let mut left = init_pos;
            let mut right = init_pos + 1;
            let mut left_done = left == 0;
            let mut right_done = right >= k;
            while !left_done || !right_done {
                let dl = if left_done { f64::INFINITY } else { (pm - sorted_means[left - 1]).abs() };
                let dr = if right_done { f64::INFINITY } else { (sorted_means[right] - pm).abs() };
                if dl <= dr {
                    if dl > best_d + 1e-11 {
                        left_done = true;
                        continue;
                    }
                    left -= 1;
                    let j = order[left];
                    let d = l1_distance(p, &centers[j * dim..(j + 1) * dim]);
                    if d < best_d || (d == best_d && j < best_j) {
                        best_d = d;
                        best_j = j;
                    }
                    if left == 0 {
                        left_done = true;
                    }
                } else {
                    if dr > best_d + 1e-11 {
                        right_done = true;
                        continue;
                    }
                    let j = order[right];
                    right += 1;
                    let d = l1_distance(p, &centers[j * dim..(j + 1) * dim]);
                    if d < best_d || (d == best_d && j < best_j) {
                        best_d = d;
                        best_j = j;
                    }
                    if right >= k {
                        right_done = true;
                    }
                }
            }
            *label = best_j as u32;
        }
    });
    out
}

/// Deterministic weighted k-means under exact 1D EMD (L1 on weighted CDFs),
/// using mean centroids (Ganzfried & Sandholm, 2014). Thread-count invariant.
fn kmeans_l1(
    points: Points,
    weights: &[f64],
    k: usize,
    c_last: f64,
    settings: &Settings,
    salt: u64,
    threads: usize,
) -> (Vec<f64>, Vec<u32>) {
    let mut rng = Pcg64::default_rng(&[settings.seed, salt]);
    let (n, dim) = (points.len(), points.dim);
    let x = points.x;
    let p_means: Vec<f64> = (0..n).map(|i| weighted_cdf_mean(points.row(i), c_last)).collect();
    let mut centers = vec![0.0; k * dim];
    let total_weight = np_sum(weights);
    let probs: Vec<f64> = weights.iter().map(|w| w / total_weight).collect();
    let pick = choice_p(&mut rng, &probs);
    centers[..dim].copy_from_slice(points.row(pick));
    let mut closest = vec![f64::INFINITY; n];
    let update_closest = |center: &[f64], closest: &mut [f64]| {
        let cm = weighted_cdf_mean(center, c_last);
        parallel_chunks(closest, 4096, threads, |start, chunk| {
            for (q, best) in chunk.iter_mut().enumerate() {
                let i = start + q;
                if (p_means[i] - cm).abs() > *best + 1e-11 {
                    continue;
                }
                let d = l1_distance(points.row(i), center);
                if d < *best {
                    *best = d;
                }
            }
        });
    };
    update_closest(&centers[..dim], &mut closest);
    let mut mass = vec![0.0; n];
    for j in 1..k {
        for ((m, &w), &c) in mass.iter_mut().zip(weights).zip(&closest) {
            *m = w * c * c;
        }
        let total = np_sum(&mass);
        let pick = if total > 0.0 {
            for m in &mut mass {
                *m /= total;
            }
            choice_p(&mut rng, &mass)
        } else {
            rng.bounded((n - 1) as u32) as usize
        };
        centers[j * dim..(j + 1) * dim].copy_from_slice(points.row(pick));
        update_closest(&centers[j * dim..(j + 1) * dim], &mut closest);
    }
    let spread = spread(&points, weights, total_weight);
    let mut labels = nearest_l1(x, dim, &centers, c_last, threads);
    for _ in 0..settings.max_iter {
        let mut cmass = vec![0.0; k];
        for (&l, &w) in labels.iter().zip(weights) {
            cmass[l as usize] += w;
        }
        let mut moved = vec![0.0; k * dim];
        for (i, (&l, &w)) in labels.iter().zip(weights).enumerate() {
            let row = &mut moved[l as usize * dim..(l as usize + 1) * dim];
            for (dst, &v) in row.iter_mut().zip(points.row(i)) {
                *dst += w * v;
            }
        }
        let empty: Vec<usize> = (0..k).filter(|&j| cmass[j] == 0.0).collect();
        for j in 0..k {
            if cmass[j] != 0.0 {
                for v in &mut moved[j * dim..(j + 1) * dim] {
                    *v /= cmass[j];
                }
            }
        }
        if !empty.is_empty() {
            let far_value: Vec<f64> = (0..n)
                .map(|i| {
                    let l = labels[i] as usize;
                    -(weights[i] * l1_distance(points.row(i), &centers[l * dim..(l + 1) * dim]))
                })
                .collect();
            let mut far: Vec<usize> = (0..n).collect();
            far.sort_by(|&a, &b| far_value[a].partial_cmp(&far_value[b]).expect("no NaN").then(a.cmp(&b)));
            for (slot, &j) in empty.iter().enumerate() {
                moved[j * dim..(j + 1) * dim].copy_from_slice(points.row(far[slot]));
            }
        }
        let squares: Vec<f64> = moved.iter().zip(&centers).map(|(m, c)| (m - c) * (m - c)).collect();
        let shift = np_sum(&squares);
        centers = moved;
        let new_labels = nearest_l1(x, dim, &centers, c_last, threads);
        let done = new_labels == labels || shift <= settings.tol * spread;
        labels = new_labels;
        if done {
            break;
        }
    }
    (centers, labels)
}

/// Ground metric and exact Kantorovich-Rubinstein lower-bound projections for
/// flop distributions over `m` turn meta-clusters.
struct EmdMetric {
    m: usize,
    river_dim: usize,
    /// `m × m` exact 1D-EMD ground distances between turn meta-clusters.
    dist: Vec<f64>,
    /// `m × river_dim` weighted river-equity CDF of each turn meta-cluster.
    turn_cdfs: Vec<f64>,
    /// Mean river equity of each turn meta-cluster.
    turn_means: Vec<f64>,
    /// Up to 8 evenly spaced landmark turn meta-clusters for 1-Lipschitz dual LBs.
    landmarks: Vec<usize>,
}

impl EmdMetric {
    fn new(m: usize, river_dim: usize, turn_cdfs: Vec<f64>, turn_means: Vec<f64>) -> EmdMetric {
        let mut dist = vec![0.0; m * m];
        for a in 0..m {
            let va = &turn_cdfs[a * river_dim..(a + 1) * river_dim];
            for b in (a + 1)..m {
                let vb = &turn_cdfs[b * river_dim..(b + 1) * river_dim];
                let d = l1_distance(va, vb);
                dist[a * m + b] = d;
                dist[b * m + a] = d;
            }
        }
        let num_lm = m.min(8);
        let landmarks: Vec<usize> =
            if num_lm == 1 { vec![0] } else { (0..num_lm).map(|i| i * (m - 1) / (num_lm - 1)).collect() };
        EmdMetric { m, river_dim, dist, turn_cdfs, turn_means, landmarks }
    }

    fn mean_of(&self, p: &[f64]) -> f64 {
        p.iter().zip(&self.turn_means).map(|(&w, &mu)| w * mu).sum()
    }

    fn rcdf_of(&self, p: &[f64], out: &mut [f64]) {
        out.fill(0.0);
        for (a, &w) in p.iter().enumerate() {
            if w == 0.0 {
                continue;
            }
            let va = &self.turn_cdfs[a * self.river_dim..(a + 1) * self.river_dim];
            for (dst, &v) in out.iter_mut().zip(va) {
                *dst += w * v;
            }
        }
    }

    fn dual_of(&self, p: &[f64], out: &mut [f64]) {
        for (slot, &lm) in out.iter_mut().zip(&self.landmarks) {
            let mut acc = 0.0;
            for (a, &w) in p.iter().enumerate() {
                if w != 0.0 {
                    acc += w * self.dist[a * self.m + lm];
                }
            }
            *slot = acc;
        }
    }
}

/// Precomputed lower-bound projections of a point set for [`nearest_emd_step`].
struct PointCache {
    means: Vec<f64>,
    rcdfs: Vec<f64>,
    duals: Vec<f64>,
}

impl PointCache {
    fn build(points: &[f64], metric: &EmdMetric) -> PointCache {
        let m = metric.m;
        let rdim = metric.river_dim;
        let nlm = metric.landmarks.len();
        let n = points.len() / m;
        let mut means = vec![0.0; n];
        let mut rcdfs = vec![0.0; n * rdim];
        let mut duals = vec![0.0; n * nlm];
        for i in 0..n {
            let p = &points[i * m..(i + 1) * m];
            means[i] = metric.mean_of(p);
            metric.rcdf_of(p, &mut rcdfs[i * rdim..(i + 1) * rdim]);
            metric.dual_of(p, &mut duals[i * nlm..(i + 1) * nlm]);
        }
        PointCache { means, rcdfs, duals }
    }
}

/// Half the exact EMD from each centroid to its nearest other centroid (`s[j]` in Hamerly 2010).
fn centroid_half_gaps(
    centers: &[f64],
    c_means: &[f64],
    c_rcdfs: &[f64],
    c_duals: &[f64],
    metric: &EmdMetric,
    threads: usize,
) -> Vec<f64> {
    let m = metric.m;
    let rdim = metric.river_dim;
    let nlm = metric.landmarks.len();
    let k = centers.len() / m;
    if k <= 1 {
        return vec![f64::INFINITY; k];
    }
    let mut order: Vec<usize> = (0..k).collect();
    order.sort_by(|&a, &b| c_means[a].partial_cmp(&c_means[b]).expect("no NaN").then(a.cmp(&b)));
    let mut pos_of = vec![0usize; k];
    for (pos, &j) in order.iter().enumerate() {
        pos_of[j] = pos;
    }
    let mut out = vec![0.0; k];
    parallel_chunks(&mut out, 32, threads, |start, chunk| {
        let mut scratch = EmdScratch::new(m);
        for (q, slot) in chunk.iter_mut().enumerate() {
            let i = start + q;
            let pi = &centers[i * m..(i + 1) * m];
            let pm = c_means[i];
            let pr = &c_rcdfs[i * rdim..(i + 1) * rdim];
            let pd = &c_duals[i * nlm..(i + 1) * nlm];
            let pos = pos_of[i];
            let mut best = f64::INFINITY;
            let mut check = |j: usize, best: &mut f64| {
                let cd = &c_duals[j * nlm..(j + 1) * nlm];
                for l in 0..nlm {
                    if (pd[l] - cd[l]).abs() > *best + 1e-11 {
                        return;
                    }
                }
                let cr = &c_rcdfs[j * rdim..(j + 1) * rdim];
                if l1_distance(pr, cr) > *best + 1e-11 {
                    return;
                }
                let d = emd_exact_with_scratch(pi, &centers[j * m..(j + 1) * m], &metric.dist, m, &mut scratch);
                if d < *best {
                    *best = d;
                }
            };
            let mut left = pos;
            let mut right = pos + 1;
            let mut left_done = left == 0;
            let mut right_done = right >= k;
            while !left_done || !right_done {
                let dl = if left_done { f64::INFINITY } else { (pm - c_means[order[left - 1]]).abs() };
                let dr = if right_done { f64::INFINITY } else { (c_means[order[right]] - pm).abs() };
                if dl <= dr {
                    if dl > best + 1e-11 {
                        left_done = true;
                        continue;
                    }
                    left -= 1;
                    check(order[left], &mut best);
                    if left == 0 {
                        left_done = true;
                    }
                } else {
                    if dr > best + 1e-11 {
                        right_done = true;
                        continue;
                    }
                    check(order[right], &mut best);
                    right += 1;
                    if right >= k {
                        right_done = true;
                    }
                }
            }
            *slot = 0.5 * best;
        }
    });
    out
}

/// Exact nearest-centroid assignment under `emd_exact` using Hamerly (2010)
/// triangle-inequality bounds (`upper`, `second_lb`, `s[j]`) plus exact
/// mean-equity, 1-Lipschitz landmark dual, and projected river-CDF lower bounds.
/// Produces the exact same labels as brute-force EMD (ties broken by lowest index).
#[allow(clippy::too_many_arguments)]
fn nearest_emd_step(
    points: &[f64],
    cache: &PointCache,
    centers: &[f64],
    metric: &EmdMetric,
    labels: &mut [u32],
    upper: &mut [f64],
    second_lb: &mut [f64],
    s_half: Option<&[f64]>,
    threads: usize,
) {
    let m = metric.m;
    let rdim = metric.river_dim;
    let nlm = metric.landmarks.len();
    let k = centers.len() / m;
    let mut c_means = vec![0.0; k];
    let mut c_rcdfs = vec![0.0; k * rdim];
    let mut c_duals = vec![0.0; k * nlm];
    for j in 0..k {
        let c = &centers[j * m..(j + 1) * m];
        c_means[j] = metric.mean_of(c);
        metric.rcdf_of(c, &mut c_rcdfs[j * rdim..(j + 1) * rdim]);
        metric.dual_of(c, &mut c_duals[j * nlm..(j + 1) * nlm]);
    }
    let mut order: Vec<usize> = (0..k).collect();
    order.sort_by(|&a, &b| c_means[a].partial_cmp(&c_means[b]).expect("no NaN").then(a.cmp(&b)));
    let sorted_means: Vec<f64> = order.iter().map(|&j| c_means[j]).collect();
    let n = labels.len();
    let mut state: Vec<(u32, f64, f64)> = (0..n).map(|i| (labels[i], upper[i], second_lb[i])).collect();
    parallel_chunks(&mut state, 256, threads, |start, slice| {
        let mut scratch = EmdScratch::new(m);
        for (q, entry) in slice.iter_mut().enumerate() {
            let idx = start + q;
            let p = &points[idx * m..(idx + 1) * m];
            if let Some(s) = s_half {
                let pj = entry.0 as usize;
                let bound = s[pj].max(entry.2);
                if entry.1 + 1e-11 < bound {
                    continue; // Provably stays in cluster `pj` with 0 EMD calls!
                }
                let exact_d = emd_exact_with_scratch(p, &centers[pj * m..(pj + 1) * m], &metric.dist, m, &mut scratch);
                entry.1 = exact_d;
                if exact_d + 1e-11 < bound {
                    continue; // Provably stays in cluster `pj` with 1 EMD call!
                }
            }
            let pm = cache.means[idx];
            let p_rcdf = &cache.rcdfs[idx * rdim..(idx + 1) * rdim];
            let p_dual = &cache.duals[idx * nlm..(idx + 1) * nlm];
            let pos = sorted_means.partition_point(|&mu| mu < pm);
            let init_pos = if pos == k {
                k - 1
            } else if pos == 0 || (sorted_means[pos] - pm) <= (pm - sorted_means[pos - 1]) {
                pos
            } else {
                pos - 1
            };
            let (mut best_j, mut best_d) = if s_half.is_some() {
                (entry.0 as usize, entry.1)
            } else {
                let j0 = order[init_pos];
                let d0 = emd_exact_with_scratch(p, &centers[j0 * m..(j0 + 1) * m], &metric.dist, m, &mut scratch);
                (j0, d0)
            };
            let mut second_d = f64::INFINITY;
            let mut consider = |j: usize, best_d: &mut f64, best_j: &mut usize, second_d: &mut f64| {
                if j == *best_j {
                    return;
                }
                let cd = &c_duals[j * nlm..(j + 1) * nlm];
                let mut lb = (pm - c_means[j]).abs();
                for l in 0..nlm {
                    let dl = (p_dual[l] - cd[l]).abs();
                    if dl > lb {
                        lb = dl;
                    }
                    if dl > *best_d + 1e-11 {
                        if lb < *second_d {
                            *second_d = lb;
                        }
                        return;
                    }
                }
                let cr = &c_rcdfs[j * rdim..(j + 1) * rdim];
                let lr = l1_distance(p_rcdf, cr);
                if lr > lb {
                    lb = lr;
                }
                if lr > *best_d + 1e-11 {
                    if lb < *second_d {
                        *second_d = lb;
                    }
                    return;
                }
                let d = emd_exact_with_scratch(p, &centers[j * m..(j + 1) * m], &metric.dist, m, &mut scratch);
                if d < *best_d || (d == *best_d && j < *best_j) {
                    if *best_d < *second_d {
                        *second_d = *best_d;
                    }
                    *best_d = d;
                    *best_j = j;
                } else if d < *second_d {
                    *second_d = d;
                }
            };
            if s_half.is_some() {
                consider(order[init_pos], &mut best_d, &mut best_j, &mut second_d);
            }
            let mut left = init_pos;
            let mut right = init_pos + 1;
            let mut left_done = left == 0;
            let mut right_done = right >= k;
            while !left_done || !right_done {
                let dl = if left_done { f64::INFINITY } else { (pm - sorted_means[left - 1]).abs() };
                let dr = if right_done { f64::INFINITY } else { (sorted_means[right] - pm).abs() };
                if dl <= dr {
                    if dl > best_d + 1e-11 {
                        if dl < second_d {
                            second_d = dl;
                        }
                        left_done = true;
                        continue;
                    }
                    left -= 1;
                    consider(order[left], &mut best_d, &mut best_j, &mut second_d);
                    if left == 0 {
                        left_done = true;
                    }
                } else {
                    if dr > best_d + 1e-11 {
                        if dr < second_d {
                            second_d = dr;
                        }
                        right_done = true;
                        continue;
                    }
                    let j = order[right];
                    right += 1;
                    consider(j, &mut best_d, &mut best_j, &mut second_d);
                    if right >= k {
                        right_done = true;
                    }
                }
            }
            *entry = (best_j as u32, best_d, second_d);
        }
    });
    for (i, &(l, u, sl)) in state.iter().enumerate() {
        labels[i] = l;
        upper[i] = u;
        second_lb[i] = sl;
    }
}

/// Exact nearest-centroid search under `emd_exact` (one-shot, no prior bounds).
fn nearest_emd(points: &[f64], centers: &[f64], metric: &EmdMetric, threads: usize) -> Vec<u32> {
    let n = points.len() / metric.m;
    let cache = PointCache::build(points, metric);
    let mut labels = vec![0u32; n];
    let mut upper = vec![f64::INFINITY; n];
    let mut second_lb = vec![0.0; n];
    nearest_emd_step(points, &cache, centers, metric, &mut labels, &mut upper, &mut second_lb, None, threads);
    labels
}

/// Deterministic weighted k-means under exact potential-aware EMD with
/// lower-bound-pruned k-means++ seeding and Hamerly (2010) triangle-inequality
/// Lloyd iterations.
fn kmeans_emd(
    points: Points,
    weights: &[f64],
    k: usize,
    metric: &EmdMetric,
    settings: &Settings,
    salt: u64,
    threads: usize,
) -> (Vec<f64>, Vec<u32>) {
    let mut rng = Pcg64::default_rng(&[settings.seed, salt]);
    let (n, m) = (points.len(), points.dim);
    let rdim = metric.river_dim;
    let nlm = metric.landmarks.len();
    let x = points.x;
    let cache = PointCache::build(x, metric);
    let mut centers = vec![0.0; k * m];
    let total_weight = np_sum(weights);
    let probs: Vec<f64> = weights.iter().map(|w| w / total_weight).collect();
    let pick = choice_p(&mut rng, &probs);
    centers[..m].copy_from_slice(points.row(pick));
    let mut closest = vec![f64::INFINITY; n];
    let mut c_rcdf = vec![0.0; rdim];
    let mut c_dual = vec![0.0; nlm];
    let mut update_closest = |center: &[f64], closest: &mut [f64]| {
        let cm = metric.mean_of(center);
        metric.rcdf_of(center, &mut c_rcdf);
        metric.dual_of(center, &mut c_dual);
        let c_rcdf_ref = &c_rcdf;
        let c_dual_ref = &c_dual;
        parallel_chunks(closest, 1024, threads, |start, chunk| {
            let mut scratch = EmdScratch::new(m);
            for (q, best) in chunk.iter_mut().enumerate() {
                let i = start + q;
                if (cache.means[i] - cm).abs() > *best + 1e-11 {
                    continue;
                }
                let pd = &cache.duals[i * nlm..(i + 1) * nlm];
                if (0..nlm).any(|l| (pd[l] - c_dual_ref[l]).abs() > *best + 1e-11) {
                    continue;
                }
                if l1_distance(&cache.rcdfs[i * rdim..(i + 1) * rdim], c_rcdf_ref) > *best + 1e-11 {
                    continue;
                }
                let d = emd_exact_with_scratch(points.row(i), center, &metric.dist, m, &mut scratch);
                if d < *best {
                    *best = d;
                }
            }
        });
    };
    update_closest(&centers[..m], &mut closest);
    let mut mass = vec![0.0; n];
    for j in 1..k {
        for ((slot, &w), &c) in mass.iter_mut().zip(weights).zip(&closest) {
            *slot = w * c * c;
        }
        let total = np_sum(&mass);
        let pick = if total > 0.0 {
            for slot in &mut mass {
                *slot /= total;
            }
            choice_p(&mut rng, &mass)
        } else {
            rng.bounded((n - 1) as u32) as usize
        };
        centers[j * m..(j + 1) * m].copy_from_slice(points.row(pick));
        update_closest(&centers[j * m..(j + 1) * m], &mut closest);
    }
    let spread = spread(&points, weights, total_weight);
    let mut labels = vec![0u32; n];
    let mut upper = vec![f64::INFINITY; n];
    let mut second_lb = vec![0.0; n];
    nearest_emd_step(x, &cache, &centers, metric, &mut labels, &mut upper, &mut second_lb, None, threads);
    let mut scratch = EmdScratch::new(m);
    let mut c_means = vec![0.0; k];
    let mut c_rcdfs = vec![0.0; k * rdim];
    let mut c_duals = vec![0.0; k * nlm];
    for _ in 0..settings.max_iter {
        let mut cmass = vec![0.0; k];
        for (&l, &w) in labels.iter().zip(weights) {
            cmass[l as usize] += w;
        }
        let mut moved = vec![0.0; k * m];
        for (i, (&l, &w)) in labels.iter().zip(weights).enumerate() {
            let row = &mut moved[l as usize * m..(l as usize + 1) * m];
            for (dst, &v) in row.iter_mut().zip(points.row(i)) {
                *dst += w * v;
            }
        }
        let empty: Vec<usize> = (0..k).filter(|&j| cmass[j] == 0.0).collect();
        for j in 0..k {
            if cmass[j] != 0.0 {
                for v in &mut moved[j * m..(j + 1) * m] {
                    *v /= cmass[j];
                }
            }
        }
        if !empty.is_empty() {
            let far_value: Vec<f64> = (0..n)
                .map(|i| {
                    let l = labels[i] as usize;
                    -(weights[i]
                        * emd_exact_with_scratch(
                            points.row(i),
                            &centers[l * m..(l + 1) * m],
                            &metric.dist,
                            m,
                            &mut scratch,
                        ))
                })
                .collect();
            let mut far: Vec<usize> = (0..n).collect();
            far.sort_by(|&a, &b| far_value[a].partial_cmp(&far_value[b]).expect("no NaN").then(a.cmp(&b)));
            for (slot, &j) in empty.iter().enumerate() {
                moved[j * m..(j + 1) * m].copy_from_slice(points.row(far[slot]));
            }
        }
        let squares: Vec<f64> = moved.iter().zip(&centers).map(|(a, b)| (a - b) * (a - b)).collect();
        let shift = np_sum(&squares);
        // Compute exact EMD drift of each centroid to update Hamerly bounds.
        let mut drift = vec![0.0; k];
        let mut r1 = 0.0f64;
        let mut r1_idx = 0usize;
        let mut r2 = 0.0f64;
        for j in 0..k {
            let d = emd_exact_with_scratch(
                &centers[j * m..(j + 1) * m],
                &moved[j * m..(j + 1) * m],
                &metric.dist,
                m,
                &mut scratch,
            );
            drift[j] = d;
            if d > r1 {
                r2 = r1;
                r1 = d;
                r1_idx = j;
            } else if d > r2 {
                r2 = d;
            }
        }
        centers = moved;
        for j in 0..k {
            let c = &centers[j * m..(j + 1) * m];
            c_means[j] = metric.mean_of(c);
            metric.rcdf_of(c, &mut c_rcdfs[j * rdim..(j + 1) * rdim]);
            metric.dual_of(c, &mut c_duals[j * nlm..(j + 1) * nlm]);
        }
        let s_half = centroid_half_gaps(&centers, &c_means, &c_rcdfs, &c_duals, metric, threads);
        for i in 0..n {
            let l = labels[i] as usize;
            upper[i] += drift[l];
            let sub = if l == r1_idx { r2 } else { r1 };
            second_lb[i] = (second_lb[i] - sub).max(0.0);
        }
        let prev_labels = labels.clone();
        nearest_emd_step(x, &cache, &centers, metric, &mut labels, &mut upper, &mut second_lb, Some(&s_half), threads);
        if labels == prev_labels || shift <= settings.tol * spread {
            break;
        }
    }
    (centers, labels)
}

// ---------------------------------------------------------------------------
// The build

struct Builder {
    out: PathBuf,
    settings: Settings,
    threads: usize,
    indexes: Vec<BoardIndex>,
    counts: [usize; 3],
    permuted: Vec<[u16; PAIRS]>,
    pair_masks: Vec<u64>,
    /// Every river class's equity row (the whole index, also for a limited set).
    equity: Vec<u16>,
}

impl Builder {
    fn index(&self, street: &str) -> &BoardIndex {
        &self.indexes[board_size(street) - 3]
    }

    fn count(&self, street: &str) -> usize {
        self.counts[board_size(street) - 3]
    }

    fn save_u16(&self, name: &str, shape: &[usize], values: &[u16]) -> Result<(), String> {
        write_npy_shaped(&self.out.join(name), "<u2", shape, values, |v| v.to_le_bytes())
    }

    fn boards(&mut self) -> Result<(), String> {
        self.indexes = std::thread::scope(|scope| {
            let handles: Vec<_> = (3..=5).map(|size| scope.spawn(move || BoardIndex::build(size))).collect();
            handles.into_iter().map(|h| h.join().expect("the index builds")).collect()
        });
        for street in STREETS {
            let index = self.index(street);
            let dir = &self.out;
            write_npy(&dir.join(format!("{street}_board_class.npy")), "<i4", &index.board_class, |v| v.to_le_bytes())?;
            write_npy(&dir.join(format!("{street}_board_perm.npy")), "|u1", &index.board_perm, |v| [*v])?;
            write_npy(&dir.join(format!("{street}_class_keys.npy")), "<i8", &index.class_keys, |v| v.to_le_bytes())?;
            let total = index.len();
            self.counts[board_size(street) - 3] = self.settings.limit.map_or(total, |l| total.min(l));
        }
        Ok(())
    }

    fn preflop(&self) -> Result<(), String> {
        let table: Vec<u16> = pair_cards().iter().map(|&[a, b]| preflop_class(a, b)).collect();
        write_npy(&self.out.join("preflop.npy"), "<u2", &table, |v| v.to_le_bytes())
    }

    /// Every river class's equity row, or for a limited set only the rows
    /// its classes reach (as Python's `direct_rows` computed them).
    fn river_equity(&mut self) {
        let index = &self.indexes[2];
        let needed = self.settings.limit.map(|_| self.reached());
        let positions = Positions::new();
        let mut equity = vec![INVALID; index.len() * PAIRS];
        parallel_chunks(&mut equity, CHUNK * PAIRS, self.threads, |start, rows| {
            for (i, row) in rows.chunks_mut(PAIRS).enumerate() {
                let cls = start / PAIRS + i;
                if needed.as_ref().is_none_or(|n| n[cls]) {
                    river_equity(&index.representative(cls), &positions, row);
                }
            }
        });
        self.equity = equity;
    }

    /// The river classes a limited set's classes reach.
    fn reached(&self) -> Vec<bool> {
        let river = &self.indexes[2];
        let mut needed = vec![false; river.len()];
        needed[..self.count("river")].fill(true);
        for street in ["flop", "turn"] {
            let index = self.index(street);
            for cls in 0..self.count(street) {
                let board = index.representative(cls);
                let taken = mask(&board);
                let rest: Vec<Card> = (0..52).filter(|&c| taken >> c & 1 == 0).collect();
                let mut mark = |extra: &[Card]| {
                    let mut finished: Vec<Card> = board.iter().chain(extra).copied().collect();
                    finished.sort_unstable();
                    needed[river.at(colex(&finished)).0] = true;
                };
                if board.len() == 4 {
                    rest.iter().for_each(|&c| mark(&[c]));
                } else {
                    for (i, &a) in rest.iter().enumerate() {
                        rest[i + 1..].iter().for_each(|&b| mark(&[a, b]));
                    }
                }
            }
        }
        needed
    }

    fn river(&self) -> Result<(), String> {
        let count = self.count("river");
        let orbit = self.index("river").orbit();
        let eq = &self.equity[..count * PAIRS];
        // Whole numbers of boards, so exact in any order.
        let mut weights = vec![0.0f64; EQUITY_SCALE as usize + 1];
        for (cls, row) in eq.chunks(PAIRS).enumerate() {
            for &v in row.iter().filter(|&&v| v != INVALID) {
                weights[usize::from(v)] += orbit[cls] as f64;
            }
        }
        let values: Vec<usize> = (0..weights.len()).filter(|&v| weights[v] != 0.0).collect();
        let k = self.settings.river_buckets.min(values.len());
        let x: Vec<f64> = values.iter().map(|&v| v as f64 / f64::from(EQUITY_SCALE)).collect();
        let w: Vec<f64> = values.iter().map(|&v| weights[v]).collect();
        let (centers, labels) = kmeans(Points { x: &x, dim: 1 }, &w, k, &self.settings, 3, self.threads);
        let order = renumber(&centers);
        let mut bucket_of = vec![INVALID; EQUITY_SCALE as usize + 1];
        for (&v, &l) in values.iter().zip(&labels) {
            bucket_of[v] = order[l as usize];
        }
        let table: Vec<u16> =
            eq.iter().map(|&v| if v == INVALID { INVALID } else { bucket_of[usize::from(v)] }).collect();
        self.save_u16("river.npy", &[count, PAIRS], &table)?;
        let mut sorted = centers.clone();
        sorted.sort_by(|a, b| a.partial_cmp(b).expect("no NaN"));
        let sorted: Vec<f32> = sorted.iter().map(|&c| c as f32).collect();
        write_npy(&self.out.join("river_centroids.npy"), "<f4", &sorted, |v| v.to_le_bytes())
    }

    fn histograms<T: Count>(&self, street: &str) -> Vec<T> {
        let count = self.count(street);
        let index = self.index(street);
        let mut out = vec![T::default(); count * PAIRS * BINS];
        parallel_chunks(&mut out, PAIRS * BINS, self.threads, |start, rows| {
            let cls = start / (PAIRS * BINS);
            histograms(
                &index.representative(cls),
                &self.indexes[2],
                &self.equity,
                &self.permuted,
                &self.pair_masks,
                rows,
            );
        });
        out
    }

    fn cluster<T: Count>(&self, street: &str, hist: &[T]) -> Result<(), String> {
        let count = self.count(street);
        let index = self.index(street);
        let orbit = index.orbit();
        let salt = if street == "turn" { 1 } else { 2 };
        let board_masks: Vec<u64> = (0..count).map(|c| mask(&index.representative(c))).collect();
        let valid = |cls: usize, p: usize| self.pair_masks[p] & board_masks[cls] == 0;
        let points: Vec<usize> = (0..count * PAIRS).filter(|&i| valid(i / PAIRS, i % PAIRS)).collect();
        let mut rng = Pcg64::default_rng(&[self.settings.seed, salt]);
        let chosen: Vec<usize> = if points.len() > self.settings.sample {
            let mut picked: Vec<usize> = rng
                .choice_without_replacement(points.len(), self.settings.sample)
                .into_iter()
                .map(|i| points[i])
                .collect();
            picked.sort_unstable();
            picked
        } else {
            points
        };
        let mut sample = vec![0.0; chosen.len() * FEATURES];
        for (row, &i) in sample.chunks_mut(FEATURES).zip(&chosen) {
            features(&hist[i * BINS..(i + 1) * BINS], row);
        }
        let weights: Vec<f64> = chosen.iter().map(|&i| orbit[i / PAIRS] as f64).collect();
        let k = self.settings.buckets(street).min(chosen.len());
        let (centers, _) =
            kmeans(Points { x: &sample, dim: FEATURES }, &weights, k, &self.settings, salt, self.threads);
        drop(sample);
        let means: Vec<f64> = centers
            .chunks(FEATURES)
            .map(|c| {
                let rest: Vec<f64> = c.iter().map(|v| 1.0 - v).collect();
                np_sum(&rest)
            })
            .collect();
        let order = renumber(&means);
        // Every valid hand, assigned in blocks of classes.
        let mut table = vec![INVALID; count * PAIRS];
        let block = 256 * PAIRS;
        for (b, rows) in table.chunks_mut(block).enumerate() {
            let first = b * block;
            let cells: Vec<usize> =
                (0..rows.len()).filter(|&i| valid((first + i) / PAIRS, (first + i) % PAIRS)).collect();
            let mut feats = vec![0.0; cells.len() * FEATURES];
            parallel_chunks(&mut feats, 1024 * FEATURES, self.threads, |start, out| {
                for (q, row) in out.chunks_mut(FEATURES).enumerate() {
                    let i = first + cells[start / FEATURES + q];
                    features(&hist[i * BINS..(i + 1) * BINS], row);
                }
            });
            let labels = nearest(&feats, FEATURES, &centers, self.threads);
            for (&i, &l) in cells.iter().zip(&labels) {
                rows[i] = order[l as usize];
            }
        }
        self.save_u16(&format!("{street}.npy"), &[count, PAIRS], &table)?;
        let mut inverse = vec![0usize; k];
        for (label, &o) in order.iter().enumerate() {
            inverse[usize::from(o)] = label;
        }
        let sorted: Vec<f32> =
            inverse.iter().flat_map(|&l| centers[l * FEATURES..(l + 1) * FEATURES].iter().map(|&c| c as f32)).collect();
        write_npy_shaped(&self.out.join(format!("{street}_centroids.npy")), "<f4", &[k, FEATURES], &sorted, |v| {
            v.to_le_bytes()
        })
    }

    /// Turn classes reached by the flop classes of a limited EMD set.
    fn reached_turn(&self) -> Vec<bool> {
        let turn = &self.indexes[1];
        let mut needed = vec![false; turn.len()];
        needed[..self.count("turn")].fill(true);
        let flop = &self.indexes[0];
        for cls in 0..self.count("flop") {
            let board = flop.representative(cls);
            let taken = mask(&board);
            for c in (0..52u8).filter(|&c| taken >> c & 1 == 0) {
                let mut t = [board[0], board[1], board[2], c];
                t.sort_unstable();
                needed[turn.at(colex(&t)).0] = true;
            }
        }
        needed
    }

    /// Build ordered river meta-clusters `(bucket_of, sorted_centroids)` for 1D-EMD turn clustering.
    fn river_meta_clusters(&self) -> (Vec<u8>, Vec<f64>) {
        let count = self.count("river");
        let orbit = self.index("river").orbit();
        let eq = &self.equity[..count * PAIRS];
        let mut weights = vec![0.0f64; EQUITY_SCALE as usize + 1];
        for (cls, row) in eq.chunks(PAIRS).enumerate() {
            for &v in row.iter().filter(|&&v| v != INVALID) {
                weights[usize::from(v)] += orbit[cls] as f64;
            }
        }
        let values: Vec<usize> = (0..weights.len()).filter(|&v| weights[v] != 0.0).collect();
        let m_r = self.settings.emd_river_clusters.min(values.len()).max(2);
        let x: Vec<f64> = values.iter().map(|&v| v as f64 / f64::from(EQUITY_SCALE)).collect();
        let w: Vec<f64> = values.iter().map(|&v| weights[v]).collect();
        let (centers, labels) = kmeans(Points { x: &x, dim: 1 }, &w, m_r, &self.settings, 13, self.threads);
        let order = renumber(&centers);
        let mut sorted = vec![0.0; m_r];
        for (old, &new) in order.iter().enumerate() {
            sorted[usize::from(new)] = centers[old];
        }
        // Assign every equity 0..=EQUITY_SCALE to its nearest ordered river centroid
        // (covers equities that may appear on reached-but-uncounted river classes under `--limit`).
        let mut meta_of = vec![0u8; EQUITY_SCALE as usize + 1];
        for (v, slot) in meta_of.iter_mut().enumerate() {
            let eq_val = v as f64 / f64::from(EQUITY_SCALE);
            let mut best = 0usize;
            let mut best_d = (eq_val - sorted[0]).abs();
            for (j, &c) in sorted.iter().enumerate().skip(1) {
                let d = (eq_val - c).abs();
                if d < best_d {
                    best_d = d;
                    best = j;
                }
            }
            *slot = best as u8;
        }
        // Preserve exact k-means assignments for observed river equities.
        for (&v, &l) in values.iter().zip(&labels) {
            meta_of[v] = order[l as usize] as u8;
        }
        (meta_of, sorted)
    }

    /// Turn histograms over the `m_r` ordered river meta-clusters for all needed turn classes.
    fn turn_river_meta_histograms(&self, meta_of: &[u8], m_r: usize, needed_turn: Option<&[bool]>) -> Vec<u8> {
        let turn_index = &self.indexes[1];
        let river_index = &self.indexes[2];
        let total_classes = if needed_turn.is_some() { turn_index.len() } else { self.count("turn") };
        let mut out = vec![0u8; total_classes * PAIRS * m_r];
        parallel_chunks(&mut out, PAIRS * m_r, self.threads, |start, rows| {
            let cls = start / (PAIRS * m_r);
            if needed_turn.is_some_and(|n| !n[cls]) {
                return;
            }
            let board = turn_index.representative(cls);
            let taken = mask(&board);
            let mut finished = [board[0], board[1], board[2], board[3], 0];
            for c in (0..52u8).filter(|&c| taken >> c & 1 == 0) {
                finished[4] = c;
                let mut sorted = finished;
                sorted.sort_unstable();
                let (r_cls, perm) = river_index.at(colex(&sorted));
                let eq_row = &self.equity[r_cls * PAIRS..(r_cls + 1) * PAIRS];
                let map = &self.permuted[perm];
                let blocked = taken | (1u64 << c);
                for p in 0..PAIRS {
                    if self.pair_masks[p] & blocked == 0 {
                        let b = usize::from(meta_of[usize::from(eq_row[map[p] as usize])]);
                        rows[p * m_r + b] += 1;
                    }
                }
            }
        });
        out
    }

    /// Potential-aware EMD turn & flop clustering (Ganzfried & Sandholm, 2014).
    fn build_emd_turn_and_flop(&self, seconds: &mut Vec<(String, Py)>) -> Result<(), String> {
        let mut stage = |name: &str, t: Instant| {
            seconds.push((name.into(), Py::Float((t.elapsed().as_secs_f64() * 100.0).round() / 100.0)))
        };

        // 1. Adaptive 1D river meta-clusters for exact 1D-EMD turn features.
        let t = Instant::now();
        let (river_meta_of, river_centers) = self.river_meta_clusters();
        let m_r = river_centers.len();
        let rdim = m_r - 1;
        let gaps: Vec<f64> = river_centers.windows(2).map(|w| w[1] - w[0]).collect();
        let c_last = river_centers[m_r - 1];
        let needed_turn = self.settings.limit.map(|_| self.reached_turn());
        let turn_hist = self.turn_river_meta_histograms(&river_meta_of, m_r, needed_turn.as_deref());
        stage("turn_histograms", t);

        // 2. Cluster turn hands under exact 1D EMD into both `turn_buckets` and `m_t` turn meta-clusters.
        let t = Instant::now();
        let turn_count = self.count("turn");
        let turn_index = self.index("turn");
        let turn_orbit = turn_index.orbit();
        let turn_masks: Vec<u64> = (0..turn_index.len()).map(|c| mask(&turn_index.representative(c))).collect();
        let valid_turn = |cls: usize, p: usize| self.pair_masks[p] & turn_masks[cls] == 0;
        let turn_points: Vec<usize> = (0..turn_count * PAIRS).filter(|&i| valid_turn(i / PAIRS, i % PAIRS)).collect();
        let mut rng = Pcg64::default_rng(&[self.settings.seed, 11]);
        let turn_chosen: Vec<usize> = if turn_points.len() > self.settings.sample {
            let mut picked: Vec<usize> = rng
                .choice_without_replacement(turn_points.len(), self.settings.sample)
                .into_iter()
                .map(|i| turn_points[i])
                .collect();
            picked.sort_unstable();
            picked
        } else {
            turn_points
        };
        let mut turn_sample = vec![0.0; turn_chosen.len() * rdim];
        for (row, &i) in turn_sample.chunks_mut(rdim).zip(&turn_chosen) {
            weighted_cdf_features(&turn_hist[i * m_r..(i + 1) * m_r], &gaps, row);
        }
        let turn_weights: Vec<f64> = turn_chosen.iter().map(|&i| turn_orbit[i / PAIRS] as f64).collect();
        let k_turn = self.settings.turn_buckets.min(turn_chosen.len());
        let (turn_centers, _) = kmeans_l1(
            Points { x: &turn_sample, dim: rdim },
            &turn_weights,
            k_turn,
            c_last,
            &self.settings,
            11,
            self.threads,
        );
        let turn_means: Vec<f64> = turn_centers.chunks(rdim).map(|c| weighted_cdf_mean(c, c_last)).collect();
        let turn_order = renumber(&turn_means);

        // Assign `turn.npy` (classes 0..turn_count).
        let mut turn_table = vec![INVALID; turn_count * PAIRS];
        let block = 256 * PAIRS;
        for (b, rows) in turn_table.chunks_mut(block).enumerate() {
            let first = b * block;
            let cells: Vec<usize> =
                (0..rows.len()).filter(|&i| valid_turn((first + i) / PAIRS, (first + i) % PAIRS)).collect();
            let mut feats = vec![0.0; cells.len() * rdim];
            parallel_chunks(&mut feats, 1024 * rdim, self.threads, |start, out| {
                for (q, row) in out.chunks_mut(rdim).enumerate() {
                    let i = first + cells[start / rdim + q];
                    weighted_cdf_features(&turn_hist[i * m_r..(i + 1) * m_r], &gaps, row);
                }
            });
            let labels = nearest_l1(&feats, rdim, &turn_centers, c_last, self.threads);
            for (&i, &l) in cells.iter().zip(&labels) {
                rows[i] = turn_order[l as usize];
            }
        }
        self.save_u16("turn.npy", &[turn_count, PAIRS], &turn_table)?;
        let mut turn_inv = vec![0usize; k_turn];
        for (label, &o) in turn_order.iter().enumerate() {
            turn_inv[usize::from(o)] = label;
        }
        let turn_sorted_centroids: Vec<f32> =
            turn_inv.iter().flat_map(|&l| turn_centers[l * rdim..(l + 1) * rdim].iter().map(|&c| c as f32)).collect();
        write_npy_shaped(&self.out.join("turn_centroids.npy"), "<f4", &[k_turn, rdim], &turn_sorted_centroids, |v| {
            v.to_le_bytes()
        })?;
        drop(turn_table);

        // Fit `m_t` turn meta-clusters (reusing `turn_sample` & `turn_weights`) for potential-aware flop EMD.
        let m_t = self.settings.emd_turn_clusters.min(turn_chosen.len()).max(2);
        let (meta_centers_raw, _) = kmeans_l1(
            Points { x: &turn_sample, dim: rdim },
            &turn_weights,
            m_t,
            c_last,
            &self.settings,
            14,
            self.threads,
        );
        drop(turn_sample);
        let meta_means_raw: Vec<f64> = meta_centers_raw.chunks(rdim).map(|c| weighted_cdf_mean(c, c_last)).collect();
        let meta_order = renumber(&meta_means_raw);
        let mut meta_inv = vec![0usize; m_t];
        for (old, &new) in meta_order.iter().enumerate() {
            meta_inv[usize::from(new)] = old;
        }
        let mut meta_cdfs = Vec::with_capacity(m_t * rdim);
        let mut meta_means = Vec::with_capacity(m_t);
        for &old in &meta_inv {
            meta_cdfs.extend_from_slice(&meta_centers_raw[old * rdim..(old + 1) * rdim]);
            meta_means.push(meta_means_raw[old]);
        }

        // Assign every needed turn class to its turn meta-cluster (`0..m_t`).
        let total_turn_classes = if needed_turn.is_some() { turn_index.len() } else { turn_count };
        let mut turn_meta = vec![0u8; total_turn_classes * PAIRS];
        for (b, rows) in turn_meta.chunks_mut(block).enumerate() {
            let first = b * block;
            let cells: Vec<usize> = (0..rows.len())
                .filter(|&i| {
                    let cls = (first + i) / PAIRS;
                    needed_turn.as_ref().is_none_or(|n| n[cls]) && valid_turn(cls, (first + i) % PAIRS)
                })
                .collect();
            if cells.is_empty() {
                continue;
            }
            let mut feats = vec![0.0; cells.len() * rdim];
            parallel_chunks(&mut feats, 1024 * rdim, self.threads, |start, out| {
                for (q, row) in out.chunks_mut(rdim).enumerate() {
                    let i = first + cells[start / rdim + q];
                    weighted_cdf_features(&turn_hist[i * m_r..(i + 1) * m_r], &gaps, row);
                }
            });
            let labels = nearest_l1(&feats, rdim, &meta_cdfs, c_last, self.threads);
            for (&i, &l) in cells.iter().zip(&labels) {
                rows[i] = l as u8;
            }
        }
        drop(turn_hist);
        stage("turn", t);

        // 3. Build 47-runout flop histograms over the `m_t` turn meta-clusters.
        let t = Instant::now();
        let flop_count = self.count("flop");
        let flop_index = self.index("flop");
        let flop_orbit = flop_index.orbit();
        let mut flop_hist = vec![0u8; flop_count * PAIRS * m_t];
        parallel_chunks(&mut flop_hist, PAIRS * m_t, self.threads, |start, rows| {
            let cls = start / (PAIRS * m_t);
            let board = flop_index.representative(cls);
            let taken = mask(&board);
            let mut next_board = [board[0], board[1], board[2], 0];
            for c in (0..52u8).filter(|&c| taken >> c & 1 == 0) {
                next_board[3] = c;
                let mut sorted = next_board;
                sorted.sort_unstable();
                let (t_cls, perm) = turn_index.at(colex(&sorted));
                let tm_row = &turn_meta[t_cls * PAIRS..(t_cls + 1) * PAIRS];
                let map = &self.permuted[perm];
                let blocked = taken | (1u64 << c);
                for p in 0..PAIRS {
                    if self.pair_masks[p] & blocked == 0 {
                        let m = usize::from(tm_row[map[p] as usize]);
                        rows[p * m_t + m] += 1;
                    }
                }
            }
        });
        drop(turn_meta);
        stage("flop_histograms", t);

        // 4. Cluster flop hands under exact optimal-transport EMD over `D_turn`.
        let t = Instant::now();
        let metric = EmdMetric::new(m_t, rdim, meta_cdfs, meta_means);
        let flop_masks: Vec<u64> = (0..flop_count).map(|c| mask(&flop_index.representative(c))).collect();
        let valid_flop = |cls: usize, p: usize| self.pair_masks[p] & flop_masks[cls] == 0;
        let flop_points: Vec<usize> = (0..flop_count * PAIRS).filter(|&i| valid_flop(i / PAIRS, i % PAIRS)).collect();
        let mut rng = Pcg64::default_rng(&[self.settings.seed, 12]);
        let flop_chosen: Vec<usize> = if flop_points.len() > self.settings.sample {
            let mut picked: Vec<usize> = rng
                .choice_without_replacement(flop_points.len(), self.settings.sample)
                .into_iter()
                .map(|i| flop_points[i])
                .collect();
            picked.sort_unstable();
            picked
        } else {
            flop_points
        };
        let to_probs = |hist: &[u8], out: &mut [f64]| {
            let total: u32 = hist.iter().map(|&h| u32::from(h)).sum();
            let inv = 1.0 / f64::from(total);
            for (dst, &h) in out.iter_mut().zip(hist) {
                *dst = f64::from(h) * inv;
            }
        };
        let mut flop_sample = vec![0.0; flop_chosen.len() * m_t];
        for (row, &i) in flop_sample.chunks_mut(m_t).zip(&flop_chosen) {
            to_probs(&flop_hist[i * m_t..(i + 1) * m_t], row);
        }
        let flop_weights: Vec<f64> = flop_chosen.iter().map(|&i| flop_orbit[i / PAIRS] as f64).collect();
        let k_flop = self.settings.flop_buckets.min(flop_chosen.len());
        let (flop_centers, _) = kmeans_emd(
            Points { x: &flop_sample, dim: m_t },
            &flop_weights,
            k_flop,
            &metric,
            &self.settings,
            12,
            self.threads,
        );
        drop(flop_sample);
        let flop_means: Vec<f64> = flop_centers.chunks(m_t).map(|c| metric.mean_of(c)).collect();
        let flop_order = renumber(&flop_means);

        let mut flop_table = vec![INVALID; flop_count * PAIRS];
        for (b, rows) in flop_table.chunks_mut(block).enumerate() {
            let first = b * block;
            let cells: Vec<usize> =
                (0..rows.len()).filter(|&i| valid_flop((first + i) / PAIRS, (first + i) % PAIRS)).collect();
            let mut probs = vec![0.0; cells.len() * m_t];
            parallel_chunks(&mut probs, 1024 * m_t, self.threads, |start, out| {
                for (q, row) in out.chunks_mut(m_t).enumerate() {
                    let i = first + cells[start / m_t + q];
                    to_probs(&flop_hist[i * m_t..(i + 1) * m_t], row);
                }
            });
            let labels = nearest_emd(&probs, &flop_centers, &metric, self.threads);
            for (&i, &l) in cells.iter().zip(&labels) {
                rows[i] = flop_order[l as usize];
            }
        }
        self.save_u16("flop.npy", &[flop_count, PAIRS], &flop_table)?;
        let mut flop_inv = vec![0usize; k_flop];
        for (label, &o) in flop_order.iter().enumerate() {
            flop_inv[usize::from(o)] = label;
        }
        let flop_sorted_centroids: Vec<f32> =
            flop_inv.iter().flat_map(|&l| flop_centers[l * m_t..(l + 1) * m_t].iter().map(|&c| c as f32)).collect();
        write_npy_shaped(&self.out.join("flop_centroids.npy"), "<f4", &[k_flop, m_t], &flop_sorted_centroids, |v| {
            v.to_le_bytes()
        })?;
        stage("flop", t);
        Ok(())
    }
}

/// Build a table set in `out` (which must not exist) and return its manifest.
pub fn build(out: &Path, settings: &Settings, threads: usize) -> Result<Value, String> {
    settings.check()?;
    if out.exists() {
        return Err(format!("{} already exists", out.display()));
    }
    let name = out.file_name().and_then(|n| n.to_str()).ok_or("the output needs a name")?;
    let partial = out.with_file_name(format!("{name}.partial"));
    if partial.exists() {
        fs::remove_dir_all(&partial).map_err(|e| format!("{}: {e}", partial.display()))?;
    }
    fs::create_dir_all(&partial).map_err(|e| format!("{}: {e}", partial.display()))?;
    let started = Instant::now();
    let date = crate::train::created();
    let mut b = Builder {
        out: partial.clone(),
        settings: settings.clone(),
        threads,
        indexes: Vec::new(),
        counts: [0; 3],
        permuted: permuted_pairs(),
        pair_masks: pair_cards().iter().map(|&[a, c]| 1u64 << a | 1u64 << c).collect(),
        equity: Vec::new(),
    };
    let mut seconds: Vec<(String, Py)> = Vec::new();
    let mut stage = |name: &str, t: Instant| {
        seconds.push((name.into(), Py::Float((t.elapsed().as_secs_f64() * 100.0).round() / 100.0)))
    };
    let t = Instant::now();
    b.boards()?;
    stage("boards", t);
    let t = Instant::now();
    b.preflop()?;
    stage("preflop", t);
    let t = Instant::now();
    b.river_equity();
    stage("river_equity", t);
    let t = Instant::now();
    b.river()?;
    stage("river", t);
    match settings.method {
        Method::EquityHistogram => {
            let t = Instant::now();
            let turn = b.histograms::<u8>("turn");
            stage("turn_histograms", t);
            let t = Instant::now();
            b.cluster("turn", &turn)?;
            drop(turn);
            stage("turn", t);
            let t = Instant::now();
            let flop = b.histograms::<u16>("flop");
            stage("flop_histograms", t);
            let t = Instant::now();
            b.cluster("flop", &flop)?;
            drop(flop);
            stage("flop", t);
        }
        Method::PotentialAwareEmd => {
            b.build_emd_turn_and_flop(&mut seconds)?;
        }
    }
    let classes = Py::Dict(STREETS.iter().map(|s| (s.to_string(), Py::Int(b.count(s) as i64))).collect());
    let software = crate::train::software();
    let files = file_hashes(&partial)?;
    let manifest = dict![
        ("format", FORMAT),
        ("kind", KIND),
        ("settings", settings.document()),
        ("histogram_bins", BINS as i64),
        ("equity_scale", i64::from(EQUITY_SCALE)),
        ("classes", classes),
        (
            "software",
            dict![
                ("implementation", "rust"),
                ("rivermind_core", env!("CARGO_PKG_VERSION")),
                ("rust", env!("CARGO_PKG_RUST_VERSION")),
                ("git_commit", py_of(&software["commit"])),
                ("card_code_modified", py_of(&software["dirty"])),
            ]
        ),
        (
            "build",
            dict![
                ("started", date.as_str()),
                ("machine", std::env::consts::ARCH),
                ("cpu_count", std::thread::available_parallelism().map(|n| n.get() as i64).unwrap_or(1)),
                ("threads", threads as i64),
                ("seconds", Py::Dict(seconds)),
                ("total_seconds", Py::Float((started.elapsed().as_secs_f64() * 10.0).round() / 10.0)),
            ]
        ),
        ("files", py_of(&Value::Object(files))),
    ];
    let text = manifest.dumps_indented() + "\n";
    fs::write(partial.join("manifest.json"), text).map_err(|e| format!("{}: {e}", partial.display()))?;
    fs::rename(&partial, out).map_err(|e| format!("{}: {e}", out.display()))?;
    serde_json::from_str(&manifest.dumps()).map_err(|e| e.to_string())
}

/// Board counts on the flop, turn and river: every set of 3, 4 and 5 cards.
const BOARDS: [usize; 3] = [22_100, 270_725, 2_598_960];

/// A synthetic card table set, for the trainer's tests and CI (P9.3b): the
/// real files with random buckets, the bytes the deleted Python
/// `differential synthetic-tables` wrote (P9.3c).
///
/// Every board falls into one of `classes` random classes with a random suit
/// permutation, and every hand in a class into a random one of `buckets`
/// buckets on each street after the flop. It plays nothing well; it only
/// gives a trainer something cheap to deal from. The draws are NumPy's
/// `default_rng(seed).integers(0, n, size)`, in Python's order.
pub fn write_synthetic(out: &Path, seed: u64, buckets: usize, classes: usize) -> Result<Value, String> {
    if !(1..usize::from(INVALID)).contains(&buckets) || classes < 1 {
        return Err(format!("buckets must be between 1 and {} and classes positive", INVALID - 1));
    }
    let mut rng = Pcg64::default_rng(&[seed]);
    let mut draw = |n: usize, count: usize| -> Vec<u32> { (0..count).map(|_| rng.bounded(n as u32 - 1)).collect() };
    fs::create_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    let preflop: Vec<u16> = draw(169, PAIRS).into_iter().map(|v| v as u16).collect();
    write_npy(&out.join("preflop.npy"), "<u2", &preflop, |v| v.to_le_bytes())?;
    for (street, boards) in STREETS.iter().zip(BOARDS) {
        let class: Vec<i32> = draw(classes, boards).into_iter().map(|v| v as i32).collect();
        write_npy(&out.join(format!("{street}_board_class.npy")), "<i4", &class, |v| v.to_le_bytes())?;
        let perm: Vec<u8> = draw(PERMS.len(), boards).into_iter().map(|v| v as u8).collect();
        write_npy(&out.join(format!("{street}_board_perm.npy")), "|u1", &perm, |v| [*v])?;
        let table: Vec<u16> = draw(buckets, classes * PAIRS).into_iter().map(|v| v as u16).collect();
        write_npy_shaped(&out.join(format!("{street}.npy")), "<u2", &[classes, PAIRS], &table, |v| v.to_le_bytes())?;
    }
    let files = file_hashes(out)?;
    let manifest = dict![
        ("format", FORMAT),
        ("kind", KIND),
        (
            "settings",
            dict![
                ("abstraction", "synthetic"),
                ("seed", seed as i64),
                ("limit", Py::Null),
                ("flop_buckets", buckets as i64),
                ("turn_buckets", buckets as i64),
                ("river_buckets", buckets as i64),
            ]
        ),
        ("classes", Py::Dict(Vec::new())),
        (
            "files",
            Py::Dict(
                files
                    .iter()
                    .map(|(name, e)| (
                        name.clone(),
                        dict![("sha256", py_of(&e["sha256"])), ("bytes", py_of(&e["bytes"]))]
                    ))
                    .collect()
            )
        ),
    ];
    fs::write(out.join("manifest.json"), manifest.dumps_indented() + "\n")
        .map_err(|e| format!("{}: {e}", out.display()))?;
    serde_json::from_str(&manifest.dumps()).map_err(|e| e.to_string())
}

fn py_of(v: &Value) -> Py {
    match v {
        Value::Null => Py::Null,
        Value::Bool(b) => Py::Bool(*b),
        Value::Number(n) => n.as_i64().map_or_else(|| Py::Float(n.as_f64().unwrap_or(f64::NAN)), Py::Int),
        Value::String(s) => Py::Str(s.clone()),
        Value::Array(a) => Py::List(a.iter().map(py_of).collect()),
        Value::Object(m) => Py::Dict(m.iter().map(|(k, v)| (k.clone(), py_of(v))).collect()),
    }
}

/// Names of files that are missing, extra or differ from the manifest's SHA-256s.
pub fn verify(dir: &Path) -> Result<Vec<String>, String> {
    let file = dir.join("manifest.json");
    let text = fs::read_to_string(&file).map_err(|e| format!("{}: {e}", file.display()))?;
    let manifest: Value = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    if manifest["kind"] != KIND || manifest["format"] != FORMAT {
        return Err(format!("{} is not a format {FORMAT} card table set", dir.display()));
    }
    let expected = manifest["files"].as_object().ok_or(format!("{} lists no files", file.display()))?;
    let found = file_hashes(dir)?;
    let names: HashSet<&String> = expected.keys().chain(found.keys()).collect();
    let mut bad: Vec<String> = names
        .into_iter()
        .filter(|n| expected.get(*n).map(|e| &e["sha256"]) != found.get(*n).map(|e| &e["sha256"]))
        .cloned()
        .collect();
    bad.sort();
    Ok(bad)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::cards;

    #[test]
    fn class_counts_match_burnside() {
        // Suit-isomorphism classes of 3-, 4- and 5-card boards.
        for (size, classes) in [(3, 1755), (4, 16_432), (5, 134_459)] {
            let index = BoardIndex::build(size);
            assert_eq!(index.len(), classes);
            assert_eq!(index.orbit().iter().sum::<i64>() as u64, comb(52, size as u64));
            // Every board maps onto its class's representative.
            for rank in (0..index.board_class.len()).step_by(997) {
                let (cls, perm) = index.at(rank);
                let mut board: Vec<Card> = Vec::with_capacity(size);
                let mut r = rank;
                for i in (1..=size).rev() {
                    let mut c = i - 1;
                    while comb(c as u64 + 1, i as u64) as usize <= r {
                        c += 1;
                    }
                    r -= comb(c as u64, i as u64) as usize;
                    board.push(c as Card);
                }
                let mut mapped: Vec<Card> = board.iter().map(|&c| crate::iso::permute_card(c, perm)).collect();
                mapped.sort_unstable();
                assert_eq!(mapped, index.representative(cls));
            }
        }
    }

    #[test]
    fn river_equity_matches_brute_force() {
        let positions = Positions::new();
        let mut row = vec![0u16; PAIRS];
        for board in ["2c7d9hJsKs", "AsKsQsJsTs", "2c2d2h3c3d", "5h6h7h8c9d"] {
            let board = cards(board).unwrap();
            let mut sorted = board.clone();
            sorted.sort_unstable();
            river_equity(&sorted, &positions, &mut row);
            let pairs = pair_cards();
            for p in (0..PAIRS).step_by(7) {
                let [a, b] = pairs[p];
                if mask(&board) & (1 << a | 1 << b) != 0 {
                    assert_eq!(row[p], INVALID);
                } else {
                    assert_eq!(u32::from(row[p]), river_equity_brute([a, b], &board), "pair {p}");
                }
            }
        }
    }

    #[test]
    fn the_synthetic_set_is_the_one_pythons_trainer_was_recorded_on() {
        // trainer-digests.json names the set Python's deleted trainer ran on by
        // its files' hashes; `write_synthetic` must write those files (P9.3c).
        let dir = std::env::temp_dir().join(format!("rivermind-synthetic-tables-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        write_synthetic(&dir, 0, 40, 7).unwrap();
        let id = crate::train::table_set_id(&dir).unwrap();
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(crate::train::recorded()["tables"][&id], "synthetic-0");
    }

    #[test]
    fn preflop_classes_are_169() {
        let classes: HashSet<u16> = pair_cards().iter().map(|&[a, b]| preflop_class(a, b)).collect();
        assert_eq!(classes.len(), 169);
    }

    #[test]
    fn renumbering_orders_by_mean_then_label() {
        assert_eq!(renumber(&[0.5, 0.1, 0.5, 0.0]), [2, 1, 3, 0]);
    }

    #[test]
    fn river_equity_ties_and_nuts() {
        let positions = Positions::new();
        let mut row = vec![0u16; PAIRS];
        // A royal flush on the board: every hand ties every other.
        river_equity(&sorted("AsKsQsJsTs"), &positions, &mut row);
        let valid: Vec<u16> = row.iter().copied().filter(|&v| v != INVALID).collect();
        assert_eq!(valid.len(), 1081);
        assert!(valid.iter().all(|&v| u32::from(v) == EQUITY_SCALE / 2));
        // Quads with the case card beat everything else.
        river_equity(&sorted("AsAhAd7c2h"), &positions, &mut row);
        let ac3d = cards("Ac3d").unwrap();
        assert_eq!(u32::from(row[pair_index(ac3d[0], ac3d[1])]), EQUITY_SCALE);
    }

    fn sorted(text: &str) -> Vec<Card> {
        let mut c = cards(text).unwrap();
        c.sort_unstable();
        c
    }

    #[test]
    fn a_hand_reads_the_same_equity_from_its_class_row_and_histograms_count_every_runout() {
        let river = BoardIndex::build(5);
        let permuted = permuted_pairs();
        let positions = Positions::new();
        let equity_of = |board: &[Card]| {
            let mut row = vec![0u16; PAIRS];
            let mut b = board.to_vec();
            b.sort_unstable();
            river_equity(&b, &positions, &mut row);
            row
        };
        for (board, hole) in [("Qc8h3d2s9c", "AhKd"), ("7s7d7h2c2d", "7c3s"), ("Ts9s8s2h3d", "As5s")] {
            let board = sorted(board);
            let hole = cards(hole).unwrap();
            let (cls, g) = river.at(colex(&board));
            let p = pair_index(hole[0], hole[1]);
            assert_eq!(equity_of(&river.representative(cls))[permuted[g][p] as usize], equity_of(&board)[p]);
        }
        // The turn's histogram from every river class row.
        let turn = sorted("Ah9d4c4s");
        let mut needed: HashSet<usize> = HashSet::new();
        for c in (0..52).filter(|c| !turn.contains(c)) {
            let mut f: Vec<Card> = turn.iter().copied().chain([c]).collect();
            f.sort_unstable();
            needed.insert(river.at(colex(&f)).0);
        }
        let mut equity = vec![INVALID; river.len() * PAIRS];
        for &cls in &needed {
            river_equity(&river.representative(cls), &positions, &mut equity[cls * PAIRS..(cls + 1) * PAIRS]);
        }
        let masks: Vec<u64> = pair_cards().iter().map(|&[a, b]| 1u64 << a | 1u64 << b).collect();
        let mut found = vec![0u8; PAIRS * BINS];
        histograms(&turn, &river, &equity, &permuted, &masks, &mut found);
        for hole in ["KhQh", "4d4h", "2c3c", "Ad9s"] {
            let hole = cards(hole).unwrap();
            let mut expected = [0u8; BINS];
            for c in (0..52).filter(|c| !turn.contains(c) && !hole.contains(c)) {
                let board: Vec<Card> = turn.iter().copied().chain([c]).collect();
                expected[equity_bin(equity_of(&board)[pair_index(hole[0], hole[1])])] += 1;
            }
            let p = pair_index(hole[0], hole[1]);
            assert_eq!(found[p * BINS..(p + 1) * BINS], expected);
            assert_eq!(expected.iter().map(|&v| usize::from(v)).sum::<usize>(), 46);
        }
        let collides = cards("AhKc").unwrap();
        let p = pair_index(collides[0], collides[1]);
        assert!(found[p * BINS..(p + 1) * BINS].iter().all(|&v| v == 0));
    }

    #[test]
    fn kmeans_is_seeded_and_buckets_follow_the_mean() {
        // Three clusters around 0.9, 0.1 and 0.5, 200 points each, with whole-number weights.
        let mut rng = Pcg64::default_rng(&[7]);
        let mut x = Vec::new();
        for m in [0.9, 0.1, 0.5] {
            for _ in 0..400 {
                x.push(m + (rng.random() - 0.5) * 0.1);
            }
        }
        let weights: Vec<f64> = (0..600).map(|_| f64::from(rng.bounded(23) + 1)).collect();
        let settings = Settings { seed: 4, ..Settings::default() };
        let one = kmeans(Points { x: &x, dim: 2 }, &weights, 3, &settings, 1, 3);
        let two = kmeans(Points { x: &x, dim: 2 }, &weights, 3, &settings, 1, 1);
        assert_eq!(one, two);
        let means: Vec<f64> = one.0.chunks(2).map(|c| c[0]).collect();
        let order = renumber(&means);
        let bucket = |i: usize| order[one.1[i] as usize];
        assert_eq!((bucket(250), bucket(0), bucket(450)), (0, 2, 1));
    }

    /// The SHA-256s of the set Python's `tables build --limit 3 --sample 2000
    /// --flop_buckets 6 --turn_buckets 6 --river_buckets 12` wrote (NumPy
    /// 2.5.5 on Accelerate, 2026-12-01), before the builder moved here.
    const PYTHON_LIMITED: [(&str, &str); 7] = [
        ("flop.npy", "c8302fdeefb00eadf844afdae782b339c71d3dbb84e7c05d8737103347179b8c"),
        ("flop_centroids.npy", "75a0d18d3d03937e9830b4720bc4347c5037fe660a8c4406539b6764264f932c"),
        ("preflop.npy", "a0a6e5edcc3d3a55fb6acff95b5dbe38615f9687cf56b4d5ca3a6b7f8d8304c9"),
        ("river.npy", "1b2e708464394fd598455705bc2f2f3cb9b56cd413c55817663b3877b46af202"),
        ("river_centroids.npy", "53c692fdd5746c840a62e6d070418e2346642ff1a4405a900e9bdb2cafa8018b"),
        ("turn.npy", "991229f1c227e005b8fa4ccd58cc6f7e921eb8e24b508b782c969f8890683b97"),
        ("turn_centroids.npy", "b6510a5454f3cf17a8d36e309a099aaa05163e141a4d36db0e6f604c00e55a20"),
    ];

    #[test]
    fn a_limited_set_builds_as_python_did_verifies_and_looks_up() {
        let dir = std::env::temp_dir().join(format!("rivermind-tables-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let settings = Settings {
            flop_buckets: 6,
            turn_buckets: 6,
            river_buckets: 12,
            sample: 2000,
            limit: Some(3),
            ..Settings::default()
        };
        let out = dir.join("set");
        let manifest = build(&out, &settings, 4).unwrap();
        for (name, sha) in PYTHON_LIMITED {
            assert_eq!(manifest["files"][name]["sha256"], sha, "{name}");
        }
        assert_eq!(manifest["classes"], serde_json::json!({"flop": 3, "turn": 3, "river": 3}));
        assert_eq!(manifest["settings"]["limit"], 3);
        assert!(!dir.join("set.partial").exists());
        let again = build(&dir.join("again"), &settings, 1).unwrap();
        assert_eq!(manifest["files"], again["files"], "whatever the threads");
        assert!(verify(&out).unwrap().is_empty());
        let tables = crate::bundle::BundleTables::open_table_set(&out).unwrap();
        let aa = cards("AsAh").unwrap();
        assert_eq!(tables.bucket([aa[0], aa[1]], &[]).unwrap(), 168);
        // A damaged or extra file is caught, and an existing set is never overwritten.
        let turn = out.join("turn.npy");
        let mut data = fs::read(&turn).unwrap();
        *data.last_mut().unwrap() ^= 1;
        fs::write(&turn, data).unwrap();
        fs::write(out.join("stray.npy"), b"x").unwrap();
        assert_eq!(verify(&out).unwrap(), ["stray.npy", "turn.npy"]);
        assert!(build(&out, &Settings { limit: Some(1), ..Settings::default() }, 1).unwrap_err().contains("exists"));
        for bad in [
            Settings { flop_buckets: 0, ..Settings::default() },
            Settings { river_buckets: 70_000, ..Settings::default() },
            Settings { sample: 0, ..Settings::default() },
            Settings { limit: Some(0), ..Settings::default() },
        ] {
            assert!(build(&dir.join("never"), &bad, 1).is_err());
        }
        assert!(!dir.join("never").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn emd_exact_matches_1d_cdf_and_satisfies_metric_axioms() {
        // 1. On a 1D ground metric D[a][b] = |c_a - c_b|, exact optimal transport equals 1D weighted CDF L1.
        let m = 8usize;
        let centers = [0.02f64, 0.12, 0.27, 0.41, 0.55, 0.72, 0.88, 0.99];
        let mut dist1d = vec![0.0; m * m];
        for a in 0..m {
            for b in 0..m {
                dist1d[a * m + b] = (centers[a] - centers[b]).abs();
            }
        }
        let gaps: Vec<f64> = centers.windows(2).map(|w| w[1] - w[0]).collect();
        let mut rng = Pcg64::default_rng(&[42]);
        let mut random_dist = |len: usize| -> Vec<f64> {
            let raw: Vec<f64> = (0..len).map(|_| rng.random().powi(2)).collect();
            let s: f64 = raw.iter().sum();
            raw.into_iter().map(|v| v / s).collect()
        };
        let cdf_1d = |p: &[f64]| -> Vec<f64> {
            let mut cum = 0.0;
            gaps.iter()
                .enumerate()
                .map(|(i, &g)| {
                    cum += p[i];
                    g * cum
                })
                .collect()
        };
        for _ in 0..50 {
            let p = random_dist(m);
            let q = random_dist(m);
            let exact = emd_exact(&p, &q, &dist1d, m);
            let cdf = l1_distance(&cdf_1d(&p), &cdf_1d(&q));
            assert!((exact - cdf).abs() < 1e-11, "exact={exact} cdf={cdf}");
        }

        // 2. General non-1D L1 metric on 10-D weighted CDFs: identity, symmetry, triangle inequality & exact LBs.
        let rdim = 10usize;
        let mut turn_cdfs = Vec::with_capacity(m * rdim);
        let mut turn_means = Vec::with_capacity(m);
        for _ in 0..m {
            let p = random_dist(rdim + 1);
            let mut cum = 0.0;
            let mut sum = 0.0;
            for &val in &p[..rdim] {
                cum += val;
                let w = 0.1 * cum;
                turn_cdfs.push(w);
                sum += w;
            }
            turn_means.push(1.0 - sum);
        }
        let metric = EmdMetric::new(m, rdim, turn_cdfs, turn_means);
        let mut rcdf_p = vec![0.0; rdim];
        let mut rcdf_q = vec![0.0; rdim];
        let mut dual_p = vec![0.0; metric.landmarks.len()];
        let mut dual_q = vec![0.0; metric.landmarks.len()];
        for _ in 0..40 {
            let p = random_dist(m);
            let q = random_dist(m);
            let r = random_dist(m);
            assert!(emd_exact(&p, &p, &metric.dist, m) < 1e-12);
            let dpq = emd_exact(&p, &q, &metric.dist, m);
            let dqp = emd_exact(&q, &p, &metric.dist, m);
            let dpr = emd_exact(&p, &r, &metric.dist, m);
            let drq = emd_exact(&r, &q, &metric.dist, m);
            assert!((dpq - dqp).abs() < 1e-11, "symmetry: {dpq} vs {dqp}");
            assert!(dpq <= dpr + drq + 1e-11, "triangle: {dpq} > {dpr} + {drq}");
            // Verify all three pruning lower bounds are strictly <= exact EMD.
            let lb_mean = (metric.mean_of(&p) - metric.mean_of(&q)).abs();
            metric.rcdf_of(&p, &mut rcdf_p);
            metric.rcdf_of(&q, &mut rcdf_q);
            let lb_river = l1_distance(&rcdf_p, &rcdf_q);
            metric.dual_of(&p, &mut dual_p);
            metric.dual_of(&q, &mut dual_q);
            let lb_dual = dual_p.iter().zip(&dual_q).map(|(a, b)| (a - b).abs()).fold(0.0f64, f64::max);
            assert!(lb_mean <= dpq + 1e-11, "mean LB violated: {lb_mean} > {dpq}");
            assert!(lb_river <= dpq + 1e-11, "river LB violated: {lb_river} > {dpq}");
            assert!(lb_dual <= dpq + 1e-11, "dual LB violated: {lb_dual} > {dpq}");
        }
    }

    #[test]
    fn nearest_emd_pruned_matches_brute_force_exactly() {
        let (m, rdim, n, k) = (12usize, 8usize, 150usize, 24usize);
        let mut rng = Pcg64::default_rng(&[77]);
        let mut random_dist = |len: usize| -> Vec<f64> {
            let raw: Vec<f64> = (0..len).map(|_| rng.random().powi(2)).collect();
            let s: f64 = raw.iter().sum();
            raw.into_iter().map(|v| v / s).collect()
        };
        let mut turn_cdfs = Vec::with_capacity(m * rdim);
        let mut turn_means = Vec::with_capacity(m);
        for _ in 0..m {
            let p = random_dist(rdim + 1);
            let mut cum = 0.0;
            let mut sum = 0.0;
            for &val in &p[..rdim] {
                cum += val;
                let w = (1.0 / rdim as f64) * cum;
                turn_cdfs.push(w);
                sum += w;
            }
            turn_means.push(1.0 - sum);
        }
        let metric = EmdMetric::new(m, rdim, turn_cdfs, turn_means);
        let mut points = Vec::with_capacity(n * m);
        for _ in 0..n {
            points.extend(random_dist(m));
        }
        let mut centers = Vec::with_capacity(k * m);
        for _ in 0..k {
            centers.extend(random_dist(m));
        }
        let pruned_1 = nearest_emd(&points, &centers, &metric, 1);
        let pruned_3 = nearest_emd(&points, &centers, &metric, 3);
        assert_eq!(pruned_1, pruned_3, "thread-count invariance");
        // Verify full Hamerly-accelerated kmeans_emd matches thread=1 and thread=3 identically.
        let weights = vec![1.0; n];
        let cfg = Settings { max_iter: 12, tol: 0.0, ..Settings::default() };
        let km1 = kmeans_emd(Points { x: &points, dim: m }, &weights, k, &metric, &cfg, 9, 1);
        let km3 = kmeans_emd(Points { x: &points, dim: m }, &weights, k, &metric, &cfg, 9, 3);
        assert_eq!(km1, km3, "Hamerly kmeans_emd must be bit-identical across thread counts");
        // And every final label in km1 must equal brute-force nearest centroid of km1.0!
        for i in 0..n {
            let p = &points[i * m..(i + 1) * m];
            let mut best_j = 0usize;
            let mut best_d = f64::INFINITY;
            for j in 0..k {
                let d = emd_exact(p, &km1.0[j * m..(j + 1) * m], &metric.dist, m);
                if d < best_d || (d == best_d && j < best_j) {
                    best_d = d;
                    best_j = j;
                }
            }
            assert_eq!(km1.1[i] as usize, best_j, "Hamerly final label for point {i} differs from brute force");
        }
        for i in 0..n {
            let p = &points[i * m..(i + 1) * m];
            let mut best_j = 0usize;
            let mut best_d = f64::INFINITY;
            for j in 0..k {
                let d = emd_exact(p, &centers[j * m..(j + 1) * m], &metric.dist, m);
                if d < best_d || (d == best_d && j < best_j) {
                    best_d = d;
                    best_j = j;
                }
            }
            assert_eq!(pruned_1[i] as usize, best_j, "point {i} pruned label differs from brute force");
        }
    }

    #[test]
    fn potential_aware_emd_separates_draw_from_static_hand_with_same_mean_equity() {
        // Three turn meta-clusters: 0 = brick (0.10 eq), 1 = static mid pair (0.45 eq), 2 = hit nut draw (0.80 eq).
        let centers = [0.10, 0.45, 0.80];
        let gaps = [0.35, 0.35];
        let make_cdf = |h: [f64; 3]| -> [f64; 2] { [gaps[0] * h[0], gaps[1] * (h[0] + h[1])] };
        let c0 = make_cdf([1.0, 0.0, 0.0]);
        let c1 = make_cdf([0.0, 1.0, 0.0]);
        let c2 = make_cdf([0.0, 0.0, 1.0]);
        let metric = EmdMetric::new(3, 2, [c0, c1, c2].concat(), centers.to_vec());
        // Static hand: 100% stays in cluster 1 (mean 0.45). Draw: 50% bricks to 0.10, 50% hits 0.80 (mean 0.45).
        let static_hand = [0.0, 1.0, 0.0];
        let draw_hand = [0.5, 0.0, 0.5];
        assert!((metric.mean_of(&static_hand) - metric.mean_of(&draw_hand)).abs() < 1e-12);
        let d = emd_exact(&static_hand, &draw_hand, &metric.dist, 3);
        assert!((d - 0.35).abs() < 1e-12, "expected exact EMD 0.35 between draw and static pair, got {d}");
    }

    #[test]
    fn potential_aware_emd_table_set_builds_deterministically_and_loads_in_bundle_tables() {
        let dir = std::env::temp_dir().join(format!("rivermind-emd-tables-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let settings = Settings {
            abstraction: "hu-m2-emd-test".into(),
            flop_buckets: 8,
            turn_buckets: 8,
            river_buckets: 12,
            sample: 1500,
            max_iter: 40,
            limit: Some(3),
            method: Method::PotentialAwareEmd,
            emd_river_clusters: 10,
            emd_turn_clusters: 8,
            ..Settings::default()
        };
        let out_a = dir.join("emd-t3");
        let out_b = dir.join("emd-t1");
        let m_a = build(&out_a, &settings, 3).unwrap();
        let m_b = build(&out_b, &settings, 1).unwrap();
        assert_eq!(m_a["settings"]["method"], "emd");
        assert_eq!(m_a["files"], m_b["files"], "EMD tables must be byte-identical across thread counts");
        assert!(verify(&out_a).unwrap().is_empty());
        let tables = crate::bundle::BundleTables::open_table_set(&out_a).unwrap();
        let aa = cards("AsAh").unwrap();
        assert_eq!(tables.bucket([aa[0], aa[1]], &[]).unwrap(), 168);
        // Look up a valid flop, turn and river hand from class 0.
        let flop0 = BoardIndex::build(3).representative(0);
        let free: Vec<Card> = (0..52u8).filter(|c| !flop0.contains(c)).take(2).collect();
        let b = tables.bucket([free[0], free[1]], &flop0).unwrap();
        assert!(usize::from(b) < 8);
        fs::remove_dir_all(&dir).unwrap();
    }
}
