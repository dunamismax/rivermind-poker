//! Play a heads-up serving bundle through a `SeatView` (P5.8): a port of
//! Python's `BlueprintPolicy`, held to it decision for decision until Python's
//! was deleted (P9.3c), and now the reference `pnpm bots:parity` holds the
//! TypeScript policy to (`reference`, whose tests pin Python's last output).
//!
//! Each decision replays the hand's real actions onto the abstract tree of the
//! depth class chosen from the effective stack: folds, checks and calls map
//! one for one, an all-in maps to all-in, and any other bet or raise maps to
//! one of the two abstract sizes bracketing it by the pseudo-harmonic rule.
//! When mapping leaves no abstract decision while the real hand goes on, the
//! bot re-enters the tree at the start of the current street, at the node
//! whose stack-to-pot ratio is closest to the real one, and replays the
//! street from there. Its own abstract choices are remembered per hand, so
//! replaying never redraws them, and every random draw comes from the
//! generator the caller passes in (D-8).
//!
//! The bot plays the served probabilities of its info set. One that training
//! never reached borrows the nearest bucket at the same node that has data,
//! and failing that the bot checks or calls. `stats` counts each case, with
//! the names Python uses.
//!
//! Search (P5.8) starts from the same place: `locate` is the node and depth
//! class this mapping puts a decision at.

use std::collections::{BTreeMap, HashMap};

use crate::abstraction::{
    Abstraction, ActionContext, abstract_actions_in, abstraction_named, action_context, street_level,
};
use crate::bundle::{BundleRef, FORMAT, ServingBundle, Tree};
use crate::cards::Card;
use crate::pyrandom::PythonRandom;
use crate::state::{Action, ActionKind, ActionRecord, Post, PostKind, Street};
use crate::view::SeatView;

/// Effective stacks below this many big blinds play the 50 big blind tree, others the 100.
pub const SPLIT_DEPTH_BB: f64 = 71.0;
/// Hands whose mapping the policy remembers.
pub const MEMORY: usize = 256;

/// The policy cannot play this bundle or this decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PolicyError(pub String);

impl std::fmt::Display for PolicyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PolicyError {}

/// Probability of mapping a size `x` between abstract sizes `a` < `b` to `a`
/// (Ganzfried and Sandholm, 2013).
pub fn pseudo_harmonic(a: f64, b: f64, x: f64) -> f64 {
    (b - x) * (1.0 + a) / ((b - a) * (1.0 + x))
}

pub(crate) type Stats = BTreeMap<String, u64>;

pub(crate) fn bump(stats: &mut Stats, name: &str) {
    *stats.entry(name.to_string()).or_insert(0) += 1;
}

/// What the policy has worked out about one hand so far.
#[derive(Clone, Debug, Default)]
pub(crate) struct Hand {
    pub(crate) d: usize,
    /// Abstract token for each real action, by its index in the hand.
    pub(crate) tokens: HashMap<usize, String>,
    /// The real actions when the policy last acted, to tell this hand from a
    /// later one with the same cards.
    pub(crate) seen: Vec<ActionRecord>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HandKey {
    seat: usize,
    hole: Option<[Card; 2]>,
    posts: Vec<Post>,
    totals: Vec<i64>,
    button: usize,
}

/// The real chips, replayed from the posts and actions, as mapping needs them.
#[derive(Clone, Debug)]
pub(crate) struct Real {
    pub(crate) seats: Vec<usize>,
    pub(crate) start: Vec<i64>,
    pub(crate) contributions: Vec<i64>,
    pub(crate) street_bets: Vec<i64>,
    pub(crate) street: Street,
    pub(crate) current_bet: i64,
}

impl Real {
    pub(crate) fn new(view: &SeatView) -> Real {
        let n = view.num_seats();
        let start = (0..n).map(|s| view.stacks[s].unwrap_or(0) + view.contributions[s]).collect();
        let mut contributions = vec![0; n];
        let mut street_bets = vec![0; n];
        for post in &view.posts {
            contributions[post.seat] += post.amount;
            if post.kind != PostKind::Ante {
                street_bets[post.seat] += post.amount;
            }
        }
        let current_bet = street_bets.iter().copied().max().unwrap_or(0);
        Real { seats: view.seat_order.clone(), start, contributions, street_bets, street: Street::Preflop, current_bet }
    }

