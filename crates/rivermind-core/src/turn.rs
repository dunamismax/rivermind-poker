//! Real-time search, heads-up (P5.8): depth-limited solving of the turn.
//!
//! At a turn decision the bot builds the turn's betting from the real chips at
//! the turn's start, with the sizes of `SEARCH_TURN` and every real turn action
//! at the size it was made, gives each player the range the blueprint's play
//! to the turn implies, and solves it with discounted CFR (Brown and Sandholm,
//! 2019) over all 1,128 hands the board leaves. The bot's own earlier turn actions are held for its real hand, as
//! on the river.
//!
//! The subgame stops at the depth limit: where the turn's betting closes with
//! chips behind, the river is not searched. There each player instead chooses,
//! per hand and without seeing the other's choice, one of four ways to play
//! the rest of the hand (Brown, Sandholm and Amos, 2018; Pluribus): the
//! blueprint as it was trained, or the blueprint with its probabilities of
//! folding, of checking or calling, or of betting and raising multiplied by
//! `BIAS` and renormalized. A leaf's value is the river played out under the
//! two chosen continuations: every river card, the blueprint's river tree
//! entered as its mapping re-enters a street (the start whose stack-to-pot
//! ratio is closest), its sizes played at the real chips, and each hand's
//! bucket on that river. Because a player can answer the other's strategy
//! with any continuation, the solve cannot lean on the opponent playing the
//! blueprint alone after the turn, which is what makes a depth-limited
//! strategy safe to play.
//!
//! The river cards are sampled: each iteration evaluates the leaves (and the
//! all-ins, whose river is dealt out) on `rivers_per_iteration` of the 48
//! unseen cards, taken in a fixed shuffled order, and scales the result so
//! that it is unbiased. Everything above the depth limit is exact. Discounted
//! CFR copes with the sampling far better than CFR+ does: on a checked turn,
//! 100 iterations of 3 cards each leave a best response 7.7 chips a hand
//! against a 1,000-chip pot, where CFR+ leaves 21 (`time_a_turn_solve`). The
//! solve is deterministic for its settings, like the river's.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, RwLock};
use std::time::Instant;

use crate::abstraction::{Abstraction, abstract_actions, street_level};
use crate::bundle::ServingBundle;
use crate::cards::Card;
use crate::pbs::{ValueNet, strength_percentiles};
use crate::policy::{PolicyError, street_entry};
use crate::pyrandom::PythonRandom;
use crate::search::{Board, F, Gadget, Lanes, Safety, W, normalize, role_of};
use crate::state::{Action, ActionKind, HandState, Street, apply, legal_actions};

/// The turn sizes search may bet and raise, by level, as fractions of the
/// called pot: two bets, one raise, then all-in only.
pub const SEARCH_TURN: Abstraction = Abstraction {
    name: "search-turn",
    seats: 2,
    preflop: &[],
    postflop: [&[], &[&[(1, 2), (1, 1)], &[(1, 1)]], &[]],
    depths: &[],
    merged: false,
};

/// The blueprint's own turn sizes (`hu-m1`'s): bets of 1/2, 1 and 3/2 of the
/// pot, one raise, then all-in only.
pub const SEARCH_TURN_WIDE: Abstraction = Abstraction {
    name: "search-turn-wide",
    seats: 2,
    preflop: &[],
    postflop: [&[], &[&[(1, 2), (1, 1), (3, 2)], &[(1, 1)]], &[]],
    depths: &[],
    merged: false,
};

/// The turn sizes by name.
pub fn turn_sizes_named(name: &str) -> Option<&'static Abstraction> {
    [&SEARCH_TURN, &SEARCH_TURN_WIDE].into_iter().find(|a| a.name == name)
}

/// The continuations each player chooses among at a leaf: the blueprint, then
/// biased toward folding, toward checking or calling, toward betting or raising.
pub const CONTINUATIONS: usize = 4;
/// How much a biased continuation multiplies its actions' probabilities by.
pub const BIAS: F = 5.0;

const K: usize = CONTINUATIONS;

/// The served probabilities of one blueprint node for every bucket, as
/// `policy::served` gives them: a bucket training never reached borrows the
/// nearest one that has data (the lower on a tie), and `known` is false where
/// no bucket has any.
pub(crate) struct NodeRows {
    pub(crate) width: usize,
    pub(crate) rows: Vec<F>,
    pub(crate) known: bool,
}

pub(crate) fn node_rows(bundle: &ServingBundle, d: usize, v: usize) -> NodeRows {
    let tree = &bundle.trees[d];
    let n = tree.actions(v).len();
    let s = tree.street[v] as usize;
    let width = tree.width[s];
    let first = bundle.base[d][s] + tree.offset[v] as usize;
    let strategy = &bundle.strategy;
    let count = bundle.buckets[s];
    let totals: Vec<f64> = (0..count).map(|b| strategy.total(first + b * width, n)).collect();
    let trained: Vec<usize> = (0..count).filter(|&b| totals[b] > 0.0).collect();
    let mut rows = vec![0.0; count * n];
    if trained.is_empty() {
        return NodeRows { width: n, rows, known: false };
    }
    for b in 0..count {
        let source = if totals[b] > 0.0 {
            b
        } else {
            let at = trained.partition_point(|&t| t < b);
            match (at.checked_sub(1).map(|i| trained[i]), trained.get(at).copied()) {
                (Some(lo), Some(hi)) => {
                    if b - lo <= hi - b {
                        lo
                    } else {
                        hi
                    }
                }
                (Some(lo), None) => lo,
                (None, Some(hi)) => hi,
                (None, None) => unreachable!("some bucket is trained"),
            }
        };
        let sum = totals[source];
        for a in 0..n {
            rows[b * n + a] = (strategy.value(first + source * width + a) / sum) as F;
        }
    }
    NodeRows { width: n, rows, known: true }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Terminal {
    Fold { folder: usize },
    Showdown,
}

/// The river below one leaf, played by the continuations: for each terminal
/// of the blueprint's river at the leaf's chips, the probability that each
/// role, playing each continuation, takes its actions to it, by river bucket.
pub(crate) struct Continuation {
    pub(crate) terminals: Vec<(Terminal, F)>,
    /// `reach[((role × terminals + t) × buckets + b) × K + k]`: a bucket's
    /// four continuations side by side, read together.
    reach: Vec<F>,
    /// Group-packed copy of `reach`: `packed[(role × groups + g) × buckets + b][l][k]`,
    /// with zeroed unused lanes so `river_leaf_with` reads all `W` lanes for a
    /// bucket from one contiguous cache block.
    packed: Vec<[[F; K]; W]>,
    buckets: usize,
    /// The terminals in lanes of `W`, showdowns apart from folds, each in
    /// `terminals`' order: `river_leaf` values a lane group at once.
    groups: Vec<Group>,
    /// Each terminal's group and lane.
    lanes: Vec<(usize, usize)>,
}

/// Up to `W` terminals of one kind, valued together.
struct Group {
    showdown: bool,
    terminals: Vec<usize>,
}

impl Continuation {
    /// No river at all: a leaf the value network values instead (P9.6).
    fn empty() -> Continuation {
        Continuation {
            terminals: Vec::new(),
            reach: Vec::new(),
            packed: Vec::new(),
            buckets: 0,
            groups: Vec::new(),
            lanes: Vec::new(),
        }
    }

    /// A role's reach of terminal `t`, `[bucket][k]`.
    pub(crate) fn cells(&self, role: usize, t: usize) -> &[[F; K]] {
        let at = (role * self.terminals.len() + t) * self.buckets;
        &self.reach.as_chunks::<K>().0[at..at + self.buckets]
    }

    /// A role's reach of every terminal in lane group `g`, `[bucket][l][k]`.
    fn group_cells(&self, role: usize, g: usize) -> &[[[F; K]; W]] {
        let at = (role * self.groups.len() + g) * self.buckets;
        &self.packed[at..at + self.buckets]
    }

    #[cfg(test)]
    pub(crate) fn row(&self, role: usize, k: usize, t: usize) -> Vec<F> {
        self.cells(role, t).iter().map(|c| c[k]).collect()
    }
}

pub(crate) struct ContinuationBuilder<'a> {
    pub(crate) bundle: &'a ServingBundle,
    pub(crate) d: usize,
    pub(crate) sizes: &'static Abstraction,
    pub(crate) cache: HashMap<usize, Rc<NodeRows>>,
}

impl ContinuationBuilder<'_> {
    pub(crate) fn rows(&mut self, v: usize) -> Rc<NodeRows> {
        let (bundle, d) = (self.bundle, self.d);
        self.cache.entry(v).or_insert_with(|| Rc::new(node_rows(bundle, d, v))).clone()
    }

    pub(crate) fn build(&mut self, leaf: &HandState) -> Result<Continuation, PolicyError> {
        let tree = &self.bundle.trees[self.d];
        let seats = leaf.seat_order();
        let behind = seats.iter().map(|&s| leaf.stacks[s]).min().unwrap_or(0);
        let entry = street_entry(tree, Street::River, behind as f64 / leaf.pot() as f64);
        self.build_from_entry(leaf, entry)
    }

    pub(crate) fn build_from_entry(
        &mut self,
        leaf: &HandState,
        entry: Option<usize>,
    ) -> Result<Continuation, PolicyError> {
        let buckets = self.bundle.buckets[3];
        let mut found: Vec<((Terminal, F), Vec<F>)> = Vec::new();
        self.walk(leaf, entry, vec![1.0; 2 * K * buckets], &mut found)?;
        let t = found.len();
        let mut reach = vec![0.0; 2 * t * buckets * K];
        for (i, (_, prods)) in found.iter().enumerate() {
            for role in 0..2 {
                for k in 0..K {
                    let from = (role * K + k) * buckets;
                    for b in 0..buckets {
                        reach[((role * t + i) * buckets + b) * K + k] = prods[from + b];
                    }
                }
            }
        }
        let terminals: Vec<(Terminal, F)> = found.into_iter().map(|(x, _)| x).collect();
        let mut groups = Vec::new();
        for showdown in [true, false] {
            let kind: Vec<usize> = (0..t).filter(|&i| (terminals[i].0 == Terminal::Showdown) == showdown).collect();
            groups.extend(kind.chunks(W).map(|c| Group { showdown, terminals: c.to_vec() }));
        }
        let mut lanes = vec![(0, 0); t];
        for (g, group) in groups.iter().enumerate() {
            for (l, &i) in group.terminals.iter().enumerate() {
                lanes[i] = (g, l);
            }
        }
        let ng = groups.len();
        let mut packed = vec![[[0.0 as F; K]; W]; 2 * ng * buckets];
        let reach_cells = reach.as_chunks::<K>().0;
        for role in 0..2 {
            for (g, group) in groups.iter().enumerate() {
                let dst = &mut packed[(role * ng + g) * buckets..(role * ng + g + 1) * buckets];
                for (l, &ti) in group.terminals.iter().enumerate() {
                    let src = &reach_cells[(role * t + ti) * buckets..(role * t + ti + 1) * buckets];
                    for (d_row, &s_cell) in dst.iter_mut().zip(src) {
                        d_row[l] = s_cell;
                    }
                }
            }
        }
        Ok(Continuation { terminals, reach, packed, buckets, groups, lanes })
    }

    fn walk(
        &mut self,
        state: &HandState,
        node: Option<usize>,
        prods: Vec<F>,
        found: &mut Vec<((Terminal, F), Vec<F>)>,
    ) -> Result<(), PolicyError> {
        let seats = state.seat_order();
        if state.is_over() {
            let amount = seats.iter().map(|&s| state.contributions[s]).min().unwrap_or(0) as F;
            let kind = match seats.iter().find(|&&s| state.folded[s]) {
                Some(&s) => Terminal::Fold { folder: role_of(state, s) },
                None => Terminal::Showdown,
            };
            found.push(((kind, amount), prods));
            return Ok(());
        }
        let buckets = self.bundle.buckets[3];
        let legal = legal_actions(state).map_err(|e| PolicyError(e.0))?;
        let role = role_of(state, legal.seat);
        let level = street_level(&state.actions, Street::River);
        let options = abstract_actions(
            &legal,
            Street::River,
            level,
            state.pot(),
            state.current_bet,
            &state.street_bets,
            self.sizes,
        );
        let m = options.len();
        let passive = options.iter().position(|o| o.token == "k" || o.token == "c").unwrap_or(0);
        let tree = &self.bundle.trees[self.d];
        let node = node.filter(|&v| tree.player[v] as usize == role && tree.street[v] == Street::River as u8);
        // The blueprint's probabilities over `options`, bucket-major.
        let mut base = vec![0.0 as F; buckets * m];
        let served = node.map(|v| (self.rows(v), v));
        for b in 0..buckets {
            let row = &mut base[b * m..(b + 1) * m];
            let mut sum = 0.0;
            if let Some((rows, v)) = &served
                && rows.known
            {
                let tokens = tree.actions(*v);
                for (a, option) in options.iter().enumerate() {
                    if let Some(i) = tokens.iter().position(|t| *t == option.token) {
                        row[a] = rows.rows[b * rows.width + i];
                        sum += row[a];
                    }
                }
            }
            if sum > 0.0 {
                row.iter_mut().for_each(|x| *x /= sum);
            } else {
                row.iter_mut().for_each(|x| *x = 0.0);
                row[passive] = 1.0;
            }
        }
        let class = |a: usize| -> usize {
            match options[a].action.kind {
                ActionKind::Fold => 1,
                ActionKind::Check | ActionKind::Call => 2,
                ActionKind::Bet | ActionKind::Raise => 3,
            }
        };
        // Each continuation's probabilities, `[k][b][a]`.
        let mut biased = vec![0.0 as F; K * buckets * m];
        for k in 0..K {
            for b in 0..buckets {
                let row = &base[b * m..(b + 1) * m];
                let out = &mut biased[(k * buckets + b) * m..(k * buckets + b + 1) * m];
                let mut sum = 0.0;
                for a in 0..m {
                    out[a] = if k > 0 && class(a) == k { row[a] * BIAS } else { row[a] };
                    sum += out[a];
                }
                out.iter_mut().for_each(|x| *x /= sum);
            }
        }
        for (a, option) in options.iter().enumerate() {
            let mut next = prods.clone();
            let mut alive = false;
            for k in 0..K {
                let at = (role * K + k) * buckets;
                for b in 0..buckets {
                    next[at + b] *= biased[(k * buckets + b) * m + a];
                    alive |= next[at + b] > 0.0;
                }
            }
            if !alive {
                continue; // no hand of the acting role plays this action
            }
            let child = node.and_then(|v| tree.child(v, &option.token)).flatten();
            let after = apply(state, option.action).map_err(|e| PolicyError(e.0))?;
            self.walk(&after, child, next, found)?;
        }
        Ok(())
    }
}

