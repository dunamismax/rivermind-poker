//! Serving bundles read through read-only memory maps (P9.3): the Rust
//! counterpart of `web/src/lib/server/bots/bundle.ts`, ported from Python's
//! `ServingBundle` (deleted at P9.3c, once its digests of every kept bundle
//! were recorded in `bundle-digests.json`).
//!
//! A bundle is a directory of flat little-endian files with a `manifest.json`
//! (`docs/bots.md`). Every array file and `strategy.u8` is mapped read-only,
//! so processes that open the same bundle share one copy of its pages in the
//! page cache, and opening one reads only `manifest.json` and `trees.json`.
//! With `verify`, every file's SHA-256 is checked against the manifest first.
//!
//! Card buckets are looked up as `CardTables.bucket` does, and a decision's
//! served probabilities are the info set's bytes at
//! `base[d][s] + bucket × width[d][s] + offset[node]`, as `Game.slot` lays
//! them out. The trees themselves are not recompiled here: `trees.json` is
//! checked by its hash, and each tree's SHA-256 against the manifest's game.

use std::collections::{BTreeMap, HashMap};
use std::fs::File;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use memmap2::Mmap;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::cards::Card;
use crate::iso::{PAIRS, PERMS, pair_cards, pair_index, permute_card, set_rank};
use crate::parity::{SplitMix32, hex};

pub const FORMAT: i64 = 1;
/// The format of a bundle whose trees are multiway graphs.
pub const GRAPH_FORMAT: i64 = 2;
pub const KIND: &str = "rivermind-serving-bundle";
/// A served probability is a multiple of 1/255.
pub const LEVELS: u32 = 255;
/// A bucket table's value where the hand collides with the board.
pub const INVALID: u16 = 0xFFFF;
pub const STREETS: [&str; 3] = ["flop", "turn", "river"];
pub const STREET_NAMES: [&str; 4] = ["preflop", "flop", "turn", "river"];
const BOARD_SIZES: [usize; 4] = [0, 3, 4, 5];

/// The bundle is missing, damaged, does not match what it is checked
/// against, or cannot answer the lookup asked of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BundleError(pub String);

impl std::fmt::Display for BundleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for BundleError {}

fn error(message: impl Into<String>) -> BundleError {
    BundleError(message.into())
}

/// One file mapped read-only, from `start` on (past a `.npy` header).
pub struct Mapped {
    map: Mmap,
    start: usize,
}

impl Mapped {
    fn open(path: &Path) -> Result<Mapped, BundleError> {
        let file = File::open(path).map_err(|e| error(format!("{}: {e}", path.display())))?;
        // Safety: the bundle's files are written once by `blueprint export`
        // and never changed in place; a release keeps its own copy, and
        // `verify` checks their hashes before they are used. Card table sets
        // and checkpoints are likewise written once and never changed.
        let map = unsafe { Mmap::map(&file) }.map_err(|e| error(format!("{}: {e}", path.display())))?;
        Ok(Mapped { map, start: 0 })
    }

    /// A NumPy `.npy` file (format 1 or 2, C order), with its dtype and shape.
    pub fn open_npy(path: &Path) -> Result<(Mapped, String, Vec<usize>), BundleError> {
        let mut mapped = Mapped::open(path)?;
        let bad = || error(format!("{} is not a .npy file this reader knows", path.display()));
        let b = &mapped.map[..];
        if b.len() < 10 || &b[..6] != b"\x93NUMPY" {
            return Err(bad());
        }
        let (len, at) = match b[6] {
            1 => (u16::from_le_bytes([b[8], b[9]]) as usize, 10),
            2 | 3 if b.len() >= 12 => (u32::from_le_bytes([b[8], b[9], b[10], b[11]]) as usize, 12),
            _ => return Err(bad()),
        };
        let header = std::str::from_utf8(b.get(at..at + len).ok_or_else(bad)?).map_err(|_| bad())?;
        let field = |key: &str| -> Option<&str> {
            let i = header.find(&format!("'{key}':"))? + key.len() + 3;
            Some(header[i..].trim_start())
        };
        let descr =
            field("descr").and_then(|v| v.strip_prefix('\'')).and_then(|v| v.split('\'').next()).ok_or_else(bad)?;
        if !field("fortran_order").is_some_and(|v| v.starts_with("False")) {
            return Err(bad());
        }
        let shape_text =
            field("shape").and_then(|v| v.strip_prefix('(')).and_then(|v| v.split(')').next()).ok_or_else(bad)?;
        let shape = shape_text
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(|t| t.parse::<usize>().map_err(|_| bad()))
            .collect::<Result<Vec<_>, _>>()?;
        let descr = descr.to_string();
        mapped.start = at + len;
        Ok((mapped, descr, shape))
    }

    pub fn bytes(&self) -> &[u8] {
        &self.map[self.start..]
    }

    pub fn u16(&self, i: usize) -> u16 {
        let b = self.bytes();
        u16::from_le_bytes([b[2 * i], b[2 * i + 1]])
    }

    pub fn i32(&self, i: usize) -> i32 {
        let b = &self.bytes()[4 * i..4 * i + 4];
        i32::from_le_bytes([b[0], b[1], b[2], b[3]])
    }

