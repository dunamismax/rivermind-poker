//! Real-time search, heads-up (P5.8): depth-limited solving of the flop.
//!
//! At a flop decision the bot builds the flop's betting from the real chips at
//! the flop's start, with the sizes of `SEARCH_FLOP` and every real flop action
//! at the size it was made, gives each player the range the blueprint's
//! pre-flop play implies, and solves it with discounted CFR (Brown and
//! Sandholm, 2019) over all 1,176 hands the flop leaves. The bot's own earlier
//! flop actions are held fixed for its real hand, as on the turn and river.
//!
//! The subgame stops at the depth limit: where the flop's betting closes with
//! chips behind, the turn and river are not searched. Instead, each player
//! chooses, per hand and without seeing the other's choice, one of four
//! continuations for the rest of the hand (Brown, Sandholm and Amos, 2018;
//! Pluribus): the blueprint as trained, or biased toward folding, checking or
//! calling, or betting and raising by `BIAS`. A leaf's value is the turn and
//! river played out under the two chosen continuations on sampled `(turn,
//! river)` runouts drawn from a deterministic stratified schedule covering all
//! 49 unseen turn cards equally often, scaled so that every value is unbiased
//! with exact card removal.
//!
//! Both unsafe re-solving and safe subgame solving (`Safety::Resolve` and
//! `Safety::Maxmargin` over the opponent's depth-limited blueprint
//! counterfactual best-response value) are supported, deterministic and
//! bit-identical across thread counts.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::Instant;

use crate::abstraction::{Abstraction, abstract_actions, street_level};
use crate::bundle::ServingBundle;
use crate::cards::{Card, DECK_SIZE};
use crate::pbs::{FlopHandProfile, ValueNet};
use crate::policy::{PolicyError, street_entry};
use crate::pyrandom::PythonRandom;
use crate::search::{Board, F, Gadget, Lanes, Safety, SearchModel, W, normalize, role_of};
use crate::state::{Action, ActionKind, HandState, Street, apply, legal_actions};
use crate::turn::{
    BIAS, CONTINUATIONS, Continuation, ContinuationBuilder, LeafScratch, NodeRows, RiverCard, Update, average_of,
    eval_river_leaf_from_weighted, set,
};

/// The flop sizes search may bet and raise, by level, as fractions of the
/// called pot: two bets (1/3 and 3/4 pot), one raise (3/4 pot), then all-in.
pub const SEARCH_FLOP: Abstraction = Abstraction {
    name: "search-flop",
    seats: 2,
    preflop: &[],
    postflop: [&[&[(1, 3), (3, 4)], &[(3, 4)]], &[], &[]],
    depths: &[],
    merged: false,
};

/// The blueprint's own flop sizes (`hu-m1`'s): bets of 1/3, 3/4 and 5/4 of the
/// pot, a 3/4 raise and a 3/4 re-raise, then all-in only.
pub const SEARCH_FLOP_WIDE: Abstraction = Abstraction {
    name: "search-flop-wide",
    seats: 2,
    preflop: &[],
    postflop: [&[&[(1, 3), (3, 4), (5, 4)], &[(3, 4)], &[(3, 4)]], &[], &[]],
    depths: &[],
    merged: false,
};

/// The flop sizes by name.
pub fn flop_sizes_named(name: &str) -> Option<&'static Abstraction> {
    [&SEARCH_FLOP, &SEARCH_FLOP_WIDE].into_iter().find(|a| a.name == name)
}

const K: usize = CONTINUATIONS;

/// Number of ordered `(turn_card, river_card)` pairs on a 3-card flop (`49 * 48`).
pub const ORDERED_RUNOUTS: usize = 49 * 48;

/// Default stratified runout pool size: one full cycle over all 49 turn cards.
pub const DEFAULT_RUNOUT_POOL: usize = 49;

#[derive(Clone, Copy, Debug, PartialEq)]
enum TurnTerminal {
    Fold { folder: usize },
    AllIn,
}

/// Up to `W` turn terminals of one kind (all-ins apart from folds), valued together.
struct TurnGroup {
    all_in: bool,
    terminals: Vec<usize>,
}

/// One turn-closing state entering the river: each role's turn-street reach
/// probability into this state by turn bucket and continuation, paired with
/// the river continuation played from here.
struct RiverBranch {
    /// `reach[(role * turn_buckets + b_turn) * K + k]`.
    reach: Vec<F>,
    turn_buckets: usize,
    river: Arc<Continuation>,
}

impl RiverBranch {
    #[inline]
    fn cell(&self, role: usize, b_turn: usize) -> &[F; K] {
        let at = (role * self.turn_buckets + b_turn) * K;
        self.reach[at..at + K].try_into().expect("K entries")
    }
}

/// The turn and river below one flop leaf, played by the four continuations.
struct FlopContinuation {
    turn_terminals: Vec<(TurnTerminal, F)>,
    /// `turn_reach[((role * turn_terminals + t) * turn_buckets + b_turn) * K + k]`.
    turn_reach: Vec<F>,
    /// Group-packed copy of `turn_reach`: `turn_packed[(role * groups + g) * turn_buckets + b][l][k]`.
    turn_packed: Vec<[[F; K]; W]>,
    turn_buckets: usize,
    turn_groups: Vec<TurnGroup>,
    turn_lanes: Vec<(usize, usize)>,
    river_branches: Vec<RiverBranch>,
}

impl FlopContinuation {
    fn turn_cells(&self, role: usize, t: usize) -> &[[F; K]] {
        let at = (role * self.turn_terminals.len() + t) * self.turn_buckets;
        &self.turn_reach.as_chunks::<K>().0[at..at + self.turn_buckets]
    }

    fn turn_group_cells(&self, role: usize, g: usize) -> &[[[F; K]; W]] {
        let at = (role * self.turn_groups.len() + g) * self.turn_buckets;
        &self.turn_packed[at..at + self.turn_buckets]
    }
}

struct FlopContinuationBuilder<'a> {
    river_builder: ContinuationBuilder<'a>,
    river_cache: HashMap<(i64, i64, Option<usize>), Arc<Continuation>>,
}

impl<'a> FlopContinuationBuilder<'a> {
    fn new(bundle: &'a ServingBundle, d: usize, sizes: &'static Abstraction) -> Self {
        Self {
            river_builder: ContinuationBuilder { bundle, d, sizes, cache: HashMap::new() },
            river_cache: HashMap::new(),
        }
    }

    fn rows(&mut self, v: usize) -> Rc<NodeRows> {
        self.river_builder.rows(v)
    }

    fn build(&mut self, leaf: &HandState) -> Result<FlopContinuation, PolicyError> {
        let tree = &self.river_builder.bundle.trees[self.river_builder.d];
        let turn_buckets = self.river_builder.bundle.buckets[2];
        let seats = leaf.seat_order();
        let behind = seats.iter().map(|&s| leaf.stacks[s]).min().unwrap_or(0);
        let entry = street_entry(tree, Street::Turn, behind as f64 / leaf.pot() as f64);
        let mut turn_found: Vec<((TurnTerminal, F), Vec<F>)> = Vec::new();
        let mut river_branches: Vec<RiverBranch> = Vec::new();
        self.walk(leaf, entry, vec![1.0; 2 * K * turn_buckets], &mut turn_found, &mut river_branches)?;

        let t = turn_found.len();
        let mut turn_reach = vec![0.0 as F; 2 * t * turn_buckets * K];
        for (i, (_, prods)) in turn_found.iter().enumerate() {
            for role in 0..2 {
                for k in 0..K {
                    let from = (role * K + k) * turn_buckets;
                    for b in 0..turn_buckets {
                        turn_reach[((role * t + i) * turn_buckets + b) * K + k] = prods[from + b];
                    }
                }
            }
        }
        let turn_terminals: Vec<(TurnTerminal, F)> = turn_found.into_iter().map(|(x, _)| x).collect();
        let mut turn_groups = Vec::new();
        for all_in in [true, false] {
            let kind: Vec<usize> = (0..t).filter(|&i| (turn_terminals[i].0 == TurnTerminal::AllIn) == all_in).collect();
            turn_groups.extend(kind.chunks(W).map(|c| TurnGroup { all_in, terminals: c.to_vec() }));
        }
        let mut turn_lanes = vec![(0, 0); t];
        for (g, group) in turn_groups.iter().enumerate() {
            for (l, &i) in group.terminals.iter().enumerate() {
                turn_lanes[i] = (g, l);
            }
        }
        let ng = turn_groups.len();
        let mut turn_packed = vec![[[0.0 as F; K]; W]; 2 * ng * turn_buckets];
        let reach_cells = turn_reach.as_chunks::<K>().0;
        for role in 0..2 {
            for (g, group) in turn_groups.iter().enumerate() {
                let dst = &mut turn_packed[(role * ng + g) * turn_buckets..(role * ng + g + 1) * turn_buckets];
                for (l, &ti) in group.terminals.iter().enumerate() {
                    let src = &reach_cells[(role * t + ti) * turn_buckets..(role * t + ti + 1) * turn_buckets];
                    for (d_row, &s_cell) in dst.iter_mut().zip(src) {
                        d_row[l] = s_cell;
                    }
                }
            }
        }
        Ok(FlopContinuation {
            turn_terminals,
            turn_reach,
            turn_packed,
            turn_buckets,
            turn_groups,
            turn_lanes,
            river_branches,
        })
    }

