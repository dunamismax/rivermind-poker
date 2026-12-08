//! Local best response (P9.1; in Rust, P9.3c): a port of
//! `rivermind/bots/blueprint/lbr.py`, which it replaces.
//!
//! Local best response (LBR; Lisý and Bowling, 2017) is a cheap lower bound
//! on how exploitable a policy is. It plays real hands against the policy and
//! keeps a **range**: a weight for every pair of hole cards the policy might
//! hold, starting even over the pairs its own cards and the board leave, and
//! multiplied after each of the policy's actions by the probability the policy
//! gives that action with that pair. It never sees the policy's cards.
//!
//! At each of its own decisions it chooses by equity against that range,
//! assuming the hand is then checked or called down to the showdown. With `wp`
//! its chance of winning (ties half), `pot` everything in the middle and
//! `call` what calling adds, calling is worth `wp × pot − (1 − wp) × call`
//! over folding. A raise is worth
//! `fp × pot + (1 − fp) × (wc × (pot + m) − (1 − wc) × (call + m))`, where `fp` is the share of the range the
//! policy folds to it, `m` the part of the raise the policy can match and `wc`
//! the equity against the part of the range that does not fold. It folds only
//! when every choice is worth less than folding. Its raises are fractions of
//! the called pot (half and the whole pot by default) and all-in.
//!
//! Whatever it plays, LBR sees only its own cards and the public actions, so
//! its expected winnings are a lower bound on the policy's exploitability. The
//! equity is exact on the flop, turn and river, enumerating every runout, and
//! estimated before the flop from `samples` random boards, drawn as NumPy's
//! `Generator.choice` draws them.
//!
//! LBR models the policy with the policy itself: for each pair it reads the
//! probabilities the policy's info set holds at the node the policy is at,
//! after the policy's own random mapping of off-tree sizes (a known small
//! advantage over a strict LBR, recorded in every report).
//!
//! At a table of more than two (`play_table`), LBR sits in one seat beside
//! copies of the policy, plays the policy's own strategy until every opponent
//! but one has folded, and its local best response from then on; a deal's
//! value is its winnings less those of the same seat when the policy plays the
//! same hand with the same draws in every seat.
//!
//! The draws, seeds, blocks and sums are Python's, so a recorded report's
//! result reproduces from the same settings: a run is a function of its
//! settings and the model whatever the thread count.

use std::collections::{BTreeMap, HashMap};
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{Map, Value, json};

use crate::bundle::ServingBundle;
use crate::cards::Card;
use crate::duplicate::{self, Models, Spec, deck_for, py_round, search_settings_for, seed_int};
use crate::evaluator::Ranker;
use crate::iso::{PAIRS, pair_cards, pair_index};
use crate::multiway::{ACTIONS, CLASSES, MultiwayPolicy, early_options, is_early_first, sum4};
use crate::multiway_search::{MultiwaySearchPolicy, evaluation_settings as mw_evaluation_settings};
use crate::nprandom::Pcg64;
use crate::policy::{BlueprintPolicy, Stats, bump};
use crate::pyrandom::PythonRandom;
use crate::search::{SearchModel, SearchPolicy};
use crate::state::{Action, HandConfig, HandState, Street, apply, start_hand};
use crate::view::{SeatView, seat_view};

/// LBR's raises as fractions of the called pot, besides all-in.
pub const SIZES: [(i64, i64); 2] = [(1, 2), (1, 1)];
/// Random boards for the equity before the flop.
pub const SAMPLES: usize = 1_000;
/// Deals per block; each block starts a fresh policy.
pub const BLOCK: u64 = 25;
pub const FORMAT: u64 = 1;
pub const KIND: &str = "rivermind-lbr";
/// How LBR models a searching bot (`--level search|turn-search`), recorded
/// beside the method, which stays the blueprint's so that the gate can
/// compare the two reports (`comparable`).
pub const SEARCH_MODEL: &str = "at a searched decision LBR reads every pair's probabilities from the bot's solve of it, the solve the bot plays from (a second solve of the same inputs, without the bot's own earlier actions held for its real hand, where it had acted on that street), and probes each of its raises with a solve of the bot's decision after it; elsewhere it reads the blueprint as for a bundle. After a searched turn the river's ranges are the ones the bot carries from its own turn solve";

/// LBR's choice: -1 to fold, 0 to check or call, `i + 1` for `raises[i]`.
///
/// `raises` holds, for each raise, the chips the policy can match beyond the
/// call (`m`), the share of its range that folds (`fp`) and LBR's equity
/// against the rest of the range. Ties go to the more passive choice.
pub fn choose(wp: f64, pot: f64, call: f64, raises: &[(f64, f64, f64)], can_fold: bool) -> i64 {
    let (mut best, mut value) = (0i64, wp * pot - (1.0 - wp) * call);
    for (i, &(m, fp, wc)) in raises.iter().enumerate() {
        let u = fp * pot + (1.0 - fp) * (wc * (pot + m) - (1.0 - wc) * (call + m));
        if u > value + 1e-9 {
            best = i as i64 + 1;
            value = u;
        }
    }
    if can_fold && value < -1e-9 {
        return -1;
    }
    best
}

fn mask(cards: &[Card]) -> u64 {
    cards.iter().fold(0, |m, &c| m | 1 << c)
}

fn pairs() -> &'static [[Card; 2]] {
    static PAIRS_CARDS: std::sync::OnceLock<Vec<[Card; 2]>> = std::sync::OnceLock::new();
    PAIRS_CARDS.get_or_init(pair_cards)
}

/// Every `k`-card combination of `cards`, in `itertools.combinations` order.
fn runouts(cards: &[Card], k: usize) -> Vec<Vec<Card>> {
    crate::evaluator::combinations(cards, k)
}

fn binomial(n: u64, k: u64) -> u64 {
    (0..k).fold(1, |acc, i| acc * (n - i) / (i + 1))
}

/// How one hand fares against each pair on a board finished at random: per
/// pair, the wins (ties half) and the runouts counted (`lbr.Showdowns`).
///
/// Every runout is enumerated from the flop on, and before the flop when there
/// are at most `samples`; otherwise `samples` runouts are drawn. A pair is
/// counted on a runout only when it shares no card with it.
#[derive(Clone, Debug)]
pub struct Showdowns {
    pub wins: Vec<f64>,
    pub counted: Vec<f64>,
    hole: [Card; 2],
    board: Vec<Card>,
    /// The pairs worked out so far (an exact board's are kept between decisions).
    done: Vec<bool>,
    runouts: Vec<Vec<Card>>,
}

impl Showdowns {
    /// Showdowns for the pairs `live` marks; draws a pre-flop sample from `rng` as Python does.
    pub fn new(
        hole: [Card; 2],
        board: &[Card],
        live: &[bool],
        rng: &mut Pcg64,
        samples: usize,
    ) -> Result<Showdowns, String> {
        let seen = mask(&hole) | mask(board);
        let unseen: Vec<Card> = (0..52).filter(|&c| seen & (1 << c) == 0).collect();
        let need = 5 - board.len();
        let runouts = if board.len() >= 3 || binomial(unseen.len() as u64, need as u64) <= samples as u64 {
            runouts(&unseen, need)
        } else {
            (0..samples)
                .map(|_| rng.choice_without_replacement(unseen.len(), need).into_iter().map(|i| unseen[i]).collect())
                .collect()
        };
        let mut out = Showdowns {
            wins: vec![0.0; PAIRS],
            counted: vec![0.0; PAIRS],
            hole,
            board: board.to_vec(),
            done: vec![false; PAIRS],
            runouts,
        };
        out.extend(live)?;
        Ok(out)
    }

    /// Whether these showdowns are exact for `hole` on `board` and can serve another decision there.
    fn reusable(&self, hole: [Card; 2], board: &[Card]) -> bool {
        board.len() >= 3 && self.hole == hole && self.board == board
    }

    /// Work out the pairs `live` marks that are not done yet.
    fn extend(&mut self, live: &[bool]) -> Result<(), String> {
        let todo: Vec<usize> = (0..PAIRS).filter(|&p| live[p] && !self.done[p]).collect();
        if todo.is_empty() {
            if live.iter().all(|&l| !l) {
                return Err("the range is empty".into());
            }
            return Ok(());
        }
        let ranker = Ranker::get();
        let cards = pairs();
        let fixed = mask(&self.hole) | mask(&self.board);
        let mut wins = vec![0.0f64; todo.len()];
        let mut counted = vec![0.0f64; todo.len()];
        let mut mine = [0u8; 7];
        let mut theirs = [0u8; 7];
        let n = self.board.len();
        mine[..2].copy_from_slice(&self.hole);
        mine[2..2 + n].copy_from_slice(&self.board);
        theirs[2..2 + n].copy_from_slice(&self.board);
        for runout in &self.runouts {
            mine[2 + n..].copy_from_slice(runout);
            theirs[2 + n..].copy_from_slice(runout);
            let ours = ranker.rank7(&mine);
            let run = mask(runout);
            for (k, &p) in todo.iter().enumerate() {
                let pair = cards[p];
                let m = mask(&pair);
                if m & run != 0 {
                    continue;
                }
                debug_assert!(m & fixed & !mask(&self.hole) == 0, "a live pair holds a board card");
                theirs[..2].copy_from_slice(&pair);
                let them = ranker.rank7(&theirs);
                wins[k] += if ours < them {
                    1.0
                } else if ours == them {
                    0.5
                } else {
                    0.0
                };
                counted[k] += 1.0;
            }
        }
        for (k, &p) in todo.iter().enumerate() {
            self.wins[p] = wins[k];
            self.counted[p] = counted[k];
            self.done[p] = true;
        }
        Ok(())
    }