    pub fn u8(&self, i: usize) -> u8 {
        self.bytes()[i]
    }
}

/// A bundle's card-table arrays, looked up as `CardTables.bucket` does.
pub struct BundleTables {
    pub preflop: Mapped,
    pub board_class: [Mapped; 3],
    pub board_perm: [Mapped; 3],
    /// Each street's bucket table, `classes × 1,326` values.
    pub buckets: [Mapped; 3],
    pub classes: [usize; 3],
}

fn map_array(
    dir: &Path,
    manifest: &Value,
    name: &str,
    dtype: &str,
    width: usize,
) -> Result<(Mapped, Vec<usize>), BundleError> {
    let spec = &manifest["arrays"][name];
    if spec["dtype"].as_str() != Some(dtype) {
        return Err(error(format!("{name} is not {dtype}")));
    }
    let shape: Vec<usize> = spec["shape"]
        .as_array()
        .ok_or_else(|| error(format!("{name} has no shape")))?
        .iter()
        .map(|v| v.as_u64().map(|n| n as usize).ok_or_else(|| error(format!("{name} has a bad shape"))))
        .collect::<Result<_, _>>()?;
    let mapped = Mapped::open(&dir.join(name))?;
    if mapped.bytes().len() != shape.iter().product::<usize>() * width {
        return Err(error(format!("{name} does not hold its shape")));
    }
    Ok((mapped, shape))
}

impl BundleTables {
    fn open(dir: &Path, manifest: &Value) -> Result<BundleTables, BundleError> {
        let (preflop, shape) = map_array(dir, manifest, "preflop.u16", "<u2", 2)?;
        if shape != [PAIRS] {
            return Err(error("preflop.u16 is not 1,326 values"));
        }
        let mut class = Vec::new();
        let mut perm = Vec::new();
        let mut buckets = Vec::new();
        let mut classes = [0usize; 3];
        for (i, street) in STREETS.iter().enumerate() {
            let boards = crate::iso::comb(52, BOARD_SIZES[i + 1] as u64) as usize;
            let (c, shape) = map_array(dir, manifest, &format!("{street}_board_class.i32"), "<i4", 4)?;
            if shape != [boards] {
                return Err(error(format!("{street}_board_class.i32 does not cover every board")));
            }
            let (p, shape) = map_array(dir, manifest, &format!("{street}_board_perm.u8"), "u1", 1)?;
            if shape != [boards] {
                return Err(error(format!("{street}_board_perm.u8 does not cover every board")));
            }
            let (b, shape) = map_array(dir, manifest, &format!("{street}.u16"), "<u2", 2)?;
            if shape.len() != 2 || shape[1] != PAIRS {
                return Err(error(format!("{street}.u16 is not classes × 1,326")));
            }
            classes[i] = shape[0];
            class.push(c);
            perm.push(p);
            buckets.push(b);
        }
        let three = |v: Vec<Mapped>| -> [Mapped; 3] { v.try_into().unwrap_or_else(|_| unreachable!()) };
        Ok(BundleTables {
            preflop,
            board_class: three(class),
            board_perm: three(perm),
            buckets: three(buckets),
            classes,
        })
    }

    /// A card table set as `tables build` writes it: the same
    /// arrays as a bundle's, in `.npy` files (`CardTables`).
    pub fn open_table_set(dir: &Path) -> Result<BundleTables, BundleError> {
        let open = |name: &str, dtype: &str| -> Result<(Mapped, Vec<usize>), BundleError> {
            let (mapped, descr, shape) = Mapped::open_npy(&dir.join(format!("{name}.npy")))?;
            if descr != dtype {
                return Err(error(format!("{name}.npy is {descr}, not {dtype}")));
            }
            Ok((mapped, shape))
        };
        let (preflop, shape) = open("preflop", "<u2")?;
        if shape != [PAIRS] {
            return Err(error("preflop.npy is not 1,326 values"));
        }
        let mut class = Vec::new();
        let mut perm = Vec::new();
        let mut buckets = Vec::new();
        let mut classes = [0usize; 3];
        for (i, street) in STREETS.iter().enumerate() {
            let boards = crate::iso::comb(52, BOARD_SIZES[i + 1] as u64) as usize;
            let (c, shape) = open(&format!("{street}_board_class"), "<i4")?;
            if shape != [boards] {
                return Err(error(format!("{street}_board_class.npy does not cover every board")));
            }
            let (p, shape) = open(&format!("{street}_board_perm"), "|u1")?;
            if shape != [boards] {
                return Err(error(format!("{street}_board_perm.npy does not cover every board")));
            }
            let (b, shape) = open(street, "<u2")?;
            if shape.len() != 2 || shape[1] != PAIRS {
                return Err(error(format!("{street}.npy is not classes × 1,326")));
            }
            classes[i] = shape[0];
            class.push(c);
            perm.push(p);
            buckets.push(b);
        }
        let three = |v: Vec<Mapped>| -> [Mapped; 3] { v.try_into().unwrap_or_else(|_| unreachable!()) };
        Ok(BundleTables {
            preflop,
            board_class: three(class),
            board_perm: three(perm),
            buckets: three(buckets),
            classes,
        })
    }