    fn walk(
        &mut self,
        state: &HandState,
        node: Option<usize>,
        prods: Vec<F>,
        turn_found: &mut Vec<((TurnTerminal, F), Vec<F>)>,
        river_branches: &mut Vec<RiverBranch>,
    ) -> Result<(), PolicyError> {
        let seats = state.seat_order();
        if state.is_over() {
            let amount = seats.iter().map(|&s| state.contributions[s]).min().unwrap_or(0) as F;
            let kind = match seats.iter().find(|&&s| state.folded[s]) {
                Some(&s) => TurnTerminal::Fold { folder: role_of(state, s) },
                None => TurnTerminal::AllIn,
            };
            turn_found.push(((kind, amount), prods));
            return Ok(());
        }
        if state.street > Street::Turn {
            let turn_buckets = self.river_builder.bundle.buckets[2];
            let tree = &self.river_builder.bundle.trees[self.river_builder.d];
            let behind = seats.iter().map(|&s| state.stacks[s]).min().unwrap_or(0);
            let pot = state.pot();
            let river_entry = node
                .filter(|&v| tree.street[v] == Street::River as u8)
                .or_else(|| street_entry(tree, Street::River, behind as f64 / pot as f64));
            let key = (pot, behind, river_entry);
            let river = if let Some(cached) = self.river_cache.get(&key) {
                cached.clone()
            } else {
                let built = Arc::new(self.river_builder.build_from_entry(state, river_entry)?);
                self.river_cache.insert(key, built.clone());
                built
            };
            let mut reach = vec![0.0 as F; 2 * turn_buckets * K];
            for role in 0..2 {
                for k in 0..K {
                    let from = (role * K + k) * turn_buckets;
                    for b in 0..turn_buckets {
                        reach[(role * turn_buckets + b) * K + k] = prods[from + b];
                    }
                }
            }
            river_branches.push(RiverBranch { reach, turn_buckets, river });
            return Ok(());
        }
        let turn_buckets = self.river_builder.bundle.buckets[2];
        let legal = legal_actions(state).map_err(|e| PolicyError(e.0))?;
        let role = role_of(state, legal.seat);
        let level = street_level(&state.actions, Street::Turn);
        let options = abstract_actions(
            &legal,
            Street::Turn,
            level,
            state.pot(),
            state.current_bet,
            &state.street_bets,
            self.river_builder.sizes,
        );
        let m = options.len();
        let passive = options.iter().position(|o| o.token == "k" || o.token == "c").unwrap_or(0);
        let tree = &self.river_builder.bundle.trees[self.river_builder.d];
        let node = node.filter(|&v| tree.player[v] as usize == role && tree.street[v] == Street::Turn as u8);
        let mut base = vec![0.0 as F; turn_buckets * m];
        let served = node.map(|v| (self.rows(v), v));
        for b in 0..turn_buckets {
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
        let mut biased = vec![0.0 as F; K * turn_buckets * m];
        for k in 0..K {
            for b in 0..turn_buckets {
                let row = &base[b * m..(b + 1) * m];
                let out = &mut biased[(k * turn_buckets + b) * m..(k * turn_buckets + b + 1) * m];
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
                let at = (role * K + k) * turn_buckets;
                for b in 0..turn_buckets {
                    next[at + b] *= biased[(k * turn_buckets + b) * m + a];
                    alive |= next[at + b] > 0.0;
                }
            }
            if !alive {
                continue;
            }
            let child = node
                .and_then(|v| self.river_builder.bundle.trees[self.river_builder.d].child(v, &option.token))
                .flatten();
            let after = apply(state, option.action).map_err(|e| PolicyError(e.0))?;
            self.walk(&after, child, next, turn_found, river_branches)?;
        }
        Ok(())
    }
}

/// One sampled `(turn_card, river_card)` runout from the flop: the 5-card
/// `RiverCard` (1,081 hands, showdown table, river buckets) paired with each
/// hand's turn bucket on `[flop..., turn_card]`.
struct Runout {
    #[cfg_attr(not(test), allow(dead_code))]
    turn_card: Card,
    #[cfg_attr(not(test), allow(dead_code))]
    river_card: Card,
    river: Arc<RiverCard>,
    turn_buckets: Vec<u16>,
}

/// Reusable scratch buffers for `eval_flop_leaf`, one set per worker thread.
#[derive(Default)]
struct FlopLeafScratch {
    base_weighted: Vec<[F; K]>,
    reach: Vec<Lanes>,
    got: Vec<Lanes>,
    showdown: Vec<Lanes>,
    alive: Vec<bool>,
    river: LeafScratch,
    local: Vec<[F; K]>,
}

struct FlopPass {
    strategy: Vec<Vec<F>>,
    fresh: Vec<bool>,
    leaf_strat: Vec<[Vec<F>; 2]>,
    fresh_leaf: Vec<[bool; 2]>,
    own: Vec<Vec<F>>,
    other: Vec<Vec<F>>,
    mix: Vec<Vec<F>>,
    u: Vec<Vec<F>>,
    tasks: Vec<(usize, usize, usize)>,
    scratch: Vec<FlopLeafScratch>,
}

impl FlopPass {
    fn new(nodes: usize, leaves: usize) -> Self {
        Self {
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

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Decision { role: usize },
    Fold { folder: usize },
    AllIn,
    Leaf { leaf: usize },
}

#[derive(Clone, Debug)]
struct Node {
    kind: Kind,
    amount: f64,
    actions: Vec<Action>,
    children: Vec<usize>,
    slot: usize,
}

/// Deterministic stratified schedule of all `49 * 48 = 2,352` ordered
/// `(turn_card, river_card)` pairs unseen on `flop`: every consecutive 49
/// entries cover all 49 turn cards exactly once, and every ordered pair appears
/// once across the full 2,352 entries.
fn build_runout_schedule(flop: &[Card]) -> Vec<(Card, Card)> {
    let unseen: Vec<Card> = (0..DECK_SIZE as Card).filter(|c| !flop.contains(c)).collect();
    let mut rng = PythonRandom::new(0);
    let mut turn_order: Vec<usize> = (0..unseen.len()).collect();
    for i in (1..turn_order.len()).rev() {
        let j = (rng.random() * (i + 1) as f64) as usize;
        turn_order.swap(i, j);
    }
    let mut river_orders: Vec<Vec<Card>> = Vec::with_capacity(unseen.len());
    for &t in &unseen {
        let mut rem: Vec<Card> = unseen.iter().copied().filter(|&c| c != t).collect();
        for i in (1..rem.len()).rev() {
            let j = (rng.random() * (i + 1) as f64) as usize;
            rem.swap(i, j);
        }
        river_orders.push(rem);
    }
    let mut schedule = Vec::with_capacity(unseen.len() * (unseen.len() - 1));
    #[allow(clippy::needless_range_loop)]
    for epoch in 0..(unseen.len() - 1) {
        for &ti in &turn_order {
            schedule.push((unseen[ti], river_orders[ti][epoch]));
        }
    }
    schedule
}

/// Learned flop-leaf PBS value network state (`P9.6`), precomputing the
/// 3-card flop draw/potential profile once per subgame.
struct FlopNetLeaves {
    net: Arc<ValueNet>,
    board: [Card; 3],
    profile: FlopHandProfile,
}

/// A flop subgame and its depth-limited solve.
pub struct FlopSolve {
    nodes: Vec<Node>,
    /// Every hole-card pair the 3-card flop leaves (1,176 hands).
    pub hands: Vec<[Card; 2]>,
    board: Board,
    /// Each role's range over `hands` at the flop's start.
    pub ranges: [Vec<F>; 2],
    regrets: Vec<F>,
    average: Vec<F>,
    frozen: Vec<Option<(usize, usize)>>,
    /// Optional safety gadget at the subgame root.
    gadget: Option<Gadget>,
    leaves: Vec<FlopContinuation>,
    /// `(pot, behind)` at each flop leaf, for PBS value-net queries (`P9.6`).
    leaf_spots: Vec<(F, F)>,
    /// Optional learned PBS value network replacing continuation leaves (`P9.6`).
    net: Option<FlopNetLeaves>,
    /// Each leaf's choice of continuation, `[leaf][role][k][hand]`.
    leaf_regrets: Vec<F>,
    leaf_average: Vec<F>,
    /// Prebuilt stratified `(turn, river)` runouts (`pool_size` entries from
    /// the deterministic 2,352-pair stratified schedule).
    runouts: Vec<Runout>,
    /// Runouts each iteration evaluates.
    pub per_iteration: usize,
    /// Discounted CFR (α 1.5, β 0, γ 2), the default; false for CFR+.
    pub discounted: bool,
    /// Worker threads for building runouts and valuing leaves.
    pub threads: usize,
    /// The node where the real flop actions lead.
    pub current: usize,
    pub iterations: usize,
    scratch: Vec<F>,
}

impl FlopSolve {
    /// Build a flop subgame from `start` (3 board cards), keeping all `real`
    /// flop actions at their exact sizes and holding `fixed`'s role's earlier
    /// flop actions fixed for its hand. Prebuilds `runout_pool` stratified
    /// `(turn, river)` runouts (clamped to `1..=2352`) in parallel on `threads`.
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
        runout_pool: usize,
        threads: usize,
    ) -> Result<FlopSolve, PolicyError> {
        Self::new_inner(
            start,
            real,
            sizes,
            ranges,
            hands,
            fixed,
            Some((bundle, d, continuation_sizes)),
            per_iteration,
            runout_pool,
            threads,
            None,
        )
    }

    /// Build a flop subgame whose leaves are valued directly by a flop-leaf PBS
    /// value network (`P9.6`) instead of the four turn/river continuations.
    /// Rejects non-flop networks cleanly; all-in showdowns still use exact
    /// stratified runouts without needing blueprint card-table lookups.
    #[allow(clippy::too_many_arguments)]
    pub fn new_with_value_net(
        start: &HandState,
        real: &[Action],
        sizes: &Abstraction,
        ranges: [Vec<f64>; 2],
        hands: Vec<[Card; 2]>,
        fixed: Option<(usize, [Card; 2])>,
        per_iteration: usize,
        runout_pool: usize,
        net: Arc<ValueNet>,
    ) -> Result<FlopSolve, PolicyError> {
        if !net.is_flop() {
            return Err(PolicyError(format!(
                "flop search requires a {} network, got {}",
                crate::pbs::FLOP_NET_FORMAT,
                net.format
            )));
        }
        Self::new_inner(start, real, sizes, ranges, hands, fixed, None, per_iteration, runout_pool, 1, Some(net))
    }

    #[allow(clippy::too_many_arguments)]
    fn new_inner(
        start: &HandState,
        real: &[Action],
        sizes: &Abstraction,
        ranges: [Vec<f64>; 2],
        hands: Vec<[Card; 2]>,
        fixed: Option<(usize, [Card; 2])>,
        continuation: Option<(&ServingBundle, usize, &'static Abstraction)>,
        per_iteration: usize,
        runout_pool: usize,
        threads: usize,
        net: Option<Arc<ValueNet>>,
    ) -> Result<FlopSolve, PolicyError> {
        if start.board.len() != 3 {
            return Err(PolicyError("a flop subgame starts with three board cards".into()));
        }
        let threads = threads.max(1);
        let board = Board::new(&hands, &start.board);
        let schedule = build_runout_schedule(&start.board);
        let pool_len = runout_pool.clamp(1, schedule.len());
        let pairs = &schedule[..pool_len];

        // Precompute turn buckets once for each distinct turn card used in `pairs` (continuations only).
        let mut turn_buckets_by_card: Vec<Vec<u16>> = vec![Vec::new(); DECK_SIZE];
        if let Some((bundle, _, _)) = continuation {
            let mut turn_cards_used: Vec<Card> = pairs.iter().map(|&(t, _)| t).collect();
            turn_cards_used.sort_unstable();
            turn_cards_used.dedup();
            for &t in &turn_cards_used {
                let mut tb = vec![u16::MAX; hands.len()];
                let board4 = [start.board[0], start.board[1], start.board[2], t];
                for (i, &h) in hands.iter().enumerate() {
                    if !h.contains(&t) {
                        tb[i] = bundle.tables.bucket(h, &board4).map_err(|e| PolicyError(e.to_string()))?;
                    }
                }
                turn_buckets_by_card[t as usize] = tb;
            }
        }

        // Collect unique unordered `{t, r}` pairs so `(t, r)` and `(r, t)` share one `RiverCard`.
        let mut unique_pairs: Vec<(Card, Card)> = pairs.iter().map(|&(t, r)| (t.min(r), t.max(r))).collect();
        unique_pairs.sort_unstable();
        unique_pairs.dedup();

        let build_river = |&(c0, c1): &(Card, Card)| -> Result<((Card, Card), Arc<RiverCard>), PolicyError> {
            let index: Vec<u16> = (0..hands.len() as u16)
                .filter(|&i| !hands[i as usize].contains(&c0) && !hands[i as usize].contains(&c1))
                .collect();
            let local: Vec<[Card; 2]> = index.iter().map(|&i| hands[i as usize]).collect();
            let full = [start.board[0], start.board[1], start.board[2], c0, c1];
            let buckets = if let Some((bundle, _, _)) = continuation {
                let b: Result<Vec<u16>, _> = local.iter().map(|&h| bundle.tables.bucket(h, &full)).collect();
                b.map_err(|e| PolicyError(e.to_string()))?
            } else {
                Vec::new()
            };
            let rc = Arc::new(RiverCard { card: c1, index, board: Board::new(&local, &full), buckets });
            Ok(((c0, c1), rc))
        };

        let built_rivers: Vec<((Card, Card), Arc<RiverCard>)> = if threads > 1 && unique_pairs.len() > 1 {
            let per = unique_pairs.len().div_ceil(threads);
            let parts: Vec<Result<Vec<_>, PolicyError>> = std::thread::scope(|scope| {
                let mut chunks = unique_pairs.chunks(per);
                let first = chunks.next().unwrap_or(&[]);
                let handles: Vec<_> = chunks
                    .map(|part| scope.spawn(|| part.iter().map(&build_river).collect::<Result<Vec<_>, _>>()))
                    .collect();
                let mut results = vec![first.iter().map(&build_river).collect::<Result<Vec<_>, _>>()];
                for handle in handles {
                    results.push(handle.join().expect("runout builder thread"));
                }
                results
            });
            let mut all = Vec::with_capacity(unique_pairs.len());
            for part in parts {
                all.extend(part?);
            }
            all
        } else {
            unique_pairs.iter().map(&build_river).collect::<Result<Vec<_>, _>>()?
        };
        let river_map: HashMap<(Card, Card), Arc<RiverCard>> = built_rivers.into_iter().collect();

        let mut runouts = Vec::with_capacity(pairs.len());
        for &(t, r) in pairs {
            let river = river_map[&(t.min(r), t.max(r))].clone();
            let turn_buckets = if continuation.is_some() {
                let tb_full = &turn_buckets_by_card[t as usize];
                river.index.iter().map(|&i| tb_full[i as usize]).collect()
            } else {
                Vec::new()
            };
            runouts.push(Runout { turn_card: t, river_card: r, river, turn_buckets });
        }

        let net_leaves = net.map(|net| {
            let board_arr = [start.board[0], start.board[1], start.board[2]];
            let profile = FlopHandProfile::compute(&board_arr, &hands);
            FlopNetLeaves { net, board: board_arr, profile }
        });

        let mut solve = FlopSolve {
            nodes: Vec::new(),
            hands,
            board,
            ranges: ranges.map(|r| r.into_iter().map(|x| x as F).collect()),
            regrets: Vec::new(),
            average: Vec::new(),
            frozen: Vec::new(),
            gadget: None,
            leaves: Vec::new(),
            leaf_spots: Vec::new(),
            net: net_leaves,
            leaf_regrets: Vec::new(),
            leaf_average: Vec::new(),
            runouts,
            per_iteration: per_iteration.max(1),
            discounted: true,
            threads,
            current: usize::MAX,
            iterations: 0,
            scratch: Vec::new(),
        };
        let fixed = match fixed {
            Some((role, cards)) => {
                let h = solve.hands.iter().position(|h| *h == cards || *h == [cards[1], cards[0]]);
                Some((role, h.ok_or_else(|| PolicyError("the fixed hand is not in the ranges".into()))?))
            }
            None => None,
        };
        let mut builder = continuation.map(|(b, d, cs)| FlopContinuationBuilder::new(b, d, cs));
        let mut slots = 0;
        solve.build(start, Some(real), sizes, fixed, &mut slots, builder.as_mut())?;
        if solve.current == usize::MAX {
            return Err(PolicyError("the real flop actions left the subgame".into()));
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
        mut builder: Option<&mut FlopContinuationBuilder>,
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
        if state.street > Street::Flop {
            if real.is_some_and(|r| !r.is_empty()) {
                return Err(PolicyError("a real action went past the flop".into()));
            }
            let behind = seats.iter().map(|&s| state.stacks[s]).min().unwrap_or(0) as F;
            let leaf = self.leaf_spots.len();
            self.leaf_spots.push((state.pot() as F, behind));
            if let Some(b) = builder.as_deref_mut() {
                self.leaves.push(b.build(state)?);
            }
            self.nodes.push(terminal(Kind::Leaf { leaf }));
            self.frozen.push(None);
            return Ok(id);
        }
        if real.is_some_and(|r| r.is_empty()) {
            self.current = id;
        }
        let legal = legal_actions(state).map_err(|e| PolicyError(e.0))?;
        let role = role_of(state, legal.seat);
        let level = street_level(&state.actions, Street::Flop);
        let mut actions: Vec<Action> =
            abstract_actions(&legal, Street::Flop, level, state.pot(), state.current_bet, &state.street_bets, sizes)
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
            children.push(self.build(&after, rest, sizes, fixed, slots, builder.as_deref_mut())?);
        }
        self.nodes[id].children = children;
        Ok(id)
    }

    /// Whether this flop solve uses a learned PBS value network at its leaves (`P9.6`).
    pub fn uses_value_net(&self) -> bool {
        self.net.is_some()
    }

    fn net_leaf(&self, leaf: usize, p: usize, own: &[F], other: &[F]) -> Vec<F> {
        let net = self.net.as_ref().expect("a flop value network");
        let ranges = if p == 0 { [own, other] } else { [other, own] };
        let (pot, behind) = self.leaf_spots[leaf];
        let (ev, weight) = net.net.flop_values_from_profile(&self.hands, &net.profile, ranges, pot, behind, &net.board);
        ev[p].iter().zip(&weight[p]).map(|(e, w)| e * w).collect()
    }

    pub fn decision_nodes(&self) -> usize {
        self.nodes.iter().filter(|n| matches!(n.kind, Kind::Decision { .. })).count()
    }

    pub fn leaf_count(&self) -> usize {
        self.leaf_spots.len()
    }

    /// The flop-leaf beliefs reached by this solve's average strategy (`P9.6`):
    /// action path from flop start to each leaf and both roles' ranges over `hands`.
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

    pub fn runout_count(&self) -> usize {
        self.runouts.len()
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

    fn draw(&self, all: bool) -> (Vec<usize>, F) {
        draw_flop(self.runouts.len(), self.iterations, self.per_iteration, all)
    }

    fn all_in(&mut self, amount: F, other: &[F], draw: &[usize], scale: F, out: &mut [F]) {
        let runouts = std::mem::take(&mut self.runouts);
        all_in_flop_with(&runouts, &mut self.scratch, amount, other, draw, scale, out);
        self.runouts = runouts;
    }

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
                            part.iter().map(|&r| self.flop_leaf(leaf, p, other, mix, r)).collect::<Vec<_>>()
                        })
                    })
                    .collect();
                let mut out: Vec<Vec<[F; K]>> = first.iter().map(|&r| self.flop_leaf(leaf, p, other, mix, r)).collect();
                for handle in handles {
                    out.extend(handle.join().expect("a flop leaf thread"));
                }
                out
            })
        } else {
            draw.iter().map(|&r| self.flop_leaf(leaf, p, other, mix, r)).collect()
        };
        for (local, &r) in locals.iter().zip(draw) {
            for (acc, &i) in local.iter().zip(&self.runouts[r].river.index) {
                for k in 0..K {
                    u[k * h + i as usize] += scale * acc[k];
                }
            }
        }
        u
    }

    fn flop_leaf(&self, leaf: usize, p: usize, other: &[F], mix: &[F], r: usize) -> Vec<[F; K]> {
        thread_local! {
            static SCRATCH: RefCell<FlopLeafScratch> = RefCell::new(FlopLeafScratch::default());
        }
        SCRATCH.with(|scratch| {
            let mut s = scratch.borrow_mut();
            eval_flop_leaf(&self.leaves[leaf], &self.runouts[r], self.hands.len(), p, other, mix, &mut s);
            s.local.clone()
        })
    }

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
    pub fn run(&mut self, iterations: usize, deadline: Option<Instant>) {
        if iterations == 0 {
            return;
        }
        let ranges = self.ranges.clone();
        let mut pass = FlopPass::new(self.nodes.len(), self.leaf_spots.len());
        let threads = if self.net.is_some() { 1 } else { self.threads.max(1) };
        let leaves = std::mem::take(&mut self.leaves);
        let runouts = std::mem::take(&mut self.runouts);
        let h = self.hands.len();

        if threads == 1 {
            pass.scratch.resize_with(1, FlopLeafScratch::default);
            for _ in 0..iterations {
                if deadline.is_some_and(|d| Instant::now() >= d) {
                    break;
                }
                let (draw, scale) = draw_flop(runouts.len(), self.iterations, self.per_iteration, false);
                self.iterations += 1;
                let up = Update::new(self.discounted, self.iterations);
                for p in 0..2 {
                    let enter = self.gadget.as_ref().map(Gadget::current_enter);
                    let hero = self.gadget.as_ref().map(|g| g.hero);
                    match (hero, enter.as_deref()) {
                        (Some(hero), Some(enter)) if p == hero => {
                            self.down(0, hero, &ranges[hero], enter, &mut pass);
                            self.value_leaves_single(hero, &draw, scale, &leaves, &runouts, &mut pass);
                            let _ = self.up(0, hero, up, &draw, scale, &runouts, &mut pass);
                        }
                        (Some(hero), Some(enter)) => {
                            self.down(0, p, enter, &ranges[hero], &mut pass);
                            self.value_leaves_single(p, &draw, scale, &leaves, &runouts, &mut pass);
                            let got = self.up(0, p, up, &draw, scale, &runouts, &mut pass);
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
                            self.value_leaves_single(p, &draw, scale, &leaves, &runouts, &mut pass);
                            let _ = self.up(0, p, up, &draw, scale, &runouts, &mut pass);
                        }
                    }
                }
            }
        } else {
            struct Job {
                p: usize,
                tasks: Vec<(usize, usize, usize)>,
                other: Vec<Vec<F>>,
                mix: Vec<Vec<F>>,
            }
            struct Control {
                epoch: usize,
                stop: bool,
                active: usize,
            }
            let n_workers = threads - 1;
            let ctrl = Mutex::new(Control { epoch: 0, stop: false, active: 0 });
            let wake_workers = Condvar::new();
            let wake_main = Condvar::new();
            let next_task = AtomicUsize::new(0);
            let job_lock: RwLock<Job> =
                RwLock::new(Job { p: 0, tasks: Vec::new(), other: Vec::new(), mix: Vec::new() });
            let results_lock: RwLock<Vec<Mutex<Vec<[F; K]>>>> = RwLock::new(Vec::new());

            let run_tasks = |s: &mut FlopLeafScratch,
                             job: &Job,
                             results: &[Mutex<Vec<[F; K]>>],
                             leaves: &[FlopContinuation],
                             runouts: &[Runout]| {
                loop {
                    let t = next_task.fetch_add(1, Ordering::Relaxed);
                    let Some(&(v, leaf, r)) = job.tasks.get(t) else {
                        break;
                    };
                    eval_flop_leaf(&leaves[leaf], &runouts[r], h, job.p, &job.other[v], &job.mix[leaf], s);
                    let mut dst = results[t].lock().expect("result slot");
                    dst.clear();
                    dst.extend_from_slice(&s.local);
                }
            };

            let leaves_ref = &leaves;
            let runouts_ref = &runouts;
            std::thread::scope(|scope| {
                for _ in 0..n_workers {
                    let ctrl = &ctrl;
                    let wake_workers = &wake_workers;
                    let wake_main = &wake_main;
                    let job_lock = &job_lock;
                    let results_lock = &results_lock;
                    let run_tasks = &run_tasks;
                    scope.spawn(move || {
                        let mut s = FlopLeafScratch::default();
                        let mut seen = 0usize;
                        loop {
                            {
                                let mut guard = ctrl.lock().expect("control lock");
                                while guard.epoch == seen && !guard.stop {
                                    guard = wake_workers.wait(guard).expect("control wait");
                                }
                                if guard.stop {
                                    break;
                                }
                                seen = guard.epoch;
                            }
                            {
                                let job = job_lock.read().expect("job read");
                                let results = results_lock.read().expect("results read");
                                run_tasks(&mut s, &job, &results, leaves_ref, runouts_ref);
                            }
                            let mut guard = ctrl.lock().expect("control lock");
                            guard.active -= 1;
                            if guard.active == 0 {
                                wake_main.notify_one();
                            }
                        }
                    });
                }

                let mut main_scratch = FlopLeafScratch::default();
                for _ in 0..iterations {
                    if deadline.is_some_and(|d| Instant::now() >= d) {
                        break;
                    }
                    let (draw, scale) = draw_flop(runouts_ref.len(), self.iterations, self.per_iteration, false);
                    self.iterations += 1;
                    let up = Update::new(self.discounted, self.iterations);
                    for p in 0..2 {
                        let enter = self.gadget.as_ref().map(Gadget::current_enter);
                        let hero = self.gadget.as_ref().map(|g| g.hero);
                        let is_opp_gadget = matches!((hero, enter.as_deref()), (Some(hero), Some(_)) if p != hero);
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
                        if !pass.tasks.is_empty() {
                            let n_tasks = pass.tasks.len();
                            {
                                let mut job = job_lock.write().expect("job write");
                                job.p = p;
                                std::mem::swap(&mut job.tasks, &mut pass.tasks);
                                std::mem::swap(&mut job.other, &mut pass.other);
                                std::mem::swap(&mut job.mix, &mut pass.mix);
                            }
                            {
                                let mut results = results_lock.write().expect("results write");
                                if results.len() < n_tasks {
                                    results.resize_with(n_tasks, || Mutex::new(Vec::new()));
                                }
                            }
                            next_task.store(0, Ordering::Release);
                            {
                                let mut guard = ctrl.lock().expect("control lock");
                                guard.active = n_workers;
                                guard.epoch += 1;
                                wake_workers.notify_all();
                            }
                            {
                                let job = job_lock.read().expect("job read");
                                let results = results_lock.read().expect("results read");
                                run_tasks(&mut main_scratch, &job, &results, leaves_ref, runouts_ref);
                            }
                            {
                                let mut guard = ctrl.lock().expect("control lock");
                                while guard.active > 0 {
                                    guard = wake_main.wait(guard).expect("main wait");
                                }
                            }
                            {
                                let mut job = job_lock.write().expect("job write");
                                std::mem::swap(&mut job.tasks, &mut pass.tasks);
                                std::mem::swap(&mut job.other, &mut pass.other);
                                std::mem::swap(&mut job.mix, &mut pass.mix);
                            }
                            let results = results_lock.read().expect("results read");
                            for (idx, &(_, leaf, r)) in pass.tasks.iter().enumerate() {
                                let local = results[idx].lock().expect("result read");
                                let u = &mut pass.u[leaf];
                                for (acc, &i) in local.iter().zip(&runouts_ref[r].river.index) {
                                    for k in 0..K {
                                        u[k * h + i as usize] += scale * acc[k];
                                    }
                                }
                            }
                        }
                        let got = self.up(0, p, up, &draw, scale, runouts_ref, &mut pass);
                        if is_opp_gadget {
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
        self.runouts = runouts;
    }

    fn prepare_leaf_tasks(&self, draw: &[usize], pass: &mut FlopPass) {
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
        leaves: &[FlopContinuation],
        runouts: &[Runout],
        pass: &mut FlopPass,
    ) {
        if self.net.is_some() {
            return;
        }
        let h = self.hands.len();
        self.prepare_leaf_tasks(draw, pass);
        let s = &mut pass.scratch[0];
        for &(v, leaf, r) in &pass.tasks {
            eval_flop_leaf(&leaves[leaf], &runouts[r], h, p, &pass.other[v], &pass.mix[leaf], s);
            let u = &mut pass.u[leaf];
            for (acc, &i) in s.local.iter().zip(&runouts[r].river.index) {
                for k in 0..K {
                    u[k * h + i as usize] += scale * acc[k];
                }
            }
        }
    }

    fn down(&self, v: usize, p: usize, own: &[F], other: &[F], pass: &mut FlopPass) {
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
                if self.net.is_none() {
                    let o = 1 - p;
                    if !pass.fresh_leaf[leaf][o] {
                        pass.leaf_strat[leaf][o] = self.leaf_strategy(leaf, o, false);
                        pass.fresh_leaf[leaf][o] = true;
                    }
                    set(&mut pass.mix[leaf], &pass.leaf_strat[leaf][o]);
                }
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

    #[allow(clippy::too_many_arguments)]
    fn up(
        &mut self,
        v: usize,
        p: usize,
        up: Update,
        draw: &[usize],
        scale: F,
        runouts: &[Runout],
        pass: &mut FlopPass,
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
                all_in_flop_with(runouts, &mut self.scratch, amount, &pass.other[v], draw, scale, &mut values);
                return values;
            }
            Kind::Leaf { leaf } if self.net.is_some() => {
                return self.net_leaf(leaf, p, &pass.own[v], &pass.other[v]);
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
                let got = self.up(c, p, up, draw, scale, runouts, pass);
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
                let got = self.up(c, p, up, draw, scale, runouts, pass);
                for (x, g) in values.iter_mut().zip(&got) {
                    *x += g;
                }
            }
        }
        self.nodes[v].children = children;
        pass.strategy[v] = strategy;
        values
    }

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
                let own = self.ranges[p].clone();
                return self.net_leaf(leaf, p, &own, other);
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

    /// Exploitability of the depth-limited flop game defined by `self.runouts`,
    /// in chips per pair of hands dealt from the ranges.
    pub fn exploitability(&mut self) -> f64 {
        let mut gained = 0.0;
        for p in 0..2 {
            let other = self.ranges[1 - p].clone();
            let values = self.best_response(0, p, &other);
            gained += values.iter().zip(&self.ranges[p]).map(|(v, r)| (v * r) as f64).sum::<f64>();
        }
        gained / 2.0 / self.pairs()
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
    /// flop subgame.
    pub fn with_safety(mut self, safety: Safety, hero: usize, alt: Vec<F>) -> Result<FlopSolve, PolicyError> {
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

    /// Compute opponent `1 - hero`'s depth-limited blueprint counterfactual
    /// best-response values over `self.runouts` and attach the requested
    /// safety gadget.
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
    ) -> Result<FlopSolve, PolicyError> {
        if safety == Safety::None {
            return Ok(self);
        }
        let flop_buckets: Result<Vec<usize>, _> =
            self.hands.iter().map(|&h| bundle.tables.bucket(h, &start.board).map(|b| b as usize)).collect();
        let flop_buckets = flop_buckets.map_err(|e| PolicyError(e.to_string()))?;
        let mut builder = FlopContinuationBuilder::new(bundle, d, sizes);
        let h = self.hands.len();
        let mut blueprint_mix = vec![0.0 as F; K * h];
        blueprint_mix[..h].fill(1.0);
        let mut scratch = Vec::new();
        let alt = flop_blueprint_cbv_walk(
            start,
            entry,
            hero,
            &self.ranges[hero],
            &flop_buckets,
            &self.board,
            &self.runouts,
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

    /// Worst-case safety violation across every opponent hand in chips per hand
    /// (evaluated over `self.runouts`).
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

    /// Exploitability of the zero-sum depth-limited gadget game itself, in
    /// chips per hand dealt (evaluated over `self.runouts`).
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

    /// Each role's range after `real`, a path of flop actions from the
    /// subgame's root, floored at `floor`. `None` when an action is not in the
    /// tree. The turn search starts from these when `Carry` carries ranges.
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
    pub fn model(&self) -> SearchModel {
        let node = &self.nodes[self.current];
        let mut strategy = vec![0.0; node.actions.len() * self.hands.len()];
        self.average_strategy(self.current, &mut strategy);
        SearchModel {
            hands: self.hands.clone(),
            actions: node.actions.clone(),
            probabilities: strategy.into_iter().map(f64::from).collect(),
        }
    }
}

/// `(runout indices, unbiased scale)` for this iteration's sample, or every
/// runout in the pool.
///
/// On a 3-card flop there are `49 * 48 = 2,352` ordered `(turn, river)` pairs;
/// any non-colliding pair of hands (4 cards) leaves `45 * 44 = 1,980` valid
/// ordered pairs, so scaling by `(49 * 48) / (45 * 44) / picked.len()` is
/// unbiased with exact card removal.
fn draw_flop(pool_len: usize, iterations: usize, per_iteration: usize, all: bool) -> (Vec<usize>, F) {
    let picked: Vec<usize> = if all {
        (0..pool_len).collect()
    } else {
        (0..per_iteration).map(|s| (iterations * per_iteration + s) % pool_len).collect()
    };
    let scale = (49.0 * 48.0) as F / (45.0 * 44.0) as F / picked.len() as F;
    (picked, scale)
}

fn all_in_flop_with(
    runouts: &[Runout],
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
        let river = &runouts[r].river;
        reach.clear();
        reach.extend(river.index.iter().map(|&i| other[i as usize]));
        got.resize(reach.len(), 0.0);
        river.board.showdown(&reach, amount, &mut got, scratch);
        for (x, &i) in river.index.iter().enumerate() {
            out[i as usize] += scale * got[x];
        }
    }
}

/// Evaluate a flop leaf's two-street continuation on one `(turn, river)` runout.
/// Writes per-hand continuation values for `p` (unscaled) into `s.local`.
#[allow(clippy::too_many_arguments)]
fn eval_flop_leaf(
    continuation: &FlopContinuation,
    runout: &Runout,
    h: usize,
    p: usize,
    other: &[F],
    mix: &[F],
    s: &mut FlopLeafScratch,
) {
    let o = 1 - p;
    let river = &runout.river;
    let n = river.index.len();
    // Base opponent reach into the flop leaf times its continuation mix: `[local][k]`.
    s.base_weighted.clear();
    s.base_weighted.extend(river.index.iter().map(|&i| {
        let i = i as usize;
        std::array::from_fn::<F, K, _>(|j| other[i] * mix[j * h + i])
    }));
    s.local.clear();
    s.local.resize(n, [0.0 as F; K]);

    // 1. Turn-street terminals (folds and all-ins), evaluated in `W`-wide lane groups.
    let turn_terms = continuation.turn_terminals.len();
    if turn_terms > 0 {
        s.reach.clear();
        s.reach.resize(n, [0.0; W]);
        s.got.clear();
        s.got.resize(continuation.turn_groups.len() * n, [0.0; W]);
        s.alive.clear();
        s.alive.resize(turn_terms, false);
        for (g, group) in continuation.turn_groups.iter().enumerate() {
            let packed = continuation.turn_group_cells(o, g);
            let mut any = [false; W];
            for ((x, w), &bt) in s.reach.iter_mut().zip(&s.base_weighted).zip(&runout.turn_buckets) {
                let row = &packed[bt as usize];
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
                let (kind, amount) = continuation.turn_terminals[t];
                value[l] = match kind {
                    TurnTerminal::Fold { folder } if folder == p => -amount,
                    _ => amount,
                };
            }
            if !any.contains(&true) {
                continue;
            }
            let got = &mut s.got[g * n..(g + 1) * n];
            if group.all_in {
                river.board.showdown_lanes(&s.reach, &value, got, &mut s.showdown);
            } else {
                river.board.fold_lanes(&s.reach, &value, got);
            }
        }
        for (t, &is_live) in s.alive.iter().enumerate() {
            if !is_live {
                continue;
            }
            let (g, l) = continuation.turn_lanes[t];
            let got = &s.got[g * n..(g + 1) * n];
            let mine = continuation.turn_cells(p, t);
            for ((acc, g_lanes), &bt) in s.local.iter_mut().zip(got).zip(&runout.turn_buckets) {
                let g_val = g_lanes[l];
                let c = &mine[bt as usize];
                for k in 0..K {
                    acc[k] += c[k] * g_val;
                }
            }
        }
    }

    // 2. River branches reached when turn betting closes with chips behind.
    for branch in &continuation.river_branches {
        s.river.weighted.clear();
        let mut any = false;
        for (w, &bt) in s.base_weighted.iter().zip(&runout.turn_buckets) {
            let c = branch.cell(o, bt as usize);
            let out = [w[0] * c[0], w[1] * c[1], w[2] * c[2], w[3] * c[3]];
            any |= out[0] != 0.0 || out[1] != 0.0 || out[2] != 0.0 || out[3] != 0.0;
            s.river.weighted.push(out);
        }
        if !any {
            continue;
        }
        eval_river_leaf_from_weighted(&branch.river, river, p, &mut s.river);
        for ((acc, river_acc), &bt) in s.local.iter_mut().zip(&s.river.local).zip(&runout.turn_buckets) {
            let mine = branch.cell(p, bt as usize);
            for k in 0..K {
                acc[k] += mine[k] * river_acc[k];
            }
        }
    }
}

/// Opponent `1 - hero`'s depth-limited blueprint counterfactual best-response
/// value on the blueprint's flop tree against `hero` playing the blueprint on
/// the flop and continuation `k = 0` at every flop leaf, over `runouts`.
#[allow(clippy::too_many_arguments)]
fn flop_blueprint_cbv_walk(
    state: &HandState,
    node: Option<usize>,
    hero: usize,
    hero_reach: &[F],
    flop_buckets: &[usize],
    flop_board: &Board,
    runouts: &[Runout],
    blueprint_mix: &[F],
    threads: usize,
    bundle: &ServingBundle,
    d: usize,
    sizes: &'static Abstraction,
    builder: &mut FlopContinuationBuilder,
    scratch: &mut Vec<F>,
) -> Result<Vec<F>, PolicyError> {
    let h = flop_buckets.len();
    let opp = 1 - hero;
    let (_, scale) = draw_flop(runouts.len(), 0, 1, true);
    if state.is_over() {
        let seats = state.seat_order();
        let amount = seats.iter().map(|&s| state.contributions[s]).min().unwrap_or(0) as F;
        let mut out = vec![0.0 as F; h];
        match seats.iter().find(|&&s| state.folded[s]) {
            Some(&s) => flop_board.fold(hero_reach, if role_of(state, s) == opp { -amount } else { amount }, &mut out),
            None => {
                let all_runouts: Vec<usize> = (0..runouts.len()).collect();
                all_in_flop_with(runouts, scratch, amount, hero_reach, &all_runouts, scale, &mut out);
            }
        }
        return Ok(out);
    }
    if state.street > Street::Flop {
        if hero_reach.iter().all(|&x| x == 0.0) {
            return Ok(vec![0.0 as F; h]);
        }
        let cont = builder.build(state)?;
        let mut u = vec![0.0 as F; K * h];
        if threads <= 1 || runouts.len() <= 1 {
            let mut s = FlopLeafScratch::default();
            for runout in runouts {
                eval_flop_leaf(&cont, runout, h, opp, hero_reach, blueprint_mix, &mut s);
                for (acc, &i) in s.local.iter().zip(&runout.river.index) {
                    for k in 0..K {
                        u[k * h + i as usize] += scale * acc[k];
                    }
                }
            }
        } else {
            let per = runouts.len().div_ceil(threads);
            let locals: Vec<Vec<[F; K]>> = std::thread::scope(|scope| {
                let mut chunks = runouts.chunks(per);
                let first = chunks.next().unwrap_or(&[]);
                let handles: Vec<_> = chunks
                    .map(|part| {
                        scope.spawn(|| {
                            let mut s = FlopLeafScratch::default();
                            part.iter()
                                .map(|runout| {
                                    eval_flop_leaf(&cont, runout, h, opp, hero_reach, blueprint_mix, &mut s);
                                    s.local.clone()
                                })
                                .collect::<Vec<_>>()
                        })
                    })
                    .collect();
                let mut s = FlopLeafScratch::default();
                let mut out: Vec<Vec<[F; K]>> = first
                    .iter()
                    .map(|runout| {
                        eval_flop_leaf(&cont, runout, h, opp, hero_reach, blueprint_mix, &mut s);
                        s.local.clone()
                    })
                    .collect();
                for handle in handles {
                    out.extend(handle.join().expect("flop cbv leaf thread"));
                }
                out
            });
            for (local, runout) in locals.iter().zip(runouts) {
                for (acc, &i) in local.iter().zip(&runout.river.index) {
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
    let level = street_level(&state.actions, Street::Flop);
    let options =
        abstract_actions(&legal, Street::Flop, level, state.pot(), state.current_bet, &state.street_bets, sizes);
    let m = options.len();
    let tree = &bundle.trees[d];
    let node = node.filter(|&v| tree.player[v] as usize == role && tree.street[v] == Street::Flop as u8);
    if role == hero {
        let passive = options.iter().position(|o| o.token == "k" || o.token == "c").unwrap_or(0);
        let rows = node.map(|v| (builder.rows(v), v));
        let mut probs: Vec<Vec<F>> = vec![vec![0.0 as F; h]; m];
        let mut bucket_cache: HashMap<usize, Vec<F>> = HashMap::new();
        for (i, &b) in flop_buckets.iter().enumerate() {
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
            let got = flop_blueprint_cbv_walk(
                &after,
                child,
                hero,
                &child_reach,
                flop_buckets,
                flop_board,
                runouts,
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
            let got = flop_blueprint_cbv_walk(
                &after,
                child,
                hero,
                hero_reach,
                flop_buckets,
                flop_board,
                runouts,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::abstraction::HU_M1;
    use crate::cards::cards;
    use crate::evaluator::evaluate;
    use crate::search::{blueprint_ranges, hands_off, street_entry_node};
    use crate::state::{HandConfig, start_hand};
    use crate::turn::Terminal;

    fn test_bundle() -> Option<ServingBundle> {
        let path = std::env::var("RIVERMIND_TEST_BUNDLE").ok()?;
        Some(ServingBundle::open(std::path::Path::new(&path), false).expect("open test bundle"))
    }

    /// A hand raised preflop to 500, called, now on the flop: 1,000-chip pot, 9,500 behind each.
    fn raised_to_flop(board: &str) -> HandState {
        let board = cards(board).unwrap();
        assert_eq!(board.len(), 3);
        let mut deck: Vec<Card> = (0..52).filter(|c| !board.contains(c)).collect();
        for (k, &at) in [5, 6, 7].iter().enumerate() {
            deck.insert(at, board[k]);
        }
        let config = HandConfig::new(50, 100, 0).unwrap();
        let mut state = start_hand(config, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        state = apply(&state, Action::raise_to(500)).unwrap();
        state = apply(&state, Action::CALL).unwrap();
        assert_eq!(state.street, Street::Flop);
        state
    }

    #[test]
    fn schedule_is_stratified_and_covers_all_2352_pairs() {
        let board = cards("2c7d9h").unwrap();
        let sched = build_runout_schedule(&board);
        assert_eq!(sched.len(), ORDERED_RUNOUTS);
        // Every consecutive 49 entries has all 49 distinct unseen turn cards.
        for epoch in 0..48 {
            let mut seen_t: Vec<Card> = sched[epoch * 49..(epoch + 1) * 49].iter().map(|&(t, _)| t).collect();
            seen_t.sort_unstable();
            seen_t.dedup();
            assert_eq!(seen_t.len(), 49, "epoch {epoch} did not cover all 49 turn cards");
        }
        // All 2,352 ordered pairs are distinct and disjoint from the flop.
        let mut all = sched.clone();
        all.sort_unstable();
        all.dedup();
        assert_eq!(all.len(), ORDERED_RUNOUTS);
        for &(t, r) in &all {
            assert_ne!(t, r);
            assert!(!board.contains(&t) && !board.contains(&r));
        }
    }

    #[test]
    fn continuation_is_a_distribution_over_two_street_terminals() {
        let Some(bundle) = test_bundle() else { return };
        let flop = raised_to_flop("2c7d9h");
        let turn_leaf = apply(&apply(&flop, Action::CHECK).unwrap(), Action::CHECK).unwrap();
        assert_eq!(turn_leaf.street, Street::Turn);
        let mut builder = FlopContinuationBuilder::new(&bundle, 1, &HU_M1);
        let cont = builder.build(&turn_leaf).unwrap();
        assert!(!cont.river_branches.is_empty());
        let tb = cont.turn_buckets;
        let rb = bundle.buckets[3];
        // Sample buckets across the full range (checking all tb*rb is 1M for hu-m1, stride keeps it fast).
        let t_step = (tb / 17).max(1);
        let r_step = (rb / 17).max(1);
        for k0 in 0..K {
            for k1 in 0..K {
                for bt in (0..tb).step_by(t_step) {
                    for br in (0..rb).step_by(r_step) {
                        let mut sum = 0.0f64;
                        for t in 0..cont.turn_terminals.len() {
                            let p0 = cont.turn_cells(0, t)[bt][k0] as f64;
                            let p1 = cont.turn_cells(1, t)[bt][k1] as f64;
                            sum += p0 * p1;
                        }
                        for branch in &cont.river_branches {
                            let b0 = branch.cell(0, bt)[k0] as f64;
                            let b1 = branch.cell(1, bt)[k1] as f64;
                            for u in 0..branch.river.terminals.len() {
                                let r0 = branch.river.cells(0, u)[br][k0] as f64;
                                let r1 = branch.river.cells(1, u)[br][k1] as f64;
                                sum += (b0 * r0) * (b1 * r1);
                            }
                        }
                        assert!(
                            (sum - 1.0).abs() < 1e-4,
                            "k0={k0} k1={k1} bt={bt} br={br}: two-street reach sum = {sum}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn leaf_values_match_brute_force_on_sampled_runouts() {
        let Some(bundle) = test_bundle() else { return };
        let flop = raised_to_flop("2c7d9h");
        let hands = hands_off(&flop.board);
        let h = hands.len();
        let ranges = [
            (0..h).map(|i| 0.2 + ((i * 19) % 7) as f64 / 10.0).collect(),
            (0..h).map(|i| 0.3 + ((i * 29) % 11) as f64 / 10.0).collect(),
        ];
        // Build with 8 runouts so brute-force verification over hands is quick and exact.
        let solve =
            FlopSolve::new(&flop, &[], &SEARCH_FLOP, ranges, hands.clone(), None, &bundle, 1, &HU_M1, 2, 8, 1).unwrap();
        let leaf = 0; // check-check leaf
        let cont = &solve.leaves[leaf];
        let mix: Vec<F> = (0..K * h)
            .map(|idx| {
                let k = idx / h;
                let i = idx % h;
                let w = [1.0, 2.0, 3.0, 4.0][(k + i) % K];
                w / 10.0
            })
            .collect();
        let (draw, scale) = solve.draw(true);
        let fast = solve.leaf_values(leaf, 0, &solve.ranges[1], &mix, &draw, scale);

        // Brute-force check for a stride of hero hands across all 8 runouts.
        for &i in &[0usize, 17, 131, 412, 888, h - 1] {
            let hero_hand = hands[i];
            for k_hero in 0..K {
                let mut slow = 0.0f64;
                for &r_idx in &draw {
                    let runout = &solve.runouts[r_idx];
                    if hero_hand.contains(&runout.turn_card) || hero_hand.contains(&runout.river_card) {
                        continue;
                    }
                    let full = [flop.board[0], flop.board[1], flop.board[2], runout.turn_card, runout.river_card];
                    let bt_hero = bundle
                        .tables
                        .bucket(hero_hand, &[flop.board[0], flop.board[1], flop.board[2], runout.turn_card])
                        .unwrap() as usize;
                    let br_hero = bundle.tables.bucket(hero_hand, &full).unwrap() as usize;
                    let rank_hero =
                        evaluate(&[hero_hand[0], hero_hand[1], full[0], full[1], full[2], full[3], full[4]]);
                    for (j, &opp_hand) in hands.iter().enumerate() {
                        if opp_hand.contains(&runout.turn_card)
                            || opp_hand.contains(&runout.river_card)
                            || opp_hand.iter().any(|c| hero_hand.contains(c))
                        {
                            continue;
                        }
                        let bt_opp = bundle
                            .tables
                            .bucket(opp_hand, &[flop.board[0], flop.board[1], flop.board[2], runout.turn_card])
                            .unwrap() as usize;
                        let br_opp = bundle.tables.bucket(opp_hand, &full).unwrap() as usize;
                        let rank_opp =
                            evaluate(&[opp_hand[0], opp_hand[1], full[0], full[1], full[2], full[3], full[4]]);
                        let sd_sign = (rank_opp.cmp(&rank_hero) as i8) as f64;
                        let o_reach = solve.ranges[1][j] as f64;
                        let mut pair_val = 0.0f64;
                        for k_opp in 0..K {
                            let w_opp = o_reach * (mix[k_opp * h + j] as f64);
                            if w_opp == 0.0 {
                                continue;
                            }
                            let mut term_sum = 0.0f64;
                            for (t_idx, &(kind, amount)) in cont.turn_terminals.iter().enumerate() {
                                let pr = (cont.turn_cells(0, t_idx)[bt_hero][k_hero] as f64)
                                    * (cont.turn_cells(1, t_idx)[bt_opp][k_opp] as f64);
                                let payoff = match kind {
                                    TurnTerminal::Fold { folder } => {
                                        if folder == 0 {
                                            -(amount as f64)
                                        } else {
                                            amount as f64
                                        }
                                    }
                                    TurnTerminal::AllIn => (amount as f64) * sd_sign,
                                };
                                term_sum += pr * payoff;
                            }
                            for branch in &cont.river_branches {
                                let b_pr =
                                    (branch.cell(0, bt_hero)[k_hero] as f64) * (branch.cell(1, bt_opp)[k_opp] as f64);
                                if b_pr == 0.0 {
                                    continue;
                                }
                                for (u_idx, &(rkind, ramount)) in branch.river.terminals.iter().enumerate() {
                                    let r_pr = (branch.river.cells(0, u_idx)[br_hero][k_hero] as f64)
                                        * (branch.river.cells(1, u_idx)[br_opp][k_opp] as f64);
                                    let payoff = match rkind {
                                        Terminal::Fold { folder } => {
                                            if folder == 0 {
                                                -(ramount as f64)
                                            } else {
                                                ramount as f64
                                            }
                                        }
                                        Terminal::Showdown => (ramount as f64) * sd_sign,
                                    };
                                    term_sum += b_pr * r_pr * payoff;
                                }
                            }
                            pair_val += w_opp * term_sum;
                        }
                        slow += (scale as f64) * pair_val;
                    }
                }
                let got = fast[k_hero * h + i] as f64;
                assert!(
                    (got - slow).abs() < 1e-3 * slow.abs().max(1.0),
                    "hand {i} k={k_hero}: fast={got} vs slow={slow}"
                );
            }
        }
    }

    #[test]
    fn the_flop_passes_are_the_walk_to_the_bit() {
        let Some(bundle) = test_bundle() else { return };
        let flop = raised_to_flop("2c7d9h");
        let hands = hands_off(&flop.board);
        let h = hands.len();
        let real = [Action::CHECK, Action::bet(333)];
        let hero = [cards("Ah").unwrap()[0], cards("Kd").unwrap()[0]];
        let ranges = [(0..h).map(|i| 0.2 + ((i * 37) % 11) as f64 / 10.0).collect(), vec![1.0; h]];
        let make = |threads| {
            FlopSolve::new(
                &flop,
                &real,
                &SEARCH_FLOP,
                ranges.clone(),
                hands.clone(),
                Some((1, hero)),
                &bundle,
                1,
                &HU_M1,
                2,
                8,
                threads,
            )
            .unwrap()
        };
        let mut single = make(1);
        single.run(4, None);
        let mut multi = make(3);
        multi.run(4, None);
        let mut walked = make(1);
        let r = walked.ranges.clone();
        for t in 1..=4 {
            let (draw, scale) = walked.draw(false);
            walked.iterations = t;
            let up = Update::new(walked.discounted, t);
            for p in 0..2 {
                walked.walk(0, p, &r[p], &r[1 - p], up, &draw, scale);
            }
        }
        let bits = |v: &[F]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert!(single.regrets.iter().any(|&x| x != 0.0));
        assert_eq!(bits(&single.regrets), bits(&walked.regrets), "1t regrets");
        assert_eq!(bits(&single.average), bits(&walked.average), "1t average");
        assert_eq!(bits(&single.leaf_regrets), bits(&walked.leaf_regrets), "1t leaf_regrets");
        assert_eq!(bits(&single.leaf_average), bits(&walked.leaf_average), "1t leaf_average");
        assert_eq!(bits(&multi.regrets), bits(&walked.regrets), "3t regrets");
        assert_eq!(bits(&multi.average), bits(&walked.average), "3t average");
        assert_eq!(bits(&multi.leaf_regrets), bits(&walked.leaf_regrets), "3t leaf_regrets");
        assert_eq!(bits(&multi.leaf_average), bits(&walked.leaf_average), "3t leaf_average");
    }

    #[test]
    fn safe_flop_passes_are_the_walk_to_the_bit() {
        let Some(bundle) = test_bundle() else { return };
        let flop = raised_to_flop("2c7d9h");
        let hands = hands_off(&flop.board);
        let h = hands.len();
        let real = [Action::CHECK, Action::bet(333)];
        let hero_cards = [cards("Ah").unwrap()[0], cards("Kd").unwrap()[0]];
        let ranges = [(0..h).map(|i| 0.2 + ((i * 37) % 11) as f64 / 10.0).collect(), vec![1.0; h]];
        let entry = street_entry_node(&bundle, 1, &[], &flop, Street::Flop);
        for safety in [Safety::Resolve, Safety::Maxmargin] {
            let make = |threads| {
                FlopSolve::new(
                    &flop,
                    &real,
                    &SEARCH_FLOP,
                    ranges.clone(),
                    hands.clone(),
                    Some((1, hero_cards)),
                    &bundle,
                    1,
                    &HU_M1,
                    2,
                    6,
                    threads,
                )
                .unwrap()
                .with_blueprint_safety(safety, 1, &flop, entry, &bundle, 1, &HU_M1)
                .unwrap()
            };
            let mut single = make(1);
            single.run(3, None);
            let mut multi = make(3);
            multi.run(3, None);
            let mut walked = make(1);
            let r = walked.ranges.clone();
            for t in 1..=3 {
                let (draw, scale) = walked.draw(false);
                walked.iterations = t;
                let up = Update::new(walked.discounted, t);
                for p in 0..2 {
                    let hero = walked.gadget.as_ref().unwrap().hero;
                    let enter = walked.gadget.as_ref().unwrap().current_enter();
                    if p == hero {
                        let _ = walked.walk(0, hero, &r[hero], &enter, up, &draw, scale);
                    } else {
                        let got = walked.walk(0, p, &enter, &r[hero], up, &draw, scale);
                        walked.gadget.as_mut().unwrap().update_discounted(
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
            let bits = |v: &[F]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            for (name, got) in [("1t", &single), ("3t", &multi)] {
                assert_eq!(bits(&got.regrets), bits(&walked.regrets), "{safety:?} {name} regrets");
                assert_eq!(bits(&got.average), bits(&walked.average), "{safety:?} {name} average");
                assert_eq!(bits(&got.leaf_regrets), bits(&walked.leaf_regrets), "{safety:?} {name} leaf_regrets");
                assert_eq!(bits(&got.leaf_average), bits(&walked.leaf_average), "{safety:?} {name} leaf_average");
                let (ga, ge) = got.gadget.as_ref().unwrap().average_strategy();
                let (wa, we) = walked.gadget.as_ref().unwrap().average_strategy();
                assert_eq!(bits(&ga), bits(&wa), "{safety:?} {name} gadget alt");
                assert_eq!(bits(&ge), bits(&we), "{safety:?} {name} gadget enter");
            }
        }
    }

    #[test]
    fn flop_converges_and_safe_gadgets_hold_every_opponent_hand_below_alt() {
        let Some(bundle) = test_bundle() else { return };
        let flop = raised_to_flop("2c7d9h");
        let hands = hands_off(&flop.board);
        let ranges = blueprint_ranges(&bundle, 1, &[], &flop.board, &hands, 0.002, Street::Flop).unwrap();
        let entry = street_entry_node(&bundle, 1, &[], &flop, Street::Flop);

        let mut unsafe_solve =
            FlopSolve::new(&flop, &[], &SEARCH_FLOP, ranges.clone(), hands.clone(), None, &bundle, 1, &HU_M1, 3, 24, 3)
                .unwrap();
        unsafe_solve.run(6, None);
        let early = unsafe_solve.exploitability();
        unsafe_solve.run(94, None);
        let late = unsafe_solve.exploitability();
        assert!(late < early, "flop exploitability did not fall: {early} -> {late}");

        for safety in [Safety::Resolve, Safety::Maxmargin] {
            let mut safe = FlopSolve::new(
                &flop,
                &[],
                &SEARCH_FLOP,
                ranges.clone(),
                hands.clone(),
                None,
                &bundle,
                1,
                &HU_M1,
                3,
                24,
                3,
            )
            .unwrap()
            .with_blueprint_safety(safety, 0, &flop, entry, &bundle, 1, &HU_M1)
            .unwrap();
            safe.run(6, None);
            let ge_early = safe.gadget_exploitability().unwrap();
            safe.run(94, None);
            let ge_late = safe.gadget_exploitability().unwrap();
            let viol = safe.safety_violation().unwrap();
            assert!(ge_late < ge_early, "{safety:?}: gadget exploitability {ge_early} -> {ge_late}");
            assert!(viol < 0.0, "{safety:?}: safety violation not below zero on 1,000-chip pot ({viol:.2} chips)");
        }
    }

    #[test]
    fn ranges_after_splits_flop_ranges_over_actions() {
        let Some(bundle) = test_bundle() else { return };
        let flop = raised_to_flop("2c7d9h");
        let hands = hands_off(&flop.board);
        let ranges = [vec![1.0; hands.len()], vec![1.0; hands.len()]];
        let mut solve =
            FlopSolve::new(&flop, &[], &SEARCH_FLOP, ranges, hands.clone(), None, &bundle, 1, &HU_M1, 1, 6, 1).unwrap();
        solve.run(6, None);
        let actions = solve.nodes[0].actions.clone();
        let role = match solve.nodes[0].kind {
            Kind::Decision { role } => role,
            _ => unreachable!(),
        };
        let mut summed = vec![0.0f64; hands.len()];
        for a in &actions {
            let after = solve.ranges_after(&[*a], 0.0).unwrap();
            for (s, &r) in summed.iter_mut().zip(&after[role]) {
                *s += r;
            }
        }
        for (i, &s) in summed.iter().enumerate() {
            assert!((s - 1.0).abs() < 1e-4, "hand {i}: sum={s}");
        }
    }

    #[test]
    fn the_turn_search_carries_the_flop_solves_ranges() {
        use crate::search::{Carry, SearchPolicy, SearchSettings};
        use crate::view::seat_view;
        let Some(bundle) = test_bundle() else { return };
        let config = HandConfig::new(50, 100, 0).unwrap();
        let settings = SearchSettings {
            iterations: 20,
            flop: true,
            flop_iterations: 6,
            runouts_per_iteration: 1,
            flop_runout_pool: 6,
            turn: true,
            turn_iterations: 6,
            rivers_per_iteration: 1,
            carry: Carry::Both,
            safety: Safety::Maxmargin,
            turn_threads: 2,
            ..SearchSettings::default()
        };
        let mut policy = SearchPolicy::new(&bundle, settings).unwrap();
        let mut opp = crate::simple::simple_bot("calling_station").unwrap();
        let mut deck_rng = PythonRandom::new(11);
        for hand in 0..8 {
            let mut deck: Vec<Card> = (0..52).collect();
            deck_rng.shuffle(&mut deck);
            policy.new_hand();
            opp.new_hand();
            let mut rngs = [PythonRandom::new(hand * 2 + 1), PythonRandom::new(hand * 2 + 2)];
            let mut state = start_hand(config, &[Some(10_000), Some(10_000)], (hand % 2) as usize, &deck).unwrap();
            while let Some(seat) = state.to_act {
                let v = seat_view(&state, seat);
                let action =
                    if seat == 0 { policy.act(&v, &mut rngs[0]).unwrap() } else { opp.act(&v, &mut rngs[1]).unwrap() };
                state = apply(&state, action).unwrap();
            }
        }
        assert!(policy.stats.get("flop_searched").copied().unwrap_or(0) > 0, "no flop searches: {:?}", policy.stats);
        assert!(policy.stats.get("flop_carried").copied().unwrap_or(0) > 0, "no flop carries: {:?}", policy.stats);
        assert!(policy.stats.get("turn_searched").copied().unwrap_or(0) > 0, "no turn searches: {:?}", policy.stats);
        assert!(policy.stats.get("searched").copied().unwrap_or(0) > 0, "no river searches: {:?}", policy.stats);
        assert_eq!(policy.stats.get("fallback").copied().unwrap_or(0), 0);
    }

    #[test]
    fn out_of_time_flop_search_plays_the_blueprint() {
        use crate::policy::BlueprintPolicy;
        use crate::search::{SearchPolicy, SearchSettings};
        use crate::view::seat_view;
        use std::time::Duration;
        let Some(bundle) = test_bundle() else { return };
        let config = HandConfig::new(50, 100, 0).unwrap();
        let mut deck_rng = PythonRandom::new(23);
        let mut timed = SearchPolicy::new(
            &bundle,
            SearchSettings {
                flop: true,
                turn: true,
                flop_runout_pool: 4,
                time_limit: Some(Duration::ZERO),
                ..SearchSettings::default()
            },
        )
        .unwrap();
        let mut plain = BlueprintPolicy::new(&bundle).unwrap();
        let mut opp = crate::simple::simple_bot("calling_station").unwrap();
        for hand in 0..8 {
            let mut deck: Vec<Card> = (0..52).collect();
            deck_rng.shuffle(&mut deck);
            timed.new_hand();
            plain.new_hand();
            opp.new_hand();
            let mut a_rng = PythonRandom::new(hand + 100);
            let mut b_rng = PythonRandom::new(hand + 100);
            let mut o_rng = PythonRandom::new(hand + 200);
            let mut state = start_hand(config, &[Some(10_000), Some(10_000)], (hand % 2) as usize, &deck).unwrap();
            while let Some(seat) = state.to_act {
                let v = seat_view(&state, seat);
                let action = if seat == 0 {
                    let a = timed.act(&v, &mut a_rng).unwrap();
                    let b = plain.act(&v, &mut b_rng).unwrap();
                    assert_eq!(a, b, "hand {hand}: timed-out search differed from blueprint");
                    a
                } else {
                    opp.act(&v, &mut o_rng).unwrap()
                };
                state = apply(&state, action).unwrap();
            }
        }
        assert!(timed.stats.get("timed_out").copied().unwrap_or(0) > 0);
        assert_eq!(timed.stats.get("flop_searched").copied().unwrap_or(0), 0);
        assert_eq!(timed.stats.get("flop_carried").copied().unwrap_or(0), 0);
    }

    #[test]
    fn flop_solve_with_value_net_returns_finite_zero_sum_values_and_clean_fallback() {
        let flop = raised_to_flop("AhKd7c");
        let hands = hands_off(&flop.board);
        let uniform = vec![1.0; hands.len()];

        // Rejects a river-format value net cleanly.
        let river_net = Arc::new(crate::pbs::ValueNet::new(&[8], 1));
        assert!(
            FlopSolve::new_with_value_net(
                &flop,
                &[],
                &SEARCH_FLOP,
                [uniform.clone(), uniform.clone()],
                hands.clone(),
                None,
                1,
                8,
                river_net,
            )
            .is_err()
        );

        // Runs cleanly with a flop-format value net, yielding finite probabilities, zero-sum leaf values, and valid beliefs.
        let flop_net = Arc::new(crate::pbs::ValueNet::new_flop(&[16], 7));
        let mut solve = FlopSolve::new_with_value_net(
            &flop,
            &[],
            &SEARCH_FLOP,
            [uniform.clone(), uniform],
            hands.clone(),
            None,
            1,
            8,
            flop_net,
        )
        .unwrap();
        assert!(solve.uses_value_net());
        assert!(solve.leaf_count() > 0);
        solve.run(12, None);

        let model = solve.model();
        assert!(!model.actions.is_empty());
        assert!(model.probabilities.iter().all(|p| p.is_finite() && *p >= 0.0));
        let h = model.hands.len();
        for i in 0..h {
            let sum: f64 = (0..model.actions.len()).map(|a| model.probabilities[a * h + i]).sum();
            assert!((sum - 1.0).abs() < 1e-4, "hand {i} probs sum {sum}");
        }
        let expl = solve.exploitability();
        assert!(expl.is_finite(), "exploitability not finite: {expl}");
        let beliefs = solve.leaf_beliefs();
        assert_eq!(beliefs.len(), solve.leaf_count());
    }

    #[test]
    #[ignore = "timing benchmark on a real heads-up bundle"]
    fn time_a_flop_solve() {
        let Some(bundle) = test_bundle() else { return };
        let flop = raised_to_flop("2c7d9h");
        let hands = hands_off(&flop.board);
        let ranges = blueprint_ranges(&bundle, 1, &[], &flop.board, &hands, 0.002, Street::Flop).unwrap();
        let entry = street_entry_node(&bundle, 1, &[], &flop, Street::Flop);
        for (threads, iters, per, pool, safety) in [
            (3, 100, 1, 49, Safety::None),
            (3, 100, 3, 49, Safety::None),
            (3, 200, 3, 49, Safety::None),
            (3, 100, 1, 49, Safety::Resolve),
            (3, 100, 3, 49, Safety::Resolve),
            (3, 100, 1, 49, Safety::Maxmargin),
            (3, 100, 3, 49, Safety::Maxmargin),
            (3, 200, 3, 49, Safety::Maxmargin),
        ] {
            let t0 = Instant::now();
            let solve = FlopSolve::new(
                &flop,
                &[],
                &SEARCH_FLOP,
                ranges.clone(),
                hands.clone(),
                None,
                &bundle,
                1,
                &HU_M1,
                per,
                pool,
                threads,
            )
            .unwrap();
            let t_new = t0.elapsed();
            let t1 = Instant::now();
            let mut solve = solve.with_blueprint_safety(safety, 0, &flop, entry, &bundle, 1, &HU_M1).unwrap();
            let t_cbv = t1.elapsed();
            let t2 = Instant::now();
            solve.run(iters, None);
            let t_run = t2.elapsed();
            let total = t0.elapsed();
            let expl =
                if safety == Safety::None { solve.exploitability() } else { solve.gadget_exploitability().unwrap() };
            let viol = solve.safety_violation();
            eprintln!(
                "flop {}t {iters}x{per} pool={pool} safety={}: new={:.0}ms cbv={:.0}ms run={:.0}ms total={:.0}ms expl={:.2} viol={:?} leaves={} nodes={}",
                threads,
                safety.name(),
                t_new.as_secs_f64() * 1e3,
                t_cbv.as_secs_f64() * 1e3,
                t_run.as_secs_f64() * 1e3,
                total.as_secs_f64() * 1e3,
                expl,
                viol.map(|v| (v * 100.0).round() / 100.0),
                solve.leaf_count(),
                solve.decision_nodes(),
            );
        }
    }
}
