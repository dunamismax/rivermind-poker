//! Play a six-seat serving bundle, and the nine-seat model built on one
//! (P9.3c): ports of `MultiwayBlueprintPolicy` in
//! `rivermind/bots/blueprint/policy.py` and `NineSeatPolicy` in `nine.py`,
//! which write Python's hands byte for byte; `bots-reference multiway` and
//! `nine` write them now, for `pnpm bots:parity`.
//!
//! The six-seat policy seats the real players in the graph by their position
//! from the button, folds the graph's early seats when fewer are dealt in, and
//! passes over a graph seat that cannot act at the real table. It maps the
//! real actions as the heads-up policy does (`policy.rs`), and where the
//! graph has no raise left a raise maps to its call (`capped`). After a street
//! that leaves the graph it re-enters at the start of the street by who is
//! still in and the stack-to-pot ratio.
//!
//! The nine-seat model (option 1, `docs/bots.md`) adds an early table for
//! the first decision of the first `k - 6` players to act at a table of seven
//! to nine, places the players on the six-seat graph when an early seat has
//! entered, and plays RiverMind Easy's action where the graph has no room or
//! the mapping finds no node.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::abstraction::{Abstraction, abstract_actions, abstraction_named, street_level};
use crate::bundle::{BundleRef, GRAPH_FORMAT, Mapped, ServingBundle, Tree};
use crate::policy::{
    Hand, HandKey, PolicyError, Real, Served, Stats, bump, depth_class, draw_index, real_action, remember, served,
    token,
};
use crate::pyrandom::PythonRandom;
use crate::simple::{Bot, HeuristicV1};
use crate::state::{Action, ActionKind, ActionRecord, Street};
use crate::view::SeatView;

/// The nine-seat model's table size, and the graph's it plays on.
pub const SEATS: usize = 9;
pub const SIX: usize = 6;
/// The depth classes, as the six-seat graphs'.
pub const DEPTHS: [i64; 2] = [50, 100];
/// An early seat's choices: fold, call (or limp), the abstraction's raise and all-in.
pub const ACTIONS: [&str; 4] = ["f", "c", "r", "a"];
/// How an earlier early seat's first action is written in a row's context.
pub const CONTEXT: [char; 4] = ['f', 'c', 'r', 'a'];
/// The pre-flop hand classes.
pub const CLASSES: usize = 169;

/// Each row of the early table: depth class, players dealt in, early position
/// (0 first to act) and the earlier early seats' actions, in `nine.ROWS`'s order.
pub fn rows() -> Vec<(i64, usize, usize, String)> {
    let mut out = Vec::new();
    for depth in DEPTHS {
        for k in SIX + 1..=SEATS {
            for i in 0..k - SIX {
                // `itertools.product(CONTEXT, repeat=i)`: the last place varies fastest.
                for n in 0..4usize.pow(i as u32) {
                    let context: String =
                        (0..i).map(|place| CONTEXT[(n / 4usize.pow((i - 1 - place) as u32)) % 4]).collect();
                    out.push((depth, k, i, context));
                }
            }
        }
    }
    out
}

/// The early seats of a hand, in their order of play: the first `k - 6` after the big blind.
pub fn early_seats(seat_order: &[usize]) -> &[usize] {
    let k = seat_order.len();
    &seat_order[2.min(k)..(2 + k.saturating_sub(SIX)).min(k)]
}

fn context_token(kind: ActionKind, all_in: bool) -> char {
    match kind {
        ActionKind::Fold => 'f',
        ActionKind::Bet | ActionKind::Raise if all_in => 'a',
        ActionKind::Bet | ActionKind::Raise => 'r',
        _ => 'c',
    }
}

/// Whether the decision is an early seat's first of the hand, which the early table plays.
pub fn is_early_first(view: &SeatView) -> bool {
    view.seat_order.len() > SIX
        && view.street == Street::Preflop
        && early_seats(&view.seat_order).contains(&view.seat)
        && !view.actions.iter().any(|r| r.seat == view.seat)
}

/// The engine action for each early choice the real table allows.
pub fn early_options(view: &SeatView, abstraction: &Abstraction) -> Vec<(&'static str, Action)> {
    let legal = view.legal.expect("the seat to act has legal actions");
    let options = abstract_actions(
        &legal,
        Street::Preflop,
        street_level(&view.actions, Street::Preflop),
        view.pot,
        view.current_bet,
        &view.street_bets,
        abstraction,
    );
    let by = |t: &str| options.iter().find(|o| o.token == t).map(|o| o.action);
    let mut out = Vec::new();
    if let Some(a) = by("f") {
        out.push(("f", a));
    }
    if let Some(a) = by("c").or_else(|| by("k")) {
        out.push(("c", a));
    }
    if let Some(o) = options.iter().find(|o| o.token.starts_with('r')) {
        out.push(("r", o.action));
    }
    if let Some(a) = by("a") {
        out.push(("a", a));
    }
    out
}