    /// The bucket of the hole cards on a board of 0, 3, 4 or 5 cards.
    pub fn bucket(&self, hole: [Card; 2], board: &[Card]) -> Result<u16, BundleError> {
        let street = BOARD_SIZES.iter().position(|&n| n == board.len());
        let mut seen = 0u64;
        let distinct = hole.iter().chain(board).all(|&c| {
            let fresh = c < 52 && seen & (1 << c) == 0;
            if fresh {
                seen |= 1 << c;
            }
            fresh
        });
        let Some(street) = street.filter(|_| distinct) else {
            return Err(error("two hole cards and a board of 0, 3, 4 or 5 other cards are needed"));
        };
        let [a, b] = hole;
        if street == 0 {
            return Ok(self.preflop.u16(pair_index(a, b)));
        }
        let s = street - 1;
        let rank = set_rank(board);
        let cls = usize::try_from(self.board_class[s].i32(rank)).map_err(|_| error("a negative board class"))?;
        let g = self.board_perm[s].u8(rank) as usize;
        if cls >= self.classes[s] {
            return Err(error(format!("this table set lacks {} board class {cls}", STREETS[s])));
        }
        let value = self.buckets[s].u16(cls * PAIRS + pair_index(permute_card(a, g), permute_card(b, g)));
        if value == INVALID {
            return Err(error("the hand collides with the board"));
        }
        Ok(value)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum TokensDoc {
    Lists(Vec<Vec<String>>),
    Indexes(Vec<u32>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum ChildrenDoc {
    Lists(Vec<Vec<i32>>),
    Flat(Vec<i32>),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum MeasureDoc {
    Lists(Vec<Vec<Option<f64>>>),
    Indexes(Vec<u32>),
}

#[derive(Deserialize)]
struct TreeDoc {
    depth: i64,
    sha256: String,
    width: [usize; 4],
    player: Vec<i32>,
    street: Vec<u8>,
    offset: Vec<u32>,
    tokens: TokensDoc,
    #[serde(default)]
    token_sets: Option<Vec<Vec<String>>>,
    #[serde(default)]
    history: Option<Vec<String>>,
    children: ChildrenDoc,
    measure: MeasureDoc,
    #[serde(default)]
    measure_sets: Option<Vec<Vec<Option<f64>>>>,
    spr: Vec<f64>,
    #[serde(default)]
    starts: Option<Vec<Vec<usize>>>,
    #[serde(default)]
    live: Option<Vec<u32>>,
}

/// A compiled tree or graph as `trees.json` stores it: what a lookup needs.
pub struct Tree {
    pub depth: i64,
    pub sha256: String,
    /// Slots per bucket on each street.
    pub width: [usize; 4],
    /// The seat to act at each node.
    pub player: Vec<i32>,
    pub street: Vec<u8>,
    pub offset: Vec<u32>,
    /// Each node's actions, as an index into `token_sets`.
    pub tokens: Vec<u32>,
    pub token_sets: Vec<Vec<String>>,
    /// Each node's betting history (heads-up trees only).
    pub history: Option<Vec<String>>,
    history_index: HashMap<String, usize>,
    /// Node `v`'s children are `children[child_start[v]..child_start[v + 1]]`,
    /// one per action; a negative child `~t` is terminal `t`.
    pub children: Vec<i32>,
    pub child_start: Vec<u32>,
    /// Each node's sizes, as an index into `measure_sets`: per action, the
    /// raise as a fraction of the called pot, `None` for fold, check and call.
    pub measure: Vec<u32>,
    pub measure_sets: Vec<Vec<Option<f64>>>,
    /// Each node's effective stack behind over the pot.
    pub spr: Vec<f64>,
    /// The nodes with no action yet on each street, after the pre-flop root.
    pub starts: [Vec<usize>; 4],
    /// The seats still in at each node, as a bit mask (graphs only).
    pub live: Option<Vec<u32>>,
}

impl Tree {
    fn from_doc(doc: TreeDoc) -> Result<Tree, BundleError> {
        let n = doc.player.len();
        let (tokens, token_sets) = match (doc.tokens, doc.token_sets) {
            (TokensDoc::Indexes(tokens), Some(sets)) => (tokens, sets),
            (TokensDoc::Lists(lists), None) => {
                let mut sets: Vec<Vec<String>> = Vec::new();
                let mut index: HashMap<Vec<String>, u32> = HashMap::new();
                let tokens = lists
                    .into_iter()
                    .map(|t| {
                        *index.entry(t.clone()).or_insert_with(|| {
                            sets.push(t);
                            (sets.len() - 1) as u32
                        })
                    })
                    .collect();
                (tokens, sets)
            }
            _ => return Err(error("a tree's tokens are neither lists nor indexes into token_sets")),
        };
        if doc.street.len() != n || doc.offset.len() != n || tokens.len() != n {
            return Err(error("a tree's columns differ in length"));
        }
        if tokens.iter().any(|&t| t as usize >= token_sets.len()) || doc.street.iter().any(|&s| s > 3) {
            return Err(error("a tree points outside its tables"));
        }
        for v in 0..n {
            let s = doc.street[v] as usize;
            if doc.offset[v] as usize + token_sets[tokens[v] as usize].len() > doc.width[s] {
                return Err(error("a node's actions run past its street's width"));
            }
        }
        let (children, child_start) = match doc.children {
            ChildrenDoc::Lists(lists) => {
                let mut start = Vec::with_capacity(n + 1);
                let mut flat = Vec::new();
                for kids in lists {
                    start.push(flat.len() as u32);
                    flat.extend(kids);
                }
                start.push(flat.len() as u32);
                (flat, start)
            }
            ChildrenDoc::Flat(flat) => {
                let mut start = Vec::with_capacity(n + 1);
                let mut at = 0u32;
                for &t in &tokens {
                    start.push(at);
                    at += token_sets[t as usize].len() as u32;
                }
                start.push(at);
                (flat, start)
            }
        };
        if child_start.len() != n + 1 || child_start[n] as usize != children.len() {
            return Err(error("a tree's children do not match its actions"));
        }
        if (0..n).any(|v| (child_start[v + 1] - child_start[v]) as usize != token_sets[tokens[v] as usize].len())
            || children.iter().any(|&c| c >= n as i32)
        {
            return Err(error("a tree's children do not match its actions"));
        }
        let (measure, measure_sets) = match (doc.measure, doc.measure_sets) {
            (MeasureDoc::Indexes(measure), Some(sets)) => (measure, sets),
            (MeasureDoc::Lists(lists), None) => {
                let mut sets: Vec<Vec<Option<f64>>> = Vec::new();
                let mut index: HashMap<Vec<Option<u64>>, u32> = HashMap::new();
                let measure = lists
                    .into_iter()
                    .map(|m| {
                        let key = m.iter().map(|x| x.map(f64::to_bits)).collect();
                        *index.entry(key).or_insert_with(|| {
                            sets.push(m);
                            (sets.len() - 1) as u32
                        })
                    })
                    .collect();
                (measure, sets)
            }
            _ => return Err(error("a tree's measures are neither lists nor indexes into measure_sets")),
        };
        if measure.len() != n
            || doc.spr.len() != n
            || (0..n).any(|v| {
                measure_sets.get(measure[v] as usize).map(Vec::len) != Some(token_sets[tokens[v] as usize].len())
            })
        {
            return Err(error("a tree's measures do not match its actions"));
        }
        let starts: [Vec<usize>; 4] = match (&doc.starts, &doc.history) {
            (Some(lists), _) => {
                if lists.len() != 4 || lists.iter().flatten().any(|&v| v >= n) {
                    return Err(error("a graph's street starts point outside it"));
                }
                [lists[0].clone(), lists[1].clone(), lists[2].clone(), lists[3].clone()]
            }
            (None, Some(history)) => {
                if history.len() != n {
                    return Err(error("a tree's columns differ in length"));
                }
                // `Tree.street_starts`: nodes with no action yet on their street.
                let mut found: [Vec<usize>; 4] = Default::default();
                for v in 0..n {
                    if history[v].is_empty() || history[v].ends_with('/') {
                        found[doc.street[v] as usize].push(v);
                    }
                }
                found
            }
            (None, None) => return Err(error("a graph lists no street starts")),
        };
        let history_index = doc
            .history
            .as_ref()
            .map(|h| h.iter().enumerate().map(|(i, text)| (text.clone(), i)).collect())
            .unwrap_or_default();
        Ok(Tree {
            depth: doc.depth,
            sha256: doc.sha256,
            width: doc.width,
            player: doc.player,
            street: doc.street,
            offset: doc.offset,
            tokens,
            token_sets,
            history: doc.history,
            history_index,
            children,
            child_start,
            measure,
            measure_sets,
            spr: doc.spr,
            starts,
            live: doc.live,
        })
    }

    pub fn len(&self) -> usize {
        self.player.len()
    }

    pub fn is_empty(&self) -> bool {
        self.player.is_empty()
    }

    /// A node's action tokens, such as `["f", "c", "r0", "a"]`.
    pub fn actions(&self, node: usize) -> &[String] {
        &self.token_sets[self.tokens[node] as usize]
    }

    /// A node's children, one per action; a negative child is a terminal.
    pub fn children(&self, node: usize) -> &[i32] {
        &self.children[self.child_start[node] as usize..self.child_start[node + 1] as usize]
    }

    /// A node's sizes, per action: `None` for fold, check and call.
    pub fn measures(&self, node: usize) -> &[Option<f64>] {
        &self.measure_sets[self.measure[node] as usize]
    }

    /// The child reached by the action `token`, if the node has it:
    /// `Some(None)` when that action ends the hand.
    pub fn child(&self, node: usize, token: &str) -> Option<Option<usize>> {
        let i = self.actions(node).iter().position(|t| t == token)?;
        let c = self.children(node)[i];
        Some(if c >= 0 { Some(c as usize) } else { None })
    }

    /// The node reached by a betting history, in a heads-up tree.
    pub fn node_of(&self, history: &str) -> Option<usize> {
        self.history_index.get(history).copied()
    }
}

/// Either a borrowed or reference-counted serving bundle, allowing offline
/// callers to pass `&ServingBundle` while served table bots share an
/// `Arc<ServingBundle>` without leaking process memory (`P12.3`).
#[derive(Clone)]
pub enum BundleRef<'a> {
    Borrowed(&'a ServingBundle),
    Shared(Arc<ServingBundle>),
}

impl Deref for BundleRef<'_> {
    type Target = ServingBundle;

    #[inline]
    fn deref(&self) -> &ServingBundle {
        match self {
            BundleRef::Borrowed(bundle) => bundle,
            BundleRef::Shared(bundle) => bundle,
        }
    }
}

impl AsRef<ServingBundle> for BundleRef<'_> {
    #[inline]
    fn as_ref(&self) -> &ServingBundle {
        self
    }
}

impl<'a> From<&'a ServingBundle> for BundleRef<'a> {
    #[inline]
    fn from(bundle: &'a ServingBundle) -> Self {
        BundleRef::Borrowed(bundle)
    }
}

impl From<Arc<ServingBundle>> for BundleRef<'static> {
    #[inline]
    fn from(bundle: Arc<ServingBundle>) -> Self {
        BundleRef::Shared(bundle)
    }
}

impl<'a> From<&'a Arc<ServingBundle>> for BundleRef<'a> {
    #[inline]
    fn from(bundle: &'a Arc<ServingBundle>) -> Self {
        BundleRef::Borrowed(bundle.as_ref())
    }
}

