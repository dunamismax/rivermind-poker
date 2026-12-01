//! External-sampling MCCFR over a chunk of iterations, in Rust (P9.3b): the
//! heads-up walk of `run_chunk` in `rivermind/bots/blueprint/mccfr.py`, made
//! to compute exactly what Python computes.
//!
//! A chunk starts from one snapshot of the regrets and returns its changes:
//! the regret changes of each info set the traverser updated, rounded to whole
//! chips (ties to even, as `np.rint`), and the average-strategy sums the
//! opponent's visits added, each list in the order its info sets were first
//! changed, as Python's dictionaries keep them. Everything random comes from
//! NumPy's generator seeded with `[seed, chunk index]` (`nprandom`): the depth
//! classes, then the deals, then the seed of a CPython generator
//! (`pyrandom`) that draws the pruning coins and every sampled action, in
//! Python's order. Every sum is taken in Python's order in `f64`, so the
//! changes are the same bytes; `chunk-parity` checks them on a real game.
//!
//! The game comes from `Game.training_document` (Python compiles the trees),
//! and the cards from a card table set's `.npy` files.

use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};
use std::path::Path;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::bundle::{BundleError, BundleTables, Mapped};
use crate::evaluator::evaluate;
use crate::nprandom::Pcg64;
use crate::parity::hex;
use crate::pyrandom::PythonRandom;

pub const GAME_KIND: &str = "rivermind-training-game";
const BOARD_CARDS: [usize; 4] = [0, 3, 4, 5];

#[derive(Deserialize)]
struct TreeDoc {
    depth: i64,
    sha256: String,
    width: [usize; 4],
    player: Vec<u8>,
    street: Vec<u8>,
    offset: Vec<u32>,
    child_start: Vec<u32>,
    children: Vec<i32>,
    terminal_fold: Vec<bool>,
    terminal_value: Vec<i64>,
}

#[derive(Deserialize)]
struct GameDoc {
    format: i64,
    kind: String,
    abstraction: String,
    buckets: [usize; 4],
    size: usize,
    base: Vec<[usize; 4]>,
    depth_weights: Vec<f64>,
    trees: Vec<TreeDoc>,
    #[serde(default)]
    depths: Option<Vec<i64>>,
    #[serde(default)]
    describe: Option<serde_json::Value>,
    #[serde(default)]
    cards: Option<serde_json::Value>,
    #[serde(default)]
    engine: Option<serde_json::Value>,
}

/// A heads-up betting tree, as the walk reads it.
pub struct TrainingTree {
    pub depth: i64,
    pub sha256: String,
    pub width: [usize; 4],
    pub player: Vec<u8>,
    pub street: Vec<u8>,
    pub offset: Vec<u32>,
    /// Node `v`'s children are `children[child_start[v]..child_start[v + 1]]`; a negative child `~t` is terminal `t`.
    pub child_start: Vec<u32>,
    pub children: Vec<i32>,
    pub terminal_fold: Vec<bool>,
    /// The button's winnings at a fold, or what a showdown's outcome (+1, 0, −1) multiplies.
    pub terminal_value: Vec<f64>,
}

impl TrainingTree {
    fn children_of(&self, v: usize) -> &[i32] {
        &self.children[self.child_start[v] as usize..self.child_start[v + 1] as usize]
    }
}

/// The trained game: trees, buckets and the layout of the flat regret and strategy arrays (`Game`).
pub struct TrainingGame {
    pub abstraction: String,
    pub buckets: [usize; 4],
    pub size: usize,
    pub base: Vec<[usize; 4]>,
    pub depth_weights: Vec<f64>,
    pub trees: Vec<TrainingTree>,
    /// What a checkpoint's manifest records, as `train.training_game` wrote it:
    /// the depth classes, `Game.describe()`, the dealer's description and the
    /// engine that compiled the trees.
    pub depths: Vec<i64>,
    pub describe: serde_json::Value,
    pub cards: serde_json::Value,
    pub engine: serde_json::Value,
}