    /// The chance of winning against pairs weighted by `weights`, or 0.5 against an empty range.
    pub fn equity(&self, weights: &[f64]) -> f64 {
        let total = dot(weights, &self.counted);
        if total > 0.0 { dot(weights, &self.wins) / total } else { 0.5 }
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// A node's probabilities for every bucket, borrowing as the policy does where
/// a bucket has no data (`PolicyModel.matrix`).
struct Matrix {
    n: usize,
    rows: Vec<f64>,
}

/// The policy's probabilities by pair at one decision, and the real action of each choice.
#[derive(Clone, Debug)]
pub struct Probabilities {
    pub n: usize,
    /// `PAIRS × n`, by pair.
    pub matrix: Vec<f64>,
    pub actions: Vec<Option<Action>>,
}

/// Each pair's probability of `action`, or `None` when every pair plays it alike (`lbr.likelihood`).
pub fn likelihood(probs: Option<&Probabilities>, action: Action) -> Option<Vec<f64>> {
    let probs = probs?;
    let picked: Vec<usize> = (0..probs.n).filter(|&i| probs.actions[i] == Some(action)).collect();
    Some((0..PAIRS).map(|p| picked.iter().fold(0.0, |acc, &i| acc + probs.matrix[p * probs.n + i])).collect())
}

/// The policy LBR plays against.
#[allow(clippy::large_enum_variant)] // one a block
pub enum Policy<'a> {
    HeadsUp(BlueprintPolicy<'a>),
    Table(MultiwayPolicy<'a>),
    /// A heads-up bundle that searches its river, or its turn and river
    /// (`search.rs`, P5.8), modelled by its solves (`SearchPolicy::record_models`).
    Search(SearchPolicy<'a>),
    /// A 3-to-9-seat model that searches postflop and unequal-stack preflop
    /// subgames (`multiway_search.rs`, P9.14).
    MultiwaySearch(MultiwaySearchPolicy<'a>),
}

impl Policy<'_> {
    fn bundle(&self) -> &ServingBundle {
        match self {
            Policy::HeadsUp(p) => &p.bundle,
            Policy::Table(p) => &p.bundle,
            Policy::Search(p) => &p.blueprint.bundle,
            Policy::MultiwaySearch(p) => &p.blueprint.bundle,
        }
    }

    pub fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, String> {
        match self {
            Policy::HeadsUp(p) => p.act(view, rng),
            Policy::Table(p) => p.act(view, rng),
            Policy::Search(p) => p.act(view, rng),
            Policy::MultiwaySearch(p) => p.act(view, rng),
        }
        .map_err(|e| e.0)
    }

    pub fn new_hand(&mut self) {
        match self {
            Policy::HeadsUp(p) => p.new_hand(),
            Policy::Table(p) => p.new_hand(),
            Policy::Search(p) => p.new_hand(),
            Policy::MultiwaySearch(p) => p.new_hand(),
        }
    }

    /// The blueprint's statistics (for a searching bot, those of the
    /// decisions it left to its blueprint).
    pub fn stats(&self) -> &Stats {
        match self {
            Policy::HeadsUp(p) => &p.stats,
            Policy::Table(p) => &p.stats,
            Policy::Search(p) => &p.blueprint.stats,
            Policy::MultiwaySearch(p) => &p.blueprint.stats,
        }
    }

    /// The statistics a report records: the blueprint's, with a searching
    /// bot's counts of searches beside them.
    pub fn report_stats(&self) -> Stats {
        let mut out = self.stats().clone();
        if let Policy::Search(p) = self {
            out.extend(p.stats.iter().map(|(k, &v)| (k.clone(), v)));
        } else if let Policy::MultiwaySearch(p) = self {
            out.extend(p.stats.iter().map(|(k, &v)| (k.clone(), v)));
        }
        out
    }

    fn set_stats(&mut self, stats: Stats) {
        match self {
            Policy::HeadsUp(p) => p.stats = stats,
            Policy::Table(p) => p.stats = stats,
            Policy::Search(p) => p.blueprint.stats = stats,
            Policy::MultiwaySearch(p) => p.blueprint.stats = stats,
        }
    }

    fn probe(&mut self, view: &SeatView, rng: &mut PythonRandom) -> (usize, Option<usize>) {
        match self {
            Policy::HeadsUp(p) => p.probe(view, rng),
            Policy::Table(p) => p.probe(view, rng),
            Policy::Search(p) => p.blueprint.probe(view, rng),
            Policy::MultiwaySearch(p) => p.blueprint.probe(view, rng),
        }
    }

    fn real_action_at(&mut self, view: &SeatView, d: usize, node: usize, token: &str) -> Action {
        match self {
            Policy::HeadsUp(p) => p.real_action_at(view, d, node, token),
            Policy::Table(p) => p.real_action_at(view, d, node, token),
            Policy::Search(p) => p.blueprint.real_action_at(view, d, node, token),
            Policy::MultiwaySearch(p) => p.blueprint.real_action_at(view, d, node, token),
        }
    }
}

/// A searched decision's model as LBR's `Probabilities`: every pair's row, a
/// pair the board blocks left at zero.
fn searched_probabilities(model: SearchModel) -> Probabilities {
    let n = model.actions.len();
    let h = model.hands.len();
    let mut matrix = vec![0.0; PAIRS * n];
    for (i, hand) in model.hands.iter().enumerate() {
        let p = pair_index(hand[0], hand[1]);
        for a in 0..n {
            matrix[p * n + a] = model.probabilities[a * h + i];
        }
    }
    Probabilities { n, matrix, actions: model.actions.into_iter().map(Some).collect() }
}

/// Whether a decision is a nine-seat early seat's first, and its probabilities by pair if so.
enum Early {
    No,
    /// An early first decision without a row: every pair plays the same fallback.
    NoRow,
    Probabilities(Probabilities),
}

/// A policy's action probabilities for every pair at once, as its `act` would play them (`lbr.PolicyModel`).
pub struct Model<'a> {
    pub policy: Policy<'a>,
    matrices: HashMap<(usize, usize), Option<Rc<Matrix>>>,
    buckets: HashMap<Vec<Card>, Rc<Vec<i32>>>,
}

impl<'a> Model<'a> {
    pub fn new(policy: Policy<'a>) -> Model<'a> {
        Model { policy, matrices: HashMap::new(), buckets: HashMap::new() }
    }

    fn matrix(&mut self, d: usize, node: usize) -> Option<Rc<Matrix>> {
        if let Some(found) = self.matrices.get(&(d, node)) {
            return found.clone();
        }
        let bundle = self.policy.bundle();
        let tree = &bundle.trees[d];
        let n = tree.actions(node).len();
        let s = tree.street[node] as usize;
        let width = tree.width[s];
        let first = bundle.base[d][s] + tree.offset[node] as usize;
        let strategy = &bundle.strategy;
        let count = bundle.buckets[s];
        let totals: Vec<f64> = (0..count).map(|b| strategy.total(first + b * width, n)).collect();
        let have: Vec<usize> = (0..count).filter(|&b| totals[b] > 0.0).collect();
        let out = if have.is_empty() {
            None
        } else {
            let mut rows = vec![0.0; count * n];
            let mut k = 0; // the first bucket with data at or above b
            for b in 0..count {
                while k < have.len() && have[k] < b {
                    k += 1;
                }
                let src = if totals[b] > 0.0 {
                    b
                } else {
                    let upper = have[k.min(have.len() - 1)];
                    let lower = if k == 0 { have[0] } else { have[k - 1] };
                    // The nearest, ties to the lower.
                    if lower.abs_diff(b) <= upper.abs_diff(b) { lower } else { upper }
                };
                let sum = totals[src];
                for i in 0..n {
                    rows[b * n + i] = strategy.value(first + src * width + i) / sum;
                }
            }
            Some(Rc::new(Matrix { n, rows }))
        };
        if self.matrices.len() > 4096 {
            self.matrices.clear();
        }
        self.matrices.insert((d, node), out.clone());
        out
    }

    /// Every pair's bucket on `board`, -1 for a pair that shares a card with it (`lbr.all_buckets`).
    fn buckets(&mut self, board: &[Card]) -> Rc<Vec<i32>> {
        if let Some(found) = self.buckets.get(board) {
            return found.clone();
        }
        let tables = &self.policy.bundle().tables;
        let out: Rc<Vec<i32>> =
            Rc::new(pairs().iter().map(|&pair| tables.bucket(pair, board).map_or(-1, |b| b as i32)).collect());
        if self.buckets.len() > 64 {
            self.buckets.clear();
        }
        self.buckets.insert(board.to_vec(), out.clone());
        out
    }

    /// The depth class and node the policy is at for `view`, leaving the policy as it was.
    pub fn node(&mut self, view: &SeatView, rng: &mut PythonRandom) -> (usize, Option<usize>) {
        self.policy.probe(view, rng)
    }

    /// The policy's action, and every pair's probabilities at the node it acted at (`None` when any pair would check or call).
    pub fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<(Action, Option<Probabilities>), String> {
        match self.early_probabilities(view) {
            Early::No => {}
            Early::NoRow => return Ok((self.policy.act(view, rng)?, None)),
            Early::Probabilities(p) => return Ok((self.policy.act(view, rng)?, Some(p))),
        }
        let lost = self.policy.stats().get("lost").copied();
        let action = self.policy.act(view, rng)?;
        // A searched decision: every pair's row from the bot's solve.
        if let Policy::Search(p) = &mut self.policy
            && let Some(model) = p.last_model.take()
        {
            return Ok((action, Some(searched_probabilities(model))));
        }
        if let Policy::MultiwaySearch(p) = &mut self.policy
            && let Some(model) = p.last_model.take()
        {
            return Ok((action, Some(searched_probabilities(model))));
        }
        if self.policy.stats().get("lost").copied() != lost {
            return Ok((action, None));
        }
        let (d, node) = self.node(view, &mut PythonRandom::new(0));
        Ok((action, self.probabilities(view, d, node)))
    }

    /// Every pair's probabilities at a decision to come (LBR's probe of a
    /// raise): the rows at the node the policy's mapping reaches, or a
    /// searching bot's solve of it (`SearchPolicy::probe_model`), which leaves
    /// the bot as it was. `None` when the policy checks or calls with any pair.
    pub fn probe_probabilities(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Option<Probabilities> {
        if let Policy::Search(p) = &mut self.policy
            && let Some(model) = p.probe_model(view, rng)
        {
            return Some(searched_probabilities(model));
        }
        if let Policy::MultiwaySearch(p) = &mut self.policy
            && let Some(model) = p.probe_model(view, rng)
        {
            return Some(searched_probabilities(model));
        }
        let (d, node) = self.node(view, rng);
        self.probabilities(view, d, node)
    }

    /// A nine-seat early seat's first decision as the early table plays it, by pair.
    fn early_probabilities(&mut self, view: &SeatView) -> Early {
        let policy = match &self.policy {
            Policy::Table(p) => p,
            Policy::MultiwaySearch(p) if !p.searches(view) => &p.blueprint,
            _ => return Early::No,
        };
        let Some(nine) = &policy.nine else { return Early::No };
        if view.legal.is_none() || !is_early_first(view) {
            return Early::No;
        }
        let options = early_options(view, policy.abstraction);
        let depth = policy.bundle.trees[policy.depth_index(view)].depth;
        let Some(row) = nine.early.early_row(view, depth) else { return Early::NoRow };
        let allowed: Vec<f64> =
            ACTIONS.iter().map(|a| if options.iter().any(|(t, _)| t == a) { 1.0 } else { 0.0 }).collect();
        let mut fallback = [0.0; 4];
        let passive = if options.iter().any(|(t, _)| *t == "f") { 0 } else { 1 };
        fallback[passive] = 1.0;
        let by_class: Vec<[f64; 4]> = (0..CLASSES)
            .map(|c| {
                let at = (row * CLASSES + c) * 4;
                let w = &nine.early.weights[at..at + 4];
                let total = sum4(w);
                let probs: Vec<f64> =
                    (0..4).map(|i| if total > 0.0 { w[i] / total } else { 0.0 } * allowed[i]).collect();
                let sum = sum4(&probs);
                if sum > 0.0 { [probs[0] / sum, probs[1] / sum, probs[2] / sum, probs[3] / sum] } else { fallback }
            })
            .collect();
        let actions = ACTIONS.iter().map(|a| options.iter().find(|(t, _)| t == a).map(|(_, x)| *x)).collect();
        let classes = self.buckets(&[]);
        let matrix = classes.iter().flat_map(|&c| by_class[c as usize]).collect();
        Early::Probabilities(Probabilities { n: 4, matrix, actions })
    }

    /// Probabilities by pair and the real action of each choice, or `None` when the policy checks or calls with any pair.
    pub fn probabilities(&mut self, view: &SeatView, d: usize, node: Option<usize>) -> Option<Probabilities> {
        let node = node?;
        let m = self.matrix(d, node)?;
        let tokens: Vec<String> = self.policy.bundle().trees[d].actions(node).to_vec();
        let actions = tokens.iter().map(|t| Some(self.policy.real_action_at(view, d, node, t))).collect();
        let b = self.buckets(&view.board);
        let mut matrix = vec![0.0; PAIRS * m.n];
        for (p, &bucket) in b.iter().enumerate() {
            if bucket >= 0 {
                let at = bucket as usize * m.n;
                matrix[p * m.n..(p + 1) * m.n].copy_from_slice(&m.rows[at..at + m.n]);
            }
        }
        Some(Probabilities { n: m.n, matrix, actions })
    }
}

/// How a run is played.
#[derive(Clone, Debug)]
pub struct LbrSettings {
    pub deals: u64,
    pub seed: u64,
    pub stack_bb: i64,
    pub small_blind: i64,
    pub big_blind: i64,
    /// LBR's raises as fractions of the called pot, numerator and denominator, besides all-in.
    pub sizes: Vec<(i64, i64)>,
    pub samples: usize,
    /// More than two: LBR in one seat against the policy in every other (`play_table`).
    pub seats: usize,
}

impl Default for LbrSettings {
    fn default() -> LbrSettings {
        LbrSettings {
            deals: 1_000,
            seed: 0,
            stack_bb: 100,
            small_blind: 50,
            big_blind: 100,
            sizes: SIZES.to_vec(),
            samples: SAMPLES,
            seats: 2,
        }
    }
}

/// `str(Fraction(p, q))`.
pub fn fraction_text((p, q): (i64, i64)) -> String {
    if q == 1 { p.to_string() } else { format!("{p}/{q}") }
}

/// A fraction as `Fraction(text)` reads it, in lowest terms: `1/2`, `3`, `0.75`.
pub fn parse_fraction(text: &str) -> Result<(i64, i64), String> {
    fn gcd(a: i64, b: i64) -> i64 {
        if b == 0 { a.abs() } else { gcd(b, a % b) }
    }
    let bad = || format!("--size takes a fraction such as 1/2, not {text:?}");
    let (p, q) = if let Some((a, b)) = text.split_once('/') {
        (a.trim().parse::<i64>().map_err(|_| bad())?, b.trim().parse::<i64>().map_err(|_| bad())?)
    } else if let Some((a, b)) = text.split_once('.') {
        let scale = 10i64.checked_pow(b.len() as u32).ok_or_else(bad)?;
        let whole = if a.is_empty() { 0 } else { a.parse::<i64>().map_err(|_| bad())? };
        (whole * scale + b.parse::<i64>().map_err(|_| bad())?, scale)
    } else {
        (text.trim().parse::<i64>().map_err(|_| bad())?, 1)
    };
    if q == 0 {
        return Err(bad());
    }
    let g = gcd(p, q).max(1);
    let (p, q) = (p / g, q / g);
    Ok(if q < 0 { (-p, -q) } else { (p, q) })
}

/// What a block of deals added up to (`lbr.LbrResult`).
#[derive(Clone, Debug, Default)]
pub struct LbrResult {
    pub deals: u64,
    pub total: f64,
    pub total_squares: f64,
    pub button: f64,
    pub big_blind: f64,
    pub showdowns: u64,
    pub lbr: BTreeMap<String, u64>,
    pub policy: BTreeMap<String, u64>,
    /// At a table: LBR's own winnings, before the paired hand's are taken away.
    pub plain: f64,
    pub plain_squares: f64,
    /// At a table: hands in which LBR made a decision of its own.
    pub took_over: u64,
    /// At a table: the paired value summed by LBR's seat, the button's first.
    pub positions: Vec<f64>,
}

fn merge(into: &mut BTreeMap<String, u64>, from: &BTreeMap<String, u64>) {
    for (k, v) in from {
        *into.entry(k.clone()).or_insert(0) += v;
    }
}

impl LbrResult {
    pub fn add(&mut self, other: &LbrResult) {
        self.deals += other.deals;
        self.total += other.total;
        self.total_squares += other.total_squares;
        self.button += other.button;
        self.big_blind += other.big_blind;
        self.showdowns += other.showdowns;
        merge(&mut self.lbr, &other.lbr);
        merge(&mut self.policy, &other.policy);
        self.plain += other.plain;
        self.plain_squares += other.plain_squares;
        self.took_over += other.took_over;
        if !other.positions.is_empty() {
            if self.positions.is_empty() {
                self.positions = vec![0.0; other.positions.len()];
            }
            for (a, b) in self.positions.iter_mut().zip(&other.positions) {
                *a += b;
            }
        }
    }

    fn interval(&self, total: f64, squares: f64) -> (f64, f64) {
        let n = self.deals;
        let nf = n as f64;
        let mean = if n > 0 { total / nf } else { 0.0 };
        let variance = if n > 1 { (squares - nf * mean * mean) / (n - 1) as f64 } else { 0.0 };
        (mean, if n > 0 { 1.96 * (variance.max(0.0) / nf).sqrt() } else { 0.0 })
    }

    /// The result as Python's `LbrResult.summary` writes it.
    pub fn summary(&self, settings: &LbrSettings) -> Map<String, Value> {
        let n = self.deals;
        let nf = n as f64;
        let seats = settings.seats as u64;
        let bb = settings.big_blind as f64;
        let (mean, half) = self.interval(self.total, self.total_squares);
        let count = |name: &str| self.policy.get(name).copied().unwrap_or(0);
        let decisions = count("decisions");
        let mut out = Map::new();
        out.insert("deals".into(), json!(n));
        out.insert("hands".into(), json!(seats * n));
        out.insert("lbr_bb_per_100".into(), json!(py_round(100.0 * mean / bb, 2)));
        out.insert(
            "ci95_bb_per_100".into(),
            json!([py_round(100.0 * (mean - half) / bb, 2), py_round(100.0 * (mean + half) / bb, 2)]),
        );
        out.insert("mbb_per_hand".into(), json!(py_round(1000.0 * mean / bb, 1)));
        if seats > 2 {
            let (plain, plain_half) = self.interval(self.plain, self.plain_squares);
            out.insert("plain_bb_per_100".into(), json!(py_round(100.0 * plain / bb, 2)));
            out.insert(
                "plain_ci95_bb_per_100".into(),
                json!([py_round(100.0 * (plain - plain_half) / bb, 2), py_round(100.0 * (plain + plain_half) / bb, 2)]),
            );
            let positions: Map<String, Value> = if n > 0 {
                position_names(settings.seats)
                    .into_iter()
                    .zip(&self.positions)
                    .map(|(name, &v)| (name, json!(py_round(100.0 * v / nf / bb, 2))))
                    .collect()
            } else {
                Map::new()
            };
            out.insert("positions_bb_per_100".into(), Value::Object(positions));
            let share = if n > 0 { py_round(self.took_over as f64 / (seats * n) as f64, 4) } else { 0.0 };
            out.insert("took_over_share".into(), json!(share));
        } else {
            let per = |x: f64| if n > 0 { py_round(100.0 * x / nf / bb, 2) } else { 0.0 };
            out.insert("lbr_button_bb_per_100".into(), json!(per(self.button)));
            out.insert("lbr_big_blind_bb_per_100".into(), json!(per(self.big_blind)));
        }
        let share = if n > 0 { py_round(self.showdowns as f64 / (seats * n) as f64, 4) } else { 0.0 };
        out.insert("showdown_share".into(), json!(share));
        out.insert("lbr_actions".into(), json!(self.lbr));
        out.insert("policy_decisions".into(), json!(self.policy));
        let trained = if decisions > 0 { py_round(count("trained") as f64 / decisions as f64, 4) } else { 0.0 };
        out.insert("policy_trained_share".into(), json!(trained));
        out
    }
}

/// Each seat's position with the button at seat 0: BTN, SB, BB, UTG, then the
/// late seats counted back from the button (`lbr.position_names`).
pub fn position_names(seats: usize) -> Vec<String> {
    let mut names: Vec<String> = ["BTN", "SB", "BB"].map(String::from).to_vec();
    names.resize(seats.max(3), String::new());
    if seats > 3 {
        names[3] = "UTG".into();
        let mut late = ["CO", "HJ", "LJ"].into_iter();
        for seat in (4..seats).rev() {
            names[seat] = late.next().unwrap_or("").into();
        }
        let empty: Vec<usize> = (4..seats).filter(|&i| names[i].is_empty()).collect();
        for (k, seat) in empty.into_iter().enumerate() {
            names[seat] = format!("UTG+{}", k + 1);
        }
    }
    names.truncate(seats);
    names
}

fn street_name(street: Street) -> &'static str {
    match street {
        Street::Preflop => "preflop",
        Street::Flop => "flop",
        Street::Turn => "turn",
        Street::River => "river",
    }
}

fn passive(view: &SeatView) -> Action {
    let legal = view.legal.expect("the seat to act has legal actions");
    if legal.can_check { Action::CHECK } else { Action::CALL }
}

/// Every pair that shares no card with `hole`, weighted 1.
fn even_range(hole: [Card; 2]) -> Vec<f64> {
    let taken = mask(&hole);
    pairs().iter().map(|p| if mask(p) & taken == 0 { 1.0 } else { 0.0 }).collect()
}

fn drop_board(weights: &mut [f64], board: &[Card]) {
    let taken = mask(board);
    for (w, p) in weights.iter_mut().zip(pairs()) {
        if mask(p) & taken != 0 {
            *w = 0.0;
        }
    }
}

/// LBR against one policy (`lbr.LocalBestResponse`).
pub struct LocalBestResponse<'a> {
    pub model: Model<'a>,
    pub settings: LbrSettings,
    pub stats: BTreeMap<String, u64>,
    showdowns: Option<Showdowns>,
}

impl<'a> LocalBestResponse<'a> {
    pub fn new(policy: Policy<'a>, settings: LbrSettings) -> LocalBestResponse<'a> {
        LocalBestResponse { model: Model::new(policy), settings, stats: BTreeMap::new(), showdowns: None }
    }

    fn raises(&self, view: &SeatView) -> Vec<Action> {
        let legal = view.legal.expect("the seat to act has legal actions");
        let Some(kind) = legal.raise_kind else { return Vec::new() };
        let owed = view.current_bet - view.street_bets[view.seat];
        let mut tos: Vec<i64> = self
            .settings
            .sizes
            .iter()
            .map(|&(p, q)| {
                // round_chips(current_bet + p/q × (pot + owed)): floor(x + 1/2), in whole numbers.
                let n = 2 * (q as i128 * view.current_bet as i128 + p as i128 * (view.pot + owed) as i128) + q as i128;
                let to = n.div_euclid(2 * q as i128) as i64;
                to.clamp(legal.min_to, legal.max_to)
            })
            .collect();
        tos.push(legal.max_to);
        tos.sort_unstable();
        tos.dedup();
        tos.into_iter().map(|to| Action { kind, amount: Some(to) }).collect()
    }

    /// The showdowns for a decision: the last ones, extended, on the same exact board; otherwise new.
    fn take_showdowns(
        &mut self,
        hole: [Card; 2],
        board: &[Card],
        live: &[bool],
        rng: &mut Pcg64,
    ) -> Result<Showdowns, String> {
        match self.showdowns.take() {
            Some(mut s) if s.reusable(hole, board) => {
                s.extend(live)?;
                Ok(s)
            }
            _ => Showdowns::new(hole, board, live, rng, self.settings.samples),
        }
    }

    /// LBR's action for `seat` against `other`'s range `weights`.
    pub fn act(
        &mut self,
        state: &HandState,
        seat: usize,
        weights: &[f64],
        probe_rng: &mut PythonRandom,
        cards_rng: &mut Pcg64,
        other: usize,
    ) -> Result<Action, String> {
        let view = seat_view(state, seat);
        let legal = view.legal.ok_or("LBR is not the seat to act")?;
        let hole = view.hole_cards.ok_or("LBR holds no cards")?;
        let live: Vec<bool> = weights.iter().map(|&w| w > 0.0).collect();
        let showdowns = self.take_showdowns(hole, &view.board, &live, cards_rng)?;
        let wp = showdowns.equity(weights);
        let owed = view.current_bet - view.street_bets[seat];
        let call = legal.call;
        let pot = view.pot - (owed - call); // an all-in call for less gets the rest of the bet back
        let options = self.raises(&view);
        let total: f64 = weights.iter().sum();
        let mut raises = Vec::with_capacity(options.len());
        for &action in &options {
            let after = apply(state, action).map_err(|e| e.0)?;
            let added = action.amount.unwrap_or(0) - view.street_bets[seat];
            let matched = (added - owed).min(view.stacks[other].unwrap_or(0)).max(0);
            let (mut fp, mut wc) = (0.0, wp);
            if !after.is_over() && after.to_act == Some(other) {
                let opp = seat_view(&after, other);
                let probs = self.model.probe_probabilities(&opp, probe_rng);
                if let Some(fold) = likelihood(probs.as_ref(), Action::FOLD) {
                    fp = dot(&fold, weights) / total;
                    let rest: Vec<f64> = weights.iter().zip(&fold).map(|(w, f)| w * (1.0 - f)).collect();
                    wc = showdowns.equity(&rest);
                }
            }
            raises.push((matched as f64, fp, wc));
        }
        self.showdowns = Some(showdowns);
        let choice = choose(wp, pot as f64, call as f64, &raises, legal.can_fold && !legal.can_check);
        let street = street_name(view.street);
        if choice < 0 {
            bump(&mut self.stats, &format!("{street}_fold"));
            return Ok(Action::FOLD);
        }
        if choice == 0 {
            bump(&mut self.stats, &format!("{street}_{}", if legal.can_check { "check" } else { "call" }));
            return Ok(passive(&view));
        }
        let action = options[choice as usize - 1];
        let kind = if action.amount == Some(legal.max_to) { "all_in" } else { "raise" };
        bump(&mut self.stats, &format!("{street}_{kind}"));
        Ok(action)
    }

    /// One heads-up hand with seat 0 on the button: LBR's winnings and whether it reached a showdown.
    pub fn play(
        &mut self,
        deck: &[Card],
        lbr_seat: usize,
        stack: i64,
        config: HandConfig,
        rngs: (&mut PythonRandom, &mut PythonRandom, &mut Pcg64),
    ) -> Result<(i64, bool), String> {
        let (policy_rng, probe_rng, cards_rng) = rngs;
        self.model.policy.new_hand();
        self.showdowns = None;
        let mut state = start_hand(config, &[Some(stack), Some(stack)], 0, deck).map_err(|e| e.0)?;
        let other = 1 - lbr_seat;
        let hole = state.hole_cards[lbr_seat].ok_or("LBR was dealt no cards")?;
        let mut weights = even_range(hole);
        let mut board: Vec<Card> = Vec::new();
        while let Some(seat) = state.to_act {
            if state.board != board {
                board = state.board.clone();
                drop_board(&mut weights, &board);
            }
            if seat == lbr_seat {
                let action = self.act(&state, seat, &weights, probe_rng, cards_rng, other)?;
                state = apply(&state, action).map_err(|e| e.0)?;
                continue;
            }
            let view = seat_view(&state, other);
            let (action, probs) = self.model.act(&view, policy_rng)?;
            self.narrow(&mut weights, probs.as_ref(), action);
            state = apply(&state, action).map_err(|e| e.0)?;
        }
        let showdown = state.result.as_ref().ok_or("a finished hand without a result")?.showdown;
        Ok((state.final_stacks()[lbr_seat].unwrap_or(0) - stack, showdown))
    }

    fn narrow(&mut self, weights: &mut Vec<f64>, probs: Option<&Probabilities>, action: Action) {
        if let Some(seen) = likelihood(probs, action) {
            let updated: Vec<f64> = weights.iter().zip(&seen).map(|(w, s)| w * s).collect();
            if updated.iter().sum::<f64>() > 0.0 {
                *weights = updated;
            } else {
                bump(&mut self.stats, "range_emptied");
            }
        }
    }

    /// One hand at a table of `settings.seats`, seat 0 on the button, with LBR
    /// in `lbr_seat` and the policy everywhere else. Returns LBR's winnings,
    /// the same seat's winnings when the policy plays every seat with the same
    /// draws, whether LBR took over and whether the hand reached a showdown.
    #[allow(clippy::too_many_arguments)]
    pub fn play_table(
        &mut self,
        deck: &[Card],
        lbr_seat: usize,
        stack: i64,
        config: HandConfig,
        seeds: &[u64],
        probe_rng: &mut PythonRandom,
        cards_rng: &mut Pcg64,
    ) -> Result<(i64, i64, bool, bool), String> {
        let seats = self.settings.seats;
        let mut rngs: Vec<PythonRandom> = seeds.iter().map(|&s| PythonRandom::new(s)).collect();
        self.model.policy.new_hand();
        self.showdowns = None;
        let stacks = vec![Some(stack); seats];
        let mut state = start_hand(config, &stacks, 0, deck).map_err(|e| e.0)?;
        let hole = state.hole_cards[lbr_seat].ok_or("LBR was dealt no cards")?;
        let start = even_range(hole);
        let mut ranges: HashMap<usize, Vec<f64>> =
            (0..seats).filter(|&s| s != lbr_seat).map(|s| (s, start.clone())).collect();
        let mut board: Vec<Card> = Vec::new();
        let mut took = false;
        while let Some(seat) = state.to_act {
            if state.board != board {
                board = state.board.clone();
                for weights in ranges.values_mut() {
                    drop_board(weights, &board);
                }
            }
            if seat == lbr_seat {
                let left: Vec<usize> =
                    (0..seats).filter(|&s| s != seat && state.dealt_in[s] && !state.folded[s]).collect();
                let action = if let [only] = left[..] {
                    took = true;
                    let weights = ranges[&only].clone();
                    self.act(&state, seat, &weights, probe_rng, cards_rng, only)?
                } else {
                    self.model.policy.act(&seat_view(&state, seat), &mut rngs[seat])?
                };
                state = apply(&state, action).map_err(|e| e.0)?;
                continue;
            }
            let view = seat_view(&state, seat);
            let (action, probs) = self.model.act(&view, &mut rngs[seat])?;
            let mut weights = std::mem::take(ranges.get_mut(&seat).expect("an opponent's range"));
            self.narrow(&mut weights, probs.as_ref(), action);
            ranges.insert(seat, weights);
            state = apply(&state, action).map_err(|e| e.0)?;
        }
        let showdown = state.result.as_ref().ok_or("a finished hand without a result")?.showdown;
        let won = state.final_stacks()[lbr_seat].unwrap_or(0) - stack;
        if !took {
            return Ok((won, won, false, showdown));
        }
        let stats = self.model.policy.stats().clone();
        let mut rngs: Vec<PythonRandom> = seeds.iter().map(|&s| PythonRandom::new(s)).collect();
        self.model.policy.new_hand();
        let mut base = start_hand(config, &stacks, 0, deck).map_err(|e| e.0)?;
        while let Some(seat) = base.to_act {
            let action = self.model.policy.act(&seat_view(&base, seat), &mut rngs[seat])?;
            base = apply(&base, action).map_err(|e| e.0)?;
        }
        self.model.policy.set_stats(stats);
        Ok((won, base.final_stacks()[lbr_seat].unwrap_or(0) - stack, true, showdown))
    }
}

/// A fresh policy for `spec`, which `models` has opened.
fn policy_for<'m>(models: &'m Models, spec: &Spec) -> Result<Policy<'m>, String> {
    match spec {
        Spec::Blueprint(_) | Spec::Bundle(_) | Spec::Nine(_) => {}
        Spec::Search { flop, turn, safety, value_net, flop_value_net, turn_sizes, .. } => {
            let (bundle, _) = models.opened(spec)?;
            let mut policy =
                SearchPolicy::new(bundle, search_settings_for(*flop, *turn, *safety, *turn_sizes)).map_err(|e| e.0)?;
            if let Some(vn) = value_net {
                let net = models.value_net(vn)?;
                if net.is_flop() {
                    policy.flop_value_net = Some(net);
                } else {
                    policy.value_net = Some(net);
                }
            }
            if let Some(fvn) = flop_value_net {
                policy.flop_value_net = Some(models.value_net(fvn)?);
            }
            policy.record_models = true;
            return Ok(Policy::Search(policy));
        }
        Spec::MultiwaySearch { turn, flop, .. } => {
            let (bundle, early) = models.opened(spec)?;
            let mut policy =
                MultiwaySearchPolicy::new(bundle, early, mw_evaluation_settings(*turn, *flop)).map_err(|e| e.0)?;
            policy.record_models = true;
            return Ok(Policy::MultiwaySearch(policy));
        }
        _ => {
            return Err(format!(
                "LBR plays a checkpoint, a serving bundle, a nine-seat model or a searching bundle, not {}",
                spec.text()
            ));
        }
    }
    let (bundle, early) = models.opened(spec)?;
    Ok(if early.is_none() && spec.seats()? == 2 {
        Policy::HeadsUp(BlueprintPolicy::new(bundle).map_err(|e| e.0)?)
    } else {
        Policy::Table(MultiwayPolicy::new(bundle, early).map_err(|e| e.0)?)
    })
}

/// Deals `first` to `last - 1` with a fresh policy (`lbr.play_block`).
pub fn play_block(
    spec: &Spec,
    models: &Models,
    settings: &LbrSettings,
    first: u64,
    last: u64,
) -> Result<LbrResult, String> {
    let mut lbr = LocalBestResponse::new(policy_for(models, spec)?, settings.clone());
    let config = HandConfig::new(settings.small_blind, settings.big_blind, 0).map_err(|e| e.0)?;
    let stack = settings.stack_bb * settings.big_blind;
    let seed = settings.seed;
    let mut result = LbrResult::default();
    if settings.seats > 2 {
        let seats = settings.seats;
        result.positions = vec![0.0; seats];
        for deal in first..last {
            let deck = deck_for(seed, deal);
            let (mut paired, mut plain) = (0.0f64, 0.0f64);
            for lbr_seat in 0..seats {
                let l = lbr_seat as u64;
                let seeds: Vec<u64> = (0..seats as u64).map(|s| seed_int("lbr-seat", &[seed, deal, l, s])).collect();
                let mut probe = PythonRandom::new(seed_int("lbr-probe", &[seed, deal, l]));
                let mut cards = Pcg64::default_rng(&[seed_int("lbr-cards", &[seed, deal, l])]);
                let (won, base, took, showdown) = lbr
                    .play_table(&deck, lbr_seat, stack, config, &seeds, &mut probe, &mut cards)
                    .map_err(|e| format!("deal {deal}, LBR in seat {lbr_seat}: {e}"))?;
                paired += (won - base) as f64;
                plain += won as f64;
                result.positions[lbr_seat] += (won - base) as f64;
                result.took_over += took as u64;
                result.showdowns += showdown as u64;
            }
            paired /= seats as f64;
            plain /= seats as f64;
            result.deals += 1;
            result.total += paired;
            result.total_squares += paired * paired;
            result.plain += plain;
            result.plain_squares += plain * plain;
        }
    } else {
        for deal in first..last {
            let deck = deck_for(seed, deal);
            let mut won = [0i64; 2];
            for (lbr_seat, slot) in won.iter_mut().enumerate() {
                let l = lbr_seat as u64;
                let mut policy_rng = PythonRandom::new(seed_int("lbr-policy", &[seed, deal, l]));
                let mut probe = PythonRandom::new(seed_int("lbr-probe", &[seed, deal, l]));
                let mut cards = Pcg64::default_rng(&[seed_int("lbr-cards", &[seed, deal, l])]);
                let (w, showdown) = lbr
                    .play(&deck, lbr_seat, stack, config, (&mut policy_rng, &mut probe, &mut cards))
                    .map_err(|e| format!("deal {deal}, LBR in seat {lbr_seat}: {e}"))?;
                *slot = w;
                result.showdowns += showdown as u64;
            }
            let value = (won[0] + won[1]) as f64 / 2.0;
            result.deals += 1;
            result.total += value;
            result.total_squares += value * value;
            result.button += won[0] as f64;
            result.big_blind += won[1] as f64;
        }
    }
    result.lbr = lbr.stats.clone();
    result.policy = lbr.model.policy.report_stats();
    Ok(result)
}

/// LBR over `settings.deals` deals on `threads` threads, the blocks summed in
/// deal order: the same result whatever the thread count. `progress` sees the
/// total each time it grows.
pub fn run_lbr(
    spec: &Spec,
    models: &Models,
    settings: &LbrSettings,
    threads: usize,
    mut progress: impl FnMut(&LbrResult),
) -> Result<LbrResult, String> {
    let blocks: Vec<(u64, u64)> =
        (0..settings.deals).step_by(BLOCK as usize).map(|lo| (lo, settings.deals.min(lo + BLOCK))).collect();
    let next = AtomicUsize::new(0);
    let (send, receive) = std::sync::mpsc::channel::<(usize, Result<LbrResult, String>)>();
    let mut total = LbrResult::default();
    std::thread::scope(|scope| -> Result<(), String> {
        for _ in 0..threads.clamp(1, blocks.len().max(1)) {
            let send = send.clone();
            let (next, blocks) = (&next, &blocks);
            scope.spawn(move || {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(lo, hi)) = blocks.get(i) else { break };
                    let part = play_block(spec, models, settings, lo, hi);
                    if part.is_err() {
                        next.store(blocks.len(), Ordering::Relaxed);
                    }
                    if send.send((i, part)).is_err() {
                        break;
                    }
                }
            });
        }
        drop(send);
        let mut waiting: BTreeMap<usize, LbrResult> = BTreeMap::new();
        let mut added = 0;
        for (i, part) in receive.iter() {
            match part {
                Ok(part) => {
                    waiting.insert(i, part);
                }
                Err(e) => {
                    next.store(blocks.len(), Ordering::Relaxed);
                    return Err(e);
                }
            }
            while let Some(part) = waiting.remove(&added) {
                total.add(&part);
                added += 1;
                progress(&total);
            }
        }
        if added != blocks.len() { Err("a block was not played".into()) } else { Ok(()) }
    })?;
    Ok(total)
}