/// A serving bundle opened for lookups.
pub struct ServingBundle {
    pub path: PathBuf,
    pub manifest: Value,
    pub format: i64,
    pub trees: Vec<Tree>,
    /// Buckets on each street.
    pub buckets: [usize; 4],
    /// The first slot of each depth class's street block.
    pub base: Vec<[usize; 4]>,
    pub size: usize,
    pub strategy: Strategy,
    pub tables: BundleTables,
}

/// What a model plays at each slot: a bundle's served bytes, or the average-
/// strategy sums of the checkpoint it was exported from, which `blueprint
/// evaluate` plays for a checkpoint (`export::open_checkpoint`, P9.3c).
pub enum Strategy {
    /// `strategy.u8`: multiples of 1/255.
    Served(Mapped),
    /// A checkpoint's `strategy.npy`: `size` little-endian float64 sums, aligned to 8.
    Average(Mapped),
}

impl Strategy {
    /// The value at `slot`: a served byte, or an average-strategy sum.
    #[inline]
    pub fn value(&self, slot: usize) -> f64 {
        match self {
            Strategy::Served(m) => m.bytes()[slot] as f64,
            Strategy::Average(_) => self.sums()[slot],
        }
    }

    /// The `n` values from `at` added up: exactly for served bytes, and as
    /// NumPy's `.sum()` adds a row of float64 sums (pairwise, in order below
    /// eight), which the Python policy divides by.
    #[inline]
    pub fn total(&self, at: usize, n: usize) -> f64 {
        match self {
            Strategy::Served(m) => m.bytes()[at..at + n].iter().map(|&p| p as u64).sum::<u64>() as f64,
            Strategy::Average(_) => crate::export::numpy_pairwise_sum(&self.sums()[at..at + n]),
        }
    }