    pub(crate) fn pot(&self) -> i64 {
        self.contributions.iter().sum()
    }

    pub(crate) fn behind(&self, seat: usize) -> i64 {
        self.start[seat] - self.contributions[seat]
    }

    pub(crate) fn enter_street(&mut self, street: Street) {
        if street != self.street {
            self.street = street;
            self.street_bets.iter_mut().for_each(|b| *b = 0);
            self.current_bet = 0;
        }
    }

    pub(crate) fn apply(&mut self, record: &ActionRecord) {
        self.contributions[record.seat] += record.added;
        self.street_bets[record.seat] += record.added;
        self.current_bet = self.current_bet.max(self.street_bets[record.seat]);
    }

    /// Effective stack behind over the pot.
    fn spr(&self) -> f64 {
        let pot = self.pot();
        if pot == 0 {
            return f64::INFINITY;
        }
        let least = self.seats.iter().map(|&s| self.behind(s)).min().unwrap_or(0);
        least as f64 / pot as f64
    }
}

/// The start of `street` whose stack-to-pot ratio is closest to the real one.
fn reenter(tree: &Tree, street: Street, real: &Real, stats: &mut Stats) -> Option<usize> {
    bump(stats, "reentries");
    street_entry(tree, street, real.spr())
}

/// The start of `street` in `tree` whose stack-to-pot ratio (the effective
/// stack behind over the pot) is closest to `target`, as re-entry chooses it.
pub fn street_entry(tree: &Tree, street: Street, target: f64) -> Option<usize> {
    let distance = |v: usize| -> f64 {
        let (a, b) = (tree.spr[v], target);
        if a <= 0.0 || b <= 0.0 || b.is_infinite() {
            return if b.is_infinite() { -a } else { (a - b).abs() };
        }
        (a.ln() - b.ln()).abs()
    };
    // `min_by` keeps the first of equal distances, as Python's `min` does.
    tree.starts[street as usize]
        .iter()
        .copied()
        .min_by(|&x, &y| distance(x).partial_cmp(&distance(y)).unwrap_or(std::cmp::Ordering::Equal))
}

fn map_raise(
    tree: &Tree,
    node: usize,
    record: &ActionRecord,
    real: &Real,
    rng: &mut PythonRandom,
    stats: &mut Stats,
) -> Option<String> {
    let tokens = tree.actions(node);
    let sizes: Vec<(f64, &str)> =
        tree.measures(node).iter().zip(tokens).filter_map(|(m, t)| m.map(|m| (m, t.as_str()))).collect();
    if sizes.is_empty() {
        return None;
    }
    if record.all_in && tokens.iter().any(|t| t == "a") {
        return Some("a".into());
    }
    let owed = real.current_bet - real.street_bets[record.seat];
    let x = (record.to - real.current_bet) as f64 / (real.pot() + owed) as f64;
    if x <= sizes[0].0 {
        if x < sizes[0].0 {
            bump(stats, "below_smallest");
        }
        return Some(sizes[0].1.into());
    }
    for pair in sizes.windows(2) {
        let ((a, ta), (b, tb)) = (pair[0], pair[1]);
        if x <= b {
            if x == b {
                return Some(tb.into());
            }
            bump(stats, "off_tree");
            return Some(if rng.random() < pseudo_harmonic(a, b, x) { ta } else { tb }.into());
        }
    }
    Some(sizes[sizes.len() - 1].1.into())
}

/// The abstract token of a real action at `node`: remembered if it fits,
/// otherwise mapped (and remembered).
#[allow(clippy::too_many_arguments)]
pub(crate) fn token(
    tree: &Tree,
    node: usize,
    hand: &mut Hand,
    index: usize,
    record: &ActionRecord,
    real: &Real,
    rng: &mut PythonRandom,
    stats: &mut Stats,
) -> Option<String> {
    let tokens = tree.actions(node);
    if let Some(known) = hand.tokens.get(&index)
        && tokens.contains(known)
    {
        return Some(known.clone());
    }
    let found = match record.kind {
        ActionKind::Bet | ActionKind::Raise => map_raise(tree, node, record, real, rng, stats),
        ActionKind::Check => Some("k".into()),
        ActionKind::Call => Some("c".into()),
        ActionKind::Fold => Some("f".into()),
    };
    if let Some(t) = &found {
        hand.tokens.insert(index, t.clone());
    }
    found
}

/// Map one street's actions from `node`: whether that worked, and the node
/// reached (`None` after a terminal).
#[allow(clippy::too_many_arguments)]
fn map_street(
    tree: &Tree,
    node: usize,
    records: &[(usize, ActionRecord)],
    real: &mut Real,
    hand: &mut Hand,
    rng: &mut PythonRandom,
    stats: &mut Stats,
    steps: &mut Vec<(usize, String)>,
) -> (bool, Option<usize>) {
    let mut at = Some(node);
    for (index, record) in records {
        let Some(v) = at else {
            return (false, None); // the abstract hand ended before the real street did
        };
        let found = token(tree, v, hand, *index, record, real, rng, stats);
        real.apply(record);
        match found.as_deref().and_then(|t| tree.child(v, t)) {
            Some(child) => {
                steps.push((v, found.unwrap_or_default()));
                at = child;
            }
            None => return (false, None),
        }
    }
    (true, at)
}

/// What tells one hand from another with the same seat: its cards, the
/// blinds, the starting stacks and the button.
pub(crate) fn hand_key(view: &SeatView) -> HandKey {
    HandKey {
        seat: view.seat,
        hole: view.hole_cards,
        posts: view.posts.clone(),
        totals: (0..view.num_seats()).map(|s| view.stacks[s].unwrap_or(0) + view.contributions[s]).collect(),
        button: view.button,
    }
}

/// The slot in `hands` of the hand `view` is in, made (with depth class `d`)
/// for a new hand or a later one with the same key, as `_hand` keeps its
/// `OrderedDict`; the most recently used last.
pub(crate) fn remember(hands: &mut Vec<(HandKey, Hand)>, view: &SeatView, d: usize) -> usize {
    let key = hand_key(view);
    match hands.iter().position(|(k, _)| *k == key) {
        Some(i) => {
            let seen = &hands[i].1.seen;
            if view.actions.len() >= seen.len() && view.actions[..seen.len()] == seen[..] {
                let entry = hands.remove(i);
                hands.push(entry);
                hands.len() - 1
            } else {
                // A later hand with the same key takes the old one's place, as
                // assigning to an `OrderedDict` key keeps its position.
                hands[i].1 = Hand { d, ..Hand::default() };
                i
            }
        }
        None => {
            hands.push((key, Hand { d, ..Hand::default() }));
            while hands.len() > MEMORY {
                hands.remove(0);
            }
            hands.len() - 1
        }
    }
}

/// The depth class for an effective stack of `effective` big blinds among
/// trees of `depths` big blinds.
pub(crate) fn depth_class(depths: &[i64], effective: f64) -> usize {
    if depths.len() == 1 {
        return 0;
    }
    if depths == [50, 100] || depths == [100, 50] {
        let want = if effective < SPLIT_DEPTH_BB { 50 } else { 100 };
        if let Some(idx) = depths.iter().position(|&d| d == want) {
            return idx;
        }
    }
    if effective <= 0.0 {
        return depths.iter().enumerate().min_by_key(|&(_, &d)| d).map_or(0, |(i, _)| i);
    }
    let eff_ln = effective.ln();
    let distance = |d: i64| ((d as f64).ln() - eff_ln).abs();
    (0..depths.len())
        .min_by(|&x, &y| distance(depths[x]).partial_cmp(&distance(depths[y])).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap_or(0)
}

/// The engine action for an abstract choice at node `node` of depth class
/// `d`, sized from the real pot and stacks.
pub(crate) fn real_action(
    bundle: &ServingBundle,
    abstraction: &'static Abstraction,
    stats: &mut Stats,
    view: &SeatView,
    d: usize,
    node: usize,
    token: &str,
) -> Action {
    let legal = view.legal.expect("the seat to act has legal actions");
    let ctx = if abstraction.rules().is_legacy() {
        ActionContext::default()
    } else {
        action_context(&view.actions, &view.seat_order, &view.folded, view.seat, view.street)
    };
    let options = abstract_actions_in(
        &legal,
        view.street,
        street_level(&view.actions, view.street),
        view.pot,
        view.current_bet,
        &view.street_bets,
        abstraction,
        ctx,
    );
    if let Some(option) = options.iter().find(|o| o.token == token) {
        return option.action;
    }
    let passive = if legal.can_check { Action::CHECK } else { Action::CALL };
    if matches!(token, "f" | "k" | "c") {
        return if legal.can_check {
            Action::CHECK
        } else if token == "f" {
            Action::FOLD
        } else {
            Action::CALL
        };
    }
    // The size does not exist at the real stacks: play the closest real size.
    bump(stats, "resized");
    let tree = &bundle.trees[d];
    let want = tree.actions(node).iter().position(|t| t == token).and_then(|k| tree.measures(node)[k]);
    let owed = view.current_bet - view.street_bets[view.seat];
    let raises: Vec<Action> = options.iter().map(|o| o.action).filter(|a| a.amount.is_some()).collect();
    let Some(want) = want else {
        return passive;
    };
    let off = |a: &Action| ((a.amount.unwrap_or(0) - view.current_bet) as f64 / (view.pot + owed) as f64 - want).abs();
    raises
        .into_iter()
        .min_by(|x, y| off(x).partial_cmp(&off(y)).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap_or(passive)
}

/// Choose by one uniform draw `x` among `probabilities`, the last where
/// rounding leaves the sum short of `x`.
pub(crate) fn draw_index(probabilities: &[f64], x: f64) -> usize {
    let mut acc = 0.0;
    for (k, p) in probabilities.iter().enumerate() {
        acc += p;
        if x < acc {
            return k;
        }
    }
    probabilities.len() - 1
}

/// What a bundle serves at an info set.
#[derive(Clone, Debug, PartialEq)]
pub enum Served {
    /// The info set's own probabilities.
    Trained(Vec<f64>),
    /// Training never reached it: the nearest bucket at the node that has data.
    Borrowed(Vec<f64>),
    /// No bucket at the node has data.
    Untrained,
}

/// The served probabilities at node `node` of depth class `d` for `bucket`,
/// normalized, as the policy plays them; for a checkpoint, its average
/// strategy as `BlueprintPolicy._strategy_at` normalizes the float64 sums.
pub fn served(bundle: &ServingBundle, d: usize, node: usize, bucket: usize) -> Served {
    let tree = &bundle.trees[d];
    let n = tree.actions(node).len();
    let s = tree.street[node] as usize;
    let width = tree.width[s];
    let first = bundle.base[d][s] + tree.offset[node] as usize;
    let strategy = &bundle.strategy;
    let total = |b: usize| strategy.total(first + b * width, n);
    let normalized =
        |b: usize, sum: f64| -> Vec<f64> { (0..n).map(|i| strategy.value(first + b * width + i) / sum).collect() };
    let own = total(bucket);
    if own > 0.0 {
        return Served::Trained(normalized(bucket, own));
    }
    let mut nearest: Option<(usize, f64)> = None;
    for b in 0..bundle.buckets[s] {
        let sum = total(b);
        if sum > 0.0 && nearest.is_none_or(|(best, _)| b.abs_diff(bucket) < best.abs_diff(bucket)) {
            nearest = Some((b, sum));
        }
    }
    match nearest {
        Some((b, sum)) => Served::Borrowed(normalized(b, sum)),
        None => Served::Untrained,
    }
}

/// A `Policy` that plays a heads-up serving bundle.
pub struct BlueprintPolicy<'a> {
    pub bundle: BundleRef<'a>,
    pub abstraction: &'static Abstraction,
    /// What happened at each decision, by Python's names.
    pub stats: BTreeMap<String, u64>,
    /// The probabilities of the last decision, or `None` when it checked or
    /// called without data.
    pub last_probabilities: Option<Vec<f64>>,
    /// The abstract nodes and tokens the last mapping walked through, street
    /// by street (a re-entered street's failed attempt left out): where
    /// search (`search.rs`) reads the blueprint's ranges from. Bookkeeping
    /// only; it never changes a decision or a draw.
    pub last_path: Vec<(usize, String)>,
    /// Hands mapped so far, oldest first.
    hands: Vec<(HandKey, Hand)>,
}

impl<'a> BlueprintPolicy<'a> {
    pub fn new(bundle: impl Into<BundleRef<'a>>) -> Result<BlueprintPolicy<'a>, PolicyError> {
        let bundle = bundle.into();
        let name = bundle.manifest["abstraction"].as_str().unwrap_or("hu-m1");
        let abstraction =
            abstraction_named(name).ok_or_else(|| PolicyError(format!("unknown abstraction {name:?}")))?;
        if bundle.format != FORMAT || abstraction.seats != 2 {
            return Err(PolicyError("the Rust policy plays heads-up bundles only".into()));
        }
        Ok(BlueprintPolicy {
            bundle,
            abstraction,
            stats: Stats::new(),
            last_probabilities: None,
            last_path: Vec::new(),
            hands: Vec::new(),
        })
    }

    /// Forget the hands mapped so far.
    pub fn new_hand(&mut self) {
        self.hands.clear();
    }

    /// The depth class for a hand, from its effective stack.
    pub fn depth_index(&self, view: &SeatView) -> usize {
        let big = view.config.big_blind as f64;
        let least = view.seat_order.iter().map(|&s| view.stacks[s].unwrap_or(0) + view.contributions[s]).min();
        let depths: Vec<i64> = self.bundle.trees.iter().map(|t| t.depth).collect();
        depth_class(&depths, least.unwrap_or(0) as f64 / big)
    }

    fn hand_index(&mut self, view: &SeatView) -> usize {
        let d = self.depth_index(view);
        remember(&mut self.hands, view, d)
    }

    /// The abstract node of the decision now facing `view.seat`, replaying the
    /// hand's actions street by street.
    fn position(&mut self, view: &SeatView, i: usize, rng: &mut PythonRandom) -> Option<usize> {
        let hand = &mut self.hands[i].1;
        let stats = &mut self.stats;
        let path = &mut self.last_path;
        path.clear();
        let tree = &self.bundle.trees[hand.d];
        let mut real = Real::new(view);
        let mut node: Option<usize> = Some(0);
        for street in Street::ALL {
            if street > view.street {
                break;
            }
            real.enter_street(street);
            if street > Street::Preflop && node.is_none_or(|v| tree.street[v] != street as u8) {
                node = reenter(tree, street, &real, stats);
            }
            let from = node?;
            let records: Vec<(usize, ActionRecord)> =
                view.actions.iter().copied().enumerate().filter(|(_, r)| r.street == street).collect();
            let start = real.clone();
            let mut steps = Vec::new();
            let (mut ok, mut reached) = map_street(tree, from, &records, &mut real, hand, rng, stats, &mut steps);
            if !ok {
                real = start;
                steps.clear();
                let again = reenter(tree, street, &real, stats)?;
                (ok, reached) = map_street(tree, again, &records, &mut real, hand, rng, stats, &mut steps);
                if !ok {
                    return None;
                }
            }
            path.append(&mut steps);
            node = reached;
        }
        let node = match node {
            Some(v) if tree.street[v] == view.street as u8 => v,
            _ => reenter(tree, view.street, &real, stats)?,
        };
        // The tree's seat 0 is the button, wherever the button really sits.
        let want = if view.seat == view.button { 0 } else { 1 };
        (tree.player[node] == want).then_some(node)
    }

    fn strategy_at(&mut self, d: usize, node: usize, bucket: usize) -> Option<Vec<f64>> {
        let (served, probabilities) = match served(&self.bundle, d, node, bucket) {
            Served::Trained(p) => ("trained", Some(p)),
            Served::Borrowed(p) => ("borrowed", Some(p)),
            Served::Untrained => ("untrained_node", None),
        };
        bump(&mut self.stats, served);
        probabilities
    }

    /// The depth class and node this policy's mapping puts the decision now
    /// facing `view.seat` at, or `None` where it finds none. It remembers and
    /// draws exactly as `act` does up to choosing.
    pub fn locate(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Option<(usize, usize)> {
        let i = self.hand_index(view);
        let d = self.hands[i].1.d;
        self.position(view, i, rng).map(|node| (d, node))
    }

    /// The depth class and node the mapping puts `view` at, leaving the
    /// tokens it remembers for the hand and its statistics as they were
    /// (`lbr.PolicyModel.node`). For a decision the policy has made it draws
    /// nothing; for one to come (LBR's probe of a raise) it maps what it must
    /// with `rng` and then forgets it.
    pub fn probe(&mut self, view: &SeatView, rng: &mut PythonRandom) -> (usize, Option<usize>) {
        let i = self.hand_index(view);
        let (tokens, seen, stats) = (self.hands[i].1.tokens.clone(), self.hands[i].1.seen.clone(), self.stats.clone());
        let node = self.position(view, i, rng);
        let hand = &mut self.hands[i].1;
        hand.tokens = tokens;
        hand.seen = seen;
        self.stats = stats;
        (hand.d, node)
    }

    /// The real action for `token` at node `node` of depth class `d`, counted in the statistics as `act` counts it.
    pub fn real_action_at(&mut self, view: &SeatView, d: usize, node: usize, token: &str) -> Action {
        self.real_action(view, d, node, token)
    }

    /// Choose an action for the seat to act.
    pub fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        let legal = view.legal.ok_or_else(|| PolicyError(format!("S{} is not the seat to act", view.seat)))?;
        if view.seat_order.len() != 2 {
            return Err(PolicyError("the blueprint plays heads-up only".into()));
        }
        bump(&mut self.stats, "decisions");
        self.last_probabilities = None;
        let i = self.hand_index(view);
        let node = self.position(view, i, rng);
        let passive = if legal.can_check { Action::CHECK } else { Action::CALL };
        let Some(node) = node else {
            bump(&mut self.stats, "lost");
            return Ok(passive);
        };
        let d = self.hands[i].1.d;
        let hole = view.hole_cards.ok_or_else(|| PolicyError("the seat holds no cards".into()))?;
        let bucket = self.bundle.tables.bucket(hole, &view.board).map_err(|e| PolicyError(e.to_string()))? as usize;
        let decision = view.actions.len();
        let Some(probabilities) = self.strategy_at(d, node, bucket) else {
            let hand = &mut self.hands[i].1;
            hand.tokens.insert(decision, if legal.can_check { "k" } else { "c" }.into());
            hand.seen = view.actions.clone();
            return Ok(passive);
        };
        let choice = draw_index(&probabilities, rng.random());
        self.last_probabilities = Some(probabilities);
        let tree = &self.bundle.trees[d];
        let token = tree.actions(node)[choice].clone();
        let hand = &mut self.hands[i].1;
        hand.tokens.insert(decision, token.clone());
        hand.seen = view.actions.clone();
        Ok(self.real_action(view, d, node, &token))
    }

    /// Choose an action for the seat to act, applying a caller-provided bounded
    /// probability transform `(tokens, served_probs, bucket, num_buckets) -> adapted_probs`
    /// (used by `P9.15` safe session adaptation while preserving exact blueprint
    /// tree tracking and `last_path` bookkeeping for later streets).
    pub fn act_adapted<F>(
        &mut self,
        view: &SeatView,
        rng: &mut PythonRandom,
        transform: F,
    ) -> Result<Action, PolicyError>
    where
        F: FnOnce(&[String], &[f64], usize, usize) -> Vec<f64>,
    {
        let legal = view.legal.ok_or_else(|| PolicyError(format!("S{} is not the seat to act", view.seat)))?;
        if view.seat_order.len() != 2 {
            return Err(PolicyError("the blueprint plays heads-up only".into()));
        }
        bump(&mut self.stats, "decisions");
        self.last_probabilities = None;
        let i = self.hand_index(view);
        let node = self.position(view, i, rng);
        let passive = if legal.can_check { Action::CHECK } else { Action::CALL };
        let Some(node) = node else {
            bump(&mut self.stats, "lost");
            return Ok(passive);
        };
        let d = self.hands[i].1.d;
        let hole = view.hole_cards.ok_or_else(|| PolicyError("the seat holds no cards".into()))?;
        let bucket = self.bundle.tables.bucket(hole, &view.board).map_err(|e| PolicyError(e.to_string()))? as usize;
        let decision = view.actions.len();
        let Some(bp_probs) = self.strategy_at(d, node, bucket) else {
            let hand = &mut self.hands[i].1;
            hand.tokens.insert(decision, if legal.can_check { "k" } else { "c" }.into());
            hand.seen = view.actions.clone();
            return Ok(passive);
        };
        let street_idx = self.bundle.trees[d].street[node] as usize;
        let num_buckets = self.bundle.buckets[street_idx];
        let tokens = self.bundle.trees[d].actions(node);
        let probabilities = transform(tokens, &bp_probs, bucket, num_buckets);
        let choice = draw_index(&probabilities, rng.random());
        self.last_probabilities = Some(probabilities);
        let token = self.bundle.trees[d].actions(node)[choice].clone();
        let hand = &mut self.hands[i].1;
        hand.tokens.insert(decision, token.clone());
        hand.seen = view.actions.clone();
        Ok(self.real_action(view, d, node, &token))
    }

    /// The engine action for an abstract choice, sized from the real pot and stacks.
    fn real_action(&mut self, view: &SeatView, d: usize, node: usize, token: &str) -> Action {
        real_action(&self.bundle, self.abstraction, &mut self.stats, view, d, node, token)
    }
}

impl crate::simple::Bot for BlueprintPolicy<'_> {
    fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        BlueprintPolicy::act(self, view, rng)
    }

    fn new_hand(&mut self) {
        BlueprintPolicy::new_hand(self);
    }

    fn stats(&self) -> Option<Stats> {
        Some(self.stats.clone())
    }

    fn last_probabilities(&self) -> Option<Vec<f64>> {
        self.last_probabilities.clone()
    }
}

/// `coverage`: the statistics with the share of decisions that had data of
/// their own.
pub fn coverage(stats: &BTreeMap<String, u64>) -> serde_json::Value {
    let mut out: serde_json::Map<String, serde_json::Value> =
        stats.iter().map(|(k, &v)| (k.clone(), serde_json::Value::from(v))).collect();
    let decisions = stats.get("decisions").copied().unwrap_or(0);
    if decisions > 0 {
        let share = stats.get("trained").copied().unwrap_or(0) as f64 / decisions as f64;
        out.insert("trained_share".into(), serde_json::json!((share * 10_000.0).round() / 10_000.0));
    }
    serde_json::Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::{depth_class, pseudo_harmonic};

    #[test]
    fn maps_by_the_pseudo_harmonic_rule() {
        assert_eq!(pseudo_harmonic(0.5, 1.0, 0.5), 1.0);
        assert_eq!(pseudo_harmonic(0.5, 1.0, 1.0), 0.0);
        // Halfway is nearer the smaller size: (1 - 0.75) × 1.5 / (0.5 × 1.75).
        assert!((pseudo_harmonic(0.5, 1.0, 0.75) - 0.428_571_428_571_428_6).abs() < 1e-15);
    }

    #[test]
    fn depth_class_selects_200bb_and_preserves_legacy_split() {
        // Legacy [50, 100] preserves exact SPLIT_DEPTH_BB = 71.0.
        assert_eq!(depth_class(&[50, 100], 70.9), 0);
        assert_eq!(depth_class(&[50, 100], 71.0), 1);
        assert_eq!(depth_class(&[50, 100], 200.0), 1);
        // v2 [50, 100, 200] selects 50 (<70.7), 100 (70.7..141.4), and 200 (>=141.4).
        assert_eq!(depth_class(&[50, 100, 200], 40.0), 0);
        assert_eq!(depth_class(&[50, 100, 200], 70.0), 0);
        assert_eq!(depth_class(&[50, 100, 200], 71.0), 1);
        assert_eq!(depth_class(&[50, 100, 200], 100.0), 1);
        assert_eq!(depth_class(&[50, 100, 200], 141.0), 1);
        assert_eq!(depth_class(&[50, 100, 200], 142.0), 2);
        assert_eq!(depth_class(&[50, 100, 200], 150.0), 2);
        assert_eq!(depth_class(&[50, 100, 200], 200.0), 2);
        assert_eq!(depth_class(&[50, 100, 200], 300.0), 2);
    }
}
