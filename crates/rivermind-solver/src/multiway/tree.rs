//! Three-player postflop game tree with unequal per-seat stacks, side pots, and cash rake.
//!
//! Seats are indexed `0, 1, 2` in postflop action order (`0` acts first on every street,
//! `2` acts last). When one seat folds and two remain, the hand continues heads-up inside
//! the same tree while the folded seat's reach remains frozen for exact card removal.
//! Unequal stacks produce exact main-pot and side-pot layers with uncalled excess
//! returned un-raked.

use serde::{Deserialize, Serialize};

use crate::cards::Card;
use crate::config::{PlayerSizings, Rake, Sizings, Street};
use crate::tree::ActionLabel;

/// Fixed player count for the experimental three-player postflop solver.
pub const NUM_PLAYERS: usize = 3;

/// Mandatory disclosure banner for every three-player solver preflight, report, and UI readout.
pub const EXPERIMENTAL_NOTICE: &str = "Experimental 3-player general-sum postflop solver: \
equilibria in 3+ player games are non-unique and per-seat best-response gains (NashConv) \
do not guarantee a minimum EV against deviating or coordinated opponents.";

const EPS: f64 = 1e-7;

/// Complete configuration for an experimental three-player postflop solve.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiwayConfig {
    /// Board cards (`"Qs Jh 2h 8c 4d"` for river, 4 cards for turn, 3 cards for flop).
    pub board: String,
    /// Ranges in postflop action order (`[seat 0 (OOP), seat 1 (MID), seat 2 (IP)]`).
    pub ranges: [String; NUM_PLAYERS],
    /// Human-readable seat labels (default `["OOP", "MID", "IP"]`).
    #[serde(default = "default_seat_names")]
    pub seat_names: [String; NUM_PLAYERS],
    /// Chips already in the pot at the start of this street.
    pub starting_pot: f64,
    /// Remaining stack behind for each seat at the start of this street.
    pub stacks: [f64; NUM_PLAYERS],
    /// Snap bets/raises at or above this percentage of a seat's remaining stack to all-in.
    #[serde(default = "default_allin_threshold")]
    pub allin_threshold: f64,
    /// Maximum number of raises per street (`0` disables raising, leaving bet/call/fold).
    #[serde(default = "default_raise_cap")]
    pub raise_cap: u32,
    /// Optional cash-game rake (`percent` in `0..100`, `cap` in chips).
    #[serde(default)]
    pub rake: Rake,
    /// Per-seat bet/raise menus across flop, turn, and river.
    #[serde(default = "default_sizings")]
    pub sizings: [PlayerSizings; NUM_PLAYERS],
    /// Maximum CFR iterations.
    #[serde(default = "default_max_iterations")]
    pub max_iterations: u64,
    /// Early-stop threshold on `max_p(seat_gain[p])` as a percentage of `starting_pot`.
    #[serde(default = "default_target_max_gap_pct")]
    pub target_max_gap_pct: f64,
    /// DCFR positive-regret discount exponent (`alpha`, default `1.5`).
    #[serde(default = "default_alpha")]
    pub alpha: f64,
    /// DCFR negative-regret discount exponent (`beta`, default `0.0`).
    #[serde(default = "default_beta")]
    pub beta: f64,
    /// DCFR strategy-sum discount exponent (`gamma`, default `2.0`).
    #[serde(default = "default_gamma")]
    pub gamma: f64,
    /// Optional hard node budget enforced during tree construction and preflight.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_nodes: Option<usize>,
}

fn default_seat_names() -> [String; NUM_PLAYERS] {
    ["OOP".to_string(), "MID".to_string(), "IP".to_string()]
}

fn default_allin_threshold() -> f64 {
    67.0
}

fn default_raise_cap() -> u32 {
    2
}

fn default_sizings() -> [PlayerSizings; NUM_PLAYERS] {
    std::array::from_fn(|_| PlayerSizings::default())
}

fn default_max_iterations() -> u64 {
    500
}

fn default_target_max_gap_pct() -> f64 {
    1.0
}

fn default_alpha() -> f64 {
    1.5
}

fn default_beta() -> f64 {
    0.0
}

fn default_gamma() -> f64 {
    2.0
}