/// How the measure works: Python's words, so reports from either compare (`lbr.comparable`).
fn method(settings: &LbrSettings) -> Value {
    let raises: Vec<Value> = settings.sizes.iter().map(|&s| json!(fraction_text(s))).chain([json!("all-in")]).collect();
    let equity = format!("exact on the flop, turn and river; {} random boards before the flop", settings.samples);
    let assumes = "the hand is checked or called to the showdown after LBR's action; the policy's folds to each raise are read from its strategy";
    let raise_equity =
        "a raise is valued by LBR's equity against the part of the range that does not fold to it, not the whole range";
    let known_advantage = "LBR reads the policy's node after the policy's own random mapping of off-tree sizes, not only its probabilities";
    if settings.seats > 2 {
        json!({
            "name": "local best response from heads-up (after Lisý and Bowling, 2017)",
            "deviator": "LBR sits in one seat and the policy in every other; LBR plays the policy's own strategy until every opponent but one has folded, then the local best response against that opponent",
            "ranges": "one per opponent, kept from its own actions since the deal, without the cards the other opponents hold",
            "value": "LBR's winnings less those of the same seat when the policy plays the same hand with the same draws in every seat; that hand is played only when LBR took over, since otherwise it is the same hand",
            "why_paired": "the policy against copies of itself wins nothing on average over the seats of a deal, so the paired value estimates the same gain with less variance; the plain winnings are reported beside it",
            "raises": raises,
            "raise_unit": "fractions of the called pot",
            "equity": equity,
            "assumes": assumes,
            "raise_equity": raise_equity,
            "known_advantage": known_advantage,
            "known_gaps": "LBR never deviates while two or more opponents are in, and a decision the policy hands to RiverMind Easy (nine seats) leaves that opponent's range as it was",
        })
    } else {
        json!({
            "name": "local best response (Lisý and Bowling, 2017)",
            "raises": raises,
            "raise_unit": "fractions of the called pot, before the flop as after it",
            "equity": equity,
            "assumes": assumes,
            "raise_equity": raise_equity,
            "range": "even over the pairs LBR's cards and the board leave, times the policy's probability of each action it took",
            "known_advantage": known_advantage,
        })
    }
}