    /// The served bytes, for a bundle; `None` for a checkpoint's sums.
    pub fn served(&self) -> Option<&[u8]> {
        match self {
            Strategy::Served(m) => Some(m.bytes()),
            Strategy::Average(_) => None,
        }
    }

    fn sums(&self) -> &[f64] {
        match self {
            Strategy::Average(m) => {
                let bytes = m.bytes();
                const { assert!(cfg!(target_endian = "little"), "the sums are little-endian") };
                // Safety: `Strategy::average` checked that the mapped bytes
                // are aligned to 8; they live as long as `m`, and any bit
                // pattern is a float64.
                unsafe { std::slice::from_raw_parts(bytes.as_ptr().cast::<f64>(), bytes.len() / 8) }
            }
            Strategy::Served(_) => &[],
        }
    }

    /// A checkpoint's `strategy.npy`, which must hold `size` float64 values.
    pub fn average(path: &Path, size: usize) -> Result<Strategy, BundleError> {
        let (mapped, descr, shape) = Mapped::open_npy(path)?;
        let bytes = mapped.bytes();
        if descr != "<f8" || shape != [size] || bytes.len() < 8 * size || bytes.as_ptr().align_offset(8) != 0 {
            return Err(error(format!("{} is not the game's float64 sums", path.display())));
        }
        Ok(Strategy::Average(mapped))
    }
}

/// Each depth class's first slot on each street, and the layout's size, as `Game.slot` lays them out.
pub fn layout_of(trees: &[Tree], buckets: [usize; 4]) -> (Vec<[usize; 4]>, usize) {
    let mut base = Vec::with_capacity(trees.len());
    let mut at = 0usize;
    for tree in trees {
        let mut row = [0usize; 4];
        for s in 0..4 {
            row[s] = at;
            at += tree.width[s] * buckets[s];
        }
        base.push(row);
    }
    (base, at)
}