impl Default for MultiwayConfig {
    fn default() -> Self {
        Self {
            board: String::new(),
            ranges: [String::new(), String::new(), String::new()],
            seat_names: default_seat_names(),
            starting_pot: 10.0,
            stacks: [50.0, 50.0, 50.0],
            allin_threshold: default_allin_threshold(),
            raise_cap: default_raise_cap(),
            rake: Rake::default(),
            sizings: default_sizings(),
            max_iterations: default_max_iterations(),
            target_max_gap_pct: default_target_max_gap_pct(),
            alpha: default_alpha(),
            beta: default_beta(),
            gamma: default_gamma(),
            max_nodes: None,
        }
    }
}

impl MultiwayConfig {
    /// Validate board card count, stacks, pot, rake, and sizing menus.
    pub fn validate(&self) -> Result<(), String> {
        let board = crate::cards::parse_cards(&self.board)?;
        Street::from_board_len(board.len())?;
        if !(self.starting_pot.is_finite() && self.starting_pot > 0.0) {
            return Err("starting_pot must be a positive finite number".into());
        }
        for (p, &s) in self.stacks.iter().enumerate() {
            if !(s.is_finite() && s > 0.0) {
                return Err(format!("stacks[{p}] must be a positive finite number"));
            }
        }
        if !(self.allin_threshold.is_finite() && (0.0..=100.0).contains(&self.allin_threshold)) {
            return Err("allin_threshold must be in [0, 100]".into());
        }
        if !(self.rake.percent.is_finite() && (0.0..100.0).contains(&self.rake.percent)) {
            return Err("rake.percent must be in [0, 100)".into());
        }
        if !(self.rake.cap.is_finite() && self.rake.cap >= 0.0) {
            return Err("rake.cap must be >= 0".into());
        }
        if !(self.alpha.is_finite() && self.beta.is_finite() && self.gamma.is_finite()) {
            return Err("DCFR parameters alpha, beta, gamma must be finite".into());
        }
        if !(self.target_max_gap_pct.is_finite() && self.target_max_gap_pct >= 0.0) {
            return Err("target_max_gap_pct must be >= 0".into());
        }
        for (p, r) in self.ranges.iter().enumerate() {
            if r.trim().is_empty() {
                return Err(format!("ranges[{p}] must not be empty"));
            }
            crate::range::Range::parse(r).map_err(|e| format!("ranges[{p}]: {e}"))?;
        }
        for (p, ps) in self.sizings.iter().enumerate() {
            for (st_name, st) in [("flop", &ps.flop), ("turn", &ps.turn), ("river", &ps.river)] {
                validate_sizings(&st.bet, &format!("sizings[{p}].{st_name}.bet"))?;
                validate_sizings(&st.raise, &format!("sizings[{p}].{st_name}.raise"))?;
            }
        }
        Ok(())
    }

    /// Parse the board and return `(cards, starting_street)`.
    pub fn parse_board(&self) -> Result<(Vec<Card>, Street), String> {
        let cards = crate::cards::parse_cards(&self.board)?;
        let street = Street::from_board_len(cards.len())?;
        Ok((cards, street))
    }
}

fn validate_sizings(s: &Sizings, label: &str) -> Result<(), String> {
    for &p in &s.percents {
        if !(p.is_finite() && p > 0.0) {
            return Err(format!("{label}: sizing percent {p} must be > 0"));
        }
    }
    Ok(())
}

/// One legal action edge leaving a three-player decision node.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MultiwayAction {
    /// Display and semantic action label.
    pub label: ActionLabel,
    /// Target street commitment for `Call` / `Bet` / `Raise` / `AllIn` (`0.0` for `Fold`/`Check`).
    pub to_amount: f64,
    /// Child node index in [`MultiwayTree::nodes`].
    pub child: u32,
}

/// Terminal outcome classification for a three-player leaf node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MultiwayTerminalKind {
    /// Two seats folded; `winner` is the sole remaining live seat (`0`, `1`, or `2`).
    Fold {
        /// Sole remaining live seat.
        winner: u8,
    },
    /// River showdown (or all-in runout) between the two or three seats set in `live`.
    Showdown,
}