/// NumPy's `.sum()` of a few values, which adds them in order (unlike
/// `reduceat`, `export::numpy_reduce_sum`).
pub fn sum4(a: &[f64]) -> f64 {
    a.iter().fold(0.0, |acc, x| acc + x)
}

fn option(options: &[(&'static str, Action)], name: &str) -> Option<Action> {
    options.iter().find(|(t, _)| *t == name).map(|(_, a)| *a)
}

/// The early seats' strategy: weights over `ACTIONS` by row and hand class,
/// a checkpoint's average strategy, a bundle's rounded one or a run's current one.
#[derive(Clone, Debug)]
pub struct EarlyTable {
    pub weights: Vec<f64>,
    index: HashMap<(i64, usize, usize, String), usize>,
}

impl EarlyTable {
    pub fn new(weights: Vec<f64>) -> Result<EarlyTable, String> {
        let rows = rows();
        if weights.len() != rows.len() * CLASSES * ACTIONS.len() {
            return Err(format!("an early table has {} weights, not {}", rows.len() * CLASSES * 4, weights.len()));
        }
        let index = rows.into_iter().enumerate().map(|(n, row)| (row, n)).collect();
        Ok(EarlyTable { weights, index })
    }

    pub fn row_count(&self) -> usize {
        self.index.len()
    }

    /// The row of a depth class, table size, early position and context.
    pub fn row(&self, depth: i64, k: usize, i: usize, context: &str) -> Option<usize> {
        self.index.get(&(depth, k, i, context.to_string())).copied()
    }

    /// The early-table row of the decision facing `view.seat`, which must be an early seat's first.
    pub fn early_row(&self, view: &SeatView, depth: i64) -> Option<usize> {
        let early = early_seats(&view.seat_order);
        let i = early.iter().position(|&s| s == view.seat)?;
        let mut first: HashMap<usize, char> = HashMap::new();
        for r in view.actions.iter().filter(|r| r.street == Street::Preflop) {
            first.entry(r.seat).or_insert_with(|| context_token(r.kind, r.all_in));
        }
        let context: Option<String> = early[..i].iter().map(|s| first.get(s).copied()).collect();
        self.row(depth, view.seat_order.len(), i, &context?)
    }

    /// The probabilities of a row and class, `None` where its weights are all zero.
    pub fn probs(&self, row: usize, cls: usize) -> Option<[f64; 4]> {
        let at = (row * CLASSES + cls) * 4;
        let w = &self.weights[at..at + 4];
        let total = sum4(w);
        (total > 0.0).then(|| [w[0] / total, w[1] / total, w[2] / total, w[3] / total])
    }
}

/// What the nine-seat model adds to the six-seat policy.
pub struct Nine {
    pub early: EarlyTable,
    easy: HeuristicV1,
    /// The players placed on the graph for the decision being mapped, by real seat.
    placed: Option<HashMap<usize, usize>>,
    /// Graph seats nobody is placed on, as a bit mask.
    unmapped: u32,
}

impl Nine {
    pub fn new(early: EarlyTable) -> Nine {
        Nine { early, easy: HeuristicV1::new(), placed: None, unmapped: 0 }
    }
}

/// The real chips at a table of more than two: who has folded, and the stack that matters to one seat.
#[derive(Clone, Debug)]
struct RealTable {
    real: Real,
    me: usize,
    folded: Vec<bool>,
}

impl RealTable {
    fn new(view: &SeatView) -> RealTable {
        RealTable { real: Real::new(view), me: view.seat, folded: vec![false; view.num_seats()] }
    }

    fn apply(&mut self, record: &ActionRecord) {
        self.real.apply(record);
        if record.kind == ActionKind::Fold {
            self.folded[record.seat] = true;
        }
    }

    /// What this seat can win or lose from here, over the pot: its stack, or the biggest stack against it if smaller.
    fn spr(&self) -> f64 {
        let pot = self.real.pot();
        if pot == 0 {
            return f64::INFINITY;
        }
        let others = self.real.seats.iter().filter(|&&s| s != self.me && !self.folded[s]).map(|&s| self.real.behind(s));
        let mine = self.real.behind(self.me);
        let at_stake = match others.max() {
            Some(most) => mine.min(most),
            None => mine,
        };
        at_stake as f64 / pot as f64
    }
}

fn spr_distance(tree: &Tree, v: usize, target: f64) -> f64 {
    let (a, b) = (tree.spr[v], target);
    if a <= 0.0 || b <= 0.0 || b.is_infinite() {
        return if b.is_infinite() { -a } else { (a - b).abs() };
    }
    (a.ln() - b.ln()).abs()
}

/// The start whose stack-to-pot ratio is closest to `target`; the first of equals, as Python's `min`.
fn closest(tree: &Tree, starts: &[usize], target: f64) -> Option<usize> {
    starts.iter().copied().min_by(|&x, &y| {
        spr_distance(tree, x, target).partial_cmp(&spr_distance(tree, y, target)).unwrap_or(std::cmp::Ordering::Equal)
    })
}

/// A `Policy` that plays a six-seat serving bundle at three to six seats, or
/// with a nine-seat model's early table at three to nine.
pub struct MultiwayPolicy<'a> {
    pub bundle: BundleRef<'a>,
    pub abstraction: &'static Abstraction,
    /// What happened at each decision, by Python's names.
    pub stats: Stats,
    /// The probabilities of the last decision, or `None` when it had no data.
    pub last_probabilities: Option<Vec<f64>>,
    pub nine: Option<Nine>,
    seats: usize,
    hands: Vec<(HandKey, Hand)>,
    /// Each depth class's street starts, by the mask of seats still in.
    starts_by_live: Vec<[HashMap<u32, Vec<usize>>; 4]>,
}

impl<'a> MultiwayPolicy<'a> {
    pub fn new(bundle: impl Into<BundleRef<'a>>, early: Option<EarlyTable>) -> Result<MultiwayPolicy<'a>, PolicyError> {
        let bundle = bundle.into();
        let name = bundle.manifest["abstraction"].as_str().unwrap_or("");
        let abstraction =
            abstraction_named(name).ok_or_else(|| PolicyError(format!("unknown abstraction {name:?}")))?;
        if bundle.format != GRAPH_FORMAT || abstraction.seats < 3 {
            return Err(PolicyError("the multiway policy plays multiway graphs only".into()));
        }
        if early.is_some() && abstraction.seats != SIX {
            return Err(PolicyError("the nine-seat model plays on a six-seat blueprint".into()));
        }
        let mut starts_by_live = Vec::new();
        for tree in &bundle.trees {
            let live = tree.live.as_ref().ok_or_else(|| PolicyError("a graph without live masks".into()))?;
            let mut streets: [HashMap<u32, Vec<usize>>; 4] = Default::default();
            for (s, found) in streets.iter_mut().enumerate() {
                for &v in &tree.starts[s] {
                    found.entry(live[v]).or_default().push(v);
                }
            }
            starts_by_live.push(streets);
        }
        Ok(MultiwayPolicy {
            bundle,
            abstraction,
            stats: Stats::new(),
            last_probabilities: None,
            nine: early.map(Nine::new),
            seats: abstraction.seats,
            hands: Vec::new(),
            starts_by_live,
        })
    }

    /// The largest table this policy plays.
    pub fn table(&self) -> usize {
        if self.nine.is_some() { SEATS } else { self.seats }
    }

    /// Forget the hands mapped so far.
    pub fn new_hand(&mut self) {
        self.hands.clear();
    }

    /// The depth class for a hand: this seat's stack or the biggest opponent stack still in, if smaller.
    pub fn depth_index(&self, view: &SeatView) -> usize {
        let depths: Vec<i64> = self.bundle.trees.iter().map(|t| t.depth).collect();
        depth_class(&depths, effective_stack_bb(view))
    }

    fn hand_index(&mut self, view: &SeatView) -> usize {
        let d = self.depth_index(view);
        remember(&mut self.hands, view, d)
    }

    /// Each real seat's seat in the graph, by its position from the button.
    pub fn tree_seats(&self, view: &SeatView) -> HashMap<usize, usize> {
        let order = &view.seat_order; // clockwise from the small blind; the button is last
        let (k, n) = (order.len(), self.seats);
        order
            .iter()
            .enumerate()
            .map(|(i, &seat)| {
                let back = k - 1 - i;
                (
                    seat,
                    if back == 0 {
                        0
                    } else if i <= 1 {
                        i + 1
                    } else {
                        n - back
                    },
                )
            })
            .collect()
    }

    /// Each placed player's graph seat, and the graph seats nobody is placed
    /// on as a mask; `None` when more than four besides the blinds stay in.
    fn place(&mut self, view: &SeatView) -> Option<(HashMap<usize, usize>, u32)> {
        let order = &view.seat_order;
        let k = order.len();
        if k <= SIX {
            return Some((self.tree_seats(view), 0));
        }
        let early = early_seats(order);
        let mut late: Vec<usize> = order[2 + k - SIX..].to_vec();
        let mut first: HashMap<usize, ActionKind> = HashMap::new();
        let mut entered: Vec<usize> = Vec::new();
        for r in view.actions.iter().filter(|r| r.street == Street::Preflop) {
            first.entry(r.seat).or_insert(r.kind);
            if matches!(r.kind, ActionKind::Call | ActionKind::Bet | ActionKind::Raise) && !entered.contains(&r.seat) {
                entered.push(r.seat);
            }
        }
        let mut placed: Vec<usize> = early.iter().copied().filter(|s| entered.contains(s)).collect();
        let mut excess = placed.len() as i64 + late.len() as i64 - 4;
        if excess > 0 {
            let folded =
                late.iter().copied().filter(|s| first.get(s) == Some(&ActionKind::Fold) && !entered.contains(s));
            let waiting = late.iter().copied().filter(|s| !first.contains_key(s) && *s != view.seat);
            let candidates: Vec<usize> = folded.chain(waiting).collect();
            for s in candidates {
                if excess == 0 {
                    break;
                }
                if let Some(at) = late.iter().position(|&x| x == s) {
                    late.remove(at);
                }
                excess -= 1;
            }
            if excess > 0 {
                return None;
            }
            bump(&mut self.stats, "dropped");
        }
        placed.extend(late);
        let slots = [3usize, 4, 5, 0];
        let skip = 4 - placed.len();
        let mut seats: HashMap<usize, usize> = placed.iter().copied().zip(slots[skip..].iter().copied()).collect();
        seats.insert(order[0], 1);
        seats.insert(order[1], 2);
        let unmapped = slots[..skip].iter().fold(0u32, |m, &t| m | 1 << t);
        Some((seats, unmapped))
    }

    /// The pre-flop node the hand starts at: the root, after a fold for each graph seat nobody sits in.
    fn open(&self, tree: &Tree, view: &SeatView) -> Option<usize> {
        let mut node = 0usize;
        for _ in 0..self.seats.saturating_sub(view.seat_order.len()) {
            if tree.actions(node)[0] != "f" {
                return None;
            }
            let child = tree.children(node)[0];
            if child < 0 {
                return None;
            }
            node = child as usize;
        }
        Some(node)
    }

    /// The node that opens `street` for the players still in, with the stack-to-pot ratio closest to the real one.
    fn reenter(
        &mut self,
        tree: &Tree,
        d: usize,
        street: Street,
        real: &RealTable,
        seats: &HashMap<usize, usize>,
        view: &SeatView,
    ) -> Option<usize> {
        if street == Street::Preflop {
            return self.open(tree, view);
        }
        let nine = self.nine.is_some() && view.seat_order.len() > SIX;
        if nine && real.real.seats.iter().any(|s| !seats.contains_key(s) && !real.folded[*s]) {
            return None;
        }
        let live = real
            .real
            .seats
            .iter()
            .filter(|s| !real.folded[**s] && (!nine || seats.contains_key(s)))
            .fold(0u32, |m, s| m | 1 << seats[s]);
        let starts = self.starts_by_live[d][street as usize].get(&live).filter(|v| !v.is_empty())?;
        bump(&mut self.stats, "reentries");
        closest(tree, starts, real.spr())
    }

    /// From `node`, the node where graph seat `actor` acts on `street`. A seat
    /// due to act before it did not act at the real table: the graph checks or
    /// calls for it, and folds a seat nobody is placed on.
    fn pass_to(&mut self, tree: &Tree, mut node: usize, actor: usize, street: Street) -> Option<usize> {
        let unmapped = self.nine.as_ref().map_or(0, |n| n.unmapped);
        for _ in 0..2 * self.seats {
            if tree.street[node] != street as u8 {
                return None;
            }
            let player = tree.player[node];
            if player == actor as i32 {
                return Some(node);
            }
            let tokens = tree.actions(node);
            let step = |t: &str| tokens.iter().position(|x| x == t).map(|i| tree.children(node)[i]);
            if unmapped & (1 << player) != 0
                && let Some(child) = step("f")
            {
                node = usize::try_from(child).ok()?;
                continue;
            }
            let child = step("k").or_else(|| step("c"))?;
            node = usize::try_from(child).ok()?;
            bump(&mut self.stats, "passed");
        }
        None
    }

    /// As the heads-up mapping, and a raise where the graph has none left is its call.
    #[allow(clippy::too_many_arguments)]
    fn token_at(
        &mut self,
        tree: &Tree,
        node: usize,
        hand: &mut Hand,
        index: usize,
        record: &ActionRecord,
        real: &Real,
        rng: &mut PythonRandom,
    ) -> Option<String> {
        let found = token(tree, node, hand, index, record, real, rng, &mut self.stats);
        if found.is_none() && matches!(record.kind, ActionKind::Bet | ActionKind::Raise) {
            let tokens = tree.actions(node);
            let call = ["c", "k"].into_iter().find(|t| tokens.iter().any(|x| x == t))?;
            bump(&mut self.stats, "capped");
            hand.tokens.insert(index, call.to_string());
            return Some(call.to_string());
        }
        found
    }

    #[allow(clippy::too_many_arguments)]
    fn map_street(
        &mut self,
        tree: &Tree,
        node: usize,
        records: &[(usize, ActionRecord)],
        real: &mut RealTable,
        hand: &mut Hand,
        rng: &mut PythonRandom,
        seats: &HashMap<usize, usize>,
        street: Street,
    ) -> (bool, Option<usize>) {
        // The nine-seat model maps the placed players' actions; the others only fold, which costs no chips.
        let mut kept = Vec::with_capacity(records.len());
        for (index, record) in records {
            if seats.contains_key(&record.seat) || self.nine.is_none() {
                kept.push((*index, *record));
            } else {
                real.apply(record);
            }
        }
        let mut at = Some(node);
        for (index, record) in &kept {
            let Some(v) = at else {
                return (false, None);
            };
            let Some(v) = self.pass_to(tree, v, seats[&record.seat], street) else {
                real.apply(record);
                return (false, None);
            };
            let found = self.token_at(tree, v, hand, *index, record, &real.real, rng);
            real.apply(record);
            match found.as_deref().and_then(|t| tree.child(v, t)) {
                Some(child) => at = child,
                None => return (false, None),
            }
        }
        (true, at)
    }

    /// The graph node of the decision now facing `view.seat`.
    fn position(&mut self, view: &SeatView, i: usize, rng: &mut PythonRandom) -> Option<usize> {
        let mut hand = std::mem::take(&mut self.hands[i].1);
        let found = self.position_of(view, &mut hand, rng);
        self.hands[i].1 = hand;
        found
    }

    fn position_of(&mut self, view: &SeatView, hand: &mut Hand, rng: &mut PythonRandom) -> Option<usize> {
        if self.nine.is_some() && view.seat_order.len() > SIX {
            let (placed, unmapped) = self.place(view)?;
            if !placed.contains_key(&view.seat) {
                return None;
            }
            let nine = self.nine.as_mut().expect("a nine-seat model");
            nine.placed = Some(placed);
            nine.unmapped = unmapped;
            let found = self.walk(view, hand, rng);
            let nine = self.nine.as_mut().expect("a nine-seat model");
            nine.placed = None;
            nine.unmapped = 0;
            return found;
        }
        self.walk(view, hand, rng)
    }

    fn walk(&mut self, view: &SeatView, hand: &mut Hand, rng: &mut PythonRandom) -> Option<usize> {
        let d = hand.d;
        let bundle = self.bundle.clone();
        let tree = &bundle.trees[d];
        let seats = match self.nine.as_ref().and_then(|n| n.placed.clone()) {
            Some(placed) => placed,
            None => self.tree_seats(view),
        };
        let mut real = RealTable::new(view);
        let mut node = self.open(tree, view);
        for street in Street::ALL {
            if street > view.street {
                break;
            }
            real.real.enter_street(street);
            if street > Street::Preflop && node.is_none_or(|v| tree.street[v] != street as u8) {
                node = self.reenter(tree, d, street, &real, &seats, view);
            }
            let records: Vec<(usize, ActionRecord)> =
                view.actions.iter().copied().enumerate().filter(|(_, r)| r.street == street).collect();
            let start = real.clone();
            let (ok, mut reached) = match node {
                None => (false, None),
                Some(v) => self.map_street(tree, v, &records, &mut real, hand, rng, &seats, street),
            };
            if !ok {
                real = start;
                let again = self.reenter(tree, d, street, &real, &seats, view)?;
                let ok;
                (ok, reached) = self.map_street(tree, again, &records, &mut real, hand, rng, &seats, street);
                if !ok {
                    return None;
                }
            }
            node = reached;
        }
        let me = seats[&view.seat];
        let found = node.and_then(|v| self.pass_to(tree, v, me, view.street));
        if found.is_some() {
            return found;
        }
        let again = self.reenter(tree, d, view.street, &real, &seats, view)?;
        self.pass_to(tree, again, me, view.street)
    }

    fn check_table(&self, view: &SeatView) -> Result<(), PolicyError> {
        let k = view.seat_order.len();
        if !(3..=self.table()).contains(&k) {
            return Err(PolicyError(format!("this blueprint plays three to {} players", self.table())));
        }
        Ok(())
    }

    /// The depth class and node the mapping puts `view` at, leaving the
    /// tokens it remembers for the hand and its statistics as they were
    /// (`lbr.PolicyModel.node`), as `BlueprintPolicy::probe`.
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
        real_action(&self.bundle, self.abstraction, &mut self.stats, view, d, node, token)
    }

    /// Choose an action for the seat to act.
    pub fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        let legal = view.legal.ok_or_else(|| PolicyError(format!("S{} is not the seat to act", view.seat)))?;
        if self.nine.is_some() && is_early_first(view) {
            return self.early(view, rng);
        }
        self.check_table(view)?;
        bump(&mut self.stats, "decisions");
        self.last_probabilities = None;
        let i = self.hand_index(view);
        let node = self.position(view, i, rng);
        let passive = if legal.can_check { Action::CHECK } else { Action::CALL };
        let Some(node) = node else {
            bump(&mut self.stats, "lost");
            return match self.nine.as_mut() {
                Some(nine) => {
                    bump(&mut self.stats, "easy");
                    nine.easy.act(view, rng)
                }
                None => Ok(passive),
            };
        };
        let d = self.hands[i].1.d;
        let hole = view.hole_cards.ok_or_else(|| PolicyError("the seat holds no cards".into()))?;
        let bucket = self.bundle.tables.bucket(hole, &view.board).map_err(|e| PolicyError(e.to_string()))? as usize;
        let decision = view.actions.len();
        let probabilities = match served(&self.bundle, d, node, bucket) {
            Served::Trained(p) => {
                bump(&mut self.stats, "trained");
                p
            }
            Served::Borrowed(p) => {
                bump(&mut self.stats, "borrowed");
                p
            }
            Served::Untrained => {
                bump(&mut self.stats, "untrained_node");
                let hand = &mut self.hands[i].1;
                hand.tokens.insert(decision, if legal.can_check { "k" } else { "c" }.into());
                hand.seen = view.actions.clone();
                return Ok(passive);
            }
        };
        let choice = draw_index(&probabilities, rng.random());
        self.last_probabilities = Some(probabilities);
        let token = self.bundle.trees[d].actions(node)[choice].clone();
        let hand = &mut self.hands[i].1;
        hand.tokens.insert(decision, token.clone());
        hand.seen = view.actions.clone();
        Ok(real_action(&self.bundle, self.abstraction, &mut self.stats, view, d, node, &token))
    }

    /// Choose an action for the seat to act with a bounded probability transform
    /// `(tokens, served_probs, bucket, num_buckets) -> adapted_probs` (`P9.15`
    /// safe session adaptation). Preserves exact tree tracking on non-early nodes.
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
        if self.nine.is_some() && is_early_first(view) {
            return self.early(view, rng);
        }
        self.check_table(view)?;
        bump(&mut self.stats, "decisions");
        self.last_probabilities = None;
        let i = self.hand_index(view);
        let node = self.position(view, i, rng);
        let passive = if legal.can_check { Action::CHECK } else { Action::CALL };
        let Some(node) = node else {
            bump(&mut self.stats, "lost");
            return match self.nine.as_mut() {
                Some(nine) => {
                    bump(&mut self.stats, "easy");
                    nine.easy.act(view, rng)
                }
                None => Ok(passive),
            };
        };
        let d = self.hands[i].1.d;
        let hole = view.hole_cards.ok_or_else(|| PolicyError("the seat holds no cards".into()))?;
        let bucket = self.bundle.tables.bucket(hole, &view.board).map_err(|e| PolicyError(e.to_string()))? as usize;
        let decision = view.actions.len();
        let bp_probs = match served(&self.bundle, d, node, bucket) {
            Served::Trained(p) => {
                bump(&mut self.stats, "trained");
                p
            }
            Served::Borrowed(p) => {
                bump(&mut self.stats, "borrowed");
                p
            }
            Served::Untrained => {
                bump(&mut self.stats, "untrained_node");
                let hand = &mut self.hands[i].1;
                hand.tokens.insert(decision, if legal.can_check { "k" } else { "c" }.into());
                hand.seen = view.actions.clone();
                return Ok(passive);
            }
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
        Ok(real_action(&self.bundle, self.abstraction, &mut self.stats, view, d, node, &token))
    }

    /// An early seat's first decision, from the early table.
    fn early(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        self.check_table(view)?;
        bump(&mut self.stats, "decisions");
        bump(&mut self.stats, "early");
        self.last_probabilities = None;
        let i = self.hand_index(view);
        self.hands[i].1.seen = view.actions.clone();
        let options = early_options(view, self.abstraction);
        let depth = self.bundle.trees[self.hands[i].1.d].depth;
        let hole = view.hole_cards.ok_or_else(|| PolicyError("the seat holds no cards".into()))?;
        let nine = self.nine.as_ref().expect("a nine-seat model");
        let mut probs = None;
        if let Some(row) = nine.early.early_row(view, depth) {
            let cls = self.bundle.tables.bucket(hole, &[]).map_err(|e| PolicyError(e.to_string()))? as usize;
            if let Some(p) = nine.early.probs(row, cls) {
                let kept: Vec<f64> =
                    ACTIONS.iter().zip(p).map(|(a, p)| if option(&options, a).is_some() { p } else { 0.0 }).collect();
                let total = sum4(&kept);
                if total > 0.0 {
                    probs = Some(kept.iter().map(|p| p / total).collect::<Vec<f64>>());
                }
            }
        }
        let Some(probs) = probs else {
            bump(&mut self.stats, "early_untrained");
            return option(&options, "f")
                .or_else(|| option(&options, "c"))
                .ok_or_else(|| PolicyError("an early seat can neither fold nor call".into()));
        };
        bump(&mut self.stats, "trained");
        let x = rng.random();
        let mut choice = probs.iter().rposition(|&p| p != 0.0).unwrap_or(0);
        let mut acc = 0.0;
        for (k, p) in probs.iter().enumerate() {
            acc += p;
            if x < acc {
                choice = k;
                break;
            }
        }
        self.last_probabilities = Some(probs);
        option(&options, ACTIONS[choice]).ok_or_else(|| PolicyError("the early table chose an illegal action".into()))
    }
}