impl TrainingGame {
    pub fn read(path: &Path) -> Result<TrainingGame, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let doc: GameDoc = serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        if doc.kind != GAME_KIND || doc.format != 1 {
            return Err(format!("{} is not a format 1 training game", path.display()));
        }
        if doc.trees.is_empty() || doc.base.len() != doc.trees.len() || doc.depth_weights.len() != doc.trees.len() {
            return Err("the game's trees, base and depth weights differ in number".into());
        }
        let mut trees = Vec::new();
        for (d, t) in doc.trees.into_iter().enumerate() {
            let n = t.player.len();
            let terminals = t.terminal_value.len();
            if t.street.len() != n
                || t.offset.len() != n
                || t.child_start.len() != n + 1
                || t.terminal_fold.len() != terminals
            {
                return Err(format!("tree {d}'s columns differ in length"));
            }
            if t.child_start[n] as usize != t.children.len() || t.child_start.windows(2).any(|w| w[1] <= w[0]) {
                return Err(format!("tree {d}'s children are not one or more a node"));
            }
            let child_ok = |c: i32| if c >= 0 { (c as usize) < n } else { ((!c) as usize) < terminals };
            if !t.children.iter().all(|&c| child_ok(c))
                || t.player.iter().any(|&p| p > 1)
                || t.street.iter().any(|&s| s > 3)
            {
                return Err(format!("tree {d} points outside itself, or is not heads-up"));
            }
            for v in 0..n {
                let s = t.street[v] as usize;
                let na = (t.child_start[v + 1] - t.child_start[v]) as usize;
                if t.offset[v] as usize + na > t.width[s] {
                    return Err(format!("tree {d}'s node {v} lies outside its street's width"));
                }
            }
            for s in 0..4 {
                let end = doc.base[d][s] + t.width[s] * doc.buckets[s];
                if end > doc.size {
                    return Err(format!("tree {d}'s street {s} lies outside the arrays"));
                }
            }
            trees.push(TrainingTree {
                depth: t.depth,
                sha256: t.sha256,
                width: t.width,
                player: t.player,
                street: t.street,
                offset: t.offset,
                child_start: t.child_start,
                children: t.children,
                terminal_fold: t.terminal_fold,
                terminal_value: t.terminal_value.into_iter().map(|v| v as f64).collect(),
            });
        }
        Ok(TrainingGame {
            abstraction: doc.abstraction,
            buckets: doc.buckets,
            size: doc.size,
            base: doc.base,
            depth_weights: doc.depth_weights,
            depths: doc.depths.unwrap_or_else(|| trees.iter().map(|t| t.depth).collect()),
            trees,
            describe: doc.describe.unwrap_or(serde_json::Value::Null),
            cards: doc.cards.unwrap_or(serde_json::Value::Null),
            engine: doc.engine.unwrap_or(serde_json::Value::Null),
        })
    }
}

/// An `int32` array of regrets in a `.npy` file, mapped read-only.
pub struct Regrets {
    mapped: Mapped,
    len: usize,
}

impl Regrets {
    pub fn open(path: &Path) -> Result<Regrets, BundleError> {
        let (mapped, descr, shape) = Mapped::open_npy(path)?;
        if descr != "<i4" || shape.len() != 1 {
            return Err(BundleError(format!("{} is not a flat int32 array", path.display())));
        }
        if mapped.bytes().len() < 4 * shape[0] || mapped.bytes().as_ptr().align_offset(4) != 0 {
            return Err(BundleError(format!("{} is short or misaligned", path.display())));
        }
        Ok(Regrets { mapped, len: shape[0] })
    }

    pub fn as_slice(&self) -> &[i32] {
        const { assert!(cfg!(target_endian = "little"), "the regrets are little-endian") };
        // Safety: the bytes are mapped for the life of `self`, aligned to 4
        // (checked in `open`) and hold `len` little-endian int32 values.
        unsafe { std::slice::from_raw_parts(self.mapped.bytes().as_ptr().cast::<i32>(), self.len) }
    }
}

/// Deals two hands and a board per iteration and buckets them, as `CardDealer.deal` does.
pub struct CardDealer {
    pub tables: BundleTables,
}

/// One iteration's deal: the buckets of seat 0 then seat 1, street by street, and the showdown's outcome for seat 0.
#[derive(Clone, Copy)]
pub struct Deal {
    pub buckets: [usize; 8],
    pub outcome: i64,
}

impl CardDealer {
    pub fn open(tables: &Path) -> Result<CardDealer, BundleError> {
        Ok(CardDealer { tables: BundleTables::open_table_set(tables)? })
    }

    /// `n` deals from `rng`: each a row of 52 doubles whose order (`argsort`) is the deck.
    ///
    /// NumPy's sort does not say how it orders equal doubles; two equal
    /// draws among a row's 52 have a chance near 10^-13, and are ordered by
    /// card here.
    pub fn deal(&self, rng: &mut Pcg64, n: usize) -> Result<Vec<Deal>, BundleError> {
        let mut deals = Vec::with_capacity(n);
        let mut keys = [(0.0f64, 0u8); 52];
        for _ in 0..n {
            for (c, key) in keys.iter_mut().enumerate() {
                *key = (rng.random(), c as u8);
            }
            keys.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let cards: [u8; 9] = std::array::from_fn(|i| keys[i].1);
            let board = &cards[4..9];
            let mut buckets = [0usize; 8];
            for seat in 0..2 {
                let hole = [cards[2 * seat], cards[2 * seat + 1]];
                for (s, &size) in BOARD_CARDS.iter().enumerate() {
                    buckets[4 * seat + s] = self.tables.bucket(hole, &board[..size])? as usize;
                }
            }
            let r0 = evaluate(&[cards[0], cards[1], board[0], board[1], board[2], board[3], board[4]]);
            let r1 = evaluate(&[cards[2], cards[3], board[0], board[1], board[2], board[3], board[4]]);
            let outcome = (r0 < r1) as i64 - (r0 > r1) as i64; // lower ranks are better
            deals.push(Deal { buckets, outcome });
        }
        Ok(deals)
    }
}