/// What one player's pass of `TurnSolve::run` keeps between its steps.
struct TurnPass {
    /// Each decision's current strategy, by node.
    strategy: Vec<Vec<F>>,
    /// Whether each decision's cached strategy matches its current regrets.
    fresh: Vec<bool>,
    /// Each leaf's cached current strategy per role (`[leaf][role]`).
    leaf_strat: Vec<[Vec<F>; 2]>,
    /// Whether each leaf's cached strategy matches its current regrets.
    fresh_leaf: Vec<[bool; 2]>,
    /// The player's reach of its own decisions and of the leaves, by node.
    own: Vec<Vec<F>>,
    /// The other's reach of the terminals and leaves, by node.
    other: Vec<Vec<F>>,
    /// The other's choice of continuation at each leaf, `[k][hand]`.
    mix: Vec<Vec<F>>,
    /// Each leaf's continuation values for the player, `[k][hand]`.
    u: Vec<Vec<F>>,
    /// The (node, leaf, river card) triples to value, leaf by leaf, each
    /// leaf's cards in the draw's order.
    tasks: Vec<(usize, usize, usize)>,
    /// Buffers for `eval_river_leaf`, one set a thread.
    scratch: Vec<LeafScratch>,
}

impl TurnPass {
    fn new(nodes: usize, leaves: usize) -> TurnPass {
        TurnPass {
            strategy: vec![Vec::new(); nodes],
            fresh: vec![false; nodes],
            leaf_strat: vec![[Vec::new(), Vec::new()]; leaves],
            fresh_leaf: vec![[false, false]; leaves],
            own: vec![Vec::new(); nodes],
            other: vec![Vec::new(); nodes],
            mix: vec![Vec::new(); leaves],
            u: vec![Vec::new(); leaves],
            tasks: Vec::new(),
            scratch: Vec::new(),
        }
    }
}

pub(crate) fn set(to: &mut Vec<F>, from: &[F]) {
    to.clear();
    to.extend_from_slice(from);
}

/// Buffers `eval_river_leaf` reuses, one set a thread.
#[derive(Default)]
pub(crate) struct LeafScratch {
    pub(crate) weighted: Vec<[F; K]>,
    reach: Vec<Lanes>,
    got: Vec<Lanes>,
    showdown: Vec<Lanes>,
    alive: Vec<bool>,
    pub(crate) local: Vec<[F; K]>,
}

/// One unseen river card: the hands that do not hold it (as indices of the
/// turn's hands), their showdown tables on the full board and their river
/// buckets.
pub(crate) struct RiverCard {
    /// The card itself.
    pub(crate) card: Card,
    pub(crate) index: Vec<u16>,
    pub(crate) board: Board,
    pub(crate) buckets: Vec<u16>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Decision {
        role: usize,
    },
    Fold {
        folder: usize,
    },
    /// Someone is all-in and the betting is over: the river is dealt out.
    AllIn,
    /// The turn's betting closed with chips behind: the depth limit.
    Leaf {
        leaf: usize,
    },
}

#[derive(Clone, Debug)]
struct Node {
    kind: Kind,
    amount: f64,
    actions: Vec<Action>,
    children: Vec<usize>,
    slot: usize,
}

/// A turn subgame and its solve.
pub struct TurnSolve {
    nodes: Vec<Node>,
    /// The hands either player may hold: every pair the turn's board leaves.
    pub hands: Vec<[Card; 2]>,
    board: Board,
    /// Each role's range over `hands` at the turn's start.
    pub ranges: [Vec<F>; 2],
    regrets: Vec<F>,
    average: Vec<F>,
    frozen: Vec<Option<(usize, usize)>>,
    /// Optional safety gadget at the subgame root.
    gadget: Option<Gadget>,
    leaves: Vec<Continuation>,
    /// Each leaf's choice of continuation, `[leaf][role][k][hand]`.
    leaf_regrets: Vec<F>,
    leaf_average: Vec<F>,
    rivers: Vec<RiverCard>,
    /// The order in which iterations take the river cards.
    schedule: Vec<usize>,
    /// River cards each iteration evaluates.
    pub per_iteration: usize,
    /// Discounted CFR (Brown and Sandholm, 2019: α 1.5, β 0, γ 2), the
    /// default; false for CFR+ with linear averaging.
    pub discounted: bool,
    /// Threads a pass's leaves are valued on, started once a pass (the
    /// result does not depend on it).
    pub threads: usize,
    /// The node where the real turn actions lead.
    pub current: usize,
    pub iterations: usize,
    scratch: Vec<F>,
    /// Each leaf's pot and chips behind (the smaller stack).
    leaf_spots: Vec<(F, F)>,
    /// With a PBS value network (P9.6), what it reads on each river card; the
    /// leaves then have no continuations.
    net: Option<NetLeaves>,
}

/// What the PBS value network (P9.6, `pbs.rs`) reads at the leaves: for each
/// river card (as `rivers` lists them), the full board, the hands the card
/// leaves (in `RiverCard::index`'s order) and their strength percentiles.
struct NetLeaves {
    net: Arc<ValueNet>,
    boards: Vec<Vec<Card>>,
    hands: Vec<Vec<[Card; 2]>>,
    pct: Vec<Vec<F>>,
}