/// The order Python writes a method's entries in, for the Markdown.
const METHOD_ORDER: [&str; 13] = [
    "name",
    "deviator",
    "ranges",
    "value",
    "why_paired",
    "raises",
    "raise_unit",
    "equity",
    "assumes",
    "raise_equity",
    "range",
    "known_advantage",
    "known_gaps",
];

/// The report a run writes, without timings, so a rerun matches it exactly (`lbr.lbr_report`).
/// `policy` is `describe(spec)`, which checks the model's files.
pub fn lbr_report(policy: Value, settings: &LbrSettings, result: &LbrResult) -> Result<Value, String> {
    let seats = settings.seats;
    let game = if seats > 2 {
        json!({
            "rules": format!("no-limit Texas hold'em, 52-card deck, {seats} seats, no ante (docs/rules.md)"),
            "seats": seats,
            "blinds": [settings.small_blind, settings.big_blind],
            "stack_bb": settings.stack_bb,
            "format": format!("each deal played {seats} times, LBR once in every seat with the button at seat 0, fresh stacks each hand"),
            "interval": "95%, normal approximation over deals, every seat of a deal together",
        })
    } else {
        json!({
            "rules": "no-limit Texas hold'em, 52-card deck, heads-up, no ante (docs/rules.md)",
            "blinds": [settings.small_blind, settings.big_blind],
            "stack_bb": settings.stack_bb,
            "format": "each deal played twice, LBR on the button and in the big blind, fresh stacks each hand",
            "interval": "95%, normal approximation over deals, both seats of a deal together",
        })
    };
    let mut recorded = json!({
        "deals": settings.deals,
        "seed": settings.seed,
        "stack_bb": settings.stack_bb,
        "small_blind": settings.small_blind,
        "big_blind": settings.big_blind,
        "sizes": settings.sizes.iter().map(|&s| fraction_text(s)).collect::<Vec<_>>(),
        "samples": settings.samples,
    });
    if seats > 2 {
        recorded["seats"] = json!(seats);
    }
    let (commit, dirty) = duplicate::commit();
    Ok(json!({
        "format": FORMAT,
        "kind": KIND,
        "method": method(settings),
        "game": game,
        "seed": settings.seed,
        "settings": recorded,
        "policy": policy,
        "engine": crate::game::engine_identity(),
        "software": {"program": format!("rivermind-core {}", env!("CARGO_PKG_VERSION")), "commit": commit, "dirty": dirty},
        "result": result.summary(settings),
    }))
}