/// A run of iterations from one snapshot of the regrets (`mccfr.Chunk`).
#[derive(Clone, Copy, Debug)]
pub struct Chunk {
    pub index: u64,
    /// The global number of the chunk's first iteration.
    pub first: u64,
    pub size: usize,
    pub seed: u64,
    pub prune_after: u64,
    pub prune_probability: f64,
    pub prune_threshold: i64,
}

/// A chunk's changes (`mccfr.ChunkResult`), each list in the order its info sets were first changed.
pub struct ChunkResult {
    pub index: u64,
    pub regret_slots: Vec<i64>,
    /// Rounded to whole chips, so adding them is exact in any order.
    pub regret_deltas: Vec<i64>,
    pub strategy_slots: Vec<i64>,
    pub strategy_deltas: Vec<f64>,
    /// Decision nodes visited.
    pub nodes: u64,
}

impl ChunkResult {
    /// SHA-256s of the four lists' little-endian bytes, as `differential chunks` prints them.
    pub fn digests(&self) -> [String; 4] {
        fn digest<T>(values: &[T], bytes: impl Fn(&T) -> [u8; 8]) -> String {
            let mut h = Sha256::new();
            for v in values {
                h.update(bytes(v));
            }
            hex(&h.finalize())
        }
        [
            digest(&self.regret_slots, |v| v.to_le_bytes()),
            digest(&self.regret_deltas, |v| v.to_le_bytes()),
            digest(&self.strategy_slots, |v| v.to_le_bytes()),
            digest(&self.strategy_deltas, |v| v.to_le_bytes()),
        ]
    }
}

/// A multiplicative hash for slot numbers, which are already well spread.
#[derive(Default)]
struct SlotHasher(u64);

impl Hasher for SlotHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 = (self.0.rotate_left(5) ^ b as u64).wrapping_mul(0x517c_c1b7_2722_0a95);
        }
    }
    fn write_usize(&mut self, n: usize) {
        self.0 = (n as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

/// Changes by info set, kept in the order each was first changed, like a Python dict of lists.
#[derive(Default)]
struct Changes {
    index: HashMap<usize, usize, BuildHasherDefault<SlotHasher>>,
    /// Each info set's first slot and where its values start.
    entries: Vec<(usize, usize)>,
    values: Vec<f64>,
}

impl Changes {
    fn get(&self, slot: usize) -> Option<usize> {
        self.index.get(&slot).copied()
    }

    fn insert(&mut self, slot: usize, values: &[f64]) -> usize {
        let start = self.values.len();
        self.values.extend_from_slice(values);
        self.entries.push((slot, start));
        self.index.insert(slot, start);
        start
    }

    fn slots(&self) -> Vec<i64> {
        let mut out = Vec::with_capacity(self.values.len());
        for (k, &(slot, start)) in self.entries.iter().enumerate() {
            let end = self.entries.get(k + 1).map_or(self.values.len(), |e| e.1);
            out.extend((slot..slot + end - start).map(|s| s as i64));
        }
        out
    }
}

struct Walk<'a> {
    tree: &'a TrainingTree,
    regrets: &'a [i32],
    row: [usize; 8],
    traverser: u8,
    sign: f64,
    showdown: f64,
    pruning: bool,
    threshold: f64,
    regret: Changes,
    strategy: Changes,
    sampler: PythonRandom,
    visited: u64,
}

impl Walk<'_> {
    fn terminal(&self, t: usize) -> f64 {
        let value = self.tree.terminal_value[t];
        if self.tree.terminal_fold[t] { self.sign * value } else { self.showdown * value }
    }

    // Indexed loops, as Python's walk is written, so the sums are taken in the same order.
    #[allow(clippy::needless_range_loop)]
    fn walk(&mut self, v: usize) -> f64 {
        self.visited += 1;
        let tree = self.tree;
        let p = tree.player[v] as usize;
        let s = tree.street[v] as usize;
        let slot = self.row[4 * p + s] + tree.offset[v] as usize;
        let kids = tree.children_of(v);
        let na = kids.len();
        let mut r = [0.0f64; 16];
        let mut sigma = [0.0f64; 16];
        assert!(na <= r.len(), "a node with more than {} actions", r.len());
        for i in 0..na {
            r[i] = self.regrets[slot + i] as f64;
        }
        let mine = self.regret.get(slot);
        if let Some(at) = mine {
            for i in 0..na {
                r[i] += self.regret.values[at + i];
            }
        }
        let mut total = 0.0;
        for &x in &r[..na] {
            if x > 0.0 {
                total += x;
            }
        }
        if total > 0.0 {
            for i in 0..na {
                sigma[i] = if r[i] > 0.0 { r[i] / total } else { 0.0 };
            }
        } else {
            sigma[..na].fill(1.0 / na as f64);
        }
        if p as u8 == self.traverser {
            let prune = self.pruning && total > 0.0 && s != 3;
            let mut values = [None::<f64>; 16];
            let mut node = 0.0;
            for i in 0..na {
                let c = kids[i];
                let u = if c < 0 {
                    self.terminal((!c) as usize)
                } else if prune && r[i] < self.threshold {
                    continue;
                } else {
                    self.walk(c as usize)
                };
                values[i] = Some(u);
                node += sigma[i] * u;
            }
            let at = match mine {
                Some(at) => at,
                None => self.regret.insert(slot, &[0.0; 16][..na]),
            };
            for i in 0..na {
                if let Some(u) = values[i] {
                    self.regret.values[at + i] += u - node;
                }
            }
            return node;
        }
        match self.strategy.get(slot) {
            None => {
                self.strategy.insert(slot, &sigma[..na]);
            }
            Some(at) => {
                for i in 0..na {
                    self.strategy.values[at + i] += sigma[i];
                }
            }
        }
        let x = self.sampler.random();
        let mut a = na - 1;
        let mut acc = 0.0;
        for (i, &q) in sigma[..na - 1].iter().enumerate() {
            acc += q;
            if x < acc {
                a = i;
                break;
            }
        }
        let c = kids[a];
        if c < 0 { self.terminal((!c) as usize) } else { self.walk(c as usize) }
    }
}