impl TurnSolve {
    /// The turn subgame from `start` (the hand at the turn's start), with
    /// `real` the turn's actions so far, all of which the tree keeps; the
    /// actions of `fixed`'s role along them are held for its hand. Leaves
    /// continue with `bundle`'s depth class `d`.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        start: &HandState,
        real: &[Action],
        sizes: &Abstraction,
        ranges: [Vec<f64>; 2],
        hands: Vec<[Card; 2]>,
        fixed: Option<(usize, [Card; 2])>,
        bundle: &ServingBundle,
        d: usize,
        continuation_sizes: &'static Abstraction,
        per_iteration: usize,
    ) -> Result<TurnSolve, PolicyError> {
        TurnSolve::build_solve(
            start,
            real,
            sizes,
            ranges,
            hands,
            fixed,
            bundle,
            d,
            continuation_sizes,
            per_iteration,
            None,
        )
    }

    /// `new`, with every leaf valued by a PBS value network (P9.6, `pbs.rs`)
    /// instead of the blueprint's continuations: the river as the network
    /// predicts a river search would solve it, for both ranges as the turn
    /// solve's current strategy leaves them. The solve is still deterministic
    /// for its settings, and on one thread.
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_value_net(
        start: &HandState,
        real: &[Action],
        sizes: &Abstraction,
        ranges: [Vec<f64>; 2],
        hands: Vec<[Card; 2]>,
        fixed: Option<(usize, [Card; 2])>,
        bundle: &ServingBundle,
        d: usize,
        per_iteration: usize,
        net: Arc<ValueNet>,
    ) -> Result<TurnSolve, PolicyError> {
        TurnSolve::build_solve(
            start,
            real,
            sizes,
            ranges,
            hands,
            fixed,
            bundle,
            d,
            &SEARCH_TURN,
            per_iteration,
            Some(net),
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_solve(
        start: &HandState,
        real: &[Action],
        sizes: &Abstraction,
        ranges: [Vec<f64>; 2],
        hands: Vec<[Card; 2]>,
        fixed: Option<(usize, [Card; 2])>,
        bundle: &ServingBundle,
        d: usize,
        continuation_sizes: &'static Abstraction,
        per_iteration: usize,
        net: Option<Arc<ValueNet>>,
    ) -> Result<TurnSolve, PolicyError> {
        if start.board.len() != 4 {
            return Err(PolicyError("a turn subgame starts with four board cards".into()));
        }
        let board = Board::new(&hands, &start.board);
        let mut rivers = Vec::new();
        for card in 0..52u8 {
            if start.board.contains(&card) {
                continue;
            }
            let index: Vec<u16> = (0..hands.len() as u16).filter(|&i| !hands[i as usize].contains(&card)).collect();
            let local: Vec<[Card; 2]> = index.iter().map(|&i| hands[i as usize]).collect();
            let mut full = start.board.clone();
            full.push(card);
            let buckets: Result<Vec<u16>, _> = local.iter().map(|&h| bundle.tables.bucket(h, &full)).collect();
            let buckets = buckets.map_err(|e| PolicyError(e.to_string()))?;
            rivers.push(RiverCard { card, index, board: Board::new(&local, &full), buckets });
        }
        // A fixed shuffle (from CPython's generator seeded 0), so that the river
        // cards come round evenly.
        let mut schedule: Vec<usize> = (0..rivers.len()).collect();
        let mut rng = PythonRandom::new(0);
        for i in (1..schedule.len()).rev() {
            let j = (rng.random() * (i + 1) as f64) as usize;
            schedule.swap(i, j);
        }
        let mut solve = TurnSolve {
            nodes: Vec::new(),
            hands,
            board,
            ranges: ranges.map(|r| r.into_iter().map(|x| x as F).collect()),
            regrets: Vec::new(),
            average: Vec::new(),
            frozen: Vec::new(),
            gadget: None,
            leaves: Vec::new(),
            leaf_regrets: Vec::new(),
            leaf_average: Vec::new(),
            rivers,
            schedule,
            per_iteration: per_iteration.max(1),
            discounted: true,
            threads: 1,
            current: usize::MAX,
            iterations: 0,
            scratch: Vec::new(),
            leaf_spots: Vec::new(),
            net: None,
        };
        if let Some(net) = net {
            let mut leaves = NetLeaves { net, boards: Vec::new(), hands: Vec::new(), pct: Vec::new() };
            for river in &solve.rivers {
                let mut full = start.board.clone();
                full.push(river.card);
                let local: Vec<[Card; 2]> = river.index.iter().map(|&i| solve.hands[i as usize]).collect();
                leaves.pct.push(strength_percentiles(&full, &local));
                leaves.hands.push(local);
                leaves.boards.push(full);
            }
            solve.net = Some(leaves);
        }
        let fixed = match fixed {
            Some((role, cards)) => {
                let h = solve.hands.iter().position(|h| *h == cards || *h == [cards[1], cards[0]]);
                Some((role, h.ok_or_else(|| PolicyError("the fixed hand is not in the ranges".into()))?))
            }
            None => None,
        };
        let mut builder = ContinuationBuilder { bundle, d, sizes: continuation_sizes, cache: HashMap::new() };
        let mut slots = 0;
        solve.build(start, Some(real), sizes, fixed, &mut slots, &mut builder)?;
        if solve.current == usize::MAX {
            return Err(PolicyError("the real turn actions left the subgame".into()));
        }
        solve.regrets = vec![0.0; slots];
        solve.average = vec![0.0; slots];
        let leaf_slots = solve.leaves.len() * 2 * K * solve.hands.len();
        solve.leaf_regrets = vec![0.0; leaf_slots];
        solve.leaf_average = vec![0.0; leaf_slots];
        Ok(solve)
    }

    fn build(
        &mut self,
        state: &HandState,
        real: Option<&[Action]>,
        sizes: &Abstraction,
        fixed: Option<(usize, usize)>,
        slots: &mut usize,
        builder: &mut ContinuationBuilder,
    ) -> Result<usize, PolicyError> {
        let id = self.nodes.len();
        let seats: Vec<usize> = state.seat_order();
        let amount = seats.iter().map(|&s| state.contributions[s]).min().unwrap_or(0) as f64;
        let terminal = |kind: Kind| Node { kind, amount, actions: Vec::new(), children: Vec::new(), slot: 0 };
        if state.is_over() {
            let kind = match seats.iter().find(|&&s| state.folded[s]) {
                Some(&s) => Kind::Fold { folder: role_of(state, s) },
                None => Kind::AllIn,
            };
            self.nodes.push(terminal(kind));
            self.frozen.push(None);
            return Ok(id);
        }
        if state.street > Street::Turn {
            if real.is_some_and(|r| !r.is_empty()) {
                return Err(PolicyError("a real action went past the turn".into()));
            }
            let leaf = self.leaves.len();
            self.leaves.push(if self.net.is_some() { Continuation::empty() } else { builder.build(state)? });
            let behind = seats.iter().map(|&s| state.stacks[s]).min().unwrap_or(0);
            self.leaf_spots.push((state.pot() as F, behind as F));
            self.nodes.push(terminal(Kind::Leaf { leaf }));
            self.frozen.push(None);
            return Ok(id);
        }
        if real.is_some_and(|r| r.is_empty()) {
            self.current = id;
        }
        let legal = legal_actions(state).map_err(|e| PolicyError(e.0))?;
        let role = role_of(state, legal.seat);
        let level = street_level(&state.actions, Street::Turn);
        let mut actions: Vec<Action> =
            abstract_actions(&legal, Street::Turn, level, state.pot(), state.current_bet, &state.street_bets, sizes)
                .into_iter()
                .map(|o| o.action)
                .collect();
        let next = real.and_then(|r| r.first().copied());
        if let Some(next) = next
            && !actions.contains(&next)
        {
            let at = actions
                .iter()
                .position(|a| a.amount.is_some() && next.amount.is_some_and(|n| a.amount.unwrap_or(0) > n))
                .unwrap_or(actions.len());
            actions.insert(at, next);
        }
        let slot = *slots;
        *slots += actions.len() * self.hands.len();
        self.nodes.push(Node {
            kind: Kind::Decision { role },
            amount,
            actions: actions.clone(),
            children: Vec::new(),
            slot,
        });
        self.frozen.push(match (fixed, next) {
            (Some((r, h)), Some(n)) if r == role => Some((h, actions.iter().position(|a| *a == n).unwrap_or(0))),
            _ => None,
        });
        let mut children = Vec::with_capacity(actions.len());
        for action in &actions {
            let after = apply(state, *action).map_err(|e| PolicyError(e.0))?;
            let rest = match (real, next) {
                (Some(r), Some(n)) if n == *action => Some(&r[1..]),
                _ => None,
            };
            children.push(self.build(&after, rest, sizes, fixed, slots, builder)?);
        }
        self.nodes[id].children = children;
        Ok(id)
    }

    pub fn decision_nodes(&self) -> usize {
        self.nodes.iter().filter(|n| matches!(n.kind, Kind::Decision { .. })).count()
    }

    /// Whether the leaves are valued by a PBS value network (P9.6).
    pub fn uses_value_net(&self) -> bool {
        self.net.is_some()
    }

    /// The network's counterfactual values for `p` at a leaf on river card
    /// `r`, for the hands that card leaves, from `p`'s reach (`own`) and the
    /// other's (`other`) into the leaf, over the turn's hands.
    fn net_leaf(&self, leaf: usize, p: usize, own: &[F], other: &[F], r: usize, river: &RiverCard) -> Vec<F> {
        let net = self.net.as_ref().expect("a value network");
        let mine: Vec<F> = river.index.iter().map(|&i| own[i as usize]).collect();
        let theirs: Vec<F> = river.index.iter().map(|&i| other[i as usize]).collect();
        let ranges = if p == 0 { [&mine[..], &theirs[..]] } else { [&theirs[..], &mine[..]] };
        let (pot, behind) = self.leaf_spots[leaf];
        let (ev, weight) = net.net.river_values(&net.hands[r], &net.pct[r], ranges, pot, behind, &net.boards[r]);
        ev[p].iter().zip(&weight[p]).map(|(e, w)| e * w).collect()
    }

    pub fn leaf_count(&self) -> usize {
        self.leaves.len()
    }

    /// Terminals of the continuations, over all leaves.
    pub fn continuation_terminals(&self) -> usize {
        self.leaves.iter().map(|l| l.terminals.len()).sum()
    }

    fn freeze(&self, v: usize, out: &mut [F]) {
        if let Some((i, k)) = self.frozen[v] {
            let h = self.hands.len();
            for a in 0..self.nodes[v].actions.len() {
                out[a * h + i] = if a == k { 1.0 } else { 0.0 };
            }
        }
    }

    fn current_strategy(&self, v: usize, out: &mut [F]) {
        let node = &self.nodes[v];
        let (n, h) = (node.actions.len(), self.hands.len());
        normalize(&self.regrets[node.slot..node.slot + n * h], n, h, out);
        self.freeze(v, out);
    }

    fn average_strategy(&self, v: usize, out: &mut [F]) {
        let node = &self.nodes[v];
        let (n, h) = (node.actions.len(), self.hands.len());
        let mut current = vec![0.0; n * h];
        self.current_strategy(v, &mut current);
        average_of(&self.average[node.slot..node.slot + n * h], &current, n, h, out);
        self.freeze(v, out);
    }

    fn leaf_slot(&self, leaf: usize, role: usize) -> usize {
        (leaf * 2 + role) * K * self.hands.len()
    }

    /// A role's choice of continuation at a leaf, `[k][hand]`: the current
    /// strategy, or the average one.
    fn leaf_strategy(&self, leaf: usize, role: usize, average: bool) -> Vec<F> {
        let h = self.hands.len();
        let at = self.leaf_slot(leaf, role);
        let mut current = vec![0.0; K * h];
        normalize(&self.leaf_regrets[at..at + K * h], K, h, &mut current);
        if !average {
            return current;
        }
        let mut out = vec![0.0; K * h];
        average_of(&self.leaf_average[at..at + K * h], &current, K, h, &mut out);
        out
    }

    /// `(river card, scale)` for this iteration's sample, or every card.
    fn draw(&self, all: bool) -> (Vec<usize>, F) {
        draw_from(&self.schedule, self.rivers.len(), self.iterations, self.per_iteration, all)
    }

    /// Values for `p` of the all-in at `v`, the river dealt out.
    fn all_in(&mut self, amount: F, other: &[F], draw: &[usize], scale: F, out: &mut [F]) {
        let rivers = std::mem::take(&mut self.rivers);
        all_in_with(&rivers, &mut self.scratch, amount, other, draw, scale, out);
        self.rivers = rivers;
    }

    /// Each continuation's values for `p` at a leaf, `[k][hand]`, against
    /// the other's reach and its choice of continuation `mix` (`[k][hand]`).
    /// With `threads` above one the river cards are valued on threads of
    /// their own; their values join in the draw's order either way, so the
    /// result is the same to the bit.
    fn leaf_values(&self, leaf: usize, p: usize, other: &[F], mix: &[F], draw: &[usize], scale: F) -> Vec<F> {
        let h = self.hands.len();
        let mut u = vec![0.0 as F; K * h];
        let locals: Vec<Vec<[F; K]>> = if self.threads > 1 && draw.len() > 1 {
            let per = draw.len().div_ceil(self.threads);
            std::thread::scope(|scope| {
                let mut parts = draw.chunks(per);
                let first = parts.next().unwrap_or(&[]);
                let handles: Vec<_> = parts
                    .map(|part| {
                        scope.spawn(move || {
                            part.iter().map(|&r| self.river_leaf(leaf, p, other, mix, r)).collect::<Vec<_>>()
                        })
                    })
                    .collect();
                let mut out: Vec<Vec<[F; K]>> =
                    first.iter().map(|&r| self.river_leaf(leaf, p, other, mix, r)).collect();
                for handle in handles {
                    out.extend(handle.join().expect("a leaf's thread"));
                }
                out
            })
        } else {
            draw.iter().map(|&r| self.river_leaf(leaf, p, other, mix, r)).collect()
        };
        for (local, &r) in locals.iter().zip(draw) {
            for (acc, &i) in local.iter().zip(&self.rivers[r].index) {
                for k in 0..K {
                    u[k * h + i as usize] += scale * acc[k];
                }
            }
        }
        u
    }

    /// Each continuation's values for `p` at a leaf on river card `r`, for
    /// the hands that card leaves (`RiverCard::index`), unscaled.
    ///
    /// For each terminal of the leaf's river, in order, the other's reach of
    /// it (its reach into the leaf times its choice of continuation), the
    /// terminal's value against that reach (`Board::fold`, `Board::showdown`),
    /// and each of `p`'s continuations' share of it; terminals the other never
    /// reaches add nothing. The terminals are valued `W` at a time, a lane
    /// each (`Continuation::groups`), and their shares are added in the
    /// terminals' order, so every value is the bit it would be one terminal
    /// at a time.
    fn river_leaf(&self, leaf: usize, p: usize, other: &[F], mix: &[F], r: usize) -> Vec<[F; K]> {
        thread_local! {
            static SCRATCH: RefCell<LeafScratch> = RefCell::new(LeafScratch::default());
        }
        SCRATCH.with(|scratch| {
            let mut s = scratch.borrow_mut();
            eval_river_leaf(&self.leaves[leaf], &self.rivers[r], self.hands.len(), p, other, mix, &mut s);
            s.local.clone()
        })
    }

    /// `river_leaf` one terminal at a time, as it was before the lanes: the
    /// tests hold the lanes to it bit for bit.
    #[cfg(test)]
    fn river_leaf_one_by_one(&self, leaf: usize, p: usize, other: &[F], mix: &[F], r: usize) -> Vec<[F; K]> {
        let h = self.hands.len();
        let o = 1 - p;
        let continuation = &self.leaves[leaf];
        let terminals = continuation.terminals.len();
        let (mut weighted, mut reach, mut got, mut local, mut scratch) =
            (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
        {
            let river = &self.rivers[r];
            let n = river.index.len();
            // The other's reach into the leaf times its choice, `[local][j]`.
            weighted.clear();
            weighted.extend(river.index.iter().map(|&i| {
                let i = i as usize;
                std::array::from_fn::<F, K, _>(|j| other[i] * mix[j * h + i])
            }));
            reach.resize(n, 0.0);
            got.resize(n, 0.0);
            local.clear();
            local.resize(n, [0.0 as F; K]);
            for t in 0..terminals {
                let theirs = continuation.cells(o, t);
                let mut any = false;
                for ((x, w), &b) in reach.iter_mut().zip(&weighted).zip(&river.buckets) {
                    let c = &theirs[b as usize];
                    *x = w[0] * c[0] + w[1] * c[1] + w[2] * c[2] + w[3] * c[3];
                    any |= *x != 0.0;
                }
                if !any {
                    continue;
                }
                let (kind, amount) = continuation.terminals[t];
                match kind {
                    Terminal::Fold { folder } => {
                        river.board.fold(&reach, if folder == p { -amount } else { amount }, &mut got)
                    }
                    Terminal::Showdown => river.board.showdown(&reach, amount, &mut got, &mut scratch),
                }
                let mine = continuation.cells(p, t);
                for ((acc, &g), &b) in local.iter_mut().zip(&got).zip(&river.buckets) {
                    let c = &mine[b as usize];
                    for k in 0..K {
                        acc[k] += c[k] * g;
                    }
                }
            }
        }
        local
    }

    /// One pass for player `p`: its counterfactual values at `v`, all in one
    /// walk (`run` does the same in three steps; the tests hold it to this).
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    fn walk(&mut self, v: usize, p: usize, own: &[F], other: &[F], up: Update, draw: &[usize], scale: F) -> Vec<F> {
        let h = self.hands.len();
        let mut values = vec![0.0; h];
        let amount = self.nodes[v].amount as F;
        match self.nodes[v].kind {
            Kind::Fold { folder } => {
                self.board.fold(other, if folder == p { -amount } else { amount }, &mut values);
                return values;
            }
            Kind::AllIn => {
                self.all_in(amount, other, draw, scale, &mut values);
                return values;
            }
            Kind::Leaf { leaf } => {
                let mix = self.leaf_strategy(leaf, 1 - p, false);
                let u = self.leaf_values(leaf, p, other, &mix, draw, scale);
                let mine = self.leaf_strategy(leaf, p, false);
                for k in 0..K {
                    for i in 0..h {
                        values[i] += mine[k * h + i] * u[k * h + i];
                    }
                }
                let at = self.leaf_slot(leaf, p);
                for k in 0..K {
                    for i in 0..h {
                        let r = &mut self.leaf_regrets[at + k * h + i];
                        *r = up.regret(*r, u[k * h + i] - values[i]);
                        let m = &mut self.leaf_average[at + k * h + i];
                        *m = *m * up.keep + up.weight * own[i] * mine[k * h + i];
                    }
                }
                return values;
            }
            Kind::Decision { .. } => {}
        }
        let Kind::Decision { role } = self.nodes[v].kind else { unreachable!() };
        let n = self.nodes[v].actions.len();
        let mut strategy = vec![0.0; n * h];
        self.current_strategy(v, &mut strategy);
        let children = self.nodes[v].children.clone();
        if role == p {
            let mut child_values = Vec::with_capacity(n);
            for (a, &c) in children.iter().enumerate() {
                let row = &strategy[a * h..(a + 1) * h];
                let reach: Vec<F> = own.iter().zip(row).map(|(o, s)| o * s).collect();
                let got = self.walk(c, p, &reach, other, up, draw, scale);
                for ((x, s), g) in values.iter_mut().zip(row).zip(&got) {
                    *x += s * g;
                }
                child_values.push(got);
            }
            let slot = self.nodes[v].slot;
            for (a, got) in child_values.iter().enumerate() {
                let regrets = &mut self.regrets[slot + a * h..slot + (a + 1) * h];
                for ((r, g), x) in regrets.iter_mut().zip(got).zip(&values) {
                    *r = up.regret(*r, g - x);
                }
                let average = &mut self.average[slot + a * h..slot + (a + 1) * h];
                let row = &strategy[a * h..(a + 1) * h];
                for ((m, o), s) in average.iter_mut().zip(own).zip(row) {
                    *m = *m * up.keep + up.weight * o * s;
                }
            }
        } else {
            for (a, &c) in children.iter().enumerate() {
                let row = &strategy[a * h..(a + 1) * h];
                let reach: Vec<F> = other.iter().zip(row).map(|(o, s)| o * s).collect();
                let got = self.walk(c, p, own, &reach, up, draw, scale);
                for (x, g) in values.iter_mut().zip(&got) {
                    *x += g;
                }
            }
        }
        values
    }

    /// Run discounted CFR (or CFR+ with linear averaging), with alternating
    /// updates, for `iterations` more iterations, or until `deadline`.
    ///
    /// Each player's pass is three steps, as the river's is: every strategy
    /// and reach down the tree (`down`), then every leaf's river cards valued
    /// together, on `threads` persistent workers started once for `run`
    /// (`value_leaves`), then values, regrets and averages back up in the
    /// walk's order (`up`). It is the one-pass `walk` to the bit
    /// (`the_turn_passes_are_the_walk_to_the_bit`): a node's regrets change
    /// only in its own player's pass, after its children, so every strategy
    /// the walk would take on its way down is already known at the top.
    pub fn run(&mut self, iterations: usize, deadline: Option<Instant>) {
        if iterations == 0 {
            return;
        }
        let ranges = self.ranges.clone();
        let mut pass = TurnPass::new(self.nodes.len(), self.leaves.len());
        let threads = self.threads.max(1);
        let leaves = std::mem::take(&mut self.leaves);
        let rivers = std::mem::take(&mut self.rivers);
        let h = self.hands.len();

        if threads == 1 || self.net.is_some() {
            pass.scratch.resize_with(1, LeafScratch::default);
            for _ in 0..iterations {
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    break;
                }
                let (draw, scale) = draw_from(&self.schedule, rivers.len(), self.iterations, self.per_iteration, false);
                self.iterations += 1;
                let up = Update::new(self.discounted, self.iterations);
                for p in 0..2 {
                    let enter = self.gadget.as_ref().map(Gadget::current_enter);
                    let hero = self.gadget.as_ref().map(|g| g.hero);
                    match (hero, enter.as_deref()) {
                        (Some(hero), Some(enter)) if p == hero => {
                            self.down(0, hero, &ranges[hero], enter, &mut pass);
                            self.value_leaves_single(hero, &draw, scale, &leaves, &rivers, &mut pass);
                            let _ = self.up(0, hero, up, &draw, scale, &rivers, &mut pass);
                        }
                        (Some(hero), Some(enter)) => {
                            self.down(0, p, enter, &ranges[hero], &mut pass);
                            self.value_leaves_single(p, &draw, scale, &leaves, &rivers, &mut pass);
                            let got = self.up(0, p, up, &draw, scale, &rivers, &mut pass);
                            self.gadget.as_mut().expect("gadget").update_discounted(
                                &got,
                                up.discounted,
                                up.positive,
                                up.negative,
                                up.keep,
                                up.weight,
                            );
                        }
                        _ => {
                            self.down(0, p, &ranges[p], &ranges[1 - p], &mut pass);
                            self.value_leaves_single(p, &draw, scale, &leaves, &rivers, &mut pass);
                            let _ = self.up(0, p, up, &draw, scale, &rivers, &mut pass);
                        }
                    }
                }
            }
        } else {
            let workers = threads - 1;
            struct Control {
                epoch: usize,
                stop: bool,
                done: usize,
            }
            struct BatchData {
                p: usize,
                tasks: Vec<(usize, usize, usize)>,
                other: Vec<Vec<F>>,
                mix: Vec<Vec<F>>,
            }
            let ctrl = Mutex::new(Control { epoch: 0, stop: false, done: 0 });
            let wake_workers = Condvar::new();
            let wake_main = Condvar::new();
            let next_task = AtomicUsize::new(0);
            let batch = RwLock::new(BatchData { p: 0, tasks: Vec::new(), other: Vec::new(), mix: Vec::new() });
            type WorkerDone = Vec<(usize, Vec<[F; K]>)>;
            let out_slots: Vec<Mutex<WorkerDone>> = (0..workers).map(|_| Mutex::new(Vec::new())).collect();

            std::thread::scope(|scope| {
                for slot in &out_slots {
                    let ctrl = &ctrl;
                    let wake_workers = &wake_workers;
                    let wake_main = &wake_main;
                    let next_task = &next_task;
                    let batch = &batch;
                    let leaves = &leaves;
                    let rivers = &rivers;
                    scope.spawn(move || {
                        let mut scratch = LeafScratch::default();
                        let mut my_epoch = 0usize;
                        let mut local_done: WorkerDone = Vec::new();
                        loop {
                            let guard = ctrl.lock().expect("control lock");
                            let guard = wake_workers
                                .wait_while(guard, |c| !c.stop && c.epoch == my_epoch)
                                .expect("worker wait");
                            if guard.stop {
                                return;
                            }
                            my_epoch = guard.epoch;
                            drop(guard);

                            local_done.clear();
                            {
                                let data = batch.read().expect("batch read");
                                let total = data.tasks.len();
                                let p = data.p;
                                loop {
                                    let t = next_task.fetch_add(1, Ordering::Relaxed);
                                    if t >= total {
                                        break;
                                    }
                                    let (v, leaf, r) = data.tasks[t];
                                    eval_river_leaf(
                                        &leaves[leaf],
                                        &rivers[r],
                                        h,
                                        p,
                                        &data.other[v],
                                        &data.mix[leaf],
                                        &mut scratch,
                                    );
                                    local_done.push((t, scratch.local.clone()));
                                }
                            }
                            {
                                let mut out = slot.lock().expect("worker output");
                                std::mem::swap(&mut *out, &mut local_done);
                            }
                            let mut guard = ctrl.lock().expect("control lock");
                            guard.done += 1;
                            if guard.done == workers {
                                wake_main.notify_one();
                            }
                        }
                    });
                }

                let mut main_scratch = LeafScratch::default();
                let mut main_done: Vec<(usize, Vec<[F; K]>)> = Vec::new();
                let mut merged: Vec<Option<Vec<[F; K]>>> = Vec::new();

                for _ in 0..iterations {
                    if deadline.is_some_and(|d| Instant::now() >= d) {
                        break;
                    }
                    let (draw, scale) =
                        draw_from(&self.schedule, rivers.len(), self.iterations, self.per_iteration, false);
                    self.iterations += 1;
                    let up = Update::new(self.discounted, self.iterations);
                    for p in 0..2 {
                        let enter = self.gadget.as_ref().map(Gadget::current_enter);
                        let hero = self.gadget.as_ref().map(|g| g.hero);
                        match (hero, enter.as_deref()) {
                            (Some(hero), Some(enter)) if p == hero => {
                                self.down(0, hero, &ranges[hero], enter, &mut pass);
                            }
                            (Some(hero), Some(enter)) => {
                                self.down(0, p, enter, &ranges[hero], &mut pass);
                            }
                            _ => {
                                self.down(0, p, &ranges[p], &ranges[1 - p], &mut pass);
                            }
                        }
                        self.prepare_leaf_tasks(&draw, &mut pass);
                        let n_tasks = pass.tasks.len();
                        if n_tasks > 0 {
                            {
                                let mut data = batch.write().expect("batch write");
                                data.p = p;
                                std::mem::swap(&mut data.tasks, &mut pass.tasks);
                                std::mem::swap(&mut data.other, &mut pass.other);
                                std::mem::swap(&mut data.mix, &mut pass.mix);
                            }
                            next_task.store(0, Ordering::Release);
                            {
                                let mut guard = ctrl.lock().expect("control lock");
                                guard.done = 0;
                                guard.epoch += 1;
                                wake_workers.notify_all();
                            }
                            main_done.clear();
                            {
                                let data = batch.read().expect("batch read");
                                loop {
                                    let t = next_task.fetch_add(1, Ordering::Relaxed);
                                    if t >= n_tasks {
                                        break;
                                    }
                                    let (v, leaf, r) = data.tasks[t];
                                    eval_river_leaf(
                                        &leaves[leaf],
                                        &rivers[r],
                                        h,
                                        p,
                                        &data.other[v],
                                        &data.mix[leaf],
                                        &mut main_scratch,
                                    );
                                    main_done.push((t, main_scratch.local.clone()));
                                }
                            }
                            {
                                let guard = ctrl.lock().expect("control lock");
                                let _guard = wake_main.wait_while(guard, |c| c.done < workers).expect("main wait");
                            }
                            {
                                let mut data = batch.write().expect("batch write");
                                std::mem::swap(&mut data.tasks, &mut pass.tasks);
                                std::mem::swap(&mut data.other, &mut pass.other);
                                std::mem::swap(&mut data.mix, &mut pass.mix);
                            }
                            merged.clear();
                            merged.resize(n_tasks, None);
                            for (t, local) in main_done.drain(..) {
                                merged[t] = Some(local);
                            }
                            for slot in &out_slots {
                                let mut out = slot.lock().expect("worker output");
                                for (t, local) in out.drain(..) {
                                    merged[t] = Some(local);
                                }
                            }
                            for (slot, &(_, leaf, r)) in merged.iter().zip(&pass.tasks) {
                                let local = slot.as_ref().expect("every pair valued");
                                let u = &mut pass.u[leaf];
                                for (acc, &i) in local.iter().zip(&rivers[r].index) {
                                    for k in 0..K {
                                        u[k * h + i as usize] += scale * acc[k];
                                    }
                                }
                            }
                        }
                        let got = self.up(0, p, up, &draw, scale, &rivers, &mut pass);
                        if hero.is_some_and(|hero| p != hero) {
                            self.gadget.as_mut().expect("gadget").update_discounted(
                                &got,
                                up.discounted,
                                up.positive,
                                up.negative,
                                up.keep,
                                up.weight,
                            );
                        }
                    }
                }
                {
                    let mut guard = ctrl.lock().expect("control lock");
                    guard.stop = true;
                    wake_workers.notify_all();
                }
            });
        }
        self.leaves = leaves;
        self.rivers = rivers;
    }

    fn prepare_leaf_tasks(&self, draw: &[usize], pass: &mut TurnPass) {
        let h = self.hands.len();
        pass.tasks.clear();
        for (v, node) in self.nodes.iter().enumerate() {
            let Kind::Leaf { leaf } = node.kind else { continue };
            let u = &mut pass.u[leaf];
            u.clear();
            u.resize(K * h, 0.0);
            if pass.other[v].iter().any(|&x| x != 0.0) {
                pass.tasks.extend(draw.iter().map(|&r| (v, leaf, r)));
            }
        }
    }

    fn value_leaves_single(
        &self,
        p: usize,
        draw: &[usize],
        scale: F,
        leaves: &[Continuation],
        rivers: &[RiverCard],
        pass: &mut TurnPass,
    ) {
        let h = self.hands.len();
        self.prepare_leaf_tasks(draw, pass);
        if self.net.is_some() {
            for &(v, leaf, r) in &pass.tasks {
                let local = self.net_leaf(leaf, p, &pass.own[v], &pass.other[v], r, &rivers[r]);
                let u = &mut pass.u[leaf];
                for (&x, &i) in local.iter().zip(&rivers[r].index) {
                    for k in 0..K {
                        u[k * h + i as usize] += scale * x;
                    }
                }
            }
            return;
        }
        let s = &mut pass.scratch[0];
        for &(v, leaf, r) in &pass.tasks {
            eval_river_leaf(&leaves[leaf], &rivers[r], h, p, &pass.other[v], &pass.mix[leaf], s);
            let u = &mut pass.u[leaf];
            for (acc, &i) in s.local.iter().zip(&rivers[r].index) {
                for k in 0..K {
                    u[k * h + i as usize] += scale * acc[k];
                }
            }
        }
    }

    /// `walk`'s way down for player `p`: each decision's current strategy,
    /// `p`'s reach of its own decisions and of the leaves, the other's reach
    /// of every terminal and leaf, and the other's choice of continuation at
    /// each leaf.
    fn down(&self, v: usize, p: usize, own: &[F], other: &[F], pass: &mut TurnPass) {
        let h = self.hands.len();
        let node = &self.nodes[v];
        match node.kind {
            Kind::Fold { .. } | Kind::AllIn => {
                set(&mut pass.other[v], other);
                return;
            }
            Kind::Leaf { leaf } => {
                set(&mut pass.own[v], own);
                set(&mut pass.other[v], other);
                let o = 1 - p;
                if !pass.fresh_leaf[leaf][o] {
                    pass.leaf_strat[leaf][o] = self.leaf_strategy(leaf, o, false);
                    pass.fresh_leaf[leaf][o] = true;
                }
                set(&mut pass.mix[leaf], &pass.leaf_strat[leaf][o]);
                return;
            }
            Kind::Decision { .. } => {}
        }
        let Kind::Decision { role } = node.kind else { unreachable!() };
        let mut strategy = std::mem::take(&mut pass.strategy[v]);
        if !pass.fresh[v] {
            strategy.resize(node.actions.len() * h, 0.0);
            self.current_strategy(v, &mut strategy);
            pass.fresh[v] = true;
        }
        for (a, &c) in node.children.iter().enumerate() {
            let row = &strategy[a * h..(a + 1) * h];
            if role == p {
                let reach: Vec<F> = own.iter().zip(row).map(|(o, s)| o * s).collect();
                self.down(c, p, &reach, other, pass);
            } else {
                let reach: Vec<F> = other.iter().zip(row).map(|(o, s)| o * s).collect();
                self.down(c, p, own, &reach, pass);
            }
        }
        if role == p {
            set(&mut pass.own[v], own);
        }
        pass.strategy[v] = strategy;
    }

    /// `walk`'s way up for player `p`, from what `down` and `value_leaves`
    /// left: its counterfactual values at `v`, with its regrets and averages
    /// updated as the walk updates them.
    #[allow(clippy::too_many_arguments)]
    fn up(
        &mut self,
        v: usize,
        p: usize,
        up: Update,
        draw: &[usize],
        scale: F,
        rivers: &[RiverCard],
        pass: &mut TurnPass,
    ) -> Vec<F> {
        let h = self.hands.len();
        let mut values = vec![0.0; h];
        let amount = self.nodes[v].amount as F;
        match self.nodes[v].kind {
            Kind::Fold { folder } => {
                self.board.fold(&pass.other[v], if folder == p { -amount } else { amount }, &mut values);
                return values;
            }
            Kind::AllIn => {
                all_in_with(rivers, &mut self.scratch, amount, &pass.other[v], draw, scale, &mut values);
                return values;
            }
            Kind::Leaf { leaf } => {
                let u = &pass.u[leaf];
                let own = &pass.own[v];
                if !pass.fresh_leaf[leaf][p] {
                    pass.leaf_strat[leaf][p] = self.leaf_strategy(leaf, p, false);
                }
                let mine = &pass.leaf_strat[leaf][p];
                for k in 0..K {
                    for i in 0..h {
                        values[i] += mine[k * h + i] * u[k * h + i];
                    }
                }
                let at = self.leaf_slot(leaf, p);
                for k in 0..K {
                    for i in 0..h {
                        let r = &mut self.leaf_regrets[at + k * h + i];
                        *r = up.regret(*r, u[k * h + i] - values[i]);
                        let m = &mut self.leaf_average[at + k * h + i];
                        *m = *m * up.keep + up.weight * own[i] * mine[k * h + i];
                    }
                }
                pass.fresh_leaf[leaf][p] = false;
                return values;
            }
            Kind::Decision { .. } => {}
        }
        let Kind::Decision { role } = self.nodes[v].kind else { unreachable!() };
        let children = std::mem::take(&mut self.nodes[v].children);
        let strategy = std::mem::take(&mut pass.strategy[v]);
        if role == p {
            let mut child_values = Vec::with_capacity(children.len());
            for (a, &c) in children.iter().enumerate() {
                let row = &strategy[a * h..(a + 1) * h];
                let got = self.up(c, p, up, draw, scale, rivers, pass);
                for ((x, s), g) in values.iter_mut().zip(row).zip(&got) {
                    *x += s * g;
                }
                child_values.push(got);
            }
            let slot = self.nodes[v].slot;
            let own = &pass.own[v];
            pass.fresh[v] = false;
            for (a, got) in child_values.iter().enumerate() {
                let regrets = &mut self.regrets[slot + a * h..slot + (a + 1) * h];
                for ((r, g), x) in regrets.iter_mut().zip(got).zip(&values) {
                    *r = up.regret(*r, g - x);
                }
                let average = &mut self.average[slot + a * h..slot + (a + 1) * h];
                let row = &strategy[a * h..(a + 1) * h];
                for ((m, o), s) in average.iter_mut().zip(own).zip(row) {
                    *m = *m * up.keep + up.weight * o * s;
                }
            }
        } else {
            for &c in &children {
                let got = self.up(c, p, up, draw, scale, rivers, pass);
                for (x, g) in values.iter_mut().zip(&got) {
                    *x += g;
                }
            }
        }
        self.nodes[v].children = children;
        pass.strategy[v] = strategy;
        values
    }

    /// The best response's values for `p` against the other's average
    /// strategy, every river card counted.
    fn best_response(&mut self, v: usize, p: usize, other: &[F]) -> Vec<F> {
        let h = self.hands.len();
        let mut values = vec![0.0; h];
        let amount = self.nodes[v].amount as F;
        let (draw, scale) = self.draw(true);
        match self.nodes[v].kind {
            Kind::Fold { folder } => {
                self.board.fold(other, if folder == p { -amount } else { amount }, &mut values);
                return values;
            }
            Kind::AllIn => {
                self.all_in(amount, other, &draw, scale, &mut values);
                return values;
            }
            Kind::Leaf { leaf } if self.net.is_some() => {
                // The network needs both ranges; a best response has none of
                // its own, so its range at the turn's start stands in.
                let own = self.ranges[p].clone();
                for &r in &draw {
                    let local = self.net_leaf(leaf, p, &own, other, r, &self.rivers[r]);
                    for (&x, &i) in local.iter().zip(&self.rivers[r].index) {
                        values[i as usize] += scale * x;
                    }
                }
                return values;
            }
            Kind::Leaf { leaf } => {
                let mix = self.leaf_strategy(leaf, 1 - p, true);
                let u = self.leaf_values(leaf, p, other, &mix, &draw, scale);
                for i in 0..h {
                    values[i] = (0..K).map(|k| u[k * h + i]).fold(F::NEG_INFINITY, F::max);
                }
                return values;
            }
            Kind::Decision { role } => {
                let children = self.nodes[v].children.clone();
                if role == p {
                    values.iter_mut().for_each(|x| *x = F::NEG_INFINITY);
                    for &c in &children {
                        let got = self.best_response(c, p, other);
                        for i in 0..h {
                            values[i] = values[i].max(got[i]);
                        }
                    }
                } else {
                    let mut strategy = vec![0.0; self.nodes[v].actions.len() * h];
                    self.average_strategy(v, &mut strategy);
                    for (a, &c) in children.iter().enumerate() {
                        let reach: Vec<F> = (0..h).map(|i| other[i] * strategy[a * h + i]).collect();
                        let got = self.best_response(c, p, &reach);
                        for i in 0..h {
                            values[i] += got[i];
                        }
                    }
                }
            }
        }
        values
    }

    /// How much a best response gains against the average strategy in the
    /// depth-limited game, every river counted, as the mean of the two
    /// players' gains in chips per pair of hands dealt from the ranges.
    pub fn exploitability(&mut self) -> f64 {
        let mut gained = 0.0;
        for p in 0..2 {
            let other = self.ranges[1 - p].clone();
            let values = self.best_response(0, p, &other);
            gained += values.iter().zip(&self.ranges[p]).map(|(v, r)| (v * r) as f64).sum::<f64>();
        }
        gained / 2.0 / self.pairs()
    }

    /// Each hand's best-response value in chips for `role` against the other's
    /// average strategy, divided by the other's unblocked reach (matching
    /// `RiverSolve::hand_values` for flop-leaf PBS target generation, `P9.6`).
    pub fn hand_values(&mut self, role: usize) -> Vec<F> {
        let other = self.ranges[1 - role].clone();
        let cfv = self.best_response(0, role, &other);
        let mut weight = vec![0.0 as F; self.hands.len()];
        self.board.fold(&other, 1.0, &mut weight);
        cfv.into_iter().zip(weight).map(|(v, w)| if w > 0.0 { v / w } else { 0.0 }).collect()
    }

    fn pairs(&self) -> f64 {
        self.pairs_of(&self.ranges[0], &self.ranges[1])
    }

    fn pairs_of(&self, a: &[F], b: &[F]) -> f64 {
        let mut out = vec![0.0; self.hands.len()];
        self.board.fold(b, 1.0, &mut out);
        out.iter().zip(a).map(|(x, r)| (x * r) as f64).sum()
    }

    /// Attach a safety gadget (`Resolve` or `Maxmargin`) at the root of the
    /// turn subgame, using `alt` as opponent `1 - hero`'s blueprint
    /// counterfactual best-response values against `ranges[hero]`.
    pub fn with_safety(mut self, safety: Safety, hero: usize, alt: Vec<F>) -> Result<TurnSolve, PolicyError> {
        if safety == Safety::None {
            self.gadget = None;
            return Ok(self);
        }
        if alt.len() != self.hands.len() {
            return Err(PolicyError("safety alternative values do not match hands".into()));
        }
        self.gadget = Some(Gadget::new(safety, hero, alt));
        Ok(self)
    }

    /// Compute opponent `1 - hero`'s exact depth-limited blueprint
    /// counterfactual best-response values over all 48 river cards and attach
    /// the requested safety gadget.
    #[allow(clippy::too_many_arguments)]
    pub fn with_blueprint_safety(
        self,
        safety: Safety,
        hero: usize,
        start: &HandState,
        entry: Option<usize>,
        bundle: &ServingBundle,
        d: usize,
        sizes: &'static Abstraction,
    ) -> Result<TurnSolve, PolicyError> {
        if safety == Safety::None {
            return Ok(self);
        }
        let turn_buckets: Result<Vec<usize>, _> =
            self.hands.iter().map(|&h| bundle.tables.bucket(h, &start.board).map(|b| b as usize)).collect();
        let turn_buckets = turn_buckets.map_err(|e| PolicyError(e.to_string()))?;
        let mut builder = ContinuationBuilder { bundle, d, sizes, cache: HashMap::new() };
        let h = self.hands.len();
        let mut blueprint_mix = vec![0.0 as F; K * h];
        blueprint_mix[..h].fill(1.0);
        let mut scratch = Vec::new();
        let alt = turn_blueprint_cbv_walk(
            start,
            entry,
            hero,
            &self.ranges[hero],
            &turn_buckets,
            &self.board,
            &self.rivers,
            &blueprint_mix,
            self.threads.max(1),
            bundle,
            d,
            sizes,
            &mut builder,
            &mut scratch,
        )?;
        self.with_safety(safety, hero, alt)
    }

    /// For a safe solve (`with_safety`), the worst-case safety violation across
    /// every opponent hand in chips per hand (every river card counted):
    /// `max_j (BR_opp(j) - alt[j]) / c(j)`.
    pub fn safety_violation(&mut self) -> Option<f64> {
        let (hero, alt) = {
            let g = self.gadget.as_ref()?;
            (g.hero, g.alt.clone())
        };
        let opp = 1 - hero;
        let hero_reach = self.ranges[hero].clone();
        let br_opp = self.best_response(0, opp, &hero_reach);
        let mut weights = vec![0.0 as F; self.hands.len()];
        self.board.fold(&hero_reach, 1.0, &mut weights);
        let mut worst = f64::NEG_INFINITY;
        for ((&br, &a), &w) in br_opp.iter().zip(&alt).zip(&weights) {
            if w > 0.0 {
                worst = worst.max(((br - a) as f64) / (w as f64));
            }
        }
        Some(worst)
    }

    /// For a safe solve (`with_safety`), the exploitability of the zero-sum
    /// depth-limited gadget game itself, in chips per hand dealt (every river
    /// card counted).
    pub fn gadget_exploitability(&mut self) -> Option<f64> {
        let (kind, hero, alt, avg_alt, avg_enter) = {
            let g = self.gadget.as_ref()?;
            let (a, e) = g.average_strategy();
            (g.kind, g.hero, g.alt.clone(), a, e)
        };
        let opp = 1 - hero;
        let h = self.hands.len();
        let hero_reach = self.ranges[hero].clone();
        let br_opp_sub = self.best_response(0, opp, &hero_reach);
        let br_hero_sub = self.best_response(0, hero, &avg_enter);
        let hero_sub_val: f64 = br_hero_sub.iter().zip(&hero_reach).map(|(&v, &r)| (v as f64) * (r as f64)).sum();
        match kind {
            Safety::Resolve => {
                let opp_val: f64 = br_opp_sub.iter().zip(&alt).map(|(&b, &a)| b.max(a) as f64).sum();
                let alt_cost: f64 = avg_alt.iter().zip(&alt).map(|(&p, &a)| (p as f64) * (a as f64)).sum();
                let hero_val = -alt_cost + hero_sub_val;
                let ones = vec![1.0 as F; h];
                let pairs = self.pairs_of(&hero_reach, &ones);
                Some((opp_val + hero_val) / 2.0 / pairs)
            }
            Safety::Maxmargin => {
                let opp_val: f64 =
                    br_opp_sub.iter().zip(&alt).map(|(&b, &a)| (b - a) as f64).fold(f64::NEG_INFINITY, f64::max);
                let alt_bonus: f64 = avg_enter.iter().zip(&alt).map(|(&q, &a)| (q as f64) * (a as f64)).sum();
                let hero_val = alt_bonus + hero_sub_val;
                let pairs = self.pairs_of(&hero_reach, &avg_enter);
                Some((opp_val + hero_val) / 2.0 / pairs)
            }
            Safety::None => None,
        }
    }

    /// Each role's range after `real`, a path of turn actions from the
    /// subgame's root: the turn's start ranges, times each acting hand's
    /// average-strategy probability of the action taken, floored at `floor`
    /// as the blueprint's ranges are. `None` when an action is not in the
    /// tree. The river search starts from these (`Carry`), so that it
    /// assumes the turn was played as this solve played it.
    pub fn ranges_after(&self, real: &[Action], floor: f64) -> Option<[Vec<f64>; 2]> {
        let h = self.hands.len();
        let mut ranges = self.ranges.clone().map(|r| r.into_iter().map(f64::from).collect::<Vec<f64>>());
        let mut strategy = Vec::new();
        let mut v = 0;
        for action in real {
            let node = &self.nodes[v];
            let Kind::Decision { role } = node.kind else { return None };
            let a = node.actions.iter().position(|x| x == action)?;
            strategy.clear();
            strategy.resize(node.actions.len() * h, 0.0);
            self.average_strategy(v, &mut strategy);
            for (r, &p) in ranges[role].iter_mut().zip(&strategy[a * h..(a + 1) * h]) {
                *r *= f64::from(p).max(floor);
            }
            v = node.children[a];
        }
        Some(ranges)
    }

    /// Every leaf's public belief state under the average strategy (P9.6's
    /// turn-carried targets): the actions from the subgame's root to the leaf
    /// and both roles' ranges over `hands` there, the turn-start ranges times
    /// each role's average-strategy probability of its actions on the way.
    pub fn leaf_beliefs(&self) -> Vec<(Vec<Action>, [Vec<f64>; 2])> {
        let h = self.hands.len();
        let mut out = Vec::new();
        let start = self.ranges.clone().map(|r| r.into_iter().map(f64::from).collect::<Vec<f64>>());
        let mut stack = vec![(0usize, Vec::new(), start)];
        let mut strategy = Vec::new();
        while let Some((v, path, ranges)) = stack.pop() {
            let node = &self.nodes[v];
            match node.kind {
                Kind::Leaf { .. } => out.push((path, ranges)),
                Kind::Decision { role } => {
                    strategy.clear();
                    strategy.resize(node.actions.len() * h, 0.0);
                    self.average_strategy(v, &mut strategy);
                    for (k, (a, &child)) in node.actions.iter().zip(&node.children).enumerate().rev() {
                        let mut next = ranges.clone();
                        for (r, &p) in next[role].iter_mut().zip(&strategy[k * h..(k + 1) * h]) {
                            *r *= f64::from(p);
                        }
                        let mut p = path.clone();
                        p.push(*a);
                        stack.push((child, p, next));
                    }
                }
                Kind::Fold { .. } | Kind::AllIn => {}
            }
        }
        out
    }

    /// The actions at the current node, and the average strategy's
    /// probabilities for `cards` there.
    pub fn strategy_for(&self, cards: [Card; 2]) -> Option<(Vec<Action>, Vec<f64>)> {
        let i = self.hands.iter().position(|h| *h == cards || *h == [cards[1], cards[0]])?;
        let node = &self.nodes[self.current];
        let h = self.hands.len();
        let mut strategy = vec![0.0; node.actions.len() * h];
        self.average_strategy(self.current, &mut strategy);
        Some((node.actions.clone(), (0..node.actions.len()).map(|a| strategy[a * h + i] as f64).collect()))
    }

    /// Every hand's probabilities at the current node (`SearchModel`).
    pub fn model(&self) -> crate::search::SearchModel {
        let node = &self.nodes[self.current];
        let mut strategy = vec![0.0; node.actions.len() * self.hands.len()];
        self.average_strategy(self.current, &mut strategy);
        crate::search::SearchModel {
            hands: self.hands.clone(),
            actions: node.actions.clone(),
            probabilities: strategy.into_iter().map(f64::from).collect(),
        }
    }
}

fn draw_from(schedule: &[usize], unseen: usize, iterations: usize, per_iteration: usize, all: bool) -> (Vec<usize>, F) {
    let picked: Vec<usize> = if all {
        (0..unseen).collect()
    } else {
        (0..per_iteration).map(|s| schedule[(iterations * per_iteration + s) % unseen]).collect()
    };
    // A pair of hands leaves `unseen - 4` river cards, each as likely.
    let scale = unseen as F / (unseen - 4) as F / picked.len() as F;
    (picked, scale)
}

fn all_in_with(
    rivers: &[RiverCard],
    scratch: &mut Vec<F>,
    amount: F,
    other: &[F],
    draw: &[usize],
    scale: F,
    out: &mut [F],
) {
    let mut reach = Vec::new();
    let mut got = Vec::new();
    for &r in draw {
        let river = &rivers[r];
        reach.clear();
        reach.extend(river.index.iter().map(|&i| other[i as usize]));
        got.resize(reach.len(), 0.0);
        river.board.showdown(&reach, amount, &mut got, scratch);
        for (x, &i) in river.index.iter().enumerate() {
            out[i as usize] += scale * got[x];
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn eval_river_leaf(
    continuation: &Continuation,
    river: &RiverCard,
    h: usize,
    p: usize,
    other: &[F],
    mix: &[F],
    s: &mut LeafScratch,
) {
    // The other's reach into the leaf times its choice, `[local][j]`.
    s.weighted.clear();
    s.weighted.extend(river.index.iter().map(|&i| {
        let i = i as usize;
        std::array::from_fn::<F, K, _>(|j| other[i] * mix[j * h + i])
    }));
    eval_river_leaf_from_weighted(continuation, river, p, s);
}

/// Evaluate a river continuation leaf given `s.weighted` already filled for
/// each hand in `river.index` (`[local][k]`). Writes per-hand continuation
/// values for `p` into `s.local`.
pub(crate) fn eval_river_leaf_from_weighted(
    continuation: &Continuation,
    river: &RiverCard,
    p: usize,
    s: &mut LeafScratch,
) {
    let o = 1 - p;
    let terminals = continuation.terminals.len();
    let n = river.index.len();
    s.reach.clear();
    s.reach.resize(n, [0.0; W]);
    s.got.clear();
    s.got.resize(continuation.groups.len() * n, [0.0; W]);
    s.alive.clear();
    s.alive.resize(terminals, false);
    for (g, group) in continuation.groups.iter().enumerate() {
        let packed = continuation.group_cells(o, g);
        let mut any = [false; W];
        for ((x, w), &b) in s.reach.iter_mut().zip(&s.weighted).zip(&river.buckets) {
            let row = &packed[b as usize];
            let mut out = [0.0 as F; W];
            for l in 0..W {
                let c = &row[l];
                let v = w[0] * c[0] + w[1] * c[1] + w[2] * c[2] + w[3] * c[3];
                out[l] = v;
                any[l] |= v != 0.0;
            }
            *x = out;
        }
        let mut value = [0.0 as F; W];
        for (l, &t) in group.terminals.iter().enumerate() {
            if any[l] {
                s.alive[t] = true;
            }
            let (kind, amount) = continuation.terminals[t];
            value[l] = match kind {
                Terminal::Fold { folder } if folder == p => -amount,
                _ => amount,
            };
        }
        if !any.contains(&true) {
            continue;
        }
        let got = &mut s.got[g * n..(g + 1) * n];
        if group.showdown {
            river.board.showdown_lanes(&s.reach, &value, got, &mut s.showdown);
        } else {
            river.board.fold_lanes(&s.reach, &value, got);
        }
    }
    // Each hand's shares, added in the terminals' order (terminal-outer for sequential access).
    s.local.clear();
    s.local.resize(n, [0.0 as F; K]);
    for (t, &is_live) in s.alive.iter().enumerate() {
        if !is_live {
            continue;
        }
        let (g, l) = continuation.lanes[t];
        let got = &s.got[g * n..(g + 1) * n];
        let mine = continuation.cells(p, t);
        for ((acc, g_lanes), &b) in s.local.iter_mut().zip(got).zip(&river.buckets) {
            let g_val = g_lanes[l];
            let c = &mine[b as usize];
            for k in 0..K {
                acc[k] += c[k] * g_val;
            }
        }
    }
}

/// Opponent `1 - hero`'s exact counterfactual best-response value on the
/// blueprint's depth-limited turn tree against `hero` playing the blueprint on
/// the turn and continuation `k = 0` (the unbiased blueprint) at every turn
/// leaf, over all 48 river cards with exact card removal.
#[allow(clippy::too_many_arguments)]
fn turn_blueprint_cbv_walk(
    state: &HandState,
    node: Option<usize>,
    hero: usize,
    hero_reach: &[F],
    turn_buckets: &[usize],
    turn_board: &Board,
    rivers: &[RiverCard],
    blueprint_mix: &[F],
    threads: usize,
    bundle: &ServingBundle,
    d: usize,
    sizes: &'static Abstraction,
    builder: &mut ContinuationBuilder,
    scratch: &mut Vec<F>,
) -> Result<Vec<F>, PolicyError> {
    let h = turn_buckets.len();
    let opp = 1 - hero;
    let unseen = rivers.len();
    let scale = 1.0 / (unseen - 4) as F;
    if state.is_over() {
        let seats = state.seat_order();
        let amount = seats.iter().map(|&s| state.contributions[s]).min().unwrap_or(0) as F;
        let mut out = vec![0.0 as F; h];
        match seats.iter().find(|&&s| state.folded[s]) {
            Some(&s) => turn_board.fold(hero_reach, if role_of(state, s) == opp { -amount } else { amount }, &mut out),
            None => {
                let all_rivers: Vec<usize> = (0..unseen).collect();
                all_in_with(rivers, scratch, amount, hero_reach, &all_rivers, scale, &mut out);
            }
        }
        return Ok(out);
    }
    if state.street > Street::Turn {
        if hero_reach.iter().all(|&x| x == 0.0) {
            return Ok(vec![0.0 as F; h]);
        }
        let cont = builder.build(state)?;
        let mut u = vec![0.0 as F; K * h];
        if threads <= 1 {
            let mut s = LeafScratch::default();
            for river in rivers {
                eval_river_leaf(&cont, river, h, opp, hero_reach, blueprint_mix, &mut s);
                for (acc, &i) in s.local.iter().zip(&river.index) {
                    for k in 0..K {
                        u[k * h + i as usize] += scale * acc[k];
                    }
                }
            }
        } else {
            let per = unseen.div_ceil(threads);
            let locals: Vec<Vec<[F; K]>> = std::thread::scope(|scope| {
                let mut chunks = rivers.chunks(per);
                let first = chunks.next().unwrap_or(&[]);
                let handles: Vec<_> = chunks
                    .map(|part| {
                        scope.spawn(|| {
                            let mut s = LeafScratch::default();
                            part.iter()
                                .map(|river| {
                                    eval_river_leaf(&cont, river, h, opp, hero_reach, blueprint_mix, &mut s);
                                    s.local.clone()
                                })
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                let mut s = LeafScratch::default();
                let mut out: Vec<Vec<[F; K]>> = first
                    .iter()
                    .map(|river| {
                        eval_river_leaf(&cont, river, h, opp, hero_reach, blueprint_mix, &mut s);
                        s.local.clone()
                    })
                    .collect();
                for handle in handles {
                    out.extend(handle.join().expect("cbv leaf thread"));
                }
                out
            });
            for (local, river) in locals.iter().zip(rivers) {
                for (acc, &i) in local.iter().zip(&river.index) {
                    for k in 0..K {
                        u[k * h + i as usize] += scale * acc[k];
                    }
                }
            }
        }
        let mut values = vec![0.0 as F; h];
        for i in 0..h {
            values[i] = (0..K).map(|k| u[k * h + i]).fold(F::NEG_INFINITY, F::max);
        }
        return Ok(values);
    }
    let legal = legal_actions(state).map_err(|e| PolicyError(e.0))?;
    let role = role_of(state, legal.seat);
    let level = street_level(&state.actions, Street::Turn);
    let options =
        abstract_actions(&legal, Street::Turn, level, state.pot(), state.current_bet, &state.street_bets, sizes);
    let m = options.len();
    let tree = &bundle.trees[d];
    let node = node.filter(|&v| tree.player[v] as usize == role && tree.street[v] == Street::Turn as u8);
    if role == hero {
        let passive = options.iter().position(|o| o.token == "k" || o.token == "c").unwrap_or(0);
        let rows = node.map(|v| (builder.rows(v), v));
        let mut probs: Vec<Vec<F>> = vec![vec![0.0 as F; h]; m];
        let mut bucket_cache: HashMap<usize, Vec<F>> = HashMap::new();
        for (i, &b) in turn_buckets.iter().enumerate() {
            let row = bucket_cache.entry(b).or_insert_with(|| {
                let mut r = vec![0.0 as F; m];
                let mut sum = 0.0 as F;
                if let Some((nr, v)) = &rows
                    && nr.known
                {
                    let tokens = tree.actions(*v);
                    for (a, opt) in options.iter().enumerate() {
                        if let Some(k) = tokens.iter().position(|t| *t == opt.token) {
                            r[a] = nr.rows[b * nr.width + k];
                            sum += r[a];
                        }
                    }
                }
                if sum > 0.0 {
                    r.iter_mut().for_each(|x| *x /= sum);
                } else {
                    r[passive] = 1.0;
                }
                r
            });
            for a in 0..m {
                probs[a][i] = row[a];
            }
        }
        let mut values = vec![0.0 as F; h];
        for (a, option) in options.iter().enumerate() {
            let child_reach: Vec<F> = hero_reach.iter().zip(&probs[a]).map(|(r, p)| r * p).collect();
            if child_reach.iter().all(|&x| x == 0.0) {
                continue;
            }
            let after = apply(state, option.action).map_err(|e| PolicyError(e.0))?;
            let child = node.and_then(|v| tree.child(v, &option.token)).flatten();
            let got = turn_blueprint_cbv_walk(
                &after,
                child,
                hero,
                &child_reach,
                turn_buckets,
                turn_board,
                rivers,
                blueprint_mix,
                threads,
                bundle,
                d,
                sizes,
                builder,
                scratch,
            )?;
            for (v, g) in values.iter_mut().zip(&got) {
                *v += g;
            }
        }
        Ok(values)
    } else {
        let mut values = vec![F::NEG_INFINITY; h];
        for option in &options {
            let after = apply(state, option.action).map_err(|e| PolicyError(e.0))?;
            let child = node.and_then(|v| tree.child(v, &option.token)).flatten();
            let got = turn_blueprint_cbv_walk(
                &after,
                child,
                hero,
                hero_reach,
                turn_buckets,
                turn_board,
                rivers,
                blueprint_mix,
                threads,
                bundle,
                d,
                sizes,
                builder,
                scratch,
            )?;
            for (v, &g) in values.iter_mut().zip(&got) {
                if g > *v {
                    *v = g;
                }
            }
        }
        Ok(values)
    }
}

/// How an iteration's regret `g - x` joins the accumulated `r`, and how much
/// the accumulated average keeps before this iteration's strategy joins it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Update {
    pub(crate) discounted: bool,
    /// Discounted CFR's factors for positive and negative regrets.
    pub(crate) positive: F,
    pub(crate) negative: F,
    /// The share of the average strategy kept (1 for CFR+'s linear averaging).
    pub(crate) keep: F,
    /// This iteration's weight in the average.
    pub(crate) weight: F,
}

impl Update {
    pub(crate) fn new(discounted: bool, t: usize) -> Update {
        let t = t as f64;
        if discounted {
            let a = t.powf(1.5);
            Update {
                discounted,
                positive: (a / (a + 1.0)) as F,
                negative: 0.5,
                keep: ((t / (t + 1.0)).powi(2)) as F,
                weight: 1.0,
            }
        } else {
            Update { discounted, positive: 1.0, negative: 1.0, keep: 1.0, weight: t as F }
        }
    }

    #[inline]
    pub(crate) fn regret(&self, r: F, gain: F) -> F {
        if self.discounted {
            r * if r > 0.0 { self.positive } else { self.negative } + gain
        } else {
            (r + gain).max(0.0)
        }
    }
}

/// The average strategy from accumulated weights, `n × h`: where a hand never
/// reached the node, its current strategy.
pub(crate) fn average_of(average: &[F], current: &[F], n: usize, h: usize, out: &mut [F]) {
    normalize(average, n, h, out);
    let mut total = vec![0.0; h];
    for a in 0..n {
        for (t, x) in total.iter_mut().zip(&average[a * h..(a + 1) * h]) {
            *t += x;
        }
    }
    for a in 0..n {
        for i in 0..h {
            if total[i] <= 0.0 {
                out[a * h + i] = current[a * h + i];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abstraction::HU_M1;
    use crate::cards::cards;
    use crate::evaluator::evaluate;
    use crate::policy::{Served, served};
    use crate::search::hands_off;
    use crate::state::HandConfig;

    /// The bundle named by `RIVERMIND_TEST_BUNDLE` (CI builds a synthetic
    /// heads-up one), or `None`, and the test is skipped.
    fn bundle() -> Option<ServingBundle> {
        let path = std::env::var("RIVERMIND_TEST_BUNDLE").ok()?;
        Some(ServingBundle::open(path, false).expect("RIVERMIND_TEST_BUNDLE opens"))
    }

    /// Out of time, a searching bot plays exactly as its blueprint, draw for
    /// draw, and counts each searched decision as timed out (P5.8's serving
    /// budget); with time to spare it searches as it does with no limit.
    #[test]
    fn out_of_time_search_plays_the_blueprint() {
        use crate::duplicate::deck_for;
        use crate::policy::BlueprintPolicy;
        use crate::search::{SearchPolicy, SearchSettings};
        use crate::view::seat_view;
        let Some(bundle) = bundle() else { return };
        let config = HandConfig::new(50, 100, 0).unwrap();
        let quick = SearchSettings {
            iterations: 20,
            turn: true,
            turn_iterations: 3,
            rivers_per_iteration: 1,
            ..Default::default()
        };
        let mut late =
            SearchPolicy::new(&bundle, SearchSettings { time_limit: Some(std::time::Duration::ZERO), ..quick })
                .unwrap();
        let mut plain = BlueprintPolicy::new(&bundle).unwrap();
        let mut roomy = SearchPolicy::new(
            &bundle,
            SearchSettings { time_limit: Some(std::time::Duration::from_secs(600)), ..quick },
        )
        .unwrap();
        let mut unlimited = SearchPolicy::new(&bundle, quick).unwrap();
        let mut decided = 0;
        for deal in 0..150 {
            late.new_hand();
            plain.new_hand();
            roomy.new_hand();
            unlimited.new_hand();
            let rngs = || PythonRandom::new(7 + deal);
            let (mut a, mut b, mut c, mut d) = (rngs(), rngs(), rngs(), rngs());
            let mut state = start_hand(config, &[Some(10_000), Some(10_000)], 0, &deck_for(4, deal)).unwrap();
            while let Some(seat) = state.to_act {
                let view = seat_view(&state, seat);
                let expected = plain.act(&view, &mut a).unwrap();
                assert_eq!(late.act(&view, &mut b).unwrap(), expected, "deal {deal}");
                let searched = unlimited.act(&view, &mut c).unwrap();
                assert_eq!(roomy.act(&view, &mut d).unwrap(), searched, "deal {deal}");
                decided += 1;
                state = apply(&state, expected).unwrap();
            }
        }
        let count = |p: &SearchPolicy, k: &str| p.stats.get(k).copied().unwrap_or(0);
        assert_eq!(late.blueprint.stats, plain.stats);
        assert!(count(&late, "timed_out") > 0 && count(&late, "searched") + count(&late, "turn_searched") == 0);
        assert_eq!(late.times.len() + late.turn_times.len(), count(&late, "timed_out") as usize);
        assert_eq!(count(&roomy, "timed_out"), 0);
        assert_eq!(roomy.stats, unlimited.stats);
        assert!(decided > 300, "{decided} decisions");
    }

    /// A hand checked to the turn: 1,000-chip pot, 9,500 behind each.
    pub(super) fn checked_to_turn(board: &str) -> HandState {
        let board = cards(board).unwrap();
        let mut deck: Vec<Card> = (0..52).filter(|c| !board.contains(c)).collect();
        for (k, &at) in [5, 6, 7, 9].iter().enumerate() {
            deck.insert(at, board[k]);
        }
        let config = HandConfig::new(50, 100, 0).unwrap();
        let mut state = start_hand(config, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        state = apply(&state, Action::raise_to(500)).unwrap();
        state = apply(&state, Action::CALL).unwrap();
        for _ in 0..2 {
            state = apply(&state, Action::CHECK).unwrap();
        }
        assert_eq!(state.street, Street::Turn);
        state
    }

    use crate::state::start_hand;

    fn solve_for(bundle: &ServingBundle, real: &[Action], fixed: Option<(usize, [Card; 2])>) -> TurnSolve {
        let state = checked_to_turn("2c7d9hJs");
        let hands = hands_off(&state.board);
        let n = hands.len();
        let ranges = [vec![1.0; n], (0..n).map(|i| 0.2 + ((i * 37) % 11) as f64 / 10.0).collect()];
        let d = bundle.depth_index(100).unwrap();
        TurnSolve::new(&state, real, &SEARCH_TURN, ranges, hands, fixed, bundle, d, &HU_M1, 1).unwrap()
    }

    /// A turn solve whose leaves a PBS value network values (P9.6): no
    /// continuations are built, a network that gives the button `a` pots and
    /// the big blind `-a` at every bin makes each leaf a pot of `a` the button
    /// wins (against the other's unblocked reach, as `Board::fold` counts it),
    /// and the solve repeats to the bit.
    #[test]
    fn value_net_leaves_value_the_river_as_the_network_says() {
        let Some(bundle) = bundle() else { return };
        let state = checked_to_turn("2c7d9hJs");
        let hands = hands_off(&state.board);
        let n = hands.len();
        let ranges = [vec![1.0; n], (0..n).map(|i| 0.2 + ((i * 37) % 11) as f64 / 10.0).collect::<Vec<_>>()];
        let d = bundle.depth_index(100).unwrap();
        let a: F = 0.75;
        let mut net = crate::pbs::ValueNet::new(&[8], 3);
        let last = net.layers.last_mut().unwrap();
        last.weights.iter_mut().for_each(|w| *w = 0.0);
        for (o, b) in last.biases.iter_mut().enumerate() {
            *b = if o < crate::pbs::BINS { a } else { -a };
        }
        let net = Arc::new(net);
        let build = || {
            TurnSolve::new_with_value_net(
                &state,
                &[],
                &SEARCH_TURN,
                ranges.clone(),
                hands.clone(),
                None,
                &bundle,
                d,
                2,
                net.clone(),
            )
            .unwrap()
        };
        let solve = build();
        assert!(solve.uses_value_net());
        assert!(solve.leaf_count() >= 5);
        assert_eq!(solve.continuation_terminals(), 0);
        let own: Vec<F> = (0..n).map(|i| 0.5 + (i % 3) as F).collect();
        let other: Vec<F> = (0..n).map(|i| ((i * 7) % 5) as F).collect();
        for leaf in [0, solve.leaf_count() - 1] {
            let (pot, _) = solve.leaf_spots[leaf];
            for r in [0, 17, 47] {
                let river = &solve.rivers[r];
                let theirs: Vec<F> = river.index.iter().map(|&i| other[i as usize]).collect();
                let local: Vec<[Card; 2]> = river.index.iter().map(|&i| hands[i as usize]).collect();
                let weight = crate::pbs::unblocked(&local, &theirs);
                for p in 0..2 {
                    let got = solve.net_leaf(leaf, p, &own, &other, r, river);
                    let sign = if p == 0 { 1.0 } else { -1.0 };
                    for (x, w) in got.iter().zip(&weight) {
                        let want = sign * a * pot * w;
                        assert!((x - want).abs() <= 1e-3 * (1.0 + want.abs()), "{x} {want}");
                    }
                }
            }
        }
        let mut first = build();
        first.run(6, None);
        let mut again = build();
        again.run(6, None);
        for cards in [hands[0], hands[n / 2], hands[n - 1]] {
            assert_eq!(first.strategy_for(cards), again.strategy_for(cards));
        }
        assert!(first.exploitability().is_finite());

        // Every leaf's belief is its path's ranges under the average strategy.
        let beliefs = first.leaf_beliefs();
        assert_eq!(beliefs.len(), first.leaf_count());
        for (path, ranges) in &beliefs {
            let after = first.ranges_after(path, 0.0).expect("a path of the tree");
            for role in 0..2 {
                for (x, y) in ranges[role].iter().zip(&after[role]) {
                    assert!((x - y).abs() <= 1e-9 * (1.0 + y.abs()), "{path:?}: {x} {y}");
                }
            }
        }
    }

    #[test]
    fn node_rows_serve_what_the_policy_serves() {
        let Some(bundle) = bundle() else { return };
        let d = bundle.depth_index(100).unwrap();
        let tree = &bundle.trees[d];
        for &v in tree.starts[Street::River as usize].iter().step_by(97).take(12) {
            let rows = node_rows(&bundle, d, v);
            for b in (0..bundle.buckets[3]).step_by(37) {
                match served(&bundle, d, v, b) {
                    Served::Trained(p) | Served::Borrowed(p) => {
                        assert!(rows.known);
                        for (a, x) in p.iter().enumerate() {
                            assert_eq!(rows.rows[b * rows.width + a], *x as F, "node {v} bucket {b}");
                        }
                    }
                    Served::Untrained => assert!(!rows.known),
                }
            }
        }
    }

    #[test]
    fn continuations_split_each_pair_of_buckets_over_the_terminals() {
        let Some(bundle) = bundle() else { return };
        let solve = solve_for(&bundle, &[], None);
        assert!(solve.leaf_count() >= 5, "{} leaves", solve.leaf_count());
        for c in &solve.leaves {
            let b = |x: usize| x * (c.buckets - 1) / 999;
            for (i, j, b0, b1) in
                [(0, 0, b(3), b(900)), (1, 2, b(500), b(17)), (3, 3, b(999), 0), (2, 1, b(250), b(250))]
            {
                let total: F = (0..c.terminals.len()).map(|t| c.row(0, i, t)[b0] * c.row(1, j, t)[b1]).sum();
                assert!((total - 1.0).abs() < 1e-4, "{total}");
            }
        }
    }

    #[test]
    fn leaf_values_match_a_brute_force_sum() {
        let Some(bundle) = bundle() else { return };
        let solve = solve_for(&bundle, &[], None);
        let state = checked_to_turn("2c7d9hJs");
        let h = solve.hands.len();
        let p = 1;
        // An uneven choice of continuations for the other role.
        let mix: Vec<F> = (0..K * h).map(|x| [0.4, 0.1, 0.3, 0.2][(x / h + x % h) % K]).collect();
        let other = solve.ranges[0].clone();
        let (draw, scale) = solve.draw(true);
        let leaf = 0;
        let fast = solve.leaf_values(leaf, p, &other, &mix, &draw, scale);
        let c = &solve.leaves[leaf];
        for i in (0..h).step_by(97) {
            let mine = solve.hands[i];
            let mut slow = [0.0f64; K];
            for river in &solve.rivers {
                let Some(x) = river.index.iter().position(|&g| g as usize == i) else { continue };
                let mut full = state.board.clone();
                full.push(river.card);
                let rank = |h: [Card; 2]| evaluate(&[h[0], h[1], full[0], full[1], full[2], full[3], full[4]]);
                for (t, &(kind, amount)) in c.terminals.iter().enumerate() {
                    // The terminal's value to `mine`, against every hand of the other's, one by one.
                    let mut v = 0.0f64;
                    for (y, &g) in river.index.iter().enumerate() {
                        let theirs = solve.hands[g as usize];
                        if theirs.iter().any(|card| mine.contains(card)) {
                            continue;
                        }
                        let reach: f64 = (0..K)
                            .map(|j| {
                                (other[g as usize]
                                    * mix[j * h + g as usize]
                                    * c.row(1 - p, j, t)[river.buckets[y] as usize])
                                    as f64
                            })
                            .sum();
                        let sign = match kind {
                            Terminal::Fold { folder } => {
                                if folder == p {
                                    -1.0
                                } else {
                                    1.0
                                }
                            }
                            // A larger evaluator value is a weaker hand.
                            Terminal::Showdown => (rank(theirs).cmp(&rank(mine)) as i8) as f64,
                        };
                        v += reach * amount as f64 * sign;
                    }
                    for (k, total) in slow.iter_mut().enumerate() {
                        *total += v * c.row(p, k, t)[river.buckets[x] as usize] as f64 * scale as f64;
                    }
                }
            }
            for (k, want) in slow.iter().enumerate() {
                let got = fast[k * h + i] as f64;
                assert!((got - want).abs() < 1e-3 * want.abs().max(10.0), "hand {i} k {k}: {got} against {want}");
            }
        }
    }

    #[test]
    fn converges_on_a_turn() {
        let Some(bundle) = bundle() else { return };
        let mut solve = solve_for(&bundle, &[], None);
        solve.per_iteration = 3;
        solve.run(10, None);
        let early = solve.exploitability();
        solve.run(90, None);
        let late = solve.exploitability();
        assert!(late < early / 4.0, "exploitability went from {early} to {late}");
    }

    #[test]
    fn keeps_a_real_bet_at_its_size_and_freezes_the_hero() {
        let Some(bundle) = bundle() else { return };
        let hero = [cards("Ah").unwrap()[0], cards("Kd").unwrap()[0]];
        let real = [Action::CHECK, Action::bet(130)];
        let solve = solve_for(&bundle, &real, Some((1, hero)));
        let check = solve.nodes[0].children[0];
        assert!(solve.nodes[check].actions.contains(&Action::bet(130)));
        assert_eq!(solve.nodes[solve.current].kind, Kind::Decision { role: 1 });
        let i = solve.hands.iter().position(|h| *h == hero || *h == [hero[1], hero[0]]).unwrap();
        assert_eq!(solve.frozen[0], Some((i, 0)));
    }

    #[test]
    fn the_wide_turn_bets_the_blueprints_sizes() {
        let Some(bundle) = bundle() else { return };
        let state = checked_to_turn("2c7d9hJs");
        let hands = hands_off(&state.board);
        let n = hands.len();
        let d = bundle.depth_index(100).unwrap();
        let sizes = |a: &'static Abstraction| {
            let solve = TurnSolve::new(
                &state,
                &[],
                a,
                [vec![1.0; n], vec![1.0; n]],
                hands.clone(),
                None,
                &bundle,
                d,
                &HU_M1,
                1,
            )
            .unwrap();
            solve.nodes[0].actions.clone()
        };
        // A 1,000-chip pot, 9,500 behind: check, the bets, all-in.
        assert_eq!(sizes(&SEARCH_TURN), [Action::CHECK, Action::bet(500), Action::bet(1000), Action::bet(9500)]);
        assert_eq!(
            sizes(turn_sizes_named("search-turn-wide").unwrap()),
            [Action::CHECK, Action::bet(500), Action::bet(1000), Action::bet(1500), Action::bet(9500)]
        );
    }

    #[test]
    fn threads_change_no_bit() {
        let Some(bundle) = bundle() else { return };
        let solved = |threads: usize| {
            let mut s = solve_for(&bundle, &[], None);
            s.per_iteration = 3;
            s.threads = threads;
            s.run(6, None);
            (s.regrets.clone(), s.average.clone(), s.leaf_regrets.clone(), s.leaf_average.clone())
        };
        let one = solved(1);
        assert!(one.0.iter().any(|&r| r != 0.0));
        assert_eq!(solved(2), one);
        assert_eq!(solved(3), one);
    }

    #[test]
    fn the_turn_passes_are_the_walk_to_the_bit() {
        let Some(bundle) = bundle() else { return };
        let bits = |s: &TurnSolve| {
            [&s.regrets, &s.average, &s.leaf_regrets, &s.leaf_average]
                .map(|v| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>())
        };
        let hero = [cards("Ah").unwrap()[0], cards("Kd").unwrap()[0]];
        for (real, fixed, discounted) in
            [(vec![], None, true), (vec![Action::CHECK], Some((1, hero)), true), (vec![], None, false)]
        {
            let walked = {
                let mut s = solve_for(&bundle, &real, fixed);
                s.per_iteration = 3;
                s.discounted = discounted;
                let ranges = s.ranges.clone();
                for _ in 0..8 {
                    let (draw, scale) = s.draw(false);
                    s.iterations += 1;
                    let up = Update::new(s.discounted, s.iterations);
                    for p in 0..2 {
                        s.walk(0, p, &ranges[p], &ranges[1 - p], up, &draw, scale);
                    }
                }
                bits(&s)
            };
            assert!(walked[0].iter().any(|&r| r != 0));
            for threads in [1, 3] {
                let mut s = solve_for(&bundle, &real, fixed);
                s.per_iteration = 3;
                s.discounted = discounted;
                s.threads = threads;
                s.run(8, None);
                assert!(bits(&s) == walked, "{threads} threads, real {real:?}, discounted {discounted}");
            }
        }
    }

    #[test]
    fn the_lanes_value_a_leaf_to_the_bit() {
        let Some(bundle) = bundle() else { return };
        let mut s = solve_for(&bundle, &[], None);
        s.per_iteration = 3;
        s.run(5, None);
        let h = s.hands.len();
        let mut compared = 0;
        for leaf in 0..s.leaves.len() {
            for p in 0..2 {
                let other: Vec<F> = (0..h).map(|i| s.ranges[1 - p][i] * (0.1 + (i % 7) as F / 7.0)).collect();
                let mix = s.leaf_strategy(leaf, 1 - p, false);
                for r in 0..s.rivers.len() {
                    let lanes = s.river_leaf(leaf, p, &other, &mix, r);
                    let one = s.river_leaf_one_by_one(leaf, p, &other, &mix, r);
                    let bits = |v: &[[F; K]]| v.iter().flatten().map(|x| x.to_bits()).collect::<Vec<_>>();
                    assert_eq!(bits(&lanes), bits(&one), "leaf {leaf}, player {p}, river {r}");
                    compared += 1;
                }
            }
        }
        assert!(compared > 0);
    }

    #[test]
    fn ranges_after_split_each_range_over_the_actions_taken() {
        let Some(bundle) = bundle() else { return };
        let hero = [cards("Ah").unwrap()[0], cards("Kd").unwrap()[0]];
        let mut solve = solve_for(&bundle, &[Action::CHECK], Some((1, hero)));
        solve.run(20, None);
        let start = solve.ranges_after(&[], 0.0).unwrap();
        let Kind::Decision { role } = solve.nodes[0].kind else { panic!("the root decides") };
        assert_eq!(role, 1);
        // With no floor, the acting role's range splits over the root's actions exactly.
        let mut total = vec![0.0; solve.hands.len()];
        for &a in &solve.nodes[0].actions {
            let after = solve.ranges_after(&[a], 0.0).unwrap();
            assert_eq!(after[0], start[0], "the other role's range is untouched");
            total.iter_mut().zip(&after[1]).for_each(|(t, x)| *t += x);
        }
        for (t, s) in total.iter().zip(&start[1]) {
            assert!((t - s).abs() < 1e-5 * s.max(1.0), "{t} against {s}");
        }
        // The hero's real check is held for its real hand.
        let i = solve.hands.iter().position(|h| *h == hero || *h == [hero[1], hero[0]]).unwrap();
        assert_eq!(solve.ranges_after(&[Action::CHECK], 0.0).unwrap()[1][i], start[1][i]);
        // Then the button's range splits over its answers to the check.
        let check = solve.nodes[0].children[0];
        let before = solve.ranges_after(&[Action::CHECK], 0.0).unwrap();
        let mut total = vec![0.0; solve.hands.len()];
        for &a in &solve.nodes[check].actions {
            let after = solve.ranges_after(&[Action::CHECK, a], 0.0).unwrap();
            assert_eq!(after[1], before[1]);
            total.iter_mut().zip(&after[0]).for_each(|(t, x)| *t += x);
        }
        for (t, s) in total.iter().zip(&before[0]) {
            assert!((t - s).abs() < 1e-5 * s.max(1.0), "{t} against {s}");
        }
        // A floor keeps every hand in; an action off the tree gives nothing.
        let floored = solve.ranges_after(&[Action::CHECK, Action::CHECK], 0.01).unwrap();
        assert!(floored[0].iter().zip(&before[0]).all(|(f, b)| *f >= 0.01 * b - 1e-9));
        assert!(solve.ranges_after(&[Action::bet(137)], 0.0).is_none());
    }

    #[test]
    fn the_river_search_carries_the_turn_solves_ranges() {
        use crate::search::{Carry, SearchPolicy, SearchSettings};
        use crate::view::seat_view;
        let Some(bundle) = bundle() else { return };
        let settings = SearchSettings {
            iterations: 20,
            turn: true,
            turn_iterations: 4,
            rivers_per_iteration: 1,
            carry: Carry::Both,
            ..SearchSettings::default()
        };
        let config = HandConfig::new(50, 100, 0).unwrap();
        let mut rivers = 0;
        for deal in 0..40u64 {
            let mut rng = PythonRandom::new(deal);
            let mut deck: Vec<Card> = (0..52).collect();
            for i in (1..52).rev() {
                deck.swap(i, (rng.random() * (i + 1) as f64) as usize);
            }
            let mut bots =
                [SearchPolicy::new(&bundle, settings).unwrap(), SearchPolicy::new(&bundle, settings).unwrap()];
            bots.iter_mut().for_each(SearchPolicy::new_hand);
            let mut state = start_hand(config, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
            while let Some(seat) = state.to_act {
                let action = bots[seat].act(&seat_view(&state, seat), &mut rng).unwrap();
                state = apply(&state, action).unwrap();
            }
            for bot in &bots {
                let get = |k: &str| bot.stats.get(k).copied().unwrap_or(0);
                assert_eq!(get("fallback"), 0);
                // Every river search after a searched turn starts from that solve's ranges.
                if get("turn_searched") > 0 {
                    assert_eq!(get("carried"), get("searched"));
                }
                rivers += get("carried");
            }
            if rivers >= 4 {
                return;
            }
        }
        panic!("only {rivers} river searches carried a turn solve's ranges in 40 deals");
    }

    #[test]
    fn safe_turn_passes_are_the_walk_to_the_bit() {
        let Some(bundle) = bundle() else { return };
        let start = checked_to_turn("2c7d9hJs");
        let hands = hands_off(&start.board);
        let entry = street_entry(&bundle.trees[1], Street::Turn, 9.5);
        for safety in [Safety::Resolve, Safety::Maxmargin] {
            let mut single = solve_for(&bundle, &[], None);
            single.threads = 1;
            single =
                single.with_blueprint_safety(safety, 0, &start, entry, &bundle, 1, &crate::abstraction::HU_M1).unwrap();
            let mut multi = solve_for(&bundle, &[], None);
            multi.threads = 3;
            multi =
                multi.with_blueprint_safety(safety, 0, &start, entry, &bundle, 1, &crate::abstraction::HU_M1).unwrap();
            // `turn_blueprint_cbv` is independent of thread count to the bit.
            let alt1: Vec<u32> = single.gadget.as_ref().unwrap().alt.iter().map(|x| x.to_bits()).collect();
            let alt3: Vec<u32> = multi.gadget.as_ref().unwrap().alt.iter().map(|x| x.to_bits()).collect();
            assert_eq!(alt1, alt3, "{safety:?}: alt bits differed across threads");

            let mut walk_solve = solve_for(&bundle, &[], None);
            walk_solve = walk_solve.with_safety(safety, 0, single.gadget.as_ref().unwrap().alt.clone()).unwrap();
            let ranges = walk_solve.ranges.clone();
            for _ in 0..4 {
                let (draw, scale) = walk_solve.draw(false);
                walk_solve.iterations += 1;
                let up = Update::new(walk_solve.discounted, walk_solve.iterations);
                for p in 0..2 {
                    let enter = walk_solve.gadget.as_ref().unwrap().current_enter();
                    if p == 0 {
                        let _ = walk_solve.walk(0, 0, &ranges[0], &enter, up, &draw, scale);
                    } else {
                        let got = walk_solve.walk(0, 1, &enter, &ranges[0], up, &draw, scale);
                        walk_solve.gadget.as_mut().unwrap().update_discounted(
                            &got,
                            up.discounted,
                            up.positive,
                            up.negative,
                            up.keep,
                            up.weight,
                        );
                    }
                }
            }
            single.run(4, None);
            multi.run(4, None);
            let bits = |v: &[F]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            for (name, got) in [("1 thread", &single), ("3 threads", &multi)] {
                assert_eq!(bits(&got.regrets), bits(&walk_solve.regrets), "{safety:?} {name} regrets");
                assert_eq!(bits(&got.average), bits(&walk_solve.average), "{safety:?} {name} average");
                assert_eq!(bits(&got.leaf_regrets), bits(&walk_solve.leaf_regrets), "{safety:?} {name} leaf_regrets");
                assert_eq!(bits(&got.leaf_average), bits(&walk_solve.leaf_average), "{safety:?} {name} leaf_average");
            }
            assert_eq!(hands.len(), single.hands.len());
        }
    }

    #[test]
    fn safe_turn_gadgets_converge_and_hold_every_opponent_hand_below_alt() {
        use crate::search::{SearchPolicy, SearchSettings};
        use crate::view::seat_view;
        let Some(bundle) = bundle() else { return };
        let start = checked_to_turn("2c7d9hJs");
        let entry = street_entry(&bundle.trees[1], Street::Turn, 9.5);
        for (safety, hero) in [(Safety::Resolve, 0), (Safety::Maxmargin, 0), (Safety::Maxmargin, 1)] {
            let mut solve = solve_for(&bundle, &[], None);
            solve.threads = 3;
            solve.per_iteration = 3;
            solve = solve
                .with_blueprint_safety(safety, hero, &start, entry, &bundle, 1, &crate::abstraction::HU_M1)
                .unwrap();
            solve.run(4, None);
            let early_exp = solve.gadget_exploitability().unwrap();
            solve.run(96, None);
            let late_exp = solve.gadget_exploitability().unwrap();
            let violation = solve.safety_violation().unwrap();
            assert!(
                late_exp < early_exp / 3.0 && late_exp < 250.0,
                "{safety:?} hero {hero}: gadget exploitability {early_exp:.2} -> {late_exp:.2}"
            );
            // Worst-case safety violation across all 1,128 opponent hands stays small
            // relative to the 1,000-chip pot (blueprint is feasible at 0).
            assert!(violation < 40.0, "{safety:?} hero {hero}: safety violation {violation:.2}");
        }
        // End-to-end through SearchPolicy with turn + Maxmargin: zero fallbacks.
        let settings = SearchSettings {
            iterations: 20,
            safety: Safety::Maxmargin,
            turn: true,
            turn_iterations: 4,
            rivers_per_iteration: 1,
            turn_threads: 2,
            ..SearchSettings::default()
        };
        let config = HandConfig::new(50, 100, 0).unwrap();
        let mut turns = 0;
        for deal in 0..30u64 {
            let mut rng = PythonRandom::new(deal);
            let mut deck: Vec<Card> = (0..52).collect();
            for i in (1..52).rev() {
                deck.swap(i, (rng.random() * (i + 1) as f64) as usize);
            }
            let mut bots =
                [SearchPolicy::new(&bundle, settings).unwrap(), SearchPolicy::new(&bundle, settings).unwrap()];
            bots.iter_mut().for_each(SearchPolicy::new_hand);
            let mut state = start_hand(config, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
            while let Some(seat) = state.to_act {
                let action = bots[seat].act(&seat_view(&state, seat), &mut rng).unwrap();
                state = apply(&state, action).unwrap();
            }
            for bot in &bots {
                assert_eq!(bot.stats.get("fallback").copied().unwrap_or(0), 0);
                turns += bot.stats.get("turn_searched").copied().unwrap_or(0);
            }
            if turns >= 3 {
                return;
            }
        }
        panic!("only {turns} safe turn searches in 30 deals");
    }

    #[test]
    #[ignore]
    fn time_a_turn_solve() {
        let Some(bundle) = bundle() else { return };
        let t = Instant::now();
        let mut solve = solve_for(&bundle, &[], None);
        eprintln!(
            "built in {:?}: {} decisions, {} leaves, {} continuation terminals",
            t.elapsed(),
            solve.decision_nodes(),
            solve.leaf_count(),
            solve.continuation_terminals()
        );
        if std::env::var("RIVERMIND_BENCH_LONG").is_ok() {
            solve.run(3000, None);
            return;
        }
        for threads in [1, 3, 1, 3] {
            let mut s = solve_for(&bundle, &[], None);
            s.per_iteration = 3;
            s.threads = threads;
            let t = Instant::now();
            s.run(100, None);
            eprintln!("threads {threads}: 100 × 3 rivers: {:?}", t.elapsed());
        }
        for discounted in [false, true] {
            for (iterations, rivers) in [(100, 3), (200, 3)] {
                let mut s = solve_for(&bundle, &[], None);
                s.per_iteration = rivers;
                s.discounted = discounted;
                let t = Instant::now();
                s.run(iterations, None);
                let took = t.elapsed();
                eprintln!(
                    "discounted {discounted}: {iterations} × {rivers} rivers: {took:?}, exploitability {}",
                    s.exploitability()
                );
            }
        }
        let t = Instant::now();
        for k in [25, 25, 50, 100, 100] {
            solve.run(k, None);
            let e = Instant::now();
            let x = solve.exploitability();
            eprintln!("{} iterations {:?}, exploitability {x} ({:?})", solve.iterations, t.elapsed(), e.elapsed());
        }
    }
}