/// Trees from a `trees.json` document (`export::trees_json` writes one).
pub fn trees_from_json(text: &[u8]) -> Result<Vec<Tree>, BundleError> {
    let docs: Vec<TreeDoc> = serde_json::from_slice(text).map_err(|e| error(format!("trees.json: {e}")))?;
    docs.into_iter().map(Tree::from_doc).collect()
}

/// The SHA-256 of every file in a bundle's directory but `manifest.json`.
fn file_hashes(dir: &Path) -> Result<BTreeMap<String, String>, BundleError> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(dir).map_err(|e| error(format!("{}: {e}", dir.display())))? {
        let entry = entry.map_err(|e| error(e.to_string()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == "manifest.json" || !entry.file_type().map_err(|e| error(e.to_string()))?.is_file() {
            continue;
        }
        let mapped = Mapped::open(&entry.path())?;
        out.insert(name, hex(&Sha256::digest(mapped.bytes())));
    }
    Ok(out)
}

impl ServingBundle {
    /// Open a bundle. With `verify`, every file must match the manifest's
    /// SHA-256 and no file may be missing or extra, as Python's reader checks.
    pub fn open(path: impl AsRef<Path>, verify: bool) -> Result<ServingBundle, BundleError> {
        let dir = path.as_ref().to_path_buf();
        let text = std::fs::read_to_string(dir.join("manifest.json"))
            .map_err(|_| error(format!("{} has no readable manifest.json", dir.display())))?;
        let manifest: Value = serde_json::from_str(&text).map_err(|e| error(format!("manifest.json: {e}")))?;
        let format = manifest["format"].as_i64().unwrap_or(0);
        if manifest["kind"].as_str() != Some(KIND) || !(format == FORMAT || format == GRAPH_FORMAT) {
            return Err(error(format!("{} is not a format {FORMAT} or {GRAPH_FORMAT} serving bundle", dir.display())));
        }
        if verify {
            let expected: BTreeMap<String, String> = manifest["files"]
                .as_object()
                .ok_or_else(|| error("the manifest lists no files"))?
                .iter()
                .map(|(name, entry)| (name.clone(), entry["sha256"].as_str().unwrap_or("").to_string()))
                .collect();
            let found = file_hashes(&dir)?;
            let bad: std::collections::BTreeSet<&str> = expected
                .keys()
                .chain(found.keys())
                .filter(|n| expected.get(*n) != found.get(*n))
                .map(String::as_str)
                .collect();
            if !bad.is_empty() {
                let names: Vec<&str> = bad.into_iter().collect();
                return Err(error(format!("files differ from the manifest: {}", names.join(", "))));
            }
        }
        let trees_text = std::fs::read(dir.join("trees.json")).map_err(|e| error(format!("trees.json: {e}")))?;
        let trees = trees_from_json(&trees_text)?;
        drop(trees_text);
        let layout = &manifest["game"];
        let listed: Vec<&str> =
            layout["trees"].as_array().map_or(Vec::new(), |t| t.iter().filter_map(|t| t["sha256"].as_str()).collect());
        if listed != trees.iter().map(|t| t.sha256.as_str()).collect::<Vec<_>>() {
            return Err(error("trees.json does not hold the manifest's trees"));
        }
        if (format == GRAPH_FORMAT) != trees.first().is_some_and(|t| t.history.is_none()) {
            return Err(error("the bundle's format does not suit its trees"));
        }
        let bucket_list: Vec<usize> = layout["buckets"]
            .as_array()
            .map_or(Vec::new(), |b| b.iter().filter_map(|v| v.as_u64().map(|n| n as usize)).collect());
        let buckets: [usize; 4] =
            bucket_list.try_into().map_err(|_| error("the layout does not give four streets' buckets"))?;
        let (base, at) = layout_of(&trees, buckets);
        if layout["size"].as_u64() != Some(at as u64) {
            return Err(error("the bundle's layout does not match its trees"));
        }
        let strategy = Mapped::open(&dir.join("strategy.u8"))?;
        if strategy.bytes().len() != at {
            return Err(error("strategy.u8 does not hold the layout"));
        }
        let strategy = Strategy::Served(strategy);
        let tables = BundleTables::open(&dir, &manifest)?;
        if tables.classes.contains(&0) || buckets[0] != 169 {
            return Err(error("the bundle's card tables are empty"));
        }
        Ok(ServingBundle { path: dir, manifest, format, trees, buckets, base, size: at, strategy, tables })
    }

    /// The table set the bundle's buckets come from.
    pub fn table_set(&self) -> Option<&str> {
        self.manifest["cards"]["table_set"].as_str()
    }

    /// The depth class index of the tree for `depth` big blinds.
    pub fn depth_index(&self, depth: i64) -> Option<usize> {
        self.trees.iter().position(|t| t.depth == depth)
    }

    /// The first slot of an info set; its actions follow in order.
    pub fn slot(&self, d: usize, node: usize, bucket: usize) -> Result<usize, BundleError> {
        let tree = &self.trees[d];
        let s = tree.street[node] as usize;
        if bucket >= self.buckets[s] {
            return Err(error(format!("bucket {bucket} is out of range for {}", STREET_NAMES[s])));
        }
        Ok(self.base[d][s] + bucket * tree.width[s] + tree.offset[node] as usize)
    }

    /// The served probabilities of an info set, in multiples of 1/255 (all
    /// zero where training never reached it), one per action of the node.
    pub fn probabilities(&self, d: usize, node: usize, bucket: usize) -> Result<&[u8], BundleError> {
        let slot = self.slot(d, node, bucket)?;
        let bytes = self.strategy.served().ok_or_else(|| error("a checkpoint's sums are not served bytes"))?;
        Ok(&bytes[slot..slot + self.trees[d].actions(node).len()])
    }

    /// The probabilities at a node for the hole cards on the board.
    pub fn lookup(&self, d: usize, node: usize, hole: [Card; 2], board: &[Card]) -> Result<&[u8], BundleError> {
        let street = self.trees[d].street[node] as usize;
        if board.len() != BOARD_SIZES[street] {
            return Err(error(format!(
                "a {} node needs a board of {} cards",
                STREET_NAMES[street], BOARD_SIZES[street]
            )));
        }
        let bucket = self.tables.bucket(hole, board)? as usize;
        self.probabilities(d, node, bucket)
    }
}

/// `count` boards of `size` distinct cards, drawn as the evaluator samples are.
fn draw(generator: &mut SplitMix32, size: usize) -> Vec<Card> {
    let mut cards = Vec::with_capacity(size);
    while cards.len() < size {
        let c = (generator.next() % 52) as Card;
        if !cards.contains(&c) {
            cards.push(c);
        }
    }
    cards
}

/// The bucket digests Python's deleted `differential buckets` wrote: for each street, a SHA-256 over the buckets
/// (`uint16`, little-endian) of all 1,326 pairs on each sampled board, a pair
/// that collides with the board counting as `0xFFFF`.
pub fn bucket_report(tables: &BundleTables, count: usize, seed: u32) -> Value {
    let pairs = pair_cards();
    let mut report = serde_json::Map::new();
    report.insert("preflop".into(), json!({"boards": 1, "sha256": hex(&Sha256::digest(tables.preflop.bytes()))}));
    for (i, street) in STREETS.iter().enumerate() {
        let size = BOARD_SIZES[i + 1];
        let mut generator = SplitMix32::new(seed.wrapping_add(size as u32));
        let mut digest = Sha256::new();
        let mut values = vec![0u8; 2 * PAIRS];
        for _ in 0..count {
            let board = draw(&mut generator, size);
            let rank = set_rank(&board);
            let cls = tables.board_class[i].i32(rank) as usize;
            let g = tables.board_perm[i].u8(rank) as usize;
            let mut mask = 0u64;
            for &c in &board {
                mask |= 1 << c;
            }
            for (p, &[a, b]) in pairs.iter().enumerate() {
                let value = if mask & (1 << a | 1 << b) != 0 {
                    INVALID
                } else {
                    tables.buckets[i].u16(cls * PAIRS + pair_index(permute_card(a, g), permute_card(b, g)))
                };
                values[2 * p..2 * p + 2].copy_from_slice(&value.to_le_bytes());
            }
            digest.update(&values);
        }
        report.insert((*street).into(), json!({"boards": count, "sha256": hex(&digest.finalize())}));
    }
    debug_assert_eq!(PERMS.len(), 24);
    Value::Object(report)
}

/// The lookup digests Python's deleted `differential lookups` wrote: for each tree, a SHA-256 over `count`
/// seeded lookups of a node, the bucket of a hand on that node's street, the
/// node's tokens and its served probability bytes.
pub fn lookup_report(bundle: &ServingBundle, count: usize, seed: u32) -> Result<Value, BundleError> {
    let mut trees = Vec::new();
    for (d, tree) in bundle.trees.iter().enumerate() {
        let mut generator = SplitMix32::new(seed.wrapping_add(d as u32));
        let mut digest = Sha256::new();
        for _ in 0..count {
            let v = generator.next() as usize % tree.len();
            let cards = draw(&mut generator, 2 + BOARD_SIZES[tree.street[v] as usize]);
            let bucket = bundle.tables.bucket([cards[0], cards[1]], &cards[2..])? as usize;
            digest.update(format!("{v}:{bucket}:{}:", tree.actions(v).join(",")).as_bytes());
            digest.update(bundle.probabilities(d, v, bucket)?);
            digest.update(b"\n");
        }
        trees.push(
            json!({"depth": tree.depth, "nodes": tree.len(), "lookups": count, "sha256": hex(&digest.finalize())}),
        );
    }
    Ok(json!({"size": bundle.size, "trees": trees}))
}

/// Python's reports, recorded before its reader was deleted (P9.3c).
const RECORDED: &str = include_str!("bundle-digests.json");

/// The settings the recorded reports were made with.
pub const RECORDED_BOARDS: usize = 200;
pub const RECORDED_LOOKUPS: usize = 20_000;
pub const RECORDED_SEED: u32 = 0;

/// A bundle's identity, which names its recorded reports: the SHA-256 of a
/// line `<file>:<sha256>\n` for each file its manifest lists, in name order.
/// Unlike the manifest's own hash it leaves out when and by what the bundle
/// was written.
pub fn bundle_identity(bundle: &Path) -> Result<String, BundleError> {
    let path = bundle.join("manifest.json");
    let fail = |e: String| BundleError(format!("{}: {e}", path.display()));
    let text = std::fs::read(&path).map_err(|e| fail(e.to_string()))?;
    let manifest: Value = serde_json::from_slice(&text).map_err(|e| fail(e.to_string()))?;
    let files = manifest["files"].as_object().ok_or_else(|| fail("no files".into()))?;
    let mut names: Vec<&String> = files.keys().collect();
    names.sort();
    let mut digest = Sha256::new();
    for name in names {
        let sha = files[name]["sha256"].as_str().ok_or_else(|| fail(format!("no sha256 for {name}")))?;
        digest.update(format!("{name}:{sha}\n").as_bytes());
    }
    Ok(hex(&digest.finalize()))
}

/// Python's `buckets` and `lookups` reports of the bundle with this identity, at the recorded settings, if it was one of those recorded:
/// `(bundle, buckets, lookups)`.
pub fn recorded_reports(identity: &str) -> Option<(String, Value, Value)> {
    let doc: Value = serde_json::from_str(RECORDED).expect("bundle-digests.json is JSON");
    let entry = doc["bundles"].get(identity)?;
    Some((entry["bundle"].as_str()?.to_string(), entry["buckets"].clone(), entry["lookups"].clone()))
}

#[cfg(test)]
mod tests {
    use super::{Tree, TreeDoc};

    fn tree(text: &str) -> Tree {
        Tree::from_doc(serde_json::from_str::<TreeDoc>(text).unwrap()).unwrap()
    }

    #[test]
    fn reads_a_heads_up_tree_in_lists() {
        // Root: fold or call; the call's child is the flop's first node.
        let t = tree(
            r#"{"depth":50,"sha256":"x","width":[2,2,0,0],"history":["","c/"],"player":[1,0],"street":[0,1],
                "offset":[0,0],"tokens":[["f","c"],["k","b0"]],"children":[[-1,1],[-2,-3]],
                "measure":[[null,null],[null,0.3333333333333333]],"spr":[49.0,24.5]}"#,
        );
        assert_eq!(t.children(0), &[-1, 1]);
        assert_eq!(t.child(0, "c"), Some(Some(1)));
        assert_eq!(t.child(0, "f"), Some(None));
        assert_eq!(t.child(0, "k"), None);
        assert_eq!(t.measures(1), &[None, Some(1.0 / 3.0)]);
        assert_eq!(t.starts, [vec![0], vec![1], vec![], vec![]]);
        assert_eq!(t.spr, vec![49.0, 24.5]);
    }

    #[test]
    fn reads_a_graph_in_columns() {
        let t = tree(
            r#"{"depth":50,"sha256":"x","width":[3,0,0,0],"player":[0,1],"street":[0,0],"offset":[0,0],
                "token_sets":[["f","c","a"],["f","c"]],"tokens":[0,1],"children":[-1,1,-2,-3,-4],
                "measure_sets":[[null,null,9.5],[null,null]],"measure":[0,1],"spr":[33.0,10.0],
                "starts":[[],[],[],[]],"live":[7,6]}"#,
        );
        assert_eq!(t.children(1), &[-3, -4]);
        assert_eq!(t.measures(0), &[None, None, Some(9.5)]);
        assert_eq!(t.live, Some(vec![7, 6]));
    }

    #[test]
    fn refuses_children_that_do_not_match_the_actions() {
        let doc = r#"{"depth":50,"sha256":"x","width":[2,0,0,0],"history":[""],"player":[0],"street":[0],
            "offset":[0],"tokens":[["f","c"]],"children":[[-1]],"measure":[[null,null]],"spr":[1.0]}"#;
        assert!(Tree::from_doc(serde_json::from_str::<TreeDoc>(doc).unwrap()).is_err());
    }

    #[test]
    fn synthetic_bundles_read_as_python_read_them() {
        // The Rust synthetic bundles at seed 0 are among the recorded ones:
        // their buckets and lookups must be Python's to the byte.
        use super::*;
        use crate::history::dumps;
        let root = std::env::temp_dir().join(format!("rivermind-bundle-digests-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        for (name, abstraction, depths) in [("hu", "hu-m1", &[][..]), ("six", "6max-s1", &[50][..])] {
            let out = root.join(name);
            crate::reference::synthetic_bundle(&out, 0, abstraction, depths).unwrap();
            let (_, buckets, lookups) = recorded_reports(&bundle_identity(&out).unwrap()).expect("a recorded bundle");
            let bundle = ServingBundle::open(&out, true).unwrap();
            assert_eq!(
                dumps(&bucket_report(&bundle.tables, RECORDED_BOARDS, RECORDED_SEED)),
                dumps(&buckets),
                "{name}"
            );
            let ours = lookup_report(&bundle, RECORDED_LOOKUPS, RECORDED_SEED).unwrap();
            assert_eq!(dumps(&ours), dumps(&lookups), "{name}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }
}