/// Run one chunk from `regrets` (`mccfr.run_chunk`, heads-up).
pub fn run_chunk(
    game: &TrainingGame,
    regrets: &[i32],
    dealer: &CardDealer,
    chunk: &Chunk,
) -> Result<ChunkResult, String> {
    if regrets.len() != game.size {
        return Err(format!("{} regrets for a game of {}", regrets.len(), game.size));
    }
    let mut rng = Pcg64::default_rng(&[chunk.seed, chunk.index]);
    let n = chunk.size;
    let mut weights = Vec::with_capacity(game.depth_weights.len());
    let mut acc = 0.0;
    for &w in &game.depth_weights {
        acc += w;
        weights.push(acc);
    }
    let last = game.trees.len() - 1;
    let depth_of: Vec<usize> = (0..n)
        .map(|_| {
            let x = rng.random();
            weights.iter().filter(|&&w| w <= x).count().min(last)
        })
        .collect();
    let deals = dealer.deal(&mut rng, n).map_err(|e| e.0)?;
    let mut walk = Walk {
        tree: &game.trees[0],
        regrets,
        row: [0; 8],
        traverser: 0,
        sign: 1.0,
        showdown: 0.0,
        pruning: false,
        threshold: chunk.prune_threshold as f64,
        regret: Changes::default(),
        strategy: Changes::default(),
        sampler: PythonRandom::new(rng.integers_62()),
        visited: 0,
    };
    for j in 0..n {
        let it = chunk.first + j as u64;
        let d = depth_of[j];
        let tree = &game.trees[d];
        walk.tree = tree;
        for seat in 0..2 {
            for s in 0..4 {
                walk.row[4 * seat + s] = game.base[d][s] + deals[j].buckets[4 * seat + s] * tree.width[s];
            }
        }
        walk.traverser = (it & 1) as u8;
        walk.sign = if walk.traverser == 0 { 1.0 } else { -1.0 };
        walk.showdown = walk.sign * deals[j].outcome as f64;
        walk.pruning = it >= chunk.prune_after && walk.sampler.random() < chunk.prune_probability;
        walk.walk(0);
    }
    Ok(ChunkResult {
        index: chunk.index,
        regret_slots: walk.regret.slots(),
        regret_deltas: walk.regret.values.iter().map(|v| v.round_ties_even() as i64).collect(),
        strategy_slots: walk.strategy.slots(),
        strategy_deltas: walk.strategy.values,
        nodes: walk.visited,
    })
}
