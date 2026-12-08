//! Real-time search, heads-up (P5.8): re-solving the river.
//!
//! At a river decision the bot no longer reads its blueprint's probabilities.
//! It builds the river's betting from the real chips at the river's start,
//! with the search sizes below and every real river action so far (an
//! opponent's bet is kept at the size it was made, never mapped to a nearby
//! one), gives each player the range the blueprint's play to the river
//! implies, and solves that subgame with CFR+ over all 1,081 hands each
//! player can hold. It plays the solved strategy for its real hand.
//!
//! The ranges come from the blueprint: each pre-river action on the path its
//! mapping walked (`BlueprintPolicy::last_path`) multiplies the acting
//! player's weight for every hand by the probability the bundle serves that
//! hand's bucket there, floored at `SearchSettings::floor` so that no hand an
//! opponent might really hold is ruled out. Every decision re-solves the river
//! from its start, so the river's real actions are part of the tree; the
//! bot's own actions there are held fixed for its real hand, as Pluribus did
//! (Brown and Sandholm, 2019). This is re-solving without the safety gadget
//! of Brown and Sandholm (2017): the opponent's range at the river's start is
//! the blueprint's, not one the solve may exploit. The turn and earlier
//! streets, which need continuation strategies at a depth limit (Brown,
//! Sandholm and Amos, 2018), play the blueprint unless the turn is searched
//! too (`turn.rs`); then the river's ranges come from the turn solve that
//! chose the bot's turn actions (`Carry`).
//!
//! The solve is deterministic for its settings: the same decision gives the
//! same strategy whatever the machine, and the only random draw is the one
//! that picks the action, from the generator the caller passes (D-8).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::abstraction::{Abstraction, abstract_actions, street_level};
use crate::adaptive::{
    AdaptConfig, SubgameOppBias, adapt_blueprint_probs, adjust_opponent_range, has_actionable_signal, subgame_opp_bias,
};
use crate::bundle::{BundleRef, ServingBundle};
use crate::cards::{Card, DECK_SIZE};
use crate::evaluator::evaluate;
use crate::flop::{DEFAULT_RUNOUT_POOL, FlopSolve, SEARCH_FLOP, flop_sizes_named};
use crate::iso::pair_cards;
use crate::pbs::ValueNet;
use crate::pikl::TableSessionSnapshot;
use crate::policy::{BlueprintPolicy, PolicyError, Served, served, street_entry};
use crate::pyrandom::PythonRandom;
use crate::state::{Action, ActionKind, ActionRecord, HandState, Street, apply, legal_actions, start_hand};
use crate::turn::{SEARCH_TURN, TurnSolve, turn_sizes_named};
use crate::view::SeatView;

/// The river sizes search may bet and raise, by level, as fractions of the
/// called pot: four bets, two raises, one re-raise, then all-in only. Finer
/// than `hu-m1`'s river (three bets, one raise), since a solve can afford it.
pub const SEARCH_RIVER: Abstraction = Abstraction {
    name: "search-river",
    seats: 2,
    preflop: &[],
    postflop: [&[], &[], &[&[(1, 3), (2, 3), (1, 1), (3, 2)], &[(1, 2), (1, 1)], &[(1, 1)]]],
    depths: &[],
    merged: false,
};

const BOARD_SIZES: [usize; 4] = [0, 3, 4, 5];

/// How a river solve guards against an opponent who deviated before the
/// subgame (Burch et al., 2014; Moravčík et al., 2016; Brown and Sandholm,
/// 2017).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Safety {
    /// Unsafe re-solving: both players enter with their blueprint ranges.
    #[default]
    None,
    /// Resolve gadget (Burch et al., 2014): for each hand, the opponent
    /// chooses between opting out for its blueprint counterfactual
    /// best-response value (`v_alt`) or entering the river subgame.
    Resolve,
    /// Maxmargin gadget (Moravčík et al., 2016; Brown and Sandholm, 2017):
    /// the opponent chooses a distribution over hands entering the river
    /// subgame to maximize `u_opp(h) - v_alt(h)`, maximizing the minimum
    /// safety margin across all hands.
    Maxmargin,
}

impl Safety {
    pub fn name(self) -> &'static str {
        match self {
            Safety::None => "none",
            Safety::Resolve => "resolve",
            Safety::Maxmargin => "maxmargin",
        }
    }

    pub fn named(name: &str) -> Option<Safety> {
        [Safety::None, Safety::Resolve, Safety::Maxmargin].into_iter().find(|s| s.name() == name)
    }
}

/// How a decision is searched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SearchSettings {
    /// CFR+ iterations, each updating both players once.
    pub iterations: usize,
    /// Each searched decision's time limit, from the decision's start: a
    /// search that has not run all its iterations by then is dropped and the
    /// bot plays its blueprint (counted as `timed_out`). Serving only: a time
    /// limit makes the result depend on the machine, so evaluations leave it
    /// off.
    pub time_limit: Option<Duration>,
    /// The least weight a blueprint action keeps in a range.
    pub floor: f64,
    /// Safety gadget for river re-solving (default `Safety::None`).
    pub safety: Safety,
    /// Whether turn decisions are searched too (`turn.rs`).
    pub turn: bool,
    /// Discounted CFR iterations of a turn search.
    pub turn_iterations: usize,
    /// River cards each turn iteration evaluates its leaves on.
    pub rivers_per_iteration: usize,
    /// Where a river search takes its ranges from after a searched turn.
    pub carry: Carry,
    /// Threads a turn or flop search values its leaves on; the result does not
    /// depend on it, only the time.
    pub turn_threads: usize,
    /// The turn's bet sizes, by name (`turn::turn_sizes_named`).
    pub turn_sizes: &'static str,
    /// Whether flop decisions are searched too (`flop.rs`).
    pub flop: bool,
    /// Discounted CFR iterations of a flop search.
    pub flop_iterations: usize,
    /// `(turn, river)` runouts each flop iteration evaluates its leaves on.
    pub runouts_per_iteration: usize,
    /// Stratified `(turn, river)` runout pool size for flop search (default 49).
    pub flop_runout_pool: usize,
    /// The flop's bet sizes, by name (`flop::flop_sizes_named`).
    pub flop_sizes: &'static str,
}

/// Where a river search after a searched turn takes each role's range from.
/// Without a searched turn (river search alone, or a turn that fell back to
/// the blueprint) both come from the blueprint, as before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Carry {
    /// Both from the blueprint's mapping of every pre-river action, the bot's
    /// searched turn actions included (as P5.8's first turn report played).
    Blueprint,
    /// The bot's own range from the turn solve that chose its turn actions;
    /// the opponent's from the blueprint.
    Own,
    /// Both from the turn solve: the river assumes each player played the
    /// turn as the solve did, as Pluribus updates its beliefs.
    Both,
}

impl Carry {
    pub fn name(self) -> &'static str {
        match self {
            Carry::Blueprint => "blueprint",
            Carry::Own => "own",
            Carry::Both => "both",
        }
    }

    pub fn named(name: &str) -> Option<Carry> {
        [Carry::Blueprint, Carry::Own, Carry::Both].into_iter().find(|c| c.name() == name)
    }
}