/// Kind-specific payload of a node in [`MultiwayTree`].
#[derive(Debug, Clone)]
pub enum MultiwayNodeKind {
    /// Decision node for `player` (`0..3`).
    Decision {
        /// Acting seat index (`0`, `1`, or `2`).
        player: u8,
        /// Legal actions leaving this node.
        actions: Vec<MultiwayAction>,
        /// Offset in `player`'s flat `regrets`/`strat_sum` storage (in elements = `actions * combos`).
        data_offset: u64,
    },
    /// Chance node dealing a turn or river card.
    Chance {
        /// Next street entered after dealing the card.
        next_street: Street,
        /// `(dealt_card, child_node_index)` sorted by ascending card index.
        children: Vec<(Card, u32)>,
    },
    /// Leaf terminal node.
    Terminal(MultiwayTerminalKind),
}

/// One node in a three-player postflop game tree.
#[derive(Debug, Clone)]
pub struct MultiwayNode {
    /// Street at this node (for chance nodes, the street prior to the dealt card).
    pub street: Street,
    /// Bitmask of seats still live in the hand (`bit p = 1 << p`).
    pub live: u8,
    /// Total chips contributed by each seat, including `starting_pot / 3` root share.
    pub put: [f64; NUM_PLAYERS],
    /// Kind-specific payload.
    pub kind: MultiwayNodeKind,
}

/// Breakdown of nodes in a [`MultiwayTree`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MultiwayNodeCounts {
    /// Total nodes in the tree.
    pub total: usize,
    /// Decision nodes.
    pub decision: usize,
    /// Chance nodes.
    pub chance: usize,
    /// Fold terminals.
    pub fold: usize,
    /// Showdown terminals.
    pub showdown: usize,
}

/// Deterministic three-player postflop game tree.
#[derive(Debug, Clone)]
pub struct MultiwayTree {
    /// Root street of the solve.
    pub root_street: Street,
    /// Starting pot at the root.
    pub starting_pot: f64,
    /// Initial stacks behind per seat.
    pub stacks: [f64; NUM_PLAYERS],
    /// Cash-game rake configuration.
    pub rake: Rake,
    /// Arena of nodes (`0` is always the root).
    pub nodes: Vec<MultiwayNode>,
    /// Total `(actions × combos)` elements per seat across all its decision nodes.
    pub data_size: [u64; NUM_PLAYERS],
    /// Node count breakdown.
    pub counts: MultiwayNodeCounts,
}

impl MultiwayTree {
    /// Build a deterministic three-player tree from `cfg`, root `board`, and per-seat live combo counts.
    pub fn build(cfg: &MultiwayConfig, board: &[Card], num_hands: [usize; NUM_PLAYERS]) -> Result<Self, String> {
        let root_street = Street::from_board_len(board.len())?;
        let mut board_mask = 0u64;
        for &c in board {
            board_mask |= 1u64 << c;
        }
        let share = cfg.starting_pot / NUM_PLAYERS as f64;
        let mut builder = TreeBuilder {
            cfg,
            board_mask,
            num_hands: num_hands.map(|n| n as u64),
            nodes: Vec::new(),
            data_size: [0; NUM_PLAYERS],
            counts: MultiwayNodeCounts::default(),
        };
        let root_state = BuildState {
            street: root_street,
            to_act: 0,
            put: [share; NUM_PLAYERS],
            street_bet: [0.0; NUM_PLAYERS],
            last_increment: 0.0,
            num_raises: 0,
            acted: [false; NUM_PLAYERS],
            live: 0b111,
            allin: 0,
            dealt_mask: 0,
        };
        builder.build_decision(root_state)?;
        Ok(Self {
            root_street,
            starting_pot: cfg.starting_pot,
            stacks: cfg.stacks,
            rake: cfg.rake,
            nodes: builder.nodes,
            data_size: builder.data_size,
            counts: builder.counts,
        })
    }

    /// Root node index (always `0`).
    #[inline]
    pub fn root(&self) -> u32 {
        0
    }