impl Bot for MultiwayPolicy<'_> {
    fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        MultiwayPolicy::act(self, view, rng)
    }

    fn new_hand(&mut self) {
        MultiwayPolicy::new_hand(self);
    }

    fn stats(&self) -> Option<Stats> {
        Some(self.stats.clone())
    }

    fn last_probabilities(&self) -> Option<Vec<f64>> {
        self.last_probabilities.clone()
    }
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// A nine-seat checkpoint's kind (`nine.CHECKPOINT_KIND`) and its bundle's.
pub use crate::export::{NINE_BUNDLE_KIND, NINE_CHECKPOINT_KIND};

/// The early table of a nine-seat checkpoint (its average strategy) or bundle (its rounded one).
pub fn load_table(directory: &Path) -> Result<EarlyTable, String> {
    let manifest = read_json(&directory.join("manifest.json"))?;
    let weights = match manifest["kind"].as_str() {
        Some(NINE_CHECKPOINT_KIND) => {
            let path = directory.join("strategy.npy");
            let (mapped, descr, _) = Mapped::open_npy(&path).map_err(|e| e.to_string())?;
            if descr != "<f8" {
                return Err(format!("{} is {descr}, not float64", path.display()));
            }
            mapped.bytes().as_chunks::<8>().0.iter().map(|&b| f64::from_le_bytes(b)).collect()
        }
        Some(NINE_BUNDLE_KIND) => {
            let path = directory.join("early.u8");
            std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?.into_iter().map(f64::from).collect()
        }
        _ => return Err(format!("{} is not a nine-seat checkpoint or bundle", directory.display())),
    };
    EarlyTable::new(weights)
}