fn commas(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn f(v: &Value) -> f64 {
    v.as_f64().unwrap_or(0.0)
}

/// The report as Markdown (`lbr.render_markdown`).
pub fn render_markdown(report: &Value, name: &str, command: &str) -> String {
    let r = &report["result"];
    let s = &report["settings"];
    let search = match report["policy"]["spec"].as_str() {
        Some("search") => " searching its river in real time",
        Some("search-resolve") => " searching its river in real time with the Resolve safety gadget",
        Some("search-maxmargin") => " searching its river in real time with the Maxmargin safety gadget",
        Some("turn-search") => " searching its turn and river in real time",
        Some("turn-search-resolve") => " searching its turn and river in real time with the Resolve safety gadget",
        Some("turn-search-maxmargin") => " searching its turn and river in real time with the Maxmargin safety gadget",
        Some("flop-search") => " searching its flop, turn and river in real time",
        Some("flop-search-resolve") => {
            " searching its flop, turn and river in real time with the Resolve safety gadget"
        }
        Some("flop-search-maxmargin") => {
            " searching its flop, turn and river in real time with the Maxmargin safety gadget"
        }
        Some("multiway-search") => " searching multiway river and unequal-stack preflop subgames in real time",
        Some("multiway-turn-search") => {
            " searching multiway turn, river and unequal-stack preflop subgames in real time"
        }
        Some("multiway-flop-search") => {
            " searching multiway flop, turn, river and unequal-stack preflop subgames in real time"
        }
        _ => "",
    };
    let policy = if search.is_empty() { &report["policy"] } else { &report["policy"]["blueprint"] };
    let (lo, hi) = (f(&r["ci95_bb_per_100"][0]), f(&r["ci95_bb_per_100"][1]));
    let seats = s["seats"].as_u64().unwrap_or(2);
    let served = policy["spec"] == "bundle" || (policy["spec"] == "nine" && policy["kind"] == "bundle");
    let place = if seats > 2 { format!(" at {seats} seats") } else { String::new() };
    let model = ["bundle", "checkpoint", "model"].iter().find_map(|k| policy[*k].as_str()).unwrap_or("");
    let mut lines = vec![
        format!("# LBR: {name}"),
        String::new(),
        format!(
            "Local best response{place} against the {} `{model}` ({} iterations){search}, {} deals ({} hands) at {} big blinds, seed {}.",
            if served { "serving bundle" } else { "checkpoint" },
            commas(policy["iteration"].as_u64().unwrap_or(0)),
            commas(r["deals"].as_u64().unwrap_or(0)),
            commas(r["hands"].as_u64().unwrap_or(0)),
            s["stack_bb"],
            s["seed"],
        ),
        String::new(),
    ];
    if seats > 2 {
        let (plo, phi) = (f(&r["plain_ci95_bb_per_100"][0]), f(&r["plain_ci95_bb_per_100"][1]));
        lines.push(format!(
            "**LBR wins {:+.2} bb/100 ({lo:+.2} to {hi:+.2}) more than the policy in its seat, {:+.1} mbb a hand.** \
             That is a lower bound on how much one player could gain by changing its strategy at a table of these copies of the policy. \
             Its plain winnings were {:+.2} bb/100 ({plo:+.2} to {phi:+.2}); LBR played its own decisions in {:.1}% of hands.",
            f(&r["lbr_bb_per_100"]),
            f(&r["mbb_per_hand"]),
            f(&r["plain_bb_per_100"]),
            100.0 * f(&r["took_over_share"]),
        ));
        lines.extend([String::new(), "| LBR's seat | bb/100 more than the policy |".into(), "| --- | --- |".into()]);
        let by = r["positions_bb_per_100"].as_object().cloned().unwrap_or_default();
        for position in position_names(seats as usize) {
            if let Some(v) = by.get(&position) {
                lines.push(format!("| {position} | {:+.2} |", f(v)));
            }
        }
        lines.push(String::new());
    } else {
        lines.push(format!(
            "**LBR wins {:+.2} bb/100 ({lo:+.2} to {hi:+.2}), {:+.1} mbb a hand.** \
             That is a lower bound on how much a best response would win: the policy is at least this exploitable.",
            f(&r["lbr_bb_per_100"]),
            f(&r["mbb_per_hand"]),
        ));
        lines.extend([
            String::new(),
            "| | bb/100 |".into(),
            "| --- | --- |".into(),
            format!("| LBR on the button | {:+.2} |", f(&r["lbr_button_bb_per_100"])),
            format!("| LBR in the big blind | {:+.2} |", f(&r["lbr_big_blind_bb_per_100"])),
            String::new(),
        ]);
    }
    lines.extend([
        format!(
            "Showdowns: {:.1}% of hands. The policy's decisions from trained info sets: {:.1}%.",
            100.0 * f(&r["showdown_share"]),
            100.0 * f(&r["policy_trained_share"])
        ),
        String::new(),
        "## Method".into(),
        String::new(),
    ]);
    let method = report["method"].as_object().cloned().unwrap_or_default();
    for key in METHOD_ORDER.iter().filter(|k| method.contains_key(**k)) {
        let value = match &method[*key] {
            Value::Array(items) => {
                items.iter().map(|v| v.as_str().unwrap_or("").to_string()).collect::<Vec<_>>().join(", ")
            }
            other => other.as_str().unwrap_or("").to_string(),
        };
        lines.push(format!("- **{}:** {value}", key.replace('_', " ")));
    }
    if let Some(text) = report["search_model"].as_str() {
        lines.push(format!("- **search model:** {text}"));
    }
    lines.extend([String::new(), "## LBR's actions".into(), String::new()]);
    lines.extend(["| Street and action | Count |".into(), "| --- | --- |".into()]);
    for (k, v) in r["lbr_actions"].as_object().cloned().unwrap_or_default() {
        lines.push(format!("| {} | {} |", k.replace('_', " "), commas(v.as_u64().unwrap_or(0))));
    }
    let software = &report["software"];
    lines.extend([
        String::new(),
        "## Reproduce".into(),
        String::new(),
        "```sh".into(),
        command.to_string(),
        "```".into(),
        String::new(),
        format!(
            "Software: commit `{}`{}, {}. Engine source `{}`.",
            software["commit"].as_str().unwrap_or("unknown"),
            if software["dirty"] == true { " (dirty)" } else { "" },
            software["program"].as_str().unwrap_or(""),
            report["engine"]["source_sha256"].as_str().unwrap_or("").chars().take(12).collect::<String>(),
        ),
        String::new(),
    ]);
    lines.join("\n")
}

/// What makes two LBR reports measure differently, apart from their deals and seeds (`lbr.comparable`).
pub fn comparable(a: &Value, b: &Value) -> Vec<String> {
    if a["kind"] != KIND || b["kind"] != KIND {
        return vec!["not both LBR reports".into()];
    }
    let seats = |r: &Value| r["settings"]["seats"].as_u64().unwrap_or(2);
    let mut differ = Vec::new();
    if seats(a) != seats(b) {
        differ.push("seats".into());
    }
    if a["method"] != b["method"] {
        differ.push("method".into());
    }
    for key in ["blinds", "stack_bb"] {
        if a["game"].get(key) != b["game"].get(key) {
            differ.push(key.into());
        }
    }
    for key in ["sizes", "samples"] {
        if a["settings"].get(key) != b["settings"].get(key) {
            differ.push(key.into());
        }
    }
    differ
}

/// The promotion gate's LBR rule (P9.1, `lbr.check`): a replacement may not be
/// more exploitable than the incumbent's interval allows.
pub fn check(candidate: &Value, incumbent: &Value) -> Result<Value, String> {
    let differ = comparable(candidate, incumbent);
    if !differ.is_empty() {
        return Err(format!("the LBR reports were not measured alike: {} differ", differ.join(", ")));
    }
    let value = f(&candidate["result"]["lbr_bb_per_100"]);
    let (lo, hi) = (f(&candidate["result"]["ci95_bb_per_100"][0]), f(&candidate["result"]["ci95_bb_per_100"][1]));
    let ceiling = f(&incumbent["result"]["ci95_bb_per_100"][1]);
    let outcome = if value <= ceiling {
        "passed"
    } else if lo > ceiling {
        "failed"
    } else {
        "inconclusive"
    };
    Ok(json!({
        "lbr_bb_per_100": candidate["result"]["lbr_bb_per_100"],
        "ci95_bb_per_100": [lo, hi],
        "incumbent_lbr_bb_per_100": incumbent["result"]["lbr_bb_per_100"],
        "incumbent_ci95_bb_per_100": incumbent["result"]["ci95_bb_per_100"],
        "passed": outcome == "passed",
        "outcome": outcome,
    }))
}

/// The gate's verdict on an evaluation report (`duplicate::gate`), with the
/// LBR rule when both LBR reports are given (`blueprint gate`): the worse of
/// the two outcomes, and passed only when both pass.
pub fn gate_with_lbr(report: &Value, incumbent: Option<&str>, lbr: Option<(&Value, &Value)>) -> Result<Value, String> {
    let mut result = duplicate::gate(report, incumbent, duplicate::GATE_STACK_BB);
    if let Some((candidate, champion)) = lbr {
        for r in [candidate, champion] {
            if r["kind"] != KIND {
                return Err("an --lbr or --incumbent-lbr report is not an LBR report (blueprint lbr)".into());
            }
        }
        let found = check(candidate, champion)?;
        let order = ["missing", "failed", "inconclusive", "passed"];
        let rank = |v: &Value| order.iter().position(|o| v == o).unwrap_or(0);
        let worse = rank(&result["outcome"]).min(rank(&found["outcome"]));
        result["passed"] = json!(result["passed"] == true && found["passed"] == true);
        result["outcome"] = json!(order[worse]);
        result["lbr"] = found;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lbr_report(value: f64, lo: f64, hi: f64, extra: Value) -> Value {
        let mut settings = json!({"sizes": ["1/2", "1"], "samples": 1000});
        for (k, v) in extra.as_object().cloned().unwrap_or_default() {
            settings[k] = v;
        }
        json!({
            "kind": KIND,
            "method": {"name": "x"},
            "game": {"blinds": [50, 100], "stack_bb": 100},
            "settings": settings,
            "result": {"lbr_bb_per_100": value, "ci95_bb_per_100": [lo, hi]},
        })
    }

    #[test]
    fn checks_lbr_as_python_does() {
        let incumbent = lbr_report(120.0, 110.0, 130.0, json!({}));
        let outcome = |r: Value| check(&r, &incumbent).unwrap()["outcome"].clone();
        assert_eq!(outcome(lbr_report(129.0, 100.0, 158.0, json!({}))), "passed");
        assert_eq!(outcome(lbr_report(80.0, 70.0, 90.0, json!({}))), "passed");
        assert_eq!(outcome(lbr_report(135.0, 125.0, 145.0, json!({}))), "inconclusive");
        assert_eq!(outcome(lbr_report(150.0, 140.0, 160.0, json!({}))), "failed");
        assert_eq!(comparable(&lbr_report(1.0, 0.0, 2.0, json!({"samples": 10})), &incumbent), ["samples"]);
        assert_eq!(comparable(&lbr_report(1.0, 0.0, 2.0, json!({"seats": 6})), &incumbent), ["seats"]);
        let unlike = check(&lbr_report(1.0, 0.0, 2.0, json!({"sizes": ["1"]})), &incumbent);
        assert!(unlike.unwrap_err().contains("sizes"));
    }

    #[test]
    fn the_gate_takes_the_worse_outcome() {
        let row = |opponent: &str, lo: f64, hi: f64| json!({"opponent": opponent, "stack_bb": 100, "bb_per_100": (lo + hi) / 2.0, "ci95_bb_per_100": [lo, hi]});
        let report = json!({"results": [row("heuristic", 10.0, 30.0), row("calling_station", 5.0, 9.0)]});
        let plain = gate_with_lbr(&report, None, None).unwrap();
        assert_eq!((plain["passed"].clone(), plain["outcome"].clone()), (json!(true), json!("passed")));
        let (mine, theirs) = (lbr_report(135.0, 125.0, 145.0, json!({})), lbr_report(120.0, 110.0, 130.0, json!({})));
        let held = gate_with_lbr(&report, None, Some((&mine, &theirs))).unwrap();
        assert_eq!((held["passed"].clone(), held["outcome"].clone()), (json!(false), json!("inconclusive")));
        let fine = gate_with_lbr(&report, None, Some((&theirs, &mine))).unwrap();
        assert_eq!((fine["passed"].clone(), fine["lbr"]["passed"].clone()), (json!(true), json!(true)));
        let missing = gate_with_lbr(&report, Some("bundle:x"), Some((&theirs, &mine))).unwrap();
        assert_eq!(missing["outcome"], "missing");
        assert!(gate_with_lbr(&report, None, Some((&report, &mine))).is_err());
    }

    #[test]
    fn chooses_as_python_does() {
        // Calling is worth wp × pot − (1 − wp) × call.
        assert_eq!(choose(0.5, 300.0, 100.0, &[], true), 0);
        assert_eq!(choose(0.1, 300.0, 100.0, &[], true), -1);
        assert_eq!(choose(0.1, 300.0, 100.0, &[], false), 0);
        // A raise everyone folds to wins the pot.
        assert_eq!(choose(0.1, 300.0, 100.0, &[(200.0, 1.0, 0.1)], true), 1);
        // Ties go to the passive choice.
        assert_eq!(choose(0.5, 200.0, 0.0, &[(0.0, 0.0, 0.5)], true), 0);
    }

    #[test]
    fn names_positions_as_python_does() {
        assert_eq!(position_names(3), ["BTN", "SB", "BB"]);
        assert_eq!(position_names(6), ["BTN", "SB", "BB", "UTG", "HJ", "CO"]);
        assert_eq!(position_names(9), ["BTN", "SB", "BB", "UTG", "UTG+1", "UTG+2", "LJ", "HJ", "CO"]);
    }

    #[test]
    fn reads_fractions_as_python_does() {
        assert_eq!(parse_fraction("1/2"), Ok((1, 2)));
        assert_eq!(parse_fraction("2/4"), Ok((1, 2)));
        assert_eq!(parse_fraction("1"), Ok((1, 1)));
        assert_eq!(parse_fraction("0.75"), Ok((3, 4)));
        assert_eq!(fraction_text((1, 2)), "1/2");
        assert_eq!(fraction_text((1, 1)), "1");
    }

    /// Brute force: one hand against one pair on a board, every runout ranked with `evaluate`.
    fn brute(hole: [Card; 2], pair: [Card; 2], board: &[Card]) -> (f64, f64) {
        let seen = mask(&hole) | mask(&pair) | mask(board);
        let unseen: Vec<Card> = (0..52).filter(|&c| seen & (1 << c) == 0).collect();
        let (mut wins, mut counted) = (0.0, 0.0);
        for runout in runouts(&unseen, 5 - board.len()) {
            let mine: Vec<Card> = hole.iter().chain(board).chain(&runout).copied().collect();
            let theirs: Vec<Card> = pair.iter().chain(board).chain(&runout).copied().collect();
            let (a, b) = (crate::evaluator::evaluate(&mine), crate::evaluator::evaluate(&theirs));
            wins += if a < b {
                1.0
            } else if a == b {
                0.5
            } else {
                0.0
            };
            counted += 1.0;
        }
        (wins, counted)
    }

    #[test]
    fn showdowns_count_every_runout_from_the_flop() {
        let hole = [0, 5];
        let board = [12, 20, 33];
        let mut live = vec![false; PAIRS];
        let taken = mask(&hole) | mask(&board);
        let mut picked = Vec::new();
        for (p, pair) in pairs().iter().enumerate() {
            if mask(pair) & taken == 0 && p % 97 == 0 {
                live[p] = true;
                picked.push(p);
            }
        }
        let mut rng = Pcg64::default_rng(&[1]);
        let s = Showdowns::new(hole, &board, &live, &mut rng, SAMPLES).unwrap();
        for p in picked {
            assert_eq!((s.wins[p], s.counted[p]), brute(hole, pairs()[p], &board), "pair {p}");
        }
        // The equity against one pair is its share of wins.
        let mut w = vec![0.0; PAIRS];
        let p = (0..PAIRS).find(|&p| live[p]).unwrap();
        w[p] = 1.0;
        assert_eq!(s.equity(&w), s.wins[p] / s.counted[p]);
        assert_eq!(s.equity(&vec![0.0; PAIRS]), 0.5);
    }

    /// Leduc hold'em: six cards (two each of jack, queen and king), an ante of
    /// one chip each, a bet of two in the first round and four in the second,
    /// at most two bets a round, one private card each and one public card
    /// between the rounds. A pair with the public card wins, otherwise the
    /// higher card; a tie splits. Seat 0 acts first in both rounds. Small
    /// enough for the exact best response, which LBR may never beat.
    #[allow(clippy::needless_range_loop, clippy::type_complexity)]
    mod leduc {
        use std::collections::HashMap;

        use super::choose;
        use crate::pyrandom::PythonRandom;

        const CARDS: usize = 6;
        const BETS: [f64; 2] = [2.0, 4.0];

        pub type Strategy = HashMap<(usize, i64, Vec<String>), HashMap<char, f64>>;

        fn rank(card: usize) -> usize {
            card / 2
        }

        fn round_over(actions: &str) -> bool {
            actions == "cc" || (actions.len() >= 2 && actions.ends_with('c') && actions.contains('r'))
        }

        fn legal(actions: &str) -> Vec<char> {
            let raised = actions.matches('r').count();
            let mut out = if actions.ends_with('r') { vec!['f'] } else { Vec::new() };
            out.push('c');
            if raised < 2 {
                out.push('r');
            }
            out
        }

        fn contributions(rounds: &[String]) -> [f64; 2] {
            let mut put = [1.0, 1.0];
            for (r, actions) in rounds.iter().enumerate() {
                let mut bet = [0.0f64, 0.0];
                for (i, a) in actions.chars().enumerate() {
                    let top = bet[0].max(bet[1]);
                    match a {
                        'c' => bet[i % 2] = top,
                        'r' => bet[i % 2] = top + BETS[r],
                        _ => {}
                    }
                }
                put = [put[0] + bet[0], put[1] + bet[1]];
            }
            put
        }

        /// +1 when `mine` wins, -1 when it loses, 0 on a tie.
        fn showdown(mine: usize, theirs: usize, public: usize) -> f64 {
            let (a, b, p) = (rank(mine), rank(theirs), rank(public));
            if a == p && b != p {
                1.0
            } else if b == p && a != p {
                -1.0
            } else {
                (a as f64 - b as f64).signum() * if a == b { 0.0 } else { 1.0 }
            }
        }

        fn with(rounds: &[String], a: char) -> Vec<String> {
            let mut out = rounds.to_vec();
            out.last_mut().unwrap().push(a);
            out
        }

        /// A strategy for every info set of either seat, by private rank, public rank (-1 before it shows) and the betting.
        pub fn random_strategy(seed: u64) -> Strategy {
            fn visit(rounds: Vec<String>, rng: &mut PythonRandom, out: &mut Strategy) {
                let actions = rounds.last().unwrap().clone();
                if actions.ends_with('f') {
                    return;
                }
                if round_over(&actions) {
                    if rounds.len() == 1 {
                        let mut next = rounds.clone();
                        next.push(String::new());
                        visit(next, rng, out);
                    }
                    return;
                }
                let options = legal(&actions);
                let publics: Vec<i64> = if rounds.len() == 1 { vec![-1] } else { vec![0, 1, 2] };
                for private in 0..3 {
                    for &public in &publics {
                        let raw: Vec<f64> = options.iter().map(|_| rng.random().powi(2) + 1e-3).collect();
                        let total: f64 = raw.iter().sum();
                        let probs = options.iter().zip(&raw).map(|(&a, &x)| (a, x / total)).collect();
                        out.insert((private, public, rounds.clone()), probs);
                    }
                }
                for a in options {
                    visit(with(&rounds, a), rng, out);
                }
            }
            let mut out = Strategy::new();
            visit(vec![String::new()], &mut PythonRandom::new(seed), &mut out);
            out
        }

        /// `seat`'s expected winnings against `strategy` in the other seat, playing the best response or LBR.
        pub fn value(seat: usize, strategy: &Strategy, best: bool) -> f64 {
            let payoff = |rounds: &[String], mine: usize, theirs: usize, public: Option<usize>| -> f64 {
                let put = contributions(rounds);
                let actions = rounds.last().unwrap();
                if actions.ends_with('f') {
                    let folder = (actions.len() - 1) % 2;
                    return if folder == seat { -put[seat] } else { put[1 - seat] };
                }
                let s = showdown(mine, theirs, public.unwrap());
                if s > 0.0 {
                    put[1 - seat]
                } else if s < 0.0 {
                    -put[seat]
                } else {
                    0.0
                }
            };
            let equity_of = |mine: usize, w: &[f64], public: Option<usize>| -> f64 {
                let (mut won, mut total) = (0.0, 0.0);
                for o in 0..CARDS {
                    if w[o] == 0.0 {
                        continue;
                    }
                    match public {
                        Some(p) => {
                            won += w[o] * (showdown(mine, o, p) + 1.0) / 2.0;
                            total += w[o];
                        }
                        None => {
                            for p in (0..CARDS).filter(|&p| p != mine && p != o) {
                                won += w[o] / 4.0 * (showdown(mine, o, p) + 1.0) / 2.0;
                                total += w[o] / 4.0;
                            }
                        }
                    }
                }
                won / total
            };
            #[allow(clippy::too_many_arguments)]
            fn walk(
                rounds: Vec<String>,
                mine: usize,
                public: Option<usize>,
                w: Vec<f64>,
                seat: usize,
                strategy: &Strategy,
                best: bool,
                payoff: &dyn Fn(&[String], usize, usize, Option<usize>) -> f64,
                equity_of: &dyn Fn(usize, &[f64], Option<usize>) -> f64,
            ) -> f64 {
                let actions = rounds.last().unwrap().clone();
                let go = |r: Vec<String>, p: Option<usize>, w: Vec<f64>| {
                    walk(r, mine, p, w, seat, strategy, best, payoff, equity_of)
                };
                if actions.ends_with('f') || (round_over(&actions) && rounds.len() == 2) {
                    return (0..CARDS).filter(|&o| w[o] != 0.0).map(|o| w[o] * payoff(&rounds, mine, o, public)).sum();
                }
                if round_over(&actions) {
                    let mut total = 0.0;
                    for p in (0..CARDS).filter(|&p| p != mine) {
                        let chance: Vec<f64> =
                            (0..CARDS).map(|o| if o == mine || o == p { 0.0 } else { 0.25 }).collect();
                        let mut next = rounds.clone();
                        next.push(String::new());
                        total += go(next, Some(p), w.iter().zip(&chance).map(|(a, b)| a * b).collect());
                    }
                    return total;
                }
                let options = legal(&actions);
                let public_rank = public.map_or(-1, |p| rank(p) as i64);
                if actions.len() % 2 != seat {
                    let mut total = 0.0;
                    for &a in &options {
                        let probs: Vec<f64> =
                            (0..CARDS).map(|o| strategy[&(rank(o), public_rank, rounds.clone())][&a]).collect();
                        total += go(with(&rounds, a), public, w.iter().zip(&probs).map(|(x, y)| x * y).collect());
                    }
                    return total;
                }
                let values: HashMap<char, f64> =
                    options.iter().map(|&a| (a, go(with(&rounds, a), public, w.clone()))).collect();
                if best {
                    return values.values().copied().fold(f64::NEG_INFINITY, f64::max);
                }
                let mass: f64 = w.iter().sum();
                if mass == 0.0 {
                    return values[&'c'];
                }
                let put = contributions(&rounds);
                let pot = put[0] + put[1];
                let call = put[0].max(put[1]) - put[seat];
                let wp = equity_of(mine, &w, public);
                let mut raises = Vec::new();
                if options.contains(&'r') {
                    let after = with(&rounds, 'r');
                    let fold: Vec<f64> = (0..CARDS)
                        .map(|o| strategy[&(rank(o), public_rank, after.clone())].get(&'f').copied().unwrap_or(0.0))
                        .collect();
                    let fp = fold.iter().zip(&w).map(|(f, x)| f * x).sum::<f64>() / mass;
                    let stay: Vec<f64> = w.iter().zip(&fold).map(|(x, f)| x * (1.0 - f)).collect();
                    let wc = if stay.iter().sum::<f64>() > 0.0 { equity_of(mine, &stay, public) } else { wp };
                    raises.push((BETS[rounds.len() - 1], fp, wc));
                }
                let choice = choose(wp, pot, call, &raises, options.contains(&'f'));
                values[&match choice {
                    c if c < 0 => 'f',
                    0 => 'c',
                    _ => 'r',
                }]
            }
            let mut total = 0.0;
            for mine in 0..CARDS {
                let w: Vec<f64> = (0..CARDS).map(|o| if o == mine { 0.0 } else { 1.0 / 5.0 }).collect();
                total +=
                    walk(vec![String::new()], mine, None, w, seat, strategy, best, &payoff, &equity_of) / CARDS as f64;
            }
            total
        }
    }

    #[test]
    fn lbr_never_beats_the_best_response_on_leduc() {
        for seed in 0..12 {
            let strategy = leduc::random_strategy(seed);
            for seat in 0..2 {
                let best = leduc::value(seat, &strategy, true);
                let local = leduc::value(seat, &strategy, false);
                assert!(local <= best + 1e-9, "seed {seed}, seat {seat}: LBR {local} beat the best response {best}");
                // LBR is a real exploiter, not a bound met by playing badly: against random strategies it wins.
                assert!(local > 0.0, "seed {seed}, seat {seat}: LBR {local}");
            }
        }
    }

    #[test]
    fn lbr_is_the_best_response_to_a_calling_policy_on_leduc() {
        // Against a policy that always checks or calls, each round's raise adds to the pot on its own,
        // so raising with better than even chances, round by round, is the best response.
        let mut strategy = leduc::random_strategy(0);
        for probs in strategy.values_mut() {
            for (a, p) in probs.iter_mut() {
                *p = if *a == 'c' { 1.0 } else { 0.0 };
            }
        }
        for seat in 0..2 {
            let (best, local) = (leduc::value(seat, &strategy, true), leduc::value(seat, &strategy, false));
            assert!((best - local).abs() < 1e-9, "seat {seat}: {local} against {best}");
        }
    }

    fn test_bundle(variable: &str) -> Option<std::path::PathBuf> {
        std::env::var_os(variable).map(std::path::PathBuf::from)
    }

    fn settings(deals: u64, seats: usize) -> LbrSettings {
        LbrSettings { deals, seats, ..LbrSettings::default() }
    }

    /// Runs on a bundle are the same whatever the thread count, and every
    /// policy decision's row for the policy's own cards is what it played.
    #[test]
    fn heads_up_runs_repeat_and_model_the_policy() {
        let Some(path) = test_bundle("RIVERMIND_TEST_BUNDLE") else { return };
        let spec = Spec::Bundle(path);
        let mut models = Models::default();
        models.load(&spec).unwrap();
        let s = settings(60, 2);
        let one = run_lbr(&spec, &models, &s, 1, |_| {}).unwrap();
        let three = run_lbr(&spec, &models, &s, 3, |_| {}).unwrap();
        assert_eq!(one.summary(&s), three.summary(&s));
        assert_eq!(one.deals, 60);
        assert!(one.lbr.values().sum::<u64>() > 0 && one.policy["decisions"] > 0);

        let (bundle, _) = models.opened(&spec).unwrap();
        let mut model = Model::new(Policy::HeadsUp(BlueprintPolicy::new(bundle).unwrap()));
        let config = HandConfig::new(50, 100, 0).unwrap();
        let (mut checked, mut rng) = (0, PythonRandom::new(5));
        for deal in 0..200 {
            model.policy.new_hand();
            let mut state = start_hand(config, &[Some(10_000), Some(10_000)], 0, &deck_for(9, deal)).unwrap();
            while let Some(seat) = state.to_act {
                let view = seat_view(&state, seat);
                let (action, probs) = model.act(&view, &mut rng).unwrap();
                let Policy::HeadsUp(policy) = &model.policy else { unreachable!() };
                if let (Some(probs), Some(played)) = (&probs, &policy.last_probabilities) {
                    let [a, b] = view.hole_cards.unwrap();
                    let p = crate::iso::pair_index(a, b);
                    assert_eq!(&probs.matrix[p * probs.n..(p + 1) * probs.n], &played[..]);
                    assert!(probs.actions.contains(&Some(action)));
                    checked += 1;
                }
                state = apply(&state, action).unwrap();
            }
        }
        assert!(checked > 200, "{checked} decisions checked");
    }

    #[test]
    fn table_runs_repeat_and_take_over() {
        let Some(path) = test_bundle("RIVERMIND_TEST_SIX_BUNDLE") else { return };
        let spec = Spec::Bundle(path);
        let mut models = Models::default();
        models.load(&spec).unwrap();
        for seats in [6, 4] {
            let s = settings(30, seats);
            let one = run_lbr(&spec, &models, &s, 1, |_| {}).unwrap();
            let two = run_lbr(&spec, &models, &s, 2, |_| {}).unwrap();
            assert_eq!(one.summary(&s), two.summary(&s));
            assert!(one.took_over > 0 && one.positions.len() == seats);
            // A hand LBR never took over is the policy's own: the paired value only counts the others.
            assert!(one.plain != one.total);
        }
    }

    /// LBR against a searching bot (P5.8): recording its models and probing
    /// it change nothing it plays, a searched decision's row for the bot's
    /// own cards is what it drew from when it had not yet acted on that
    /// street, a probe sees the solve the bot then makes, and runs repeat
    /// whatever the threads.
    #[test]
    fn lbr_models_a_searching_bot() {
        use crate::search::SearchSettings;
        let Some(path) = test_bundle("RIVERMIND_TEST_BUNDLE") else { return };
        let spec = Spec::Bundle(path.clone());
        let mut models = Models::default();
        models.load(&spec).unwrap();
        let (bundle, _) = models.opened(&spec).unwrap();
        let config = HandConfig::new(50, 100, 0).unwrap();
        for turn in [false, true] {
            let quick = SearchSettings {
                iterations: 30,
                turn,
                turn_iterations: 4,
                rivers_per_iteration: 1,
                ..Default::default()
            };
            let mut plain = SearchPolicy::new(bundle, quick).unwrap();
            let mut modelled = Model::new(Policy::Search(SearchPolicy::new(bundle, quick).unwrap()));
            if let Policy::Search(p) = &mut modelled.policy {
                p.record_models = true;
            }
            let (mut rows, mut searched) = (0, 0);
            for deal in 0..200 {
                plain.new_hand();
                modelled.policy.new_hand();
                let (mut a, mut b) = (PythonRandom::new(deal), PythonRandom::new(deal));
                let mut probe = PythonRandom::new(1000 + deal);
                let mut state = start_hand(config, &[Some(10_000), Some(10_000)], 0, &deck_for(3, deal)).unwrap();
                while let Some(seat) = state.to_act {
                    let view = seat_view(&state, seat);
                    // A probe before the decision leaves the bot as it was.
                    let probed = modelled.probe_probabilities(&view, &mut probe);
                    let expected = plain.act(&view, &mut a).unwrap();
                    let (action, probs) = modelled.act(&view, &mut b).unwrap();
                    assert_eq!(action, expected, "deal {deal}");
                    let Policy::Search(bot) = &modelled.policy else { unreachable!() };
                    assert_eq!(bot.stats, plain.stats);
                    assert_eq!(bot.blueprint.stats, plain.blueprint.stats);
                    if let Some(played) = &bot.last_probabilities {
                        searched += 1;
                        let probs = probs.expect("a searched decision is modelled");
                        assert!(probs.actions.contains(&Some(action)));
                        let [x, y] = view.hole_cards.unwrap();
                        let p = crate::iso::pair_index(x, y);
                        let row = &probs.matrix[p * probs.n..(p + 1) * probs.n];
                        assert!((row.iter().sum::<f64>() - 1.0).abs() < 1e-5);
                        let acted = view.actions.iter().any(|r| r.street == view.street && r.seat == seat);
                        if !acted {
                            assert_eq!(row, &played[..]);
                            // Probed with the same mapping, the solve is the one played.
                            let probed = probed.expect("a searched decision is probed");
                            assert_eq!(probed.matrix, probs.matrix);
                            rows += 1;
                        }
                    } else if bot.searches(&view) {
                        assert!(bot.stats.contains_key("fallback"));
                    }
                    state = apply(&state, action).unwrap();
                }
            }
            assert!(rows > 5 && searched >= rows, "turn {turn}: {rows} rows, {searched} searched");
        }

        let search = Spec::Search {
            bundle: path,
            flop: false,
            turn: false,
            safety: crate::search::Safety::None,
            value_net: None,
            flop_value_net: None,
            turn_sizes: None,
        };
        let mut models = Models::default();
        models.load(&search).unwrap();
        let s = settings(20, 2);
        let one = run_lbr(&search, &models, &s, 1, |_| {}).unwrap();
        let two = run_lbr(&search, &models, &s, 2, |_| {}).unwrap();
        assert_eq!(one.summary(&s), two.summary(&s));
        assert!(one.policy.get("searched").copied().unwrap_or(0) > 0, "{:?}", one.policy);
    }

    #[test]
    fn the_range_starts_even_over_the_cards_left() {
        let w = even_range([0, 1]);
        assert_eq!(w.iter().sum::<f64>(), 1225.0);
        let mut w = w;
        drop_board(&mut w, &[2, 3, 4]);
        assert_eq!(w.iter().sum::<f64>(), (47 * 46 / 2) as f64);
    }
}