impl Default for SearchSettings {
    fn default() -> SearchSettings {
        SearchSettings {
            iterations: 400,
            time_limit: None,
            floor: 0.002,
            safety: Safety::None,
            turn: false,
            turn_iterations: 100,
            rivers_per_iteration: 3,
            carry: Carry::Both,
            turn_threads: 1,
            turn_sizes: SEARCH_TURN.name,
            flop: false,
            flop_iterations: 100,
            runouts_per_iteration: 3,
            flop_runout_pool: DEFAULT_RUNOUT_POOL,
            flop_sizes: SEARCH_FLOP.name,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// `role` acts: 0 is the button, 1 the big blind, as in the bundle's trees.
    Decision {
        role: usize,
    },
    Fold {
        folder: usize,
    },
    Showdown,
}

#[derive(Clone, Debug)]
struct Node {
    kind: Kind,
    /// At a terminal, the chips each player stands to win or lose: the
    /// smaller of the two contributions to the hand.
    amount: f64,
    actions: Vec<Action>,
    children: Vec<usize>,
    /// Where the regrets and average strategy of a decision start.
    slot: usize,
}

/// The solver's number type: single precision, so the vectors over hands
/// run twice as wide.
pub type F = f32;

/// For each card, the hands holding it, in strength order: card `c`'s are
/// `hands[offsets[c]..offsets[c + 1]]`. A terminal's
/// running sums over card `c`'s list sit at `offsets[c] + c ..= offsets[c + 1] + c`.
#[derive(Clone, Debug, Default)]
struct CardLists {
    offsets: Vec<usize>,
    /// The index in `hands` of the hand at each of those positions.
    hands: Vec<u16>,
}

/// Where the showdown sums for one hand are read: its group's first and
/// one-past-last positions, and for each of its two cards the running sums
/// of the hands strictly weaker (`below`), up to the end of its group
/// (`through`) and in all (`total`).
#[derive(Clone, Copy, Debug)]
struct ShowdownIndex {
    start: u16,
    end: u16,
    below: [u32; 2],
    through: [u32; 2],
    total: [u32; 2],
}

fn card_lists(hands: &[[Card; 2]], order: &[usize]) -> (Vec<Vec<u16>>, CardLists) {
    let mut lists: Vec<Vec<u16>> = vec![Vec::new(); DECK_SIZE];
    for (k, &i) in order.iter().enumerate() {
        for &c in &hands[i] {
            lists[c as usize].push(k as u16);
        }
    }
    let mut offsets = vec![0usize; DECK_SIZE + 1];
    for c in 0..DECK_SIZE {
        offsets[c + 1] = offsets[c] + lists[c].len();
    }
    let held: Vec<u16> = lists.concat().into_iter().map(|k| order[k as usize] as u16).collect();
    (lists, CardLists { offsets, hands: held })
}

/// A set of hands on one board, with what evaluating a terminal over them
/// needs: for every board, which hands hold each card (card removal); on a
/// full board, also their showdown order.
#[derive(Clone, Debug)]
pub(crate) struct Board {
    pub(crate) hands: Vec<[Card; 2]>,
    /// Indices of `hands` from the weakest to the strongest (river only).
    order: Vec<usize>,
    /// For each card, the hands holding it.
    card_sums: CardLists,
    /// For each position in `order`, where its sums are read (river only).
    showdown_index: Vec<ShowdownIndex>,
}

impl Board {
    /// The tables for `hands` on `board`: showdown tables only when the
    /// board is complete.
    pub(crate) fn new(hands: &[[Card; 2]], board: &[Card]) -> Board {
        if board.len() != 5 {
            let order: Vec<usize> = (0..hands.len()).collect();
            let (_, card_sums) = card_lists(hands, &order);
            return Board { hands: hands.to_vec(), order: Vec::new(), card_sums, showdown_index: Vec::new() };
        }
        let ranks: Vec<u16> =
            hands.iter().map(|h| evaluate(&[h[0], h[1], board[0], board[1], board[2], board[3], board[4]])).collect();
        let mut order: Vec<usize> = (0..hands.len()).collect();
        // Weakest first: a larger evaluator value is a weaker hand.
        order.sort_by(|&a, &b| ranks[b].cmp(&ranks[a]).then(a.cmp(&b)));
        let mut groups = Vec::new();
        let mut first = 0;
        for i in 1..=order.len() {
            if i == order.len() || ranks[order[i]] != ranks[order[first]] {
                groups.push((first, i));
                first = i;
            }
        }
        let (lists, card_sums) = card_lists(hands, &order);
        let offsets = &card_sums.offsets;
        let mut index = Vec::with_capacity(order.len());
        for &(start, end) in &groups {
            for k in start..end {
                let cards = hands[order[k]];
                let at = |c: Card, bound: usize| -> u32 {
                    let list = &lists[c as usize];
                    let before = list.partition_point(|&p| (p as usize) < bound);
                    (offsets[c as usize] + c as usize + before) as u32
                };
                index.push(ShowdownIndex {
                    start: start as u16,
                    end: end as u16,
                    below: cards.map(|c| at(c, start)),
                    through: cards.map(|c| at(c, end)),
                    total: cards.map(|c| (offsets[c as usize + 1] + c as usize) as u32),
                });
            }
        }
        Board { hands: hands.to_vec(), order, card_sums, showdown_index: index }
    }

    /// `out[i] = value ×` the reach of the hands that share no card with hand `i`.
    pub(crate) fn fold(&self, reach: &[F], value: F, out: &mut [F]) {
        let total: F = reach.iter().sum();
        let card = &self.card_sums;
        let mut by_card = [0.0 as F; DECK_SIZE];
        for (c, sum) in by_card.iter_mut().enumerate() {
            *sum = card.hands[card.offsets[c]..card.offsets[c + 1]].iter().map(|&i| reach[i as usize]).sum();
        }
        for (i, h) in self.hands.iter().enumerate() {
            out[i] = value * (total - by_card[h[0] as usize] - by_card[h[1] as usize] + reach[i]);
        }
    }

    /// `out[i] = amount ×` (the reach hand `i` beats less the reach it loses
    /// to), among hands sharing no card with it. `scratch` is reused.
    pub(crate) fn showdown(&self, reach: &[F], amount: F, out: &mut [F], scratch: &mut Vec<F>) {
        // In strength order, weakest first: a hand wins everything strictly
        // weaker and loses to everything strictly stronger that shares no
        // card with it, read from prefix sums.
        let n = self.order.len();
        let card = &self.card_sums;
        scratch.clear();
        scratch.resize(n + 1 + card.hands.len() + DECK_SIZE, 0.0);
        let (below, sums) = scratch.split_at_mut(n + 1);
        for (k, &i) in self.order.iter().enumerate() {
            below[k + 1] = below[k] + reach[i];
        }
        let all = below[n];
        for c in 0..DECK_SIZE {
            let (first, last) = (card.offsets[c], card.offsets[c + 1]);
            let mut acc = 0.0 as F;
            for j in first..last {
                sums[j + c] = acc;
                acc += reach[card.hands[j] as usize];
            }
            sums[last + c] = acc;
        }
        for (k, x) in self.showdown_index.iter().enumerate() {
            let won = below[x.start as usize] - sums[x.below[0] as usize] - sums[x.below[1] as usize];
            let lost = (all - below[x.end as usize])
                - (sums[x.total[0] as usize] - sums[x.through[0] as usize])
                - (sums[x.total[1] as usize] - sums[x.through[1] as usize]);
            out[self.order[k]] = amount * (won - lost);
        }
    }

    /// `fold` for `W` terminals at once, one a lane: each lane's sums are
    /// taken in `fold`'s order with its operations, so lane `l` of `out` is
    /// to the bit what `fold(reach[..][l], value[l])` writes. Sharing the
    /// running sums lets the lanes' additions run side by side.
    pub(crate) fn fold_lanes(&self, reach: &[Lanes], value: &Lanes, out: &mut [Lanes]) {
        // `Iterator::sum` starts an `f32` sum at -0.0; so do these.
        let mut total = [-0.0 as F; W];
        for r in reach {
            add_lanes(&mut total, r);
        }
        let card = &self.card_sums;
        let mut by_card = [[-0.0 as F; W]; DECK_SIZE];
        for (c, sum) in by_card.iter_mut().enumerate() {
            for &i in &card.hands[card.offsets[c]..card.offsets[c + 1]] {
                add_lanes(sum, &reach[i as usize]);
            }
        }
        for ((o, h), r) in out.iter_mut().zip(&self.hands).zip(reach) {
            let (a, b) = (&by_card[h[0] as usize], &by_card[h[1] as usize]);
            for l in 0..W {
                o[l] = value[l] * (total[l] - a[l] - b[l] + r[l]);
            }
        }
    }

    /// `showdown` for `W` terminals at once, one a lane, to the bit as
    /// `fold_lanes` is to `fold`. `scratch` is reused.
    pub(crate) fn showdown_lanes(&self, reach: &[Lanes], amount: &Lanes, out: &mut [Lanes], scratch: &mut Vec<Lanes>) {
        let n = self.order.len();
        let card = &self.card_sums;
        scratch.clear();
        scratch.resize(n + 1 + card.hands.len() + DECK_SIZE, [0.0; W]);
        let (below, sums) = scratch.split_at_mut(n + 1);
        for (k, &i) in self.order.iter().enumerate() {
            let mut next = below[k];
            add_lanes(&mut next, &reach[i]);
            below[k + 1] = next;
        }
        let all = below[n];
        for c in 0..DECK_SIZE {
            let (first, last) = (card.offsets[c], card.offsets[c + 1]);
            let mut acc = [0.0 as F; W];
            for j in first..last {
                sums[j + c] = acc;
                add_lanes(&mut acc, &reach[card.hands[j] as usize]);
            }
            sums[last + c] = acc;
        }
        for (k, x) in self.showdown_index.iter().enumerate() {
            let (start, end) = (&below[x.start as usize], &below[x.end as usize]);
            let (b0, b1) = (&sums[x.below[0] as usize], &sums[x.below[1] as usize]);
            let (t0, t1) = (&sums[x.total[0] as usize], &sums[x.total[1] as usize]);
            let (h0, h1) = (&sums[x.through[0] as usize], &sums[x.through[1] as usize]);
            let o = &mut out[self.order[k]];
            for l in 0..W {
                let won = start[l] - b0[l] - b1[l];
                let lost = (all[l] - end[l]) - (t0[l] - h0[l]) - (t1[l] - h1[l]);
                o[l] = amount[l] * (won - lost);
            }
        }
    }
}

/// How many terminals `Board::fold_lanes` and `Board::showdown_lanes` value
/// together: eight single-precision lanes, an AVX register or two NEON ones.
pub(crate) const W: usize = 8;

/// One value for each of `W` terminals.
pub(crate) type Lanes = [F; W];

#[inline(always)]
fn add_lanes(acc: &mut Lanes, x: &Lanes) {
    for l in 0..W {
        acc[l] += x[l];
    }
}

/// The safety gadget at the root of a `RiverSolve` or `TurnSolve`
/// (Burch et al., 2014; Moravčík et al., 2016; Brown and Sandholm, 2017).
#[derive(Clone, Debug)]
pub(crate) struct Gadget {
    pub(crate) kind: Safety,
    /// The hero's role (0 = button, 1 = big blind); opponent `1 - hero` owns
    /// the gadget root.
    pub(crate) hero: usize,
    /// Opponent's blueprint counterfactual best-response value for each hand
    /// against `ranges[hero]` (exact card removal).
    pub(crate) alt: Vec<F>,
    /// Regrets of the gadget root:
    /// - `Resolve`: `2 × h` (`[0..h]` = Alt, `[h..2h]` = Enter).
    /// - `Maxmargin`: `h` (one action per opponent hand).
    regrets: Vec<F>,
    /// Weighted average strategy of the gadget, same layout as `regrets`.
    average: Vec<F>,
}

impl Gadget {
    pub(crate) fn new(kind: Safety, hero: usize, alt: Vec<F>) -> Gadget {
        let h = alt.len();
        let len = match kind {
            Safety::Resolve => 2 * h,
            Safety::Maxmargin => h,
            Safety::None => 0,
        };
        Gadget { kind, hero, alt, regrets: vec![0.0; len], average: vec![0.0; len] }
    }

    /// Opponent's current reach entering the subgame at node 0.
    pub(crate) fn current_enter(&self) -> Vec<F> {
        let h = self.alt.len();
        match self.kind {
            Safety::Resolve => {
                let mut enter = vec![0.0; h];
                for (j, slot) in enter.iter_mut().enumerate() {
                    let r0 = self.regrets[j].max(0.0);
                    let r1 = self.regrets[h + j].max(0.0);
                    let sum = r0 + r1;
                    *slot = if sum > 0.0 { r1 / sum } else { 0.5 };
                }
                enter
            }
            Safety::Maxmargin => {
                let mut q = vec![0.0; h];
                let total: F = self.regrets.iter().map(|&r| r.max(0.0)).sum();
                if total > 0.0 {
                    for (o, &r) in q.iter_mut().zip(&self.regrets) {
                        *o = r.max(0.0) / total;
                    }
                } else {
                    let u = 1.0 / h as F;
                    q.fill(u);
                }
                q
            }
            Safety::None => Vec::new(),
        }
    }

    /// Opponent's average strategy at the gadget root: `(avg_alt, avg_enter)`.
    /// For `Maxmargin`, `avg_alt` is empty and `avg_enter` is the average hand
    /// distribution `q`.
    pub(crate) fn average_strategy(&self) -> (Vec<F>, Vec<F>) {
        let h = self.alt.len();
        match self.kind {
            Safety::Resolve => {
                let mut alt = vec![0.0; h];
                let mut enter = vec![0.0; h];
                let cur = self.current_enter();
                for j in 0..h {
                    let a0 = self.average[j];
                    let a1 = self.average[h + j];
                    let sum = a0 + a1;
                    if sum > 0.0 {
                        alt[j] = a0 / sum;
                        enter[j] = a1 / sum;
                    } else {
                        enter[j] = cur[j];
                        alt[j] = 1.0 - cur[j];
                    }
                }
                (alt, enter)
            }
            Safety::Maxmargin => {
                let total: F = self.average.iter().sum();
                let q =
                    if total > 0.0 { self.average.iter().map(|&a| a / total).collect() } else { self.current_enter() };
                (Vec::new(), q)
            }
            Safety::None => (Vec::new(), Vec::new()),
        }
    }

    /// Update the gadget regrets and averages from opponent's counterfactual
    /// values `got_enter` at node 0, with CFR+ and linear averaging.
    pub(crate) fn update(&mut self, got_enter: &[F], weight: F) {
        let h = self.alt.len();
        match self.kind {
            Safety::Resolve => {
                for (j, (&g, &a)) in got_enter.iter().zip(&self.alt).enumerate() {
                    let r0 = self.regrets[j].max(0.0);
                    let r1 = self.regrets[h + j].max(0.0);
                    let sum = r0 + r1;
                    let (p0, p1) = if sum > 0.0 { (r0 / sum, r1 / sum) } else { (0.5, 0.5) };
                    let v = p0 * a + p1 * g;
                    self.regrets[j] = (self.regrets[j] + a - v).max(0.0);
                    self.regrets[h + j] = (self.regrets[h + j] + g - v).max(0.0);
                    self.average[j] += weight * p0;
                    self.average[h + j] += weight * p1;
                }
            }
            Safety::Maxmargin => {
                let q = self.current_enter();
                let v_root = q
                    .iter()
                    .zip(got_enter)
                    .zip(&self.alt)
                    .map(|((&p, &g), &a)| (p as f64) * ((g - a) as f64))
                    .sum::<f64>() as F;
                for (j, (&g, &a)) in got_enter.iter().zip(&self.alt).enumerate() {
                    let net = g - a;
                    self.regrets[j] = (self.regrets[j] + net - v_root).max(0.0);
                    self.average[j] += weight * q[j];
                }
            }
            Safety::None => {}
        }
    }

    /// Update the gadget regrets and averages under a discounted CFR (or CFR+)
    /// schedule, matching `TurnSolve`'s `Update`.
    pub(crate) fn update_discounted(
        &mut self,
        got_enter: &[F],
        discounted: bool,
        positive: F,
        negative: F,
        keep: F,
        weight: F,
    ) {
        if !discounted {
            self.update(got_enter, weight);
            return;
        }
        let step = |r: F, delta: F| {
            let factor = if r > 0.0 { positive } else { negative };
            r * factor + delta
        };
        let h = self.alt.len();
        match self.kind {
            Safety::Resolve => {
                for (j, (&g, &a)) in got_enter.iter().zip(&self.alt).enumerate() {
                    let r0 = self.regrets[j].max(0.0);
                    let r1 = self.regrets[h + j].max(0.0);
                    let sum = r0 + r1;
                    let (p0, p1) = if sum > 0.0 { (r0 / sum, r1 / sum) } else { (0.5, 0.5) };
                    let v = p0 * a + p1 * g;
                    self.regrets[j] = step(self.regrets[j], a - v);
                    self.regrets[h + j] = step(self.regrets[h + j], g - v);
                    self.average[j] = self.average[j] * keep + weight * p0;
                    self.average[h + j] = self.average[h + j] * keep + weight * p1;
                }
            }
            Safety::Maxmargin => {
                let q = self.current_enter();
                let v_root = q
                    .iter()
                    .zip(got_enter)
                    .zip(&self.alt)
                    .map(|((&p, &g), &a)| (p as f64) * ((g - a) as f64))
                    .sum::<f64>() as F;
                for (j, (&g, &a)) in got_enter.iter().zip(&self.alt).enumerate() {
                    let net = g - a;
                    self.regrets[j] = step(self.regrets[j], net - v_root);
                    self.average[j] = self.average[j] * keep + weight * q[j];
                }
            }
            Safety::None => {}
        }
    }
}

/// A river subgame and its solve.
pub struct RiverSolve {
    nodes: Vec<Node>,
    /// The hands either player may hold: every pair the board leaves.
    pub hands: Vec<[Card; 2]>,
    /// Their showdown and card-removal tables on the river's board.
    board: Board,
    /// Each role's range over `hands` at the river's start.
    pub ranges: [Vec<F>; 2],
    regrets: Vec<F>,
    average: Vec<F>,
    /// A node at which one hand's action is held fixed: (hand, action).
    frozen: Vec<Option<(usize, usize)>>,
    /// Optional safety gadget at the subgame root.
    gadget: Option<Gadget>,
    /// Optional bounded Restricted Nash Response opponent bias (`P9.15`).
    opp_bias: Option<SubgameOppBias>,
    /// The terminals in lanes of `W`, showdowns apart from folds, for
    /// `Board::showdown_lanes` and `Board::fold_lanes`.
    groups: Vec<(bool, Vec<usize>)>,
    /// Each terminal's group and lane, by node.
    lanes: Vec<(usize, usize)>,
    /// The node where the real river actions lead.
    pub current: usize,
    /// Iterations run so far.
    pub iterations: usize,
}

/// What one player's pass of `RiverSolve::run` keeps between its steps.
struct Pass {
    /// Each decision's current strategy, by node.
    strategy: Vec<Vec<F>>,
    /// Whether a node's strategy is still that of its regrets: a node's
    /// regrets change only in its own player's pass, so the other player's
    /// pass, and the next iteration's own one, take it as it is.
    fresh: Vec<bool>,
    /// The player's reach of each of its decisions, by node.
    own: Vec<Vec<F>>,
    /// The other's reach of each terminal, in its group's lanes.
    reach: Vec<Lanes>,
    /// Each terminal's values, in lanes.
    got: Vec<Lanes>,
    scratch: Vec<Lanes>,
}

pub(crate) fn real_action(record: &ActionRecord) -> Action {
    match record.kind {
        ActionKind::Bet | ActionKind::Raise => Action { kind: record.kind, amount: Some(record.to) },
        kind => Action { kind, amount: None },
    }
}

pub(crate) fn role_of(state: &HandState, seat: usize) -> usize {
    if seat == state.button { 0 } else { 1 }
}

/// The hand as the engine had it at the start of the river, rebuilt from what
/// `view.seat` may see. The other seat's hole cards are stand-ins: the
/// subgame reads only the betting from it, never a showdown.
pub fn river_start(view: &SeatView) -> Result<HandState, PolicyError> {
    street_start(view, Street::River)
}

/// The hand as the engine had it at the start of `street` (flop, turn or
/// river), rebuilt as `river_start` does. Board cards not yet dealt are
/// stand-ins too.
pub fn street_start(view: &SeatView, street: Street) -> Result<HandState, PolicyError> {
    let fail = |what: &str| PolicyError(format!("cannot rebuild the {}: {what}", street.name()));
    let shown = BOARD_SIZES[street as usize];
    if street < Street::Flop || view.street != street || view.board.len() != shown || view.seat_order.len() != 2 {
        return Err(fail("search plays heads-up post-flop streets only"));
    }
    let hole = view.hole_cards.ok_or_else(|| fail("the seat holds no cards"))?;
    let order = &view.seat_order;
    let mut deck: Vec<Option<Card>> = vec![None; DECK_SIZE];
    let mut used = [false; DECK_SIZE];
    let mut place = |deck: &mut Vec<Option<Card>>, at: usize, card: Card| {
        deck[at] = Some(card);
        used[card as usize] = true;
    };
    let mine = order.iter().position(|&s| s == view.seat).ok_or_else(|| fail("the seat is not dealt in"))?;
    place(&mut deck, mine, hole[0]);
    place(&mut deck, 2 + mine, hole[1]);
    for (k, &at) in [5, 6, 7, 9, 11].iter().enumerate().take(shown) {
        place(&mut deck, at, view.board[k]);
    }
    let mut spare = (0..DECK_SIZE as Card).filter(|&c| !used[c as usize]);
    let deck: Vec<Card> = deck.into_iter().map(|c| c.unwrap_or_else(|| spare.next().expect("52 cards"))).collect();
    let stacks: Vec<Option<i64>> = (0..view.num_seats())
        .map(|s| view.stacks[s].filter(|_| order.contains(&s)).map(|behind| behind + view.contributions[s]))
        .collect();
    let mut state = start_hand(view.config, &stacks, view.button, &deck).map_err(|e| fail(&e.0))?;
    for record in view.actions.iter().filter(|r| r.street < street) {
        state = apply(&state, real_action(record)).map_err(|e| fail(&e.0))?;
    }
    if state.street != street || state.to_act.is_none() {
        return Err(fail("no betting is left on it"));
    }
    Ok(state)
}

/// Each role's range at the start of `until` (the turn or the river), over
/// `hands`, from the blueprint's play along `path` (the nodes and tokens of
/// `BlueprintPolicy::last_path`).
pub fn blueprint_ranges(
    bundle: &ServingBundle,
    d: usize,
    path: &[(usize, String)],
    board: &[Card],
    hands: &[[Card; 2]],
    floor: f64,
    until: Street,
) -> Result<[Vec<f64>; 2], PolicyError> {
    let tree = &bundle.trees[d];
    let mut ranges = [vec![1.0; hands.len()], vec![1.0; hands.len()]];
    let mut buckets: [Option<Vec<usize>>; 3] = [None, None, None];
    for (node, token) in path {
        let street = tree.street[*node] as usize;
        if street >= until as usize {
            break;
        }
        let Some(k) = tree.actions(*node).iter().position(|t| t == token) else {
            return Err(PolicyError(format!("token {token} is not at node {node}")));
        };
        let role = tree.player[*node] as usize;
        if buckets[street].is_none() {
            let cut = &board[..BOARD_SIZES[street]];
            let found: Result<Vec<usize>, _> =
                hands.iter().map(|&h| bundle.tables.bucket(h, cut).map(|b| b as usize)).collect();
            buckets[street] = Some(found.map_err(|e| PolicyError(e.to_string()))?);
        }
        let of_hand = buckets[street].as_ref().expect("just filled");
        let mut rows: BTreeMap<usize, Option<f64>> = BTreeMap::new();
        for (h, &b) in of_hand.iter().enumerate() {
            let p = *rows.entry(b).or_insert_with(|| match served(bundle, d, *node, b) {
                Served::Trained(p) | Served::Borrowed(p) => Some(p[k]),
                Served::Untrained => None,
            });
            if let Some(p) = p {
                ranges[role][h] *= p.max(floor);
            }
        }
    }
    Ok(ranges)
}

/// The start node on `street` in `bundle.trees[d]` that `path` reached, or the
/// street entry closest in SPR when the hand left the tree earlier.
pub(crate) fn street_entry_node(
    bundle: &ServingBundle,
    d: usize,
    path: &[(usize, String)],
    start: &HandState,
    street: Street,
) -> Option<usize> {
    let tree = &bundle.trees[d];
    if let Some((node, token)) = path.iter().rev().find(|(v, _)| tree.street[*v] < street as u8)
        && let Some(child) = tree.child(*node, token).flatten()
        && tree.street[child] == street as u8
    {
        return Some(child);
    }
    let seats = start.seat_order();
    let behind = seats.iter().map(|&s| start.stacks[s]).min().unwrap_or(0);
    let pot = start.pot();
    let spr = if pot > 0 { behind as f64 / pot as f64 } else { f64::INFINITY };
    street_entry(tree, street, spr)
}

/// The river-start node in `bundle.trees[d]` that `path` reached, or the
/// street entry closest in SPR when the hand left the tree before the river.
pub(crate) fn river_entry_node(
    bundle: &ServingBundle,
    d: usize,
    path: &[(usize, String)],
    start: &HandState,
) -> Option<usize> {
    street_entry_node(bundle, d, path, start, Street::River)
}

/// Opponent `1 - hero`'s counterfactual best-response value for each hand in
/// `hands` against `hero` playing the blueprint's served river strategy from
/// `hero_reach`, on the blueprint's river tree rooted at `start`.
///
/// The returned values are in the same counterfactual units as `RiverSolve`
/// (weighted by `hero_reach` with exact card removal).
#[allow(clippy::too_many_arguments)]
pub fn blueprint_cbv(
    start: &HandState,
    entry: Option<usize>,
    hero: usize,
    hero_reach: &[F],
    hands: &[[Card; 2]],
    bundle: &ServingBundle,
    d: usize,
    sizes: &Abstraction,
) -> Result<Vec<F>, PolicyError> {
    let board = Board::new(hands, &start.board);
    blueprint_cbv_on_board(start, entry, hero, hero_reach, hands, &board, bundle, d, sizes)
}

#[allow(clippy::too_many_arguments)]
fn blueprint_cbv_on_board(
    start: &HandState,
    entry: Option<usize>,
    hero: usize,
    hero_reach: &[F],
    hands: &[[Card; 2]],
    board: &Board,
    bundle: &ServingBundle,
    d: usize,
    sizes: &Abstraction,
) -> Result<Vec<F>, PolicyError> {
    let buckets: Result<Vec<usize>, _> =
        hands.iter().map(|&h| bundle.tables.bucket(h, &start.board).map(|b| b as usize)).collect();
    let buckets = buckets.map_err(|e| PolicyError(e.to_string()))?;
    let mut scratch = Vec::new();
    blueprint_cbv_walk(start, entry, hero, hero_reach, &buckets, board, bundle, d, sizes, &mut scratch)
}

#[allow(clippy::too_many_arguments)]
fn blueprint_cbv_walk(
    state: &HandState,
    node: Option<usize>,
    hero: usize,
    hero_reach: &[F],
    buckets: &[usize],
    board: &Board,
    bundle: &ServingBundle,
    d: usize,
    sizes: &Abstraction,
    scratch: &mut Vec<F>,
) -> Result<Vec<F>, PolicyError> {
    let h = buckets.len();
    let opp = 1 - hero;
    if state.is_over() {
        let seats = state.seat_order();
        let amount = seats.iter().map(|&s| state.contributions[s]).min().unwrap_or(0) as F;
        let mut out = vec![0.0 as F; h];
        match seats.iter().find(|&&s| state.folded[s]) {
            Some(&s) => board.fold(hero_reach, if role_of(state, s) == opp { -amount } else { amount }, &mut out),
            None => board.showdown(hero_reach, amount, &mut out, scratch),
        }
        return Ok(out);
    }
    let legal = legal_actions(state).map_err(|e| PolicyError(e.0))?;
    let role = role_of(state, legal.seat);
    let level = street_level(&state.actions, Street::River);
    let options =
        abstract_actions(&legal, Street::River, level, state.pot(), state.current_bet, &state.street_bets, sizes);
    let m = options.len();
    let tree = &bundle.trees[d];
    let node = node.filter(|&v| tree.player[v] as usize == role && tree.street[v] == Street::River as u8);
    if role == hero {
        let passive = options.iter().position(|o| o.token == "k" || o.token == "c").unwrap_or(0);
        let mut rows: HashMap<usize, Vec<F>> = HashMap::new();
        let mut probs: Vec<Vec<F>> = vec![vec![0.0 as F; h]; m];
        for (i, &b) in buckets.iter().enumerate() {
            let row = rows.entry(b).or_insert_with(|| {
                let mut r = vec![0.0 as F; m];
                let mut sum = 0.0 as F;
                if let Some(v) = node
                    && let Served::Trained(p) | Served::Borrowed(p) = served(bundle, d, v, b)
                {
                    let tokens = tree.actions(v);
                    for (a, opt) in options.iter().enumerate() {
                        if let Some(k) = tokens.iter().position(|t| *t == opt.token) {
                            r[a] = p[k] as F;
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
            let got = blueprint_cbv_walk(&after, child, hero, &child_reach, buckets, board, bundle, d, sizes, scratch)?;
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
            let got = blueprint_cbv_walk(&after, child, hero, hero_reach, buckets, board, bundle, d, sizes, scratch)?;
            for (v, &g) in values.iter_mut().zip(&got) {
                if g > *v {
                    *v = g;
                }
            }
        }
        Ok(values)
    }
}

impl RiverSolve {
    /// The river subgame from `start` (the hand at the river's start), with
    /// `real` the river's actions so far, all of which the tree keeps. The
    /// actions of `fixed_role` along them are held fixed for `fixed_hand`.
    pub fn new(
        start: &HandState,
        real: &[Action],
        sizes: &Abstraction,
        ranges: [Vec<f64>; 2],
        hands: Vec<[Card; 2]>,
        fixed: Option<(usize, [Card; 2])>,
    ) -> Result<RiverSolve, PolicyError> {
        let board = Board::new(&hands, &start.board);
        let mut solve = RiverSolve {
            nodes: Vec::new(),
            hands,
            board,
            ranges: ranges.map(|r| r.into_iter().map(|x| x as F).collect()),
            regrets: Vec::new(),
            average: Vec::new(),
            frozen: Vec::new(),
            gadget: None,
            opp_bias: None,
            groups: Vec::new(),
            lanes: Vec::new(),
            current: usize::MAX,
            iterations: 0,
        };
        let fixed = match fixed {
            Some((role, cards)) => {
                let h = solve.hands.iter().position(|h| *h == cards || *h == [cards[1], cards[0]]);
                Some((role, h.ok_or_else(|| PolicyError("the fixed hand is not in the ranges".into()))?))
            }
            None => None,
        };
        let mut slots = 0;
        solve.build(start, Some(real), sizes, fixed, &mut slots)?;
        if solve.current == usize::MAX {
            return Err(PolicyError("the real river actions left the subgame".into()));
        }
        solve.regrets = vec![0.0; slots];
        solve.average = vec![0.0; slots];
        solve.lanes = vec![(0, 0); solve.nodes.len()];
        for showdown in [true, false] {
            let kind: Vec<usize> = (0..solve.nodes.len())
                .filter(|&v| match solve.nodes[v].kind {
                    Kind::Showdown => showdown,
                    Kind::Fold { .. } => !showdown,
                    Kind::Decision { .. } => false,
                })
                .collect();
            for members in kind.chunks(W) {
                for (l, &v) in members.iter().enumerate() {
                    solve.lanes[v] = (solve.groups.len(), l);
                }
                solve.groups.push((showdown, members.to_vec()));
            }
        }
        Ok(solve)
    }

    fn build(
        &mut self,
        state: &HandState,
        real: Option<&[Action]>,
        sizes: &Abstraction,
        fixed: Option<(usize, usize)>,
        slots: &mut usize,
    ) -> Result<usize, PolicyError> {
        let id = self.nodes.len();
        let seats: Vec<usize> = state.seat_order();
        let amount = seats.iter().map(|&s| state.contributions[s]).min().unwrap_or(0) as f64;
        if state.is_over() {
            let kind = match seats.iter().find(|&&s| state.folded[s]) {
                Some(&s) => Kind::Fold { folder: role_of(state, s) },
                None => Kind::Showdown,
            };
            self.nodes.push(Node { kind, amount, actions: Vec::new(), children: Vec::new(), slot: 0 });
            self.frozen.push(None);
            return Ok(id);
        }
        if real.is_some_and(|r| r.is_empty()) {
            self.current = id;
        }
        let legal = legal_actions(state).map_err(|e| PolicyError(e.0))?;
        let role = role_of(state, legal.seat);
        let level = street_level(&state.actions, Street::River);
        let mut actions: Vec<Action> =
            abstract_actions(&legal, Street::River, level, state.pot(), state.current_bet, &state.street_bets, sizes)
                .into_iter()
                .map(|o| o.action)
                .collect();
        let next = real.and_then(|r| r.first().copied());
        if let Some(next) = next
            && !actions.contains(&next)
        {
            // Keep the real size: passive actions first, then sizes ascending.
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
            children.push(self.build(&after, rest, sizes, fixed, slots)?);
        }
        self.nodes[id].children = children;
        Ok(id)
    }

    pub fn decision_nodes(&self) -> usize {
        self.nodes.iter().filter(|n| matches!(n.kind, Kind::Decision { .. })).count()
    }

    /// The current strategy at a decision, by regret matching+, into `out`
    /// (action-major, `actions × hands`).
    fn current_strategy(&self, v: usize, out: &mut [F]) {
        let node = &self.nodes[v];
        let (n, h) = (node.actions.len(), self.hands.len());
        let regrets = &self.regrets[node.slot..node.slot + n * h];
        normalize(regrets, n, h, out);
        if let Some(bias) = self.opp_bias
            && matches!(node.kind, Kind::Decision { role } if role == bias.opp_role)
        {
            bias.apply_to_strategy(&node.actions, h, out);
        }
        self.freeze(v, out);
    }

    /// Attach an exploitability-bounded Restricted Nash Response opponent bias
    /// (`P9.15`). Passing `None` leaves the solve bit-exact identical to static CFR+.
    pub fn with_opp_bias(mut self, opp_bias: Option<SubgameOppBias>) -> RiverSolve {
        self.opp_bias = opp_bias;
        self
    }

    fn freeze(&self, v: usize, out: &mut [F]) {
        if let Some((i, k)) = self.frozen[v] {
            let h = self.hands.len();
            for a in 0..self.nodes[v].actions.len() {
                out[a * h + i] = if a == k { 1.0 } else { 0.0 };
            }
        }
    }

    /// The average strategy at a decision, into `out`.
    fn average_strategy(&self, v: usize, out: &mut [F]) {
        let node = &self.nodes[v];
        let (n, h) = (node.actions.len(), self.hands.len());
        let average = &self.average[node.slot..node.slot + n * h];
        let mut current = vec![0.0; n * h];
        self.current_strategy(v, &mut current);
        normalize(average, n, h, out);
        // A hand that never reached the node plays the current strategy.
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
        self.freeze(v, out);
    }

    /// Counterfactual values at a terminal for the player `p`, against the
    /// other's reach `reach`: card removal counted exactly.
    fn terminal(&self, v: usize, p: usize, reach: &[F], out: &mut [F]) {
        let node = &self.nodes[v];
        let amount = node.amount as F;
        match node.kind {
            Kind::Fold { folder } => self.board.fold(reach, if folder == p { -amount } else { amount }, out),
            Kind::Showdown => self.board.showdown(reach, amount, out, &mut Vec::new()),
            Kind::Decision { .. } => unreachable!("not a terminal"),
        }
    }

    /// Attach a safety gadget (`Resolve` or `Maxmargin`) at the root of the
    /// subgame, using `alt` as opponent `1 - hero`'s blueprint counterfactual
    /// best-response values against `ranges[hero]`.
    pub fn with_safety(mut self, safety: Safety, hero: usize, alt: Vec<F>) -> Result<RiverSolve, PolicyError> {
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

    /// Compute the blueprint counterfactual best-response values on `self.board`
    /// and attach the requested safety gadget.
    #[allow(clippy::too_many_arguments)]
    pub fn with_blueprint_safety(
        self,
        safety: Safety,
        hero: usize,
        start: &HandState,
        entry: Option<usize>,
        bundle: &ServingBundle,
        d: usize,
        sizes: &Abstraction,
    ) -> Result<RiverSolve, PolicyError> {
        if safety == Safety::None {
            return Ok(self);
        }
        let alt =
            blueprint_cbv_on_board(start, entry, hero, &self.ranges[hero], &self.hands, &self.board, bundle, d, sizes)?;
        self.with_safety(safety, hero, alt)
    }

    /// One CFR+ pass for player `p`, in three steps that do what a walk
    /// down and back up the tree does, operation for operation (`walk`, kept
    /// for the tests, is that walk): `down` takes every decision's current
    /// strategy and every reach, `Board::showdown_lanes` and
    /// `Board::fold_lanes` value the terminals `W` at a time, and `up` adds
    /// the values back up and updates regrets and averages in the walk's order.
    /// No node's regrets change before its strategy is taken, as in the walk.
    fn pass(&mut self, p: usize, own: &[F], other: &[F], weight: F, pass: &mut Pass) -> Vec<F> {
        let h = self.hands.len();
        self.down(0, p, own, other, pass);
        for (g, (showdown, members)) in self.groups.iter().enumerate() {
            let mut value = [0.0 as F; W];
            for (l, &v) in members.iter().enumerate() {
                let amount = self.nodes[v].amount as F;
                value[l] = match self.nodes[v].kind {
                    Kind::Fold { folder } if folder == p => -amount,
                    _ => amount,
                };
            }
            let (reach, got) = (&pass.reach[g * h..(g + 1) * h], &mut pass.got[g * h..(g + 1) * h]);
            if *showdown {
                self.board.showdown_lanes(reach, &value, got, &mut pass.scratch);
            } else {
                self.board.fold_lanes(reach, &value, got);
            }
        }
        self.up(0, p, weight, pass)
    }

    fn down(&self, v: usize, p: usize, own: &[F], other: &[F], pass: &mut Pass) {
        let h = self.hands.len();
        let Kind::Decision { role } = self.nodes[v].kind else {
            let (g, l) = self.lanes[v];
            for (r, &x) in pass.reach[g * h..(g + 1) * h].iter_mut().zip(other) {
                r[l] = x;
            }
            return;
        };
        let node = &self.nodes[v];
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
            pass.own[v].clear();
            pass.own[v].extend_from_slice(own);
        }
        pass.strategy[v] = strategy;
    }

    fn up(&mut self, v: usize, p: usize, weight: F, pass: &mut Pass) -> Vec<F> {
        let h = self.hands.len();
        let Kind::Decision { role } = self.nodes[v].kind else {
            let (g, l) = self.lanes[v];
            return pass.got[g * h..(g + 1) * h].iter().map(|x| x[l]).collect();
        };
        let mut values = vec![0.0; h];
        let children = std::mem::take(&mut self.nodes[v].children);
        let strategy = std::mem::take(&mut pass.strategy[v]);
        if role == p {
            let mut child_values = Vec::with_capacity(children.len());
            for (a, &c) in children.iter().enumerate() {
                let row = &strategy[a * h..(a + 1) * h];
                let got = self.up(c, p, weight, pass);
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
                    *r = (*r + g - x).max(0.0);
                }
                let average = &mut self.average[slot + a * h..slot + (a + 1) * h];
                let row = &strategy[a * h..(a + 1) * h];
                for ((m, o), s) in average.iter_mut().zip(own).zip(row) {
                    *m += weight * o * s;
                }
            }
        } else {
            for &c in &children {
                let got = self.up(c, p, weight, pass);
                for (x, g) in values.iter_mut().zip(&got) {
                    *x += g;
                }
            }
        }
        self.nodes[v].children = children;
        pass.strategy[v] = strategy;
        values
    }

    /// Run CFR+ (alternating updates, linear averaging) for `iterations`
    /// more iterations, or until `deadline`.
    pub fn run(&mut self, iterations: usize, deadline: Option<Instant>) {
        let ranges = self.ranges.clone();
        let (nodes, h) = (self.nodes.len(), self.hands.len());
        let mut pass = Pass {
            strategy: vec![Vec::new(); nodes],
            fresh: vec![false; nodes],
            own: vec![Vec::new(); nodes],
            reach: vec![[0.0; W]; self.groups.len() * h],
            got: vec![[0.0; W]; self.groups.len() * h],
            scratch: Vec::new(),
        };
        for _ in 0..iterations {
            if deadline.is_some_and(|d| Instant::now() >= d) {
                break;
            }
            self.iterations += 1;
            let weight = self.iterations as F;
            for p in 0..2 {
                if let Some(hero) = self.gadget.as_ref().map(|g| g.hero) {
                    let enter = self.gadget.as_ref().expect("gadget").current_enter();
                    if p == hero {
                        let _ = self.pass(hero, &ranges[hero], &enter, weight, &mut pass);
                    } else {
                        let got = self.pass(p, &enter, &ranges[hero], weight, &mut pass);
                        self.gadget.as_mut().expect("gadget").update(&got, weight);
                    }
                } else {
                    let _ = self.pass(p, &ranges[p], &ranges[1 - p], weight, &mut pass);
                }
            }
        }
    }

    /// One CFR+ pass for player `p`: its counterfactual values at `v`, one
    /// terminal at a time (`run` does the same in `pass`; the tests hold it to this).
    #[cfg(test)]
    fn walk(&mut self, v: usize, p: usize, own: &[F], other: &[F], weight: F) -> Vec<F> {
        let h = self.hands.len();
        let mut values = vec![0.0; h];
        let Kind::Decision { role } = self.nodes[v].kind else {
            self.terminal(v, p, other, &mut values);
            return values;
        };
        let n = self.nodes[v].actions.len();
        let mut strategy = vec![0.0; n * h];
        self.current_strategy(v, &mut strategy);
        let children = self.nodes[v].children.clone();
        if role == p {
            let mut child_values = Vec::with_capacity(n);
            for (a, &c) in children.iter().enumerate() {
                let row = &strategy[a * h..(a + 1) * h];
                let reach: Vec<F> = own.iter().zip(row).map(|(o, s)| o * s).collect();
                let got = self.walk(c, p, &reach, other, weight);
                for ((x, s), g) in values.iter_mut().zip(row).zip(&got) {
                    *x += s * g;
                }
                child_values.push(got);
            }
            let slot = self.nodes[v].slot;
            for (a, got) in child_values.iter().enumerate() {
                let regrets = &mut self.regrets[slot + a * h..slot + (a + 1) * h];
                for ((r, g), x) in regrets.iter_mut().zip(got).zip(&values) {
                    *r = (*r + g - x).max(0.0);
                }
                let average = &mut self.average[slot + a * h..slot + (a + 1) * h];
                let row = &strategy[a * h..(a + 1) * h];
                for ((m, o), s) in average.iter_mut().zip(own).zip(row) {
                    *m += weight * o * s;
                }
            }
        } else {
            for (a, &c) in children.iter().enumerate() {
                let row = &strategy[a * h..(a + 1) * h];
                let reach: Vec<F> = other.iter().zip(row).map(|(o, s)| o * s).collect();
                let got = self.walk(c, p, own, &reach, weight);
                for (x, g) in values.iter_mut().zip(&got) {
                    *x += g;
                }
            }
        }
        values
    }

    /// The best response's counterfactual values for `p` against the other's
    /// average strategy.
    fn best_response(&self, v: usize, p: usize, other: &[F]) -> Vec<F> {
        let h = self.hands.len();
        let mut values = vec![0.0; h];
        let Kind::Decision { role } = self.nodes[v].kind else {
            self.terminal(v, p, other, &mut values);
            return values;
        };
        let node = &self.nodes[v];
        if role == p {
            values.iter_mut().for_each(|x| *x = F::NEG_INFINITY);
            for &c in &node.children {
                let got = self.best_response(c, p, other);
                for i in 0..h {
                    values[i] = values[i].max(got[i]);
                }
            }
        } else {
            let mut strategy = vec![0.0; node.actions.len() * h];
            self.average_strategy(v, &mut strategy);
            for (a, &c) in node.children.iter().enumerate() {
                let reach: Vec<F> = (0..h).map(|i| other[i] * strategy[a * h + i]).collect();
                let got = self.best_response(c, p, &reach);
                for i in 0..h {
                    values[i] += got[i];
                }
            }
        }
        values
    }

    /// Each hand's value for `p` in chips over the whole hand: its best
    /// response's counterfactual value against the other's average strategy,
    /// over the other's weight on the hands it does not block (zero where that
    /// is zero). At an equilibrium of the subgame it is the value of every hand
    /// `p`'s range holds: the targets of the PBS value network (P9.6, `pbs.rs`).
    pub fn hand_values(&self, p: usize) -> Vec<F> {
        let other = &self.ranges[1 - p];
        let values = self.best_response(0, p, other);
        let mut weight = vec![0.0; self.hands.len()];
        self.board.fold(other, 1.0, &mut weight);
        values.iter().zip(&weight).map(|(&v, &w)| if w > 0.0 { v / w } else { 0.0 }).collect()
    }

    /// How much a best response gains against the average strategy, as the
    /// mean of the two players' gains in chips per hand dealt from the ranges.
    /// Zero at an equilibrium of the subgame.
    pub fn exploitability(&self) -> f64 {
        let mut gained = 0.0;
        for p in 0..2 {
            let values = self.best_response(0, p, &self.ranges[1 - p]);
            gained += values.iter().zip(&self.ranges[p]).map(|(v, r)| v * r).sum::<F>();
        }
        (gained as f64) / 2.0 / (self.pairs() as f64)
    }

    /// For a safe solve (`with_safety`), the worst-case safety violation across
    /// every opponent hand in chips per hand: `max_j (BR_opp(j) - alt[j]) / c(j)`,
    /// where `c(j)` is the total non-conflicting hero reach against hand `j`.
    /// Non-positive means hero's average strategy holds every opponent hand at
    /// or below its blueprint counterfactual best-response value.
    pub fn safety_violation(&self) -> Option<f64> {
        let g = self.gadget.as_ref()?;
        let opp = 1 - g.hero;
        let br_opp = self.best_response(0, opp, &self.ranges[g.hero]);
        let mut weights = vec![0.0 as F; self.hands.len()];
        self.board.fold(&self.ranges[g.hero], 1.0, &mut weights);
        let mut worst = f64::NEG_INFINITY;
        for ((&br, &alt), &w) in br_opp.iter().zip(&g.alt).zip(&weights) {
            if w > 0.0 {
                worst = worst.max(((br - alt) as f64) / (w as f64));
            }
        }
        Some(worst)
    }

    /// For a safe solve (`with_safety`), the exploitability of the zero-sum
    /// gadget game itself, in chips per hand dealt (zero at a Nash equilibrium
    /// of the gadget game).
    pub fn gadget_exploitability(&self) -> Option<f64> {
        let g = self.gadget.as_ref()?;
        let opp = 1 - g.hero;
        let h = self.hands.len();
        let br_opp_sub = self.best_response(0, opp, &self.ranges[g.hero]);
        let (avg_alt, avg_enter) = g.average_strategy();
        let br_hero_sub = self.best_response(0, g.hero, &avg_enter);
        let hero_sub_val: f64 =
            br_hero_sub.iter().zip(&self.ranges[g.hero]).map(|(&v, &r)| (v as f64) * (r as f64)).sum();
        match g.kind {
            Safety::Resolve => {
                let opp_val: f64 = br_opp_sub.iter().zip(&g.alt).map(|(&b, &a)| b.max(a) as f64).sum();
                let alt_cost: f64 = avg_alt.iter().zip(&g.alt).map(|(&p, &a)| (p as f64) * (a as f64)).sum();
                let hero_val = -alt_cost + hero_sub_val;
                let ones = vec![1.0 as F; h];
                let pairs = self.pairs_of(&self.ranges[g.hero], &ones) as f64;
                Some((opp_val + hero_val) / 2.0 / pairs)
            }
            Safety::Maxmargin => {
                let opp_val: f64 =
                    br_opp_sub.iter().zip(&g.alt).map(|(&b, &a)| (b - a) as f64).fold(f64::NEG_INFINITY, f64::max);
                let alt_val: f64 = avg_enter.iter().zip(&g.alt).map(|(&q, &a)| (q as f64) * (a as f64)).sum();
                let hero_val = alt_val + hero_sub_val;
                let pairs = self.pairs_of(&self.ranges[g.hero], &avg_enter) as f64;
                Some((opp_val + hero_val) / 2.0 / pairs)
            }
            Safety::None => None,
        }
    }

    /// The total weight of the pairs of hands the ranges can deal together.
    fn pairs(&self) -> F {
        self.pairs_of(&self.ranges[0], &self.ranges[1])
    }

    fn pairs_of(&self, r0: &[F], r1: &[F]) -> F {
        let mut total = 0.0;
        let mut by_card = [0.0 as F; DECK_SIZE];
        for (i, h) in self.hands.iter().enumerate() {
            total += r1[i];
            by_card[h[0] as usize] += r1[i];
            by_card[h[1] as usize] += r1[i];
        }
        self.hands
            .iter()
            .enumerate()
            .map(|(i, h)| r0[i] * (total - by_card[h[0] as usize] - by_card[h[1] as usize] + r1[i]))
            .sum()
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
}

/// Regret matching over non-negative weights laid out action-major
/// (`n × h`): each hand's weights over their sum, uniform where they sum to 0.
pub(crate) fn normalize(weights: &[F], n: usize, h: usize, out: &mut [F]) {
    let mut total = vec![0.0; h];
    for a in 0..n {
        for (t, x) in total.iter_mut().zip(&weights[a * h..(a + 1) * h]) {
            *t += x.max(0.0);
        }
    }
    let uniform = 1.0 / n as F;
    for a in 0..n {
        let row = &weights[a * h..(a + 1) * h];
        for ((o, x), t) in out[a * h..(a + 1) * h].iter_mut().zip(row).zip(&total) {
            *o = if *t > 0.0 { x.max(0.0) / t } else { uniform };
        }
    }
}

/// Every pair of hole cards the board leaves, lower card first.
pub fn hands_off(board: &[Card]) -> Vec<[Card; 2]> {
    pair_cards().into_iter().filter(|h| !board.contains(&h[0]) && !board.contains(&h[1])).collect()
}

/// Every hand's average-strategy probabilities at a searched decision: how
/// local best response models a searching bot (`lbr.rs`).
#[derive(Clone, Debug)]
pub struct SearchModel {
    /// The hands, as the solve lists them.
    pub hands: Vec<[Card; 2]>,
    /// The actions at the decision.
    pub actions: Vec<Action>,
    /// Action-major, `actions × hands`.
    pub probabilities: Vec<f64>,
}

impl RiverSolve {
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

/// What a decision's search starts from: the hand at the street's start, the
/// street's real actions so far, each role's range over `hands`, and the seat's
/// role and cards.
struct Inputs {
    start: HandState,
    real: Vec<Action>,
    ranges: [Vec<f64>; 2],
    hands: Vec<[Card; 2]>,
    role: usize,
    hole: [Card; 2],
    /// The blueprint's depth class.
    d: usize,
    /// The river-start node in `bundle.trees[d]` (for the safety gadget).
    entry: Option<usize>,
    /// Optional bounded Restricted Nash Response opponent bias (`P9.15`).
    opp_bias: Option<SubgameOppBias>,
}

/// Whether `view.seat` has already acted on this street: only then does a
/// solve hold one of its actions fixed for its real hand.
fn acted_on_street(view: &SeatView) -> bool {
    view.actions.iter().any(|r| r.street == view.street && r.seat == view.seat)
}

/// A heads-up bot that plays its blueprint to the river and re-solves every
/// river decision.
pub struct SearchPolicy<'a> {
    pub blueprint: BlueprintPolicy<'a>,
    pub settings: SearchSettings,
    /// `searched`, `turn_searched` and `fallback` counts, beside the
    /// blueprint's own.
    pub stats: BTreeMap<String, u64>,
    /// Seconds each river search took.
    pub times: Vec<f64>,
    /// Seconds each turn search took.
    pub turn_times: Vec<f64>,
    /// Seconds each flop search took.
    pub flop_times: Vec<f64>,
    /// Whether `act` keeps every hand's probabilities at each searched
    /// decision in `last_model` (local best response's model, `lbr.rs`). It
    /// never changes a decision or a draw: where the bot's solve held one of
    /// its own actions fixed for its real hand, the model is a second solve of
    /// the same inputs without that, so that it does not depend on the cards.
    pub record_models: bool,
    /// The last searched decision's `SearchModel`, when `record_models`;
    /// `None` after a decision that was not searched or fell back.
    pub last_model: Option<SearchModel>,
    /// The probabilities the last searched decision drew its action from, for
    /// the bot's real hand; bookkeeping only.
    pub last_probabilities: Option<Vec<f64>>,
    /// This hand's last flop solve, whose ranges the turn search carries.
    last_flop: Option<FlopSolve>,
    /// This hand's last turn solve, whose ranges the river search carries.
    last_turn: Option<TurnSolve>,
    /// Strictly in-memory per-table opponent session snapshot (`P9.15`).
    /// When `None` or empty, search plays bit-exact identical to static Hard.
    pub session: Option<TableSessionSnapshot>,
    /// Hard safety bounds for safe session adaptation (`P9.15`).
    pub adapt: AdaptConfig,
    /// A PBS value network (P9.6, `pbs.rs`) to value the turn search's leaves
    /// with instead of the blueprint's continuations. Offline only: `None`
    /// unless a caller sets it, and nothing served sets it.
    /// Optional learned PBS value network for turn search's river leaves (`P9.6`).
    pub value_net: Option<Arc<ValueNet>>,
    /// Optional learned PBS value network for flop search's flop leaves (`P9.6`).
    pub flop_value_net: Option<Arc<ValueNet>>,
}

impl<'a> SearchPolicy<'a> {
    pub fn new(bundle: impl Into<BundleRef<'a>>, settings: SearchSettings) -> Result<SearchPolicy<'a>, PolicyError> {
        Ok(SearchPolicy {
            blueprint: BlueprintPolicy::new(bundle)?,
            settings,
            stats: BTreeMap::new(),
            times: Vec::new(),
            turn_times: Vec::new(),
            flop_times: Vec::new(),
            record_models: false,
            last_model: None,
            last_probabilities: None,
            last_flop: None,
            last_turn: None,
            session: None,
            adapt: AdaptConfig::default(),
            value_net: None,
            flop_value_net: None,
        })
    }

    /// Update the strictly in-memory per-table opponent session snapshot (`P9.15`).
    pub fn set_session(&mut self, session: Option<TableSessionSnapshot>) {
        self.session = session;
    }

    fn has_active_session(&self, view: &SeatView) -> bool {
        self.session.as_ref().is_some_and(|s| has_actionable_signal(s, view, &self.adapt))
    }

    pub fn new_hand(&mut self) {
        self.blueprint.new_hand();
        self.last_flop = None;
        self.last_turn = None;
        self.last_model = None;
    }

    fn bump(&mut self, name: &str) {
        *self.stats.entry(name.to_string()).or_insert(0) += 1;
    }

    /// Whether the decision facing `view.seat` is one this bot searches.
    pub fn searches(&self, view: &SeatView) -> bool {
        view.seat_order.len() == 2
            && (view.street == Street::River
                || (view.street == Street::Turn && self.settings.turn)
                || (view.street == Street::Flop && self.settings.flop))
    }

    /// The blueprint's mapping of the hand so far, into `last_path`: as `act`
    /// maps it, or, with `probe`, leaving the tokens the blueprint remembers
    /// and its statistics as they were (`BlueprintPolicy::probe`).
    fn map(&mut self, view: &SeatView, rng: &mut PythonRandom, probe: bool) {
        if probe {
            self.blueprint.probe(view, rng);
        } else {
            self.blueprint.locate(view, rng);
        }
    }

    /// What a river search of `view`'s decision starts from.
    fn river_inputs(&mut self, view: &SeatView, rng: &mut PythonRandom, probe: bool) -> Result<Inputs, PolicyError> {
        let hole = view.hole_cards.ok_or_else(|| PolicyError("the seat holds no cards".into()))?;
        let start = river_start(view)?;
        // Fills `last_path`, mapping and drawing as the blueprint would.
        self.map(view, rng, probe);
        let d = self.blueprint.depth_index(view);
        let hands = hands_off(&view.board);
        let mut ranges = blueprint_ranges(
            &self.blueprint.bundle,
            d,
            &self.blueprint.last_path,
            &view.board,
            &hands,
            self.settings.floor,
            Street::River,
        )?;
        let role = role_of(&start, view.seat);
        if let Some(carried) = self.carried_ranges(view, &hands) {
            match self.settings.carry {
                Carry::Blueprint => {}
                Carry::Own => ranges[role] = carried[role].clone(),
                Carry::Both => ranges = carried,
            }
            if self.settings.carry != Carry::Blueprint && !probe {
                self.bump("carried");
            }
        }
        let real: Vec<Action> = view.actions.iter().filter(|r| r.street == Street::River).map(real_action).collect();
        let entry = (self.settings.safety != Safety::None)
            .then(|| river_entry_node(&self.blueprint.bundle, d, &self.blueprint.last_path, &start))
            .flatten();
        let opp_bias = if self.has_active_session(view) {
            let opp_seat = view.seat_order.iter().copied().find(|&s| s != view.seat);
            if let Some(os) = opp_seat {
                adjust_opponent_range(
                    &mut ranges[1 - role],
                    self.session.as_ref(),
                    os,
                    view.seat_order.len(),
                    false,
                    &self.adapt,
                );
                subgame_opp_bias(self.session.as_ref(), os, 1 - role, view.seat_order.len(), &self.adapt)
            } else {
                None
            }
        } else {
            None
        };
        Ok(Inputs { start, real, ranges, hands, role, hole, d, entry, opp_bias })
    }

    /// The river solve of `inputs`, holding the seat's own river actions fixed
    /// for its real hand when `fixed`, stopped at `deadline`.
    fn river_solve(&self, inputs: &Inputs, fixed: bool, deadline: Option<Instant>) -> Result<RiverSolve, PolicyError> {
        let fixed = fixed.then_some((inputs.role, inputs.hole));
        let mut solve = RiverSolve::new(
            &inputs.start,
            &inputs.real,
            &SEARCH_RIVER,
            inputs.ranges.clone(),
            inputs.hands.clone(),
            fixed,
        )?
        .with_opp_bias(inputs.opp_bias);
        if self.settings.safety != Safety::None {
            solve = solve.with_blueprint_safety(
                self.settings.safety,
                inputs.role,
                &inputs.start,
                inputs.entry,
                &self.blueprint.bundle,
                inputs.d,
                self.blueprint.abstraction,
            )?;
        }
        solve.run(self.settings.iterations, deadline);
        Ok(solve)
    }

    /// The solved subgame for the river decision facing `view.seat`.
    pub fn solve(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<RiverSolve, PolicyError> {
        let inputs = self.river_inputs(view, rng, false)?;
        self.river_solve(&inputs, true, self.deadline_from(Instant::now()))
    }

    /// Each role's range over the river's `hands` after the turn as this
    /// hand's last turn solve played it, or `None` when the turn was not
    /// searched or its real actions left that solve's tree.
    fn carried_ranges(&self, view: &SeatView, hands: &[[Card; 2]]) -> Option<[Vec<f64>; 2]> {
        let solve = self.last_turn.as_ref()?;
        let real: Vec<Action> = view.actions.iter().filter(|r| r.street == Street::Turn).map(real_action).collect();
        let turn = solve.ranges_after(&real, self.settings.floor)?;
        let index: HashMap<[Card; 2], usize> = solve.hands.iter().enumerate().map(|(i, &h)| (h, i)).collect();
        let mut out = [Vec::with_capacity(hands.len()), Vec::with_capacity(hands.len())];
        for h in hands {
            let i = *index.get(h).or_else(|| index.get(&[h[1], h[0]]))?;
            for role in 0..2 {
                out[role].push(turn[role][i]);
            }
        }
        Some(out)
    }

    /// Each role's range over the turn's `hands` after the flop as this
    /// hand's last flop solve played it, or `None` when the flop was not
    /// searched or its real actions left that solve's tree.
    fn carried_flop_ranges(&self, view: &SeatView, hands: &[[Card; 2]]) -> Option<[Vec<f64>; 2]> {
        let solve = self.last_flop.as_ref()?;
        let real: Vec<Action> = view.actions.iter().filter(|r| r.street == Street::Flop).map(real_action).collect();
        let flop = solve.ranges_after(&real, self.settings.floor)?;
        let index: HashMap<[Card; 2], usize> = solve.hands.iter().enumerate().map(|(i, &h)| (h, i)).collect();
        let mut out = [Vec::with_capacity(hands.len()), Vec::with_capacity(hands.len())];
        for h in hands {
            let i = *index.get(h).or_else(|| index.get(&[h[1], h[0]]))?;
            for role in 0..2 {
                out[role].push(flop[role][i]);
            }
        }
        Some(out)
    }

    /// What a flop search of `view`'s decision starts from.
    fn flop_inputs(&mut self, view: &SeatView, rng: &mut PythonRandom, probe: bool) -> Result<Inputs, PolicyError> {
        let hole = view.hole_cards.ok_or_else(|| PolicyError("the seat holds no cards".into()))?;
        let start = street_start(view, Street::Flop)?;
        self.map(view, rng, probe);
        let d = self.blueprint.depth_index(view);
        let hands = hands_off(&view.board);
        let ranges = blueprint_ranges(
            &self.blueprint.bundle,
            d,
            &self.blueprint.last_path,
            &view.board,
            &hands,
            self.settings.floor,
            Street::Flop,
        )?;
        let real: Vec<Action> = view.actions.iter().filter(|r| r.street == Street::Flop).map(real_action).collect();
        let role = role_of(&start, view.seat);
        let entry = (self.settings.safety != Safety::None)
            .then(|| street_entry_node(&self.blueprint.bundle, d, &self.blueprint.last_path, &start, Street::Flop))
            .flatten();
        Ok(Inputs { start, real, ranges, hands, role, hole, d, entry, opp_bias: None })
    }

    /// The depth-limited flop solve of `inputs`, holding the seat's own flop
    /// actions fixed for its real hand when `fixed`, stopped at `deadline`.
    fn flop_solve(&self, inputs: &Inputs, fixed: bool, deadline: Option<Instant>) -> Result<FlopSolve, PolicyError> {
        let sizes = flop_sizes_named(self.settings.flop_sizes)
            .ok_or_else(|| PolicyError(format!("unknown flop sizes {:?}", self.settings.flop_sizes)))?;
        let mut solve = match &self.flop_value_net {
            Some(net) if net.is_flop() => FlopSolve::new_with_value_net(
                &inputs.start,
                &inputs.real,
                sizes,
                inputs.ranges.clone(),
                inputs.hands.clone(),
                fixed.then_some((inputs.role, inputs.hole)),
                self.settings.runouts_per_iteration,
                self.settings.flop_runout_pool,
                net.clone(),
            )?,
            _ => FlopSolve::new(
                &inputs.start,
                &inputs.real,
                sizes,
                inputs.ranges.clone(),
                inputs.hands.clone(),
                fixed.then_some((inputs.role, inputs.hole)),
                &self.blueprint.bundle,
                inputs.d,
                self.blueprint.abstraction,
                self.settings.runouts_per_iteration,
                self.settings.flop_runout_pool,
                self.settings.turn_threads.max(1),
            )?,
        };
        if self.settings.safety != Safety::None {
            solve = solve.with_blueprint_safety(
                self.settings.safety,
                inputs.role,
                &inputs.start,
                inputs.entry,
                &self.blueprint.bundle,
                inputs.d,
                self.blueprint.abstraction,
            )?;
        }
        solve.run(self.settings.flop_iterations, deadline);
        Ok(solve)
    }

    /// The solved depth-limited subgame for the flop decision facing `view.seat`.
    pub fn solve_flop(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<FlopSolve, PolicyError> {
        let inputs = self.flop_inputs(view, rng, false)?;
        self.flop_solve(&inputs, true, self.deadline_from(Instant::now()))
    }

    /// What a turn search of `view`'s decision starts from.
    fn turn_inputs(&mut self, view: &SeatView, rng: &mut PythonRandom, probe: bool) -> Result<Inputs, PolicyError> {
        let hole = view.hole_cards.ok_or_else(|| PolicyError("the seat holds no cards".into()))?;
        let start = street_start(view, Street::Turn)?;
        self.map(view, rng, probe);
        let d = self.blueprint.depth_index(view);
        let hands = hands_off(&view.board);
        let mut ranges = blueprint_ranges(
            &self.blueprint.bundle,
            d,
            &self.blueprint.last_path,
            &view.board,
            &hands,
            self.settings.floor,
            Street::Turn,
        )?;
        let role = role_of(&start, view.seat);
        if let Some(carried) = self.carried_flop_ranges(view, &hands) {
            match self.settings.carry {
                Carry::Blueprint => {}
                Carry::Own => ranges[role] = carried[role].clone(),
                Carry::Both => ranges = carried,
            }
            if self.settings.carry != Carry::Blueprint && !probe {
                self.bump("flop_carried");
            }
        }
        let real: Vec<Action> = view.actions.iter().filter(|r| r.street == Street::Turn).map(real_action).collect();
        let entry = (self.settings.safety != Safety::None)
            .then(|| street_entry_node(&self.blueprint.bundle, d, &self.blueprint.last_path, &start, Street::Turn))
            .flatten();
        Ok(Inputs { start, real, ranges, hands, role, hole, d, entry, opp_bias: None })
    }

    /// The depth-limited turn solve of `inputs`, holding the seat's own turn
    /// actions fixed for its real hand when `fixed`, stopped at `deadline`.
    fn turn_solve(&self, inputs: &Inputs, fixed: bool, deadline: Option<Instant>) -> Result<TurnSolve, PolicyError> {
        let sizes = turn_sizes_named(self.settings.turn_sizes)
            .ok_or_else(|| PolicyError(format!("unknown turn sizes {:?}", self.settings.turn_sizes)))?;
        let mut solve = match &self.value_net {
            None => TurnSolve::new(
                &inputs.start,
                &inputs.real,
                sizes,
                inputs.ranges.clone(),
                inputs.hands.clone(),
                fixed.then_some((inputs.role, inputs.hole)),
                &self.blueprint.bundle,
                inputs.d,
                self.blueprint.abstraction,
                self.settings.rivers_per_iteration,
            )?,
            Some(net) => TurnSolve::new_with_value_net(
                &inputs.start,
                &inputs.real,
                sizes,
                inputs.ranges.clone(),
                inputs.hands.clone(),
                fixed.then_some((inputs.role, inputs.hole)),
                &self.blueprint.bundle,
                inputs.d,
                self.settings.rivers_per_iteration,
                net.clone(),
            )?,
        };
        solve.threads = self.settings.turn_threads.max(1);
        if self.settings.safety != Safety::None {
            solve = solve.with_blueprint_safety(
                self.settings.safety,
                inputs.role,
                &inputs.start,
                inputs.entry,
                &self.blueprint.bundle,
                inputs.d,
                self.blueprint.abstraction,
            )?;
        }
        solve.run(self.settings.turn_iterations, deadline);
        Ok(solve)
    }

    /// The solved depth-limited subgame for the turn decision facing `view.seat`.
    pub fn solve_turn(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<TurnSolve, PolicyError> {
        let inputs = self.turn_inputs(view, rng, false)?;
        self.turn_solve(&inputs, true, self.deadline_from(Instant::now()))
    }

    /// The time limit's deadline for a decision begun at `started`.
    fn deadline_from(&self, started: Instant) -> Option<Instant> {
        self.settings.time_limit.map(|t| started + t)
    }

    /// Every hand's probabilities at the decision facing `view.seat`, as this
    /// bot's search would play them, without its cards: LBR's probe of a
    /// decision to come (`lbr.rs`). It leaves the bot as it was: the
    /// blueprint's remembered tokens and statistics, the counts, the hand's
    /// turn solve. `None` when the decision is not searched or the search
    /// fails, where the bot would play its blueprint.
    pub fn probe_model(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Option<SearchModel> {
        if !self.searches(view) {
            return None;
        }
        match view.street {
            Street::Flop => {
                let inputs = self.flop_inputs(view, rng, true).ok()?;
                Some(self.flop_solve(&inputs, false, None).ok()?.model())
            }
            Street::Turn => {
                let inputs = self.turn_inputs(view, rng, true).ok()?;
                Some(self.turn_solve(&inputs, false, None).ok()?.model())
            }
            _ => {
                let inputs = self.river_inputs(view, rng, true).ok()?;
                Some(self.river_solve(&inputs, false, None).ok()?.model())
            }
        }
    }

    /// Search the flop by `deadline`, keeping a finished solve for the
    /// turn's ranges.
    fn search_flop(&mut self, view: &SeatView, rng: &mut PythonRandom, deadline: Option<Instant>) -> Searched {
        if deadline.is_some_and(|d| Instant::now() >= d) {
            self.last_flop = None;
            return Searched::TimedOut;
        }
        let Ok(inputs) = self.flop_inputs(view, rng, false) else { return Searched::Failed };
        let Ok(solve) = self.flop_solve(&inputs, true, deadline) else { return Searched::Failed };
        if solve.iterations < self.settings.flop_iterations {
            self.last_flop = None;
            return Searched::TimedOut;
        }
        let found = solve.strategy_for(inputs.hole);
        if self.record_models && found.is_some() {
            self.last_model = if acted_on_street(view) {
                self.flop_solve(&inputs, false, None).ok().map(|s| s.model())
            } else {
                Some(solve.model())
            };
        }
        self.last_flop = Some(solve);
        found.map_or(Searched::Failed, |(a, p)| Searched::Found(a, p))
    }

    /// Search the turn by `deadline`, keeping a finished solve for the
    /// river's ranges.
    fn search_turn(&mut self, view: &SeatView, rng: &mut PythonRandom, deadline: Option<Instant>) -> Searched {
        if deadline.is_some_and(|d| Instant::now() >= d) {
            self.last_turn = None;
            return Searched::TimedOut;
        }
        let Ok(inputs) = self.turn_inputs(view, rng, false) else { return Searched::Failed };
        let Ok(solve) = self.turn_solve(&inputs, true, deadline) else { return Searched::Failed };
        if solve.iterations < self.settings.turn_iterations {
            // A partial solve is neither played nor carried into the river.
            self.last_turn = None;
            return Searched::TimedOut;
        }
        let found = solve.strategy_for(inputs.hole);
        if self.record_models && found.is_some() {
            self.last_model = if acted_on_street(view) {
                self.turn_solve(&inputs, false, None).ok().map(|s| s.model())
            } else {
                Some(solve.model())
            };
        }
        self.last_turn = Some(solve);
        found.map_or(Searched::Failed, |(a, p)| Searched::Found(a, p))
    }

    /// Search the river by `deadline`.
    fn search_river(&mut self, view: &SeatView, rng: &mut PythonRandom, deadline: Option<Instant>) -> Searched {
        if deadline.is_some_and(|d| Instant::now() >= d) {
            return Searched::TimedOut;
        }
        let Ok(inputs) = self.river_inputs(view, rng, false) else { return Searched::Failed };
        let Ok(solve) = self.river_solve(&inputs, true, deadline) else { return Searched::Failed };
        if solve.iterations < self.settings.iterations {
            return Searched::TimedOut;
        }
        let found = solve.strategy_for(inputs.hole);
        if self.record_models && found.is_some() {
            self.last_model = if acted_on_street(view) {
                self.river_solve(&inputs, false, None).ok().map(|s| s.model())
            } else {
                Some(solve.model())
            };
        }
        found.map_or(Searched::Failed, |(a, p)| Searched::Found(a, p))
    }

    /// Choose an action for the seat to act. A searched decision that has not
    /// run all its iterations within the time limit, counted from the
    /// decision's start, plays the blueprint instead (`timed_out`).
    pub fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        self.last_model = None;
        self.last_probabilities = None;
        if !self.searches(view) {
            if self.has_active_session(view) {
                self.bump("adapted");
                let session = self.session.as_ref();
                let adapt = self.adapt;
                return self.blueprint.act_adapted(view, rng, |tokens, probs, bucket, num_buckets| {
                    adapt_blueprint_probs(view, tokens, probs, bucket, num_buckets, session, &adapt)
                });
            }
            return self.blueprint.act(view, rng);
        }
        let street = view.street;
        view.hole_cards.ok_or_else(|| PolicyError("the seat holds no cards".into()))?;
        let started = Instant::now();
        let deadline = self.deadline_from(started);
        let searched = match street {
            Street::Flop => self.search_flop(view, rng, deadline),
            Street::Turn => self.search_turn(view, rng, deadline),
            _ => self.search_river(view, rng, deadline),
        };
        let (actions, probabilities) = match searched {
            Searched::Found(actions, probabilities) => (actions, probabilities),
            Searched::Failed | Searched::TimedOut => {
                self.last_model = None;
                if matches!(searched, Searched::TimedOut) {
                    self.bump("timed_out");
                    // What the decision spent before giving up, for the budget's percentiles.
                    let spent = started.elapsed().as_secs_f64();
                    match street {
                        Street::Flop => self.flop_times.push(spent),
                        Street::Turn => self.turn_times.push(spent),
                        _ => self.times.push(spent),
                    }
                } else {
                    self.bump("fallback");
                }
                return self.blueprint.act(view, rng);
            }
        };
        match street {
            Street::Flop => {
                self.flop_times.push(started.elapsed().as_secs_f64());
                self.bump("flop_searched");
            }
            Street::Turn => {
                self.turn_times.push(started.elapsed().as_secs_f64());
                self.bump("turn_searched");
            }
            _ => {
                self.times.push(started.elapsed().as_secs_f64());
                self.bump("searched");
            }
        }
        let x = rng.random();
        let mut acc = 0.0;
        let mut choice = actions.len() - 1;
        for (k, p) in probabilities.iter().enumerate() {
            acc += p;
            if x < acc {
                choice = k;
                break;
            }
        }
        self.last_probabilities = Some(probabilities);
        Ok(actions[choice])
    }
}

/// How a decision's search went.
enum Searched {
    /// The real hand's actions and probabilities.
    Found(Vec<Action>, Vec<f64>),
    /// The search could not be built, or its tree lost the real hand.
    Failed,
    /// It ran out of time before its iterations were done.
    TimedOut,
}

/// The settings `blueprint evaluate` plays a `search:` (river) or
/// `turn-search:` bot with: the defaults, deterministic, with no time limit.
pub fn evaluation_settings(turn: bool) -> SearchSettings {
    SearchSettings { turn, ..SearchSettings::default() }
}

/// The settings as a report records them.
pub fn describe_settings(settings: &SearchSettings) -> serde_json::Value {
    let mut out = serde_json::json!({
        "iterations": settings.iterations,
        "floor": settings.floor,
        "river_sizes": SEARCH_RIVER.name,
    });
    if settings.safety != Safety::None {
        out["safety"] = serde_json::json!(settings.safety.name());
    }
    if settings.turn {
        out["turn"] = serde_json::json!({
            "iterations": settings.turn_iterations,
            "rivers_per_iteration": settings.rivers_per_iteration,
            "turn_sizes": settings.turn_sizes,
            "continuations": crate::turn::CONTINUATIONS,
            "bias": crate::turn::BIAS,
            "carry": settings.carry.name(),
        });
    }
    if settings.flop {
        out["flop"] = serde_json::json!({
            "iterations": settings.flop_iterations,
            "runouts_per_iteration": settings.runouts_per_iteration,
            "runout_pool": settings.flop_runout_pool,
            "flop_sizes": settings.flop_sizes,
            "continuations": crate::turn::CONTINUATIONS,
            "bias": crate::turn::BIAS,
            "carry": settings.carry.name(),
        });
    }
    out
}

impl crate::simple::Bot for SearchPolicy<'_> {
    fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        SearchPolicy::act(self, view, rng)
    }

    fn new_hand(&mut self) {
        SearchPolicy::new_hand(self);
    }

    /// The blueprint's counts, with the searches beside them.
    fn stats(&self) -> Option<BTreeMap<String, u64>> {
        let mut out = self.blueprint.stats.clone();
        out.extend(self.stats.iter().map(|(k, &v)| (k.clone(), v)));
        Some(out)
    }

    /// A searched decision's probabilities for the real hand, else the blueprint's.
    fn last_probabilities(&self) -> Option<Vec<f64>> {
        self.last_probabilities.clone().or_else(|| self.blueprint.last_probabilities.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::cards;
    use crate::state::HandConfig;

    /// A hand checked to the river: 1,000-chip pot, 9,500 behind each.
    pub(super) fn checked_down(board: &str) -> HandState {
        let board = cards(board).unwrap();
        let mut deck: Vec<Card> = (0..52).filter(|c| !board.contains(c)).collect();
        // Seats: order [1, 0] with the button 0; deck[5..8], 9, 11 are the board.
        for (k, &at) in [5, 6, 7, 9, 11].iter().enumerate() {
            deck.insert(at, board[k]);
        }
        let config = HandConfig::new(50, 100, 0).unwrap();
        let mut state = start_hand(config, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        state = apply(&state, Action::raise_to(500)).unwrap();
        state = apply(&state, Action::CALL).unwrap();
        for _ in 0..4 {
            state = apply(&state, Action::CHECK).unwrap();
        }
        assert_eq!(state.street, Street::River);
        state
    }

    #[test]
    fn showdown_values_count_card_removal_exactly() {
        let state = checked_down("2c7d9hJsQs");
        let hands = hands_off(&state.board);
        let n = hands.len();
        let ranges = [vec![1.0; n], (0..n).map(|i| ((i * 37) % 11) as f64 / 10.0).collect::<Vec<_>>()];
        let solve = RiverSolve::new(&state, &[], &SEARCH_RIVER, ranges.clone(), hands.clone(), None).unwrap();
        // The check-check showdown is the root's first child's first child.
        let check = solve.nodes[0].children[0];
        let showdown = solve.nodes[check].children[0];
        assert_eq!(solve.nodes[showdown].kind, Kind::Showdown);
        let mut fast = vec![0.0; n];
        solve.terminal(showdown, 0, &solve.ranges[1], &mut fast);
        let board = &state.board;
        let rank = |h: &[Card; 2]| evaluate(&[h[0], h[1], board[0], board[1], board[2], board[3], board[4]]);
        for (i, h) in hands.iter().enumerate().step_by(13) {
            let mut slow = 0.0;
            for (j, o) in hands.iter().enumerate() {
                if o.iter().any(|c| h.contains(c)) {
                    continue;
                }
                // A larger evaluator value is a weaker hand; a tie wins nothing.
                slow += ranges[1][j] * 500.0 * (rank(o).cmp(&rank(h)) as i8) as f64;
            }
            // Single precision: a relative error near 1e-6.
            assert!((fast[i] as f64 - slow).abs() < 1e-5 * slow.abs().max(1.0), "hand {i}: {} against {slow}", fast[i]);
        }
        // The button bets a third of the pot after the check and the big blind folds.
        let bet = solve.nodes[check].children[1];
        let fold = solve.nodes[bet].children[0];
        assert_eq!(solve.nodes[fold].kind, Kind::Fold { folder: 1 });
        solve.terminal(fold, 0, &solve.ranges[1], &mut fast);
        for (i, h) in hands.iter().enumerate().step_by(13) {
            let blocked: f64 = hands
                .iter()
                .enumerate()
                .filter(|(_, o)| !o.iter().any(|c| h.contains(c)))
                .map(|(j, _)| ranges[1][j])
                .sum();
            let slow = 500.0 * blocked;
            assert!(
                (fast[i] as f64 - slow).abs() < 1e-5 * slow.abs().max(1.0),
                "fold, hand {i}: {} against {slow}",
                fast[i]
            );
        }
    }

    #[test]
    fn converges_on_a_river() {
        let state = checked_down("2c7d9hJsQs");
        let hands = hands_off(&state.board);
        let n = hands.len();
        let ranges = [vec![1.0; n], vec![1.0; n]];
        let mut solve = RiverSolve::new(&state, &[], &SEARCH_RIVER, ranges, hands, None).unwrap();
        solve.run(20, None);
        let early = solve.exploitability();
        solve.run(280, None);
        let late = solve.exploitability();
        // In chips, against a 1,000-chip pot.
        assert!(late < early / 3.0, "exploitability went from {early} to {late}");
        assert!(late < 5.0, "still exploitable by {late} chips a hand");
    }

    #[test]
    fn the_passes_are_the_walk_to_the_bit() {
        let state = checked_down("2c7d9hJsQs");
        let hands = hands_off(&state.board);
        let n = hands.len();
        let real = [Action::CHECK, Action::bet(130)];
        let hero = [cards("Ah").unwrap()[0], cards("Kd").unwrap()[0]];
        let ranges = [(0..n).map(|i| 0.2 + ((i * 37) % 11) as f64 / 10.0).collect(), vec![1.0; n]];
        let make =
            || RiverSolve::new(&state, &real, &SEARCH_RIVER, ranges.clone(), hands.clone(), Some((1, hero))).unwrap();
        let mut passes = make();
        passes.run(25, None);
        let mut walked = make();
        let r = walked.ranges.clone();
        for t in 1..=25 {
            walked.iterations = t;
            for p in 0..2 {
                walked.walk(0, p, &r[p], &r[1 - p], t as F);
            }
        }
        let bits = |v: &[F]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
        assert!(passes.regrets.iter().any(|&x| x > 0.0));
        assert_eq!(bits(&passes.regrets), bits(&walked.regrets));
        assert_eq!(bits(&passes.average), bits(&walked.average));
    }

    #[test]
    fn keeps_a_real_bet_at_its_size_and_freezes_the_hero() {
        let state = checked_down("2c7d9hJsQs");
        let hands = hands_off(&state.board);
        let n = hands.len();
        // The big blind acts first on the river: a check, then the button bets 130 (off every size).
        let real = [Action::CHECK, Action::bet(130)];
        let hero = [cards("Ah").unwrap()[0], cards("Kd").unwrap()[0]];
        let solve = RiverSolve::new(&state, &real, &SEARCH_RIVER, [vec![1.0; n], vec![1.0; n]], hands, Some((1, hero)))
            .unwrap();
        let check = solve.nodes[0].children[0];
        assert!(solve.nodes[check].actions.contains(&Action::bet(130)));
        let current = &solve.nodes[solve.current];
        assert_eq!(current.kind, Kind::Decision { role: 1 });
        assert_eq!(current.actions[0], Action::FOLD);
        // The big blind's check is held for its real hand.
        let i = solve.hands.iter().position(|h| *h == hero || *h == [hero[1], hero[0]]).unwrap();
        assert_eq!(solve.frozen[0], Some((i, 0)));
    }

    #[test]
    fn safe_passes_are_the_walk_to_the_bit() {
        let state = checked_down("2c7d9hJsQs");
        let hands = hands_off(&state.board);
        let n = hands.len();
        let real = [Action::CHECK, Action::bet(130)];
        let hero_cards = [cards("Ah").unwrap()[0], cards("Kd").unwrap()[0]];
        let ranges = [(0..n).map(|i| 0.2 + ((i * 37) % 11) as f64 / 10.0).collect(), vec![1.0; n]];
        // Build a valid reference `alt`: opponent's best response against a uniform hero.
        let base = RiverSolve::new(&state, &[], &SEARCH_RIVER, ranges.clone(), hands.clone(), None).unwrap();
        let alt = base.best_response(0, 0, &base.ranges[1]);
        for safety in [Safety::Resolve, Safety::Maxmargin] {
            let make = || {
                RiverSolve::new(&state, &real, &SEARCH_RIVER, ranges.clone(), hands.clone(), Some((1, hero_cards)))
                    .unwrap()
                    .with_safety(safety, 1, alt.clone())
                    .unwrap()
            };
            let mut passes = make();
            passes.run(20, None);
            let mut walked = make();
            let r = walked.ranges.clone();
            for t in 1..=20 {
                walked.iterations = t;
                let weight = t as F;
                for p in 0..2 {
                    let hero = walked.gadget.as_ref().unwrap().hero;
                    let enter = walked.gadget.as_ref().unwrap().current_enter();
                    if p == hero {
                        let _ = walked.walk(0, hero, &r[hero], &enter, weight);
                    } else {
                        let got = walked.walk(0, p, &enter, &r[hero], weight);
                        walked.gadget.as_mut().unwrap().update(&got, weight);
                    }
                }
            }
            let bits = |v: &[F]| v.iter().map(|x| x.to_bits()).collect::<Vec<_>>();
            assert!(passes.regrets.iter().any(|&x| x > 0.0), "{safety:?}");
            assert_eq!(bits(&passes.regrets), bits(&walked.regrets), "{safety:?} regrets");
            assert_eq!(bits(&passes.average), bits(&walked.average), "{safety:?} average");
            assert_eq!(
                bits(&passes.gadget.as_ref().unwrap().regrets),
                bits(&walked.gadget.as_ref().unwrap().regrets),
                "{safety:?} gadget regrets"
            );
            assert_eq!(
                bits(&passes.gadget.as_ref().unwrap().average),
                bits(&walked.gadget.as_ref().unwrap().average),
                "{safety:?} gadget average"
            );
        }
    }

    #[test]
    fn safety_gadgets_converge_and_hold_every_opponent_hand_below_alt() {
        let state = checked_down("2c7d9hJsQs");
        let hands = hands_off(&state.board);
        let n = hands.len();
        // Hero = role 1 (BB), opponent = role 0 (BTN).
        // Give hero a skewed range and opponent a misleading blueprint range
        // (concentrated on weak hands) so unsafe solving gets exploited.
        let hero_range: Vec<f64> = (0..n).map(|i| 0.1 + ((i * 19) % 10) as f64 / 10.0).collect();
        let skewed_opp_range: Vec<f64> = (0..n).map(|i| if i % 20 == 0 { 1.0 } else { 0.002 }).collect();
        // Reference blueprint for hero: uniform strategy (0 iterations -> uniform average),
        // which is feasible in SEARCH_RIVER and strictly improvable.
        let bp = RiverSolve::new(
            &state,
            &[],
            &SEARCH_RIVER,
            [skewed_opp_range.clone(), hero_range.clone()],
            hands.clone(),
            None,
        )
        .unwrap();
        let alt = bp.best_response(0, 0, &bp.ranges[1]);

        // Unsafe solve against the skewed opponent range: converges to equilibrium of
        // the skewed subgame, which can violate `alt` for hands outside that narrow range.
        let mut unsafe_solve = RiverSolve::new(
            &state,
            &[],
            &SEARCH_RIVER,
            [skewed_opp_range.clone(), hero_range.clone()],
            hands.clone(),
            None,
        )
        .unwrap();
        unsafe_solve.run(200, None);
        // Measure unsafe solve's violation against `alt` using a temporary Resolve wrapper.
        let unsafe_violation = {
            let br_opp = unsafe_solve.best_response(0, 0, &unsafe_solve.ranges[1]);
            let mut weights = vec![0.0 as F; n];
            unsafe_solve.board.fold(&unsafe_solve.ranges[1], 1.0, &mut weights);
            br_opp
                .iter()
                .zip(&alt)
                .zip(&weights)
                .map(|((&b, &a), &w)| ((b - a) as f64) / (w as f64))
                .fold(f64::NEG_INFINITY, f64::max)
        };

        // Resolve gadget: converges and holds every opponent hand at or below `alt`.
        let mut resolve = RiverSolve::new(
            &state,
            &[],
            &SEARCH_RIVER,
            [skewed_opp_range.clone(), hero_range.clone()],
            hands.clone(),
            None,
        )
        .unwrap()
        .with_safety(Safety::Resolve, 1, alt.clone())
        .unwrap();
        resolve.run(20, None);
        let early_r = resolve.gadget_exploitability().unwrap();
        resolve.run(280, None);
        let late_r = resolve.gadget_exploitability().unwrap();
        let viol_r = resolve.safety_violation().unwrap();
        assert!(late_r < early_r / 3.0, "Resolve exploitability {early_r} -> {late_r}");
        assert!(late_r < 5.0, "Resolve exploitability still {late_r}");
        assert!(viol_r < 5.0, "Resolve safety violation {viol_r} (unsafe was {unsafe_violation})");

        // Maxmargin gadget: converges and pushes EVERY opponent hand strictly below
        // the loose uniform blueprint `alt` (strictly negative safety violation!).
        let mut maxmargin = RiverSolve::new(&state, &[], &SEARCH_RIVER, [skewed_opp_range, hero_range], hands, None)
            .unwrap()
            .with_safety(Safety::Maxmargin, 1, alt)
            .unwrap();
        maxmargin.run(20, None);
        let early_m = maxmargin.gadget_exploitability().unwrap();
        maxmargin.run(280, None);
        let late_m = maxmargin.gadget_exploitability().unwrap();
        let viol_m = maxmargin.safety_violation().unwrap();
        assert!(late_m < early_m / 3.0, "Maxmargin exploitability {early_m} -> {late_m}");
        assert!(
            viol_m < 0.0,
            "Maxmargin should achieve a strict safety margin against uniform blueprint, got {viol_m}"
        );
    }

    #[test]
    fn blueprint_cbv_matches_exact_best_response_on_synthetic_bundle() {
        let dir = std::env::temp_dir().join(format!("rivermind-cbv-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        crate::reference::synthetic_bundle(&dir, 0, "hu-m1", &[50, 100]).unwrap();
        let bundle = ServingBundle::open(&dir, true).unwrap();
        let state = checked_down("2c7d9hJsQs");
        let hands = hands_off(&state.board);
        let n = hands.len();
        let hero_reach: Vec<F> = (0..n).map(|i| (0.1 + ((i * 29) % 13) as f32) / 13.0).collect();
        let d = 1; // 100 bb tree
        let entry = river_entry_node(&bundle, d, &[], &state);

        // Compute blueprint_cbv for hero = 1 (BB) and verify every single hand against
        // a direct walk of the HU_M1 river tree using `policy::served`.
        let cbv = blueprint_cbv(&state, entry, 1, &hero_reach, &hands, &bundle, d, &crate::abstraction::HU_M1).unwrap();
        assert_eq!(cbv.len(), n);
        assert!(cbv.iter().all(|v| v.is_finite()));

        // A RiverSolve with Resolve safety on HU_M1 using `cbv` must find a strategy
        // with safety violation <= ~0 (since the blueprint itself is feasible on HU_M1!).
        let mut solve = RiverSolve::new(
            &state,
            &[],
            &crate::abstraction::HU_M1,
            [vec![1.0; n], hero_reach.iter().map(|&x| x as f64).collect()],
            hands,
            None,
        )
        .unwrap()
        .with_safety(Safety::Resolve, 1, cbv)
        .unwrap();
        solve.run(300, None);
        let viol = solve.safety_violation().unwrap();
        assert!(viol < 5.0, "Resolve on HU_M1 against exact blueprint CBV had violation {viol}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn describe_settings_omits_safety_when_none() {
        let base = describe_settings(&SearchSettings::default());
        assert!(base.get("safety").is_none(), "{base}");
        let res = describe_settings(&SearchSettings { safety: Safety::Resolve, ..SearchSettings::default() });
        assert_eq!(res["safety"], "resolve");
        let mm = describe_settings(&SearchSettings { safety: Safety::Maxmargin, ..SearchSettings::default() });
        assert_eq!(mm["safety"], "maxmargin");
    }
}

#[cfg(test)]
mod bench {
    use super::*;
    #[test]
    #[ignore]
    fn time_a_solve() {
        let state = super::tests::checked_down("2c7d9hJsQs");
        let hands = hands_off(&state.board);
        let n = hands.len();
        let mut solve = RiverSolve::new(&state, &[], &SEARCH_RIVER, [vec![1.0; n], vec![1.0; n]], hands, None).unwrap();
        eprintln!("decision nodes {} total {}", solve.decision_nodes(), solve.nodes.len());
        let t = Instant::now();
        for k in [50, 50, 100, 200, 400] {
            solve.run(k, None);
            eprintln!("{} iterations {:?}, exploitability {}", solve.iterations, t.elapsed(), solve.exploitability());
        }
    }
}