    /// Approximate heap memory occupied by the tree nodes and edge vectors, in bytes.
    pub fn approx_bytes(&self) -> u64 {
        let mut bytes = (self.nodes.len() * std::mem::size_of::<MultiwayNode>()) as u64;
        for n in &self.nodes {
            match &n.kind {
                MultiwayNodeKind::Decision { actions, .. } => {
                    bytes += (actions.len() * std::mem::size_of::<MultiwayAction>()) as u64;
                }
                MultiwayNodeKind::Chance { children, .. } => {
                    bytes += (children.len() * std::mem::size_of::<(Card, u32)>()) as u64;
                }
                MultiwayNodeKind::Terminal(_) => {}
            }
        }
        bytes
    }
}

/// One resolved main-pot or side-pot layer at a terminal node.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SidePotLayer {
    /// Post-rake chips awarded from this layer (or returned un-raked if `is_uncalled_return`).
    pub net_amount: f64,
    /// Bitmask of live seats eligible to win this layer.
    pub contenders: u8,
    /// `true` when only a single player contributed to this slice (uncalled excess returned un-raked).
    pub is_uncalled_return: bool,
}

/// Return the other two seat indices `(q, r)` in ascending order (`q < r`).
#[inline]
pub const fn other_seats(p: usize) -> (usize, usize) {
    match p {
        0 => (1, 2),
        1 => (0, 2),
        _ => (0, 1),
    }
}

/// Resolve total contributions `put` and `live` mask into exact main-pot and side-pot layers,
/// returning uncalled single-payer excess un-raked and applying proportional rake across
/// contested layers (capped at `rake.cap`).
pub fn resolve_side_pots(put: [f64; NUM_PLAYERS], live: u8, rake: Rake) -> (Vec<SidePotLayer>, f64) {
    let mut levels: Vec<f64> = put.to_vec();
    levels.sort_by(f64::total_cmp);
    levels.dedup_by(|a, b| (*a - *b).abs() < EPS);

    let mut raw_layers: Vec<(f64, u8, bool)> = Vec::with_capacity(NUM_PLAYERS);
    let mut prev = 0.0;
    for &lv in &levels {
        if lv <= prev + EPS {
            continue;
        }
        let mut payers = 0usize;
        let mut contenders = 0u8;
        for (i, &pi) in put.iter().enumerate() {
            if pi >= lv - EPS {
                payers += 1;
                if live & (1 << i) != 0 {
                    contenders |= 1 << i;
                }
            }
        }
        if payers == 0 {
            prev = lv;
            continue;
        }
        let amount = (lv - prev) * payers as f64;
        // Single-payer slice where nobody else matched this contribution is returned un-raked.
        let is_uncalled_return = payers == 1 && contenders.count_ones() <= 1;
        raw_layers.push((amount, contenders, is_uncalled_return));
        prev = lv;
    }

    let contested: f64 = raw_layers.iter().filter(|&&(_, _, uncalled)| !uncalled).map(|&(amt, _, _)| amt).sum();
    let mut rake_taken = (rake.percent / 100.0) * contested;
    if rake.cap > 0.0 {
        rake_taken = rake_taken.min(rake.cap);
    }
    let rake_frac = if contested > EPS { rake_taken / contested } else { 0.0 };

    let layers = raw_layers
        .into_iter()
        .map(|(amt, contenders, is_uncalled_return)| {
            let net_amount = if is_uncalled_return { amt } else { amt * (1.0 - rake_frac) };
            SidePotLayer { net_amount, contenders, is_uncalled_return }
        })
        .collect();
    (layers, rake_taken)
}

/// Net chip payoff table `pay[cq][cr]` for seat `p` at a terminal node, where `(q, r)` are
/// `other_seats(p)` and `cq, cr ∈ {0 = opponent weaker than p, 1 = tied with p, 2 = stronger than p}`.
///
/// Net payoffs are zero-centered against the start of the solve (`award - put[p]`), so for
/// every triple of hands `pay_0 + pay_1 + pay_2 == -rake_taken` (`0.0` when rake-free).
/// Folded seats' rows/columns are identical across `0..3`.
pub fn payoff_table(put: [f64; NUM_PLAYERS], live: u8, rake: Rake, p: usize) -> [[f64; 3]; 3] {
    let (layers, _rake_taken) = resolve_side_pots(put, live, rake);
    let (q, r) = other_seats(p);
    let mut table = [[0.0f64; 3]; 3];

    for (cq, row) in table.iter_mut().enumerate() {
        for (cr, cell) in row.iter_mut().enumerate() {
            let mut award = 0.0;
            for layer in &layers {
                if layer.contenders & (1 << p) == 0 {
                    continue;
                }
                let mut best = true;
                let mut winners = 1.0;
                for (opp, cmp_class) in [(q, cq), (r, cr)] {
                    if layer.contenders & (1 << opp) == 0 {
                        continue;
                    }
                    match cmp_class {
                        0 => {}
                        1 => winners += 1.0,
                        _ => best = false,
                    }
                }
                if best {
                    award += layer.net_amount / winners;
                }
            }
            *cell = award - put[p];
        }
    }
    table
}