/// The six-seat bundle a nine-seat model builds on (`six` overrides the path
/// it names), checked against the file hashes it records, and its early table.
pub fn load_nine(directory: &Path, six: Option<&Path>) -> Result<(ServingBundle, EarlyTable), String> {
    let manifest = read_json(&directory.join("manifest.json"))?;
    let path: PathBuf = match six {
        Some(p) => p.to_path_buf(),
        None => PathBuf::from(manifest["builds_on"]["bundle"].as_str().ok_or("no six-seat bundle named")?),
    };
    let theirs = read_json(&path.join("manifest.json"))?;
    let files: serde_json::Map<String, Value> = theirs["files"]
        .as_object()
        .ok_or("a bundle without files")?
        .iter()
        .map(|(k, v)| (k.clone(), v["sha256"].clone()))
        .collect();
    if Value::Object(files) != manifest["builds_on"]["files"] {
        return Err(format!("{} is not the six-seat bundle {} was trained on", path.display(), directory.display()));
    }
    let bundle = ServingBundle::open(&path, false).map_err(|e| e.to_string())?;
    Ok((bundle, load_table(directory)?))
}

/// Effective starting stack for a multiway decision: this seat's starting stack
/// or the largest opponent starting stack still in the hand, in big blinds.
pub fn effective_stack_bb(view: &SeatView) -> f64 {
    let start = |s: usize| view.stacks[s].unwrap_or(0) + view.contributions[s];
    let others =
        view.seat_order.iter().filter(|&&s| s != view.seat && !view.folded[s]).map(|&s| start(s)).max().unwrap_or(0);
    start(view.seat).min(others) as f64 / view.config.big_blind as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_as_python_lists_them() {
        let rows = rows();
        // Per depth class: one row at seven, 1 + 4 at eight, 1 + 4 + 16 at nine.
        assert_eq!(rows.len(), 2 * (1 + 5 + 21));
        assert_eq!(rows[0], (50, 7, 0, String::new()));
        assert_eq!(rows[6], (50, 9, 0, String::new()));
        assert_eq!(rows[11], (50, 9, 2, "ff".into()));
        assert_eq!(rows[12], (50, 9, 2, "fc".into()));
        assert_eq!(rows[26], (50, 9, 2, "aa".into()));
        assert_eq!(rows[27], (100, 7, 0, String::new()));
    }

    #[test]
    fn early_seats_follow_the_big_blind() {
        assert_eq!(early_seats(&[4, 5, 6, 7, 8, 0, 1, 2, 3]), &[6, 7, 8]);
        assert_eq!(early_seats(&[1, 2, 3, 4, 5, 6, 0]), &[3]);
        assert!(early_seats(&[1, 2, 3, 4, 5, 0]).is_empty());
    }

    #[test]
    fn depth_index_ignores_folded_stacks() {
        // Reproduces #45658 (P9.11): a 771 bb UTG folds, a 38 bb CO shoves, and a 164 bb BB faces only 38 bb.
        use crate::cards::DECK_SIZE;
        use crate::state::{HandConfig, apply, start_hand};
        use crate::view::seat_view;

        let deck: Vec<u8> = (0..DECK_SIZE as u8).collect();
        let cfg = HandConfig::new(100, 200, 0).unwrap();
        // Seat 0=BTN(142bb), 1=SB(88bb), 2=BB(164bb), 3=UTG(771bb), 4=HJ(110bb), 5=CO(38bb).
        let stacks = [Some(28_400), Some(17_600), Some(32_800), Some(154_200), Some(22_000), Some(7_600)];
        let mut state = start_hand(cfg, &stacks, 0, &deck).unwrap();
        assert_eq!(depth_class(&[50, 100], effective_stack_bb(&seat_view(&state, 3))), 1);
        state = apply(&state, Action::FOLD).unwrap(); // UTG(771bb) folds
        state = apply(&state, Action::FOLD).unwrap(); // HJ(110bb) folds
        state = apply(&state, Action::raise_to(7_600)).unwrap(); // CO(38bb) shoves
        // BTN still has SB(88bb) and BB(164bb) behind -> 100 bb class.
        assert_eq!(depth_class(&[50, 100], effective_stack_bb(&seat_view(&state, 0))), 1);
        state = apply(&state, Action::FOLD).unwrap(); // BTN folds
        state = apply(&state, Action::FOLD).unwrap(); // SB folds
        // Now BB(164bb) faces only CO(38bb): effective stack is 38 bb -> 50 bb class (index 0).
        let bb_eff = effective_stack_bb(&seat_view(&state, 2));
        assert!((bb_eff - 38.0).abs() < 1e-9);
        assert_eq!(depth_class(&[50, 100], bb_eff), 0);
    }

    #[test]
    fn v2_bundles_mmap_and_play_across_2_6_and_native_9_seats() {
        use crate::bundle::ServingBundle;
        use crate::cards::DECK_SIZE;
        use crate::policy::BlueprintPolicy;
        use crate::pyrandom::PythonRandom;
        use crate::reference::synthetic_bundle;
        use crate::state::{HandConfig, apply, start_hand};
        use crate::view::seat_view;

        let dir = std::env::temp_dir().join(format!("rivermind-v2-mmap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        // 1. hu-m2 across all three depths (50, 100, 200 bb): mmap verify + 200 bb play + 0% ghost all-in on 4.5 bb.
        let hu_dir = dir.join("hu-m2");
        synthetic_bundle(&hu_dir, 0, "hu-m2", &[50, 100, 200]).unwrap();
        let hu_bundle = ServingBundle::open(&hu_dir, true).unwrap();
        assert_eq!(hu_bundle.trees.iter().map(|t| t.depth).collect::<Vec<_>>(), [50, 100, 200]);
        let mut hu_bot = BlueprintPolicy::new(&hu_bundle).unwrap();
        let mut rng = PythonRandom::new(7);
        let cfg = HandConfig::new(50, 100, 0).unwrap();
        let deck: Vec<u8> = (0..DECK_SIZE as u8).collect();
        let state = start_hand(cfg, &[Some(20_000), Some(20_000)], 0, &deck).unwrap();
        assert_eq!(hu_bot.depth_index(&seat_view(&state, 0)), 2);
        // Opponent opens to 4.5 bb (450): must map to r1 with 0% ghost-all-in!
        let opened45 = apply(&state, Action::raise_to(450)).unwrap();
        let (d, node) = hu_bot.locate(&seat_view(&opened45, 1), &mut rng).unwrap();
        assert_eq!(d, 2);
        assert_eq!(hu_bundle.trees[d].history.as_ref().unwrap()[node], "r1");
        let act = hu_bot.act(&seat_view(&opened45, 1), &mut rng).unwrap();
        assert!(apply(&opened45, act).is_ok());

        // 2. Native 9max-s2 (no bolted-on early table): mmap verify + self-play at 9 seats and 7 seats with zero lost/early.
        let nine_dir = dir.join("9max-s2");
        synthetic_bundle(&nine_dir, 0, "9max-s2", &[50]).unwrap();
        let nine_bundle = ServingBundle::open(&nine_dir, true).unwrap();
        let mut nine_bot = MultiwayPolicy::new(&nine_bundle, None).unwrap();
        assert_eq!(nine_bot.table(), 9);
        assert!(nine_bot.nine.is_none());
        for seats in [9usize, 7] {
            let mut st = start_hand(cfg, &vec![Some(5_000); seats], 0, &deck).unwrap();
            let mut steps = 0;
            while !st.is_over() && steps < 40 {
                let s = st.to_act.unwrap();
                let view = seat_view(&st, s);
                let action = nine_bot.act(&view, &mut rng).unwrap();
                st = apply(&st, action).unwrap();
                steps += 1;
            }
            assert!(st.is_over(), "9max-s2 {seats}-seat hand finished cleanly");
        }
        assert_eq!(nine_bot.stats.get("early").copied().unwrap_or(0), 0);
        assert_eq!(nine_bot.stats.get("lost").copied().unwrap_or(0), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