#[derive(Clone)]
struct BuildState {
    street: Street,
    to_act: u8,
    put: [f64; NUM_PLAYERS],
    street_bet: [f64; NUM_PLAYERS],
    last_increment: f64,
    num_raises: u32,
    acted: [bool; NUM_PLAYERS],
    live: u8,
    allin: u8,
    dealt_mask: u64,
}

struct TreeBuilder<'a> {
    cfg: &'a MultiwayConfig,
    board_mask: u64,
    num_hands: [u64; NUM_PLAYERS],
    nodes: Vec<MultiwayNode>,
    data_size: [u64; NUM_PLAYERS],
    counts: MultiwayNodeCounts,
}

fn round_chips(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

impl<'a> TreeBuilder<'a> {
    fn check_budget(&self) -> Result<(), String> {
        if let Some(cap) = self.cfg.max_nodes {
            if self.nodes.len() >= cap {
                return Err(format!(
                    "3-way tree exceeded max_nodes budget ({cap}); reduce sizings, raise_cap, or street depth"
                ));
            }
        }
        Ok(())
    }

    fn root_share(&self) -> f64 {
        self.cfg.starting_pot / NUM_PLAYERS as f64
    }

    fn behind(&self, st: &BuildState, p: usize) -> f64 {
        (self.cfg.stacks[p] - (st.put[p] - self.root_share())).max(0.0)
    }

    fn can_act(st: &BuildState, p: usize) -> bool {
        (st.live & (1 << p) != 0) && (st.allin & (1 << p) == 0)
    }

    fn highest_bet(st: &BuildState) -> f64 {
        (0..NUM_PLAYERS).filter(|&i| st.live & (1 << i) != 0).map(|i| st.street_bet[i]).fold(0.0, f64::max)
    }

    fn legal_actions(&self, st: &BuildState) -> Vec<(ActionLabel, f64)> {
        let me = st.to_act as usize;
        let hi = Self::highest_bet(st);
        let facing = (hi - st.street_bet[me]).max(0.0);
        let behind = self.behind(st, me);
        let own_max = st.street_bet[me] + behind;

        let others_can_act = (0..NUM_PLAYERS).any(|i| i != me && Self::can_act(st, i));
        let max_cover = (0..NUM_PLAYERS)
            .filter(|&i| i != me && (st.live & (1 << i) != 0))
            .map(|i| st.street_bet[i] + if st.allin & (1 << i) != 0 { 0.0 } else { self.behind(st, i) })
            .fold(0.0, f64::max);
        let max_to = own_max.min(max_cover.max(hi));
        let street_sizings = match st.street {
            Street::Flop => &self.cfg.sizings[me].flop,
            Street::Turn => &self.cfg.sizings[me].turn,
            Street::River => &self.cfg.sizings[me].river,
        };
        let pot_now: f64 = st.put.iter().sum();
        let allin_thresh = self.cfg.allin_threshold / 100.0;

        let mut out = Vec::new();
        if facing > EPS {
            out.push((ActionLabel::Fold, 0.0));
            let call_to = hi.min(own_max);
            out.push((ActionLabel::Call, call_to));

            let can_raise =
                behind > facing + EPS && st.num_raises < self.cfg.raise_cap && others_can_act && max_to > hi + EPS;
            if can_raise {
                let pot_after_call = pot_now + facing;
                let min_to = (hi + st.last_increment.max(EPS)).min(max_to);
                let mut tos: Vec<(f64, bool)> = Vec::new();
                for &pct in &street_sizings.raise.percents {
                    let raw = hi + (pct / 100.0) * pot_after_call;
                    let mut to = round_chips(raw.max(min_to));
                    let is_allin = to >= max_to - EPS || (to - st.street_bet[me]) >= allin_thresh * behind - EPS;
                    if is_allin {
                        to = max_to;
                    }
                    if to > hi + EPS {
                        tos.push((to, is_allin || (to - own_max).abs() <= EPS));
                    }
                }
                if street_sizings.raise.allin && max_to > hi + EPS {
                    tos.push((max_to, (max_to - own_max).abs() <= EPS || max_to >= own_max - EPS));
                }
                dedupe_amounts(&mut tos);
                for (to, is_allin) in tos {
                    if is_allin || (to - own_max).abs() <= EPS {
                        out.push((ActionLabel::AllIn, to));
                    } else {
                        out.push((ActionLabel::Raise(to), to));
                    }
                }
            }
        } else {
            out.push((ActionLabel::Check, 0.0));
            if behind > EPS && others_can_act && max_to > EPS {
                let mut tos: Vec<(f64, bool)> = Vec::new();
                for &pct in &street_sizings.bet.percents {
                    let mut to = round_chips((pct / 100.0) * pot_now);
                    if to <= EPS {
                        continue;
                    }
                    let is_allin = to >= max_to - EPS || to >= allin_thresh * behind - EPS;
                    if is_allin {
                        to = max_to;
                    }
                    if to > EPS {
                        tos.push((to, is_allin || (to - own_max).abs() <= EPS));
                    }
                }
                if street_sizings.bet.allin && max_to > EPS {
                    tos.push((max_to, (max_to - own_max).abs() <= EPS || max_to >= own_max - EPS));
                }
                dedupe_amounts(&mut tos);
                for (to, is_allin) in tos {
                    if is_allin || (to - own_max).abs() <= EPS {
                        out.push((ActionLabel::AllIn, to));
                    } else {
                        out.push((ActionLabel::Bet(to), to));
                    }
                }
            }
        }
        out
    }

    fn build_decision(&mut self, st: BuildState) -> Result<u32, String> {
        self.check_budget()?;
        let legal = self.legal_actions(&st);
        let me = st.to_act as usize;
        let data_offset = self.data_size[me];
        self.data_size[me] += legal.len() as u64 * self.num_hands[me];

        let node_idx = self.nodes.len() as u32;
        self.counts.total += 1;
        self.counts.decision += 1;
        self.nodes.push(MultiwayNode {
            street: st.street,
            live: st.live,
            put: st.put,
            kind: MultiwayNodeKind::Decision { player: st.to_act, actions: Vec::new(), data_offset },
        });

        let mut built_actions = Vec::with_capacity(legal.len());
        for (label, to_amount) in legal {
            let child = self.apply_action(&st, label, to_amount)?;
            built_actions.push(MultiwayAction { label, to_amount, child });
        }
        if let MultiwayNodeKind::Decision { actions, .. } = &mut self.nodes[node_idx as usize].kind {
            *actions = built_actions;
        }
        Ok(node_idx)
    }

    fn apply_action(&mut self, st0: &BuildState, label: ActionLabel, to_amount: f64) -> Result<u32, String> {
        let mut st = st0.clone();
        let me = st.to_act as usize;
        let hi_before = Self::highest_bet(&st);

        match label {
            ActionLabel::Fold => {
                st.live &= !(1 << me);
                st.acted[me] = true;
                if st.live.count_ones() == 1 {
                    let winner = st.live.trailing_zeros() as u8;
                    return Ok(self.push_terminal(MultiwayTerminalKind::Fold { winner }, &st));
                }
            }
            ActionLabel::Check => {
                st.acted[me] = true;
            }
            ActionLabel::Call => {
                let added = (to_amount - st.street_bet[me]).max(0.0);
                st.put[me] += added;
                st.street_bet[me] = to_amount;
                st.acted[me] = true;
                if self.behind(&st, me) <= EPS {
                    st.allin |= 1 << me;
                }
            }
            ActionLabel::Bet(_) | ActionLabel::Raise(_) | ActionLabel::AllIn => {
                let added = (to_amount - st.street_bet[me]).max(0.0);
                let is_raise = hi_before > EPS && to_amount > hi_before + EPS;
                if to_amount > hi_before + EPS {
                    st.last_increment = st.last_increment.max(to_amount - hi_before);
                    if is_raise {
                        st.num_raises += 1;
                    }
                    st.acted = [false; NUM_PLAYERS];
                }
                st.put[me] += added;
                st.street_bet[me] = to_amount;
                st.acted[me] = true;
                if self.behind(&st, me) <= EPS {
                    st.allin |= 1 << me;
                }
            }
        }

        if self.street_over(&st) {
            return self.finish_street(st);
        }
        match self.next_actor(&st, me) {
            Some(next) => {
                st.to_act = next as u8;
                self.build_decision(st)
            }
            None => self.finish_street(st),
        }
    }

    fn street_over(&self, st: &BuildState) -> bool {
        if st.live.count_ones() <= 1 {
            return true;
        }
        let hi = Self::highest_bet(st);
        (0..NUM_PLAYERS).all(|i| !Self::can_act(st, i) || (st.acted[i] && (st.street_bet[i] - hi).abs() <= 1e-5))
    }

    fn next_actor(&self, st: &BuildState, from: usize) -> Option<usize> {
        (1..=NUM_PLAYERS).map(|k| (from + k) % NUM_PLAYERS).find(|&j| Self::can_act(st, j))
    }

    fn finish_street(&mut self, st: BuildState) -> Result<u32, String> {
        let Some(next_street) = st.street.next() else {
            return Ok(self.push_terminal(MultiwayTerminalKind::Showdown, &st));
        };
        self.check_budget()?;
        let active_actors = (0..NUM_PLAYERS).filter(|&i| Self::can_act(&st, i)).count();
        let node_idx = self.nodes.len() as u32;
        self.counts.total += 1;
        self.counts.chance += 1;
        self.nodes.push(MultiwayNode {
            street: st.street,
            live: st.live,
            put: st.put,
            kind: MultiwayNodeKind::Chance { next_street, children: Vec::new() },
        });

        let mut children = Vec::with_capacity(49);
        for card in 0..52u8 {
            let mask = 1u64 << card;
            if (self.board_mask | st.dealt_mask) & mask != 0 {
                continue;
            }
            let mut next_st = st.clone();
            next_st.street = next_street;
            next_st.street_bet = [0.0; NUM_PLAYERS];
            next_st.last_increment = 0.0;
            next_st.num_raises = 0;
            next_st.acted = [false; NUM_PLAYERS];
            next_st.dealt_mask |= mask;
            let child = if active_actors <= 1 {
                self.finish_street(next_st)?
            } else {
                next_st.to_act = self.next_actor(&next_st, NUM_PLAYERS - 1).expect("at least 2 active actors") as u8;
                self.build_decision(next_st)?
            };
            children.push((card, child));
        }
        if let MultiwayNodeKind::Chance { children: slot, .. } = &mut self.nodes[node_idx as usize].kind {
            *slot = children;
        }
        Ok(node_idx)
    }

    fn push_terminal(&mut self, kind: MultiwayTerminalKind, st: &BuildState) -> u32 {
        let node_idx = self.nodes.len() as u32;
        self.counts.total += 1;
        match kind {
            MultiwayTerminalKind::Fold { .. } => self.counts.fold += 1,
            MultiwayTerminalKind::Showdown => self.counts.showdown += 1,
        }
        self.nodes.push(MultiwayNode {
            street: st.street,
            live: st.live,
            put: st.put,
            kind: MultiwayNodeKind::Terminal(kind),
        });
        node_idx
    }
}

fn dedupe_amounts(v: &mut Vec<(f64, bool)>) {
    v.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    let mut out: Vec<(f64, bool)> = Vec::with_capacity(v.len());
    for (amt, is_allin) in v.drain(..) {
        if let Some(last) = out.last_mut() {
            if (last.0 - amt).abs() < 1e-4 {
                last.1 |= is_allin;
                continue;
            }
        }
        out.push((amt, is_allin));
    }
    *v = out;
}
