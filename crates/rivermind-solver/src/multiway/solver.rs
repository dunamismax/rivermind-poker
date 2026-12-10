//! Three-player postflop DCFR solver, exact memory preflight, and independent per-seat
//! best-response convergence measurement.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

#[cfg(feature = "parallel")]
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::cards::Card;
use crate::config::Street;
use crate::preflop::NUM_HAND_CLASSES;
use crate::query::{grid_cell_index, grid_cell_label};
use crate::range::{combo_cards, Range, NUM_COMBOS};
use crate::tree::ActionLabel;

use super::eval::{
    build_root_shared, make_hand, root_triple_mass, terminal_cfv_exact, MultiwayHand, MultiwayRiverRanks,
    MultiwayScratch,
};
use super::tree::{
    other_seats, payoff_table, MultiwayConfig, MultiwayNode, MultiwayNodeCounts, MultiwayNodeKind, MultiwayTree,
    EXPERIMENTAL_NOTICE, NUM_PLAYERS,
};

/// Interior-mutable `Vec<f32>` allowing parallel disjoint writes across chance subtrees.
struct SyncF32Buf(UnsafeCell<Vec<f32>>);

// SAFETY: Decision nodes own strictly disjoint `[data_offset .. data_offset + na * nh)` slices
// and parallel traversal only visits disjoint chance subtrees.
unsafe impl Sync for SyncF32Buf {}

impl SyncF32Buf {
    fn zeroed(len: usize) -> Self {
        Self(UnsafeCell::new(vec![0.0f32; len]))
    }

    #[inline]
    #[allow(clippy::mut_from_ref)]
    unsafe fn slice_mut(&self, offset: usize, len: usize) -> &mut [f32] {
        let ptr = unsafe { (*self.0.get()).as_mut_ptr().add(offset) };
        unsafe { std::slice::from_raw_parts_mut(ptr, len) }
    }

    #[inline]
    unsafe fn slice(&self, offset: usize, len: usize) -> &[f32] {
        let ptr = unsafe { (*self.0.get()).as_ptr().add(offset) };
        unsafe { std::slice::from_raw_parts(ptr, len) }
    }

    fn byte_len(&self) -> u64 {
        let len = unsafe { (*self.0.get()).len() };
        (len * std::mem::size_of::<f32>()) as u64
    }
}

/// Exact preflight statistics and RAM breakdown for a three-player postflop configuration.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiwayTreeStats {
    /// Root street of the spot.
    pub root_street: Street,
    /// Node count breakdown (`total`, `decision`, `chance`, `fold`, `showdown`).
    pub nodes: MultiwayNodeCounts,
    /// Live board-filtered combo counts per seat `[OOP, MID, IP]`.
    pub root_combos: [usize; NUM_PLAYERS],
    /// Exact mutually-compatible root triple mass across all three seats.
    pub root_triple_mass: f64,
    /// Number of distinct 5-card river boards evaluated in the table.
    pub river_boards: usize,
    /// Total `(actions × combos)` solver storage elements per seat.
    pub storage_elements: [u64; NUM_PLAYERS],
    /// Exact `f32` regrets + strategy-sum array bytes (`8 × sum(storage_elements)`).
    pub f32_storage_bytes: u64,
    /// Approximate tree structure bytes.
    pub tree_bytes: u64,
    /// Estimated precomputed 5-card river rank table bytes.
    pub eval_table_bytes: u64,
    /// Total estimated solver working-set bytes (`f32_storage + tree + eval_table`).
    pub total_estimated_bytes: u64,
    /// Mandatory disclosure explaining general-sum / non-unique equilibrium semantics.
    pub experimental_notice: String,
}

/// Exact preflight before allocating solver arrays or river rank tables.
pub fn multiway_tree_stats(cfg: &MultiwayConfig) -> Result<MultiwayTreeStats, String> {
    cfg.validate()?;
    let (board, root_street) = cfg.parse_board()?;
    let hands = parse_three_ranges(&cfg.ranges, &board)?;
    let triple_mass = root_triple_mass(&hands);
    if triple_mass <= 0.0 {
        return Err("the three ranges have zero mutually-compatible triples after card removal".into());
    }
    let root_combos = std::array::from_fn(|p| hands[p].len());
    let tree = MultiwayTree::build(cfg, &board, root_combos)?;
    let storage_elements = tree.data_size;
    let total_elems: u64 = storage_elements.iter().sum();
    let f32_storage_bytes = total_elems * 8;
    let tree_bytes = tree.approx_bytes();

    let unseen = 52 - board.len();
    let river_boards = match root_street {
        Street::River => 1,
        Street::Turn => unseen,
        Street::Flop => unseen * (unseen - 1) / 2,
    };
    let shared_est: usize = (0..NUM_PLAYERS)
        .map(|p| {
            let (q, r) = other_seats(p);
            build_root_shared(&hands[q], &hands[r]).len()
        })
        .sum();
    let per_board_bytes = ((root_combos.iter().sum::<usize>() * 8) + (shared_est * 12)) as u64;
    let eval_table_bytes = per_board_bytes * river_boards as u64;
    let total_estimated_bytes = f32_storage_bytes + tree_bytes + eval_table_bytes;

    Ok(MultiwayTreeStats {
        root_street,
        nodes: tree.counts,
        root_combos,
        root_triple_mass: triple_mass,
        river_boards,
        storage_elements,
        f32_storage_bytes,
        tree_bytes,
        eval_table_bytes,
        total_estimated_bytes,
        experimental_notice: EXPERIMENTAL_NOTICE.to_string(),
    })
}

fn parse_three_ranges(
    range_strs: &[String; NUM_PLAYERS],
    board: &[Card],
) -> Result<[Vec<MultiwayHand>; NUM_PLAYERS], String> {
    let mut board_mask = 0u64;
    for &c in board {
        board_mask |= 1u64 << c;
    }
    let mut hands: [Vec<MultiwayHand>; NUM_PLAYERS] = Default::default();
    for p in 0..NUM_PLAYERS {
        let parsed = Range::parse(&range_strs[p]).map_err(|e| format!("ranges[{p}]: {e}"))?;
        let mut list = Vec::new();
        let weights = parsed.weights();
        for (idx, &w) in weights.iter().enumerate().take(NUM_COMBOS) {
            if w <= 0.0 {
                continue;
            }
            let (c0, c1) = combo_cards(idx);
            let mask = (1u64 << c0) | (1u64 << c1);
            if mask & board_mask != 0 {
                continue;
            }
            list.push(make_hand(c0, c1, w));
        }
        if list.is_empty() {
            return Err(format!("seat {p} has zero live combos after board card removal"));
        }
        hands[p] = list;
    }
    Ok(hands)
}

/// Precomputed 5-card river hand rankings indexed directly by dealt runout cards.
pub struct MultiwayRiverTable {
    root_street: Street,
    entries: Vec<Option<MultiwayRiverRanks>>,
}

impl MultiwayRiverTable {
    fn build(board: &[Card], root_street: Street, hands: &[Vec<MultiwayHand>; NUM_PLAYERS]) -> Self {
        let mut board_mask = 0u64;
        for &c in board {
            board_mask |= 1u64 << c;
        }
        match root_street {
            Street::River => {
                let b5 = [board[0], board[1], board[2], board[3], board[4]];
                Self { root_street, entries: vec![Some(MultiwayRiverRanks::new(&b5, hands))] }
            }
            Street::Turn => {
                let cards: Vec<Card> = (0..52u8).filter(|&c| board_mask & (1u64 << c) == 0).collect();
                #[cfg(feature = "parallel")]
                let computed: Vec<(Card, MultiwayRiverRanks)> = cards
                    .par_iter()
                    .map(|&c| {
                        let b5 = [board[0], board[1], board[2], board[3], c];
                        (c, MultiwayRiverRanks::new(&b5, hands))
                    })
                    .collect();
                #[cfg(not(feature = "parallel"))]
                let computed: Vec<(Card, MultiwayRiverRanks)> = cards
                    .iter()
                    .map(|&c| {
                        let b5 = [board[0], board[1], board[2], board[3], c];
                        (c, MultiwayRiverRanks::new(&b5, hands))
                    })
                    .collect();
                let mut entries: Vec<Option<MultiwayRiverRanks>> = (0..52).map(|_| None).collect();
                for (c, rr) in computed {
                    entries[c as usize] = Some(rr);
                }
                Self { root_street, entries }
            }
            Street::Flop => {
                let mut pairs = Vec::with_capacity(1176);
                for a in 0..52u8 {
                    if board_mask & (1u64 << a) != 0 {
                        continue;
                    }
                    for b in (a + 1)..52u8 {
                        if board_mask & (1u64 << b) != 0 {
                            continue;
                        }
                        pairs.push((a, b));
                    }
                }
                #[cfg(feature = "parallel")]
                let computed: Vec<(usize, MultiwayRiverRanks)> = pairs
                    .par_iter()
                    .map(|&(a, b)| {
                        let b5 = [board[0], board[1], board[2], a, b];
                        (a as usize * 52 + b as usize, MultiwayRiverRanks::new(&b5, hands))
                    })
                    .collect();
                #[cfg(not(feature = "parallel"))]
                let computed: Vec<(usize, MultiwayRiverRanks)> = pairs
                    .iter()
                    .map(|&(a, b)| {
                        let b5 = [board[0], board[1], board[2], a, b];
                        (a as usize * 52 + b as usize, MultiwayRiverRanks::new(&b5, hands))
                    })
                    .collect();
                let mut entries: Vec<Option<MultiwayRiverRanks>> = (0..(52 * 52)).map(|_| None).collect();
                for (k, rr) in computed {
                    entries[k] = Some(rr);
                }
                Self { root_street, entries }
            }
        }
    }

    #[inline]
    fn get(&self, dealt: &[Card]) -> &MultiwayRiverRanks {
        let key = match self.root_street {
            Street::River => 0,
            Street::Turn => dealt[0] as usize,
            Street::Flop => {
                let (a, b) = if dealt[0] < dealt[1] {
                    (dealt[0] as usize, dealt[1] as usize)
                } else {
                    (dealt[1] as usize, dealt[0] as usize)
                };
                a * 52 + b
            }
        };
        self.entries[key].as_ref().expect("precomputed river ranks missing")
    }

    /// Approximate heap memory occupied by precomputed river rankings.
    pub fn approx_bytes(&self) -> u64 {
        let vec_shell = (self.entries.len() * std::mem::size_of::<Option<MultiwayRiverRanks>>()) as u64;
        let inner: u64 = self.entries.iter().flatten().map(MultiwayRiverRanks::approx_bytes).sum();
        vec_shell + inner
    }
}

/// Constructed three-player postflop game ready for solving and inspection.
pub struct MultiwayGame {
    /// Original configuration.
    pub config: MultiwayConfig,
    /// Root board cards.
    pub board: Vec<Card>,
    /// Deterministic three-player game tree.
    pub tree: MultiwayTree,
    /// Live root combos per seat `[OOP, MID, IP]`.
    pub hands: [Vec<MultiwayHand>; NUM_PLAYERS],
    /// Root combo weights per seat `[OOP, MID, IP]`.
    pub weights: [Vec<f32>; NUM_PLAYERS],
    /// Precomputed shared root combos for each hero seat `p`'s opponent pair `(q, r)`.
    pub root_shared: [Vec<(u16, u16, u8, u8)>; NUM_PLAYERS],
    /// Precomputed 5-card river rank tables.
    pub river_table: MultiwayRiverTable,
    /// Exact mutually-compatible root triple mass.
    pub root_triple_mass: f64,
}

impl MultiwayGame {
    /// Validate `cfg`, build the 3-way tree, and precompute exact 7-card river rank tables.
    pub fn new(cfg: &MultiwayConfig) -> Result<Self, String> {
        cfg.validate()?;
        let (board, root_street) = cfg.parse_board()?;
        let hands = parse_three_ranges(&cfg.ranges, &board)?;
        let triple_mass = root_triple_mass(&hands);
        if triple_mass <= 0.0 {
            return Err("the three ranges have zero mutually-compatible triples after card removal".into());
        }
        let num_hands = std::array::from_fn(|p| hands[p].len());
        let tree = MultiwayTree::build(cfg, &board, num_hands)?;
        let weights = std::array::from_fn(|p| hands[p].iter().map(|h| h.weight).collect());
        let root_shared = std::array::from_fn(|p| {
            let (q, r) = other_seats(p);
            build_root_shared(&hands[q], &hands[r])
        });
        let river_table = MultiwayRiverTable::build(&board, root_street, &hands);
        Ok(Self {
            config: cfg.clone(),
            board,
            tree,
            hands,
            weights,
            root_shared,
            river_table,
            root_triple_mass: triple_mass,
        })
    }
}

/// Independent per-seat best-response convergence report for a three-player game.
///
/// Three-player poker is **general-sum** (`zero_sum == false`) with non-unique equilibria:
/// each seat's `seat_gain[p]` measures how much seat `p` alone could gain by deviating to
/// a best response while the other two seats keep their average strategies fixed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiwayExploitReport {
    /// Always `false`: 3-player poker is general-sum with non-unique Nash equilibria.
    pub zero_sum: bool,
    /// Each seat's net EV (in chips relative to start of street) under the average profile.
    pub seat_ev: [f64; NUM_PLAYERS],
    /// Each seat's unilateral best-response EV against the other two seats' average strategies.
    pub seat_br_ev: [f64; NUM_PLAYERS],
    /// Per-seat unilateral best-response gain (`seat_br_ev[p] - seat_ev[p]`), in chips.
    pub seat_gain: [f64; NUM_PLAYERS],
    /// Per-seat best-response gain expressed as a percentage of `starting_pot`.
    pub seat_gain_pct_of_pot: [f64; NUM_PLAYERS],
    /// Total NashConv (`sum_p seat_gain[p]`), in chips.
    pub nash_conv: f64,
    /// Total NashConv expressed as a percentage of `starting_pot`.
    pub nash_conv_pct_of_pot: f64,
    /// Maximum unilateral gain across the three seats (`max_p seat_gain_pct_of_pot[p]`).
    pub max_seat_gain_pct_of_pot: f64,
    /// Sum of `seat_ev` (equals `0.0` rake-free, or `-expected_rake` under cash rake).
    pub ev_sum: f64,
    /// Mandatory disclosure string for UI and API consumers.
    pub experimental_notice: String,
}

/// Progress snapshot emitted every `report_every` iterations by [`MultiwaySolver::run_with_cancel`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiwayProgress {
    /// Completed CFR iterations.
    pub iteration: u64,
    /// Elapsed wall-clock milliseconds since the run began (`0` on `wasm32`).
    pub elapsed_ms: u64,
    /// Independent per-seat best-response report at `iteration`.
    pub report: MultiwayExploitReport,
}

/// Action summary at an inspected three-player decision node.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiwayActionView {
    /// Human-readable action label (`"Check"`, `"Bet 7.0"`, `"All-in"`, etc.).
    pub label: String,
    /// Machine-friendly token (`"fold"`, `"check"`, `"call"`, `"bet"`, `"raise"`, `"allin"`).
    pub kind: String,
    /// Target street commitment for `call`/`bet`/`raise`/`allin`.
    pub to_amount: f64,
    /// Child node index in the tree.
    pub child: u32,
    /// Range-weighted frequency of this action across the acting seat's live combos (`[0, 1]`).
    pub frequency: f64,
}

/// One 13×13 hand-class cell at an inspected three-player decision node.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiwayGridCell {
    /// Canonical `0..169` hand-class index (`row * 13 + col`).
    pub class_index: usize,
    /// Hand-class label (`"AA"`, `"AKs"`, `"AKo"`, ...).
    pub label: String,
    /// Number of live combos in this cell for the acting seat.
    pub combos: u8,
    /// Total root weight of live combos in this cell (`0.0` when absent from range).
    pub weight: f64,
    /// Weight-averaged action frequencies matching the node's action order.
    pub freqs: Vec<f64>,
}

/// Inspectable summary of one decision node in a solved three-player tree.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiwayNodeView {
    /// Node index in the tree (`0` = root).
    pub node_id: u32,
    /// Acting seat index (`0`, `1`, or `2`).
    pub player: u8,
    /// Acting seat display name.
    pub seat_name: String,
    /// Street at this node.
    pub street: Street,
    /// Bitmask of seats currently live in the pot.
    pub live: u8,
    /// Total chips in the pot at this node (`sum(put)`).
    pub pot: f64,
    /// Total contribution per seat (including `starting_pot / 3` root share).
    pub put: [f64; NUM_PLAYERS],
    /// Legal actions with range-weighted average frequencies and child node pointers.
    pub actions: Vec<MultiwayActionView>,
    /// All 169 hand-class cells (`0..169` row-major in the standard 13×13 grid).
    pub cells: Vec<MultiwayGridCell>,
}

fn format_action_label(label: ActionLabel) -> (String, String) {
    match label {
        ActionLabel::Fold => ("Fold".into(), "fold".into()),
        ActionLabel::Check => ("Check".into(), "check".into()),
        ActionLabel::Call => ("Call".into(), "call".into()),
        ActionLabel::Bet(x) => (format!("Bet {x:.1}"), "bet".into()),
        ActionLabel::Raise(x) => (format!("Raise {x:.1}"), "raise".into()),
        ActionLabel::AllIn => ("All-in".into(), "allin".into()),
    }
}

/// Outcome returned by [`MultiwaySolver::run_with_cancel`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MultiwayRunOutcome {
    /// New iterations completed in this call.
    pub iterations_run: u64,
    /// Total cumulative iterations.
    pub total_iterations: u64,
    /// `true` if stopped early via the cancellation flag.
    pub cancelled: bool,
    /// `true` if `max_seat_gain_pct_of_pot <= target_max_gap_pct` was reached.
    pub reached_target: bool,
    /// Most recent independent best-response report, if any.
    pub last_progress: Option<MultiwayProgress>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EvalMode {
    Average,
    BestResponse,
}

#[derive(Clone, Copy)]
struct DealtCards {
    cards: [Card; 2],
    len: u8,
}

impl DealtCards {
    const EMPTY: Self = Self { cards: [0; 2], len: 0 };

    #[inline]
    fn push(mut self, c: Card) -> Self {
        self.cards[self.len as usize] = c;
        self.len += 1;
        self
    }

    #[inline]
    fn as_slice(&self) -> &[Card] {
        &self.cards[..self.len as usize]
    }
}

#[derive(Clone, Copy)]
struct StepDiscounts {
    pos: f32,
    neg: f32,
    strat: f32,
}

/// Experimental three-player postflop DCFR solver (`f32` storage, exact card removal).
pub struct MultiwaySolver {
    game: MultiwayGame,
    regrets: [SyncF32Buf; NUM_PLAYERS],
    strat_sum: [SyncF32Buf; NUM_PLAYERS],
    iteration: u64,
}

impl MultiwaySolver {
    /// Allocate zeroed regret and strategy-sum arrays for `game`.
    pub fn new(game: MultiwayGame) -> Self {
        let ds = game.tree.data_size;
        let regrets = std::array::from_fn(|p| SyncF32Buf::zeroed(ds[p] as usize));
        let strat_sum = std::array::from_fn(|p| SyncF32Buf::zeroed(ds[p] as usize));
        Self { game, regrets, strat_sum, iteration: 0 }
    }

    /// Borrow the underlying [`MultiwayGame`].
    pub fn game(&self) -> &MultiwayGame {
        &self.game
    }

    /// Completed iteration count.
    pub fn iteration(&self) -> u64 {
        self.iteration
    }

    /// Exact bytes allocated for regret and strategy-sum arrays.
    pub fn storage_bytes(&self) -> u64 {
        let r: u64 = self.regrets.iter().map(SyncF32Buf::byte_len).sum();
        let s: u64 = self.strat_sum.iter().map(SyncF32Buf::byte_len).sum();
        r + s
    }

    /// Run one alternating DCFR iteration across seats `0, 1, 2`.
    pub fn iterate(&mut self) {
        self.iteration += 1;
        let t = self.iteration as f64;
        let disc = if self.iteration <= 1 {
            StepDiscounts { pos: 1.0, neg: 1.0, strat: 1.0 }
        } else {
            let tp = t - 1.0;
            let ta = tp.powf(self.game.config.alpha);
            let pos = (ta / (ta + 1.0)) as f32;
            let neg = if self.game.config.beta == 0.0 {
                0.5f32
            } else {
                let tb = tp.powf(self.game.config.beta);
                (tb / (tb + 1.0)) as f32
            };
            let strat = (tp / t).powf(self.game.config.gamma) as f32;
            StepDiscounts { pos, neg, strat }
        };

        let mut scratch = MultiwayScratch::new();
        for p in 0..NUM_PLAYERS {
            let reach =
                [self.game.weights[0].as_slice(), self.game.weights[1].as_slice(), self.game.weights[2].as_slice()];
            let mut out = vec![0.0f32; self.game.hands[p].len()];
            self.cfr_traverse(0, p, reach, DealtCards::EMPTY, disc, &mut scratch, &mut out);
        }
    }

    /// Run up to `max_iterations` DCFR iterations, reporting independent per-seat best-response
    /// gaps every `report_every` iterations and stopping early on `cancel` or when
    /// `max_seat_gain_pct_of_pot <= target_max_gap_pct`.
    pub fn run_with_cancel<F>(
        &mut self,
        max_iterations: u64,
        report_every: u64,
        target_max_gap_pct: Option<f64>,
        cancel: &AtomicBool,
        mut on_progress: F,
    ) -> MultiwayRunOutcome
    where
        F: FnMut(&MultiwayProgress),
    {
        #[cfg(not(target_arch = "wasm32"))]
        let started = Instant::now();

        let mut iterations_run = 0u64;
        let mut cancelled = false;
        let mut reached_target = false;
        let mut last_progress = None;

        for _ in 0..max_iterations {
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            self.iterate();
            iterations_run += 1;

            let is_report_step = report_every > 0 && self.iteration.is_multiple_of(report_every);
            let is_final_step = iterations_run == max_iterations;
            if is_report_step || is_final_step {
                let report = self.exploitability();
                #[cfg(not(target_arch = "wasm32"))]
                let elapsed_ms = started.elapsed().as_millis() as u64;
                #[cfg(target_arch = "wasm32")]
                let elapsed_ms = 0u64;

                let progress = MultiwayProgress { iteration: self.iteration, elapsed_ms, report };
                on_progress(&progress);
                let met = target_max_gap_pct.is_some_and(|tgt| progress.report.max_seat_gain_pct_of_pot <= tgt);
                last_progress = Some(progress);
                if met {
                    reached_target = true;
                    break;
                }
            }
        }

        MultiwayRunOutcome {
            iterations_run,
            total_iterations: self.iteration,
            cancelled,
            reached_target,
            last_progress,
        }
    }

    /// Return the normalized action-major average strategy (`[a * nh + h]`) at decision node `node_idx`.
    pub fn average_strategy(&self, node_idx: u32) -> Vec<f32> {
        let node = &self.game.tree.nodes[node_idx as usize];
        let MultiwayNodeKind::Decision { player, actions, data_offset } = &node.kind else {
            return Vec::new();
        };
        let p = *player as usize;
        let na = actions.len();
        let nh = self.game.hands[p].len();
        let mut out = vec![0.0f32; na * nh];
        self.average_strategy_into(p, na, nh, *data_offset as usize, &mut out);
        out
    }

    /// Build a UI/CLI-ready 13×13 strategy summary for decision node `node_idx`.
    ///
    /// Returns `None` if `node_idx` is out of bounds or not a decision node.
    pub fn node_view(&self, node_idx: u32) -> Option<MultiwayNodeView> {
        let node = self.game.tree.nodes.get(node_idx as usize)?;
        let MultiwayNodeKind::Decision { player, actions, .. } = &node.kind else {
            return None;
        };
        let p = *player as usize;
        let na = actions.len();
        let hands = &self.game.hands[p];
        let nh = hands.len();
        let strat = self.average_strategy(node_idx);

        let mut total_w = 0.0f64;
        let mut act_totals = vec![0.0f64; na];
        let mut cell_combos = [0u8; NUM_HAND_CLASSES];
        let mut cell_weights = [0.0f64; NUM_HAND_CLASSES];
        let mut cell_act_w = vec![vec![0.0f64; na]; NUM_HAND_CLASSES];

        for (i, h) in hands.iter().enumerate() {
            let w = h.weight as f64;
            if w <= 0.0 {
                continue;
            }
            let cls = grid_cell_index(h.c0, h.c1);
            total_w += w;
            cell_combos[cls] = cell_combos[cls].saturating_add(1);
            cell_weights[cls] += w;
            for a in 0..na {
                let p_a = strat[a * nh + i] as f64;
                act_totals[a] += w * p_a;
                cell_act_w[cls][a] += w * p_a;
            }
        }

        let action_views: Vec<MultiwayActionView> = actions
            .iter()
            .enumerate()
            .map(|(a, act)| {
                let (label, kind) = format_action_label(act.label);
                MultiwayActionView {
                    label,
                    kind,
                    to_amount: act.to_amount,
                    child: act.child,
                    frequency: if total_w > 0.0 { act_totals[a] / total_w } else { 0.0 },
                }
            })
            .collect();

        let cells: Vec<MultiwayGridCell> = (0..NUM_HAND_CLASSES)
            .map(|cls| {
                let w = cell_weights[cls];
                let freqs = if w > 0.0 { cell_act_w[cls].iter().map(|&aw| aw / w).collect() } else { vec![0.0; na] };
                MultiwayGridCell {
                    class_index: cls,
                    label: grid_cell_label((cls / 13) as u8, (cls % 13) as u8),
                    combos: cell_combos[cls],
                    weight: w,
                    freqs,
                }
            })
            .collect();

        Some(MultiwayNodeView {
            node_id: node_idx,
            player: *player,
            seat_name: self.game.config.seat_names[p].clone(),
            street: node.street,
            live: node.live,
            pot: node.put.iter().sum(),
            put: node.put,
            actions: action_views,
            cells,
        })
    }

    /// Independent per-seat best-response and average-strategy evaluation.
    ///
    /// Computes each seat's EV under the current average strategy profile and its exact
    /// unilateral best-response EV against the other two seats' fixed average strategies.
    pub fn exploitability(&self) -> MultiwayExploitReport {
        let denom = self.game.root_triple_mass;
        let pot = self.game.tree.starting_pot;

        let eval_seat = |p: usize| -> (f64, f64) {
            let reach =
                [self.game.weights[0].as_slice(), self.game.weights[1].as_slice(), self.game.weights[2].as_slice()];
            let nh = self.game.hands[p].len();
            let mut scratch = MultiwayScratch::new();
            let mut ev_cfv = vec![0.0f32; nh];
            let mut br_cfv = vec![0.0f32; nh];
            self.eval_traverse(0, p, reach, DealtCards::EMPTY, EvalMode::Average, &mut scratch, &mut ev_cfv);
            self.eval_traverse(0, p, reach, DealtCards::EMPTY, EvalMode::BestResponse, &mut scratch, &mut br_cfv);
            let ev: f64 =
                self.game.weights[p].iter().zip(ev_cfv.iter()).map(|(&w, &v)| w as f64 * v as f64).sum::<f64>() / denom;
            let br: f64 =
                self.game.weights[p].iter().zip(br_cfv.iter()).map(|(&w, &v)| w as f64 * v as f64).sum::<f64>() / denom;
            (ev, br)
        };

        #[cfg(feature = "parallel")]
        let results: Vec<(f64, f64)> = (0..NUM_PLAYERS).into_par_iter().map(eval_seat).collect();
        #[cfg(not(feature = "parallel"))]
        let results: Vec<(f64, f64)> = (0..NUM_PLAYERS).map(eval_seat).collect();

        let seat_ev = [results[0].0, results[1].0, results[2].0];
        let seat_br_ev = [results[0].1, results[1].1, results[2].1];
        let seat_gain = std::array::from_fn(|p| (seat_br_ev[p] - seat_ev[p]).max(0.0));
        let seat_gain_pct_of_pot = std::array::from_fn(|p| seat_gain[p] / pot * 100.0);
        let nash_conv: f64 = seat_gain.iter().sum();
        let nash_conv_pct_of_pot = nash_conv / pot * 100.0;
        let max_seat_gain_pct_of_pot = seat_gain_pct_of_pot.iter().copied().fold(0.0f64, f64::max);
        let ev_sum: f64 = seat_ev.iter().sum();

        MultiwayExploitReport {
            zero_sum: false,
            seat_ev,
            seat_br_ev,
            seat_gain,
            seat_gain_pct_of_pot,
            nash_conv,
            nash_conv_pct_of_pot,
            max_seat_gain_pct_of_pot,
            ev_sum,
            experimental_notice: EXPERIMENTAL_NOTICE.to_string(),
        }
    }

    fn current_strategy_into(&self, p: usize, na: usize, nh: usize, offset: usize, sigma: &mut [f32]) {
        let reg = unsafe { self.regrets[p].slice(offset, na * nh) };
        let uniform = 1.0f32 / na as f32;
        for i in 0..nh {
            let mut sum = 0.0f32;
            for a in 0..na {
                let r = reg[a * nh + i].max(0.0);
                sigma[a * nh + i] = r;
                sum += r;
            }
            if sum > 0.0 {
                let inv = 1.0 / sum;
                for a in 0..na {
                    sigma[a * nh + i] *= inv;
                }
            } else {
                for a in 0..na {
                    sigma[a * nh + i] = uniform;
                }
            }
        }
    }

    fn average_strategy_into(&self, p: usize, na: usize, nh: usize, offset: usize, sigma: &mut [f32]) {
        let ss = unsafe { self.strat_sum[p].slice(offset, na * nh) };
        let uniform = 1.0f32 / na as f32;
        for i in 0..nh {
            let mut sum = 0.0f32;
            for a in 0..na {
                let s = ss[a * nh + i].max(0.0);
                sigma[a * nh + i] = s;
                sum += s;
            }
            if sum > 0.0 {
                let inv = 1.0 / sum;
                for a in 0..na {
                    sigma[a * nh + i] *= inv;
                }
            } else {
                for a in 0..na {
                    sigma[a * nh + i] = uniform;
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn cfr_traverse(
        &self,
        node_idx: u32,
        p: usize,
        reach: [&[f32]; NUM_PLAYERS],
        dealt: DealtCards,
        disc: StepDiscounts,
        scratch: &mut MultiwayScratch,
        out: &mut [f32],
    ) {
        let node = &self.game.tree.nodes[node_idx as usize];
        match &node.kind {
            MultiwayNodeKind::Terminal(_) => {
                if opponents_dead(p, &reach) {
                    out.fill(0.0);
                    return;
                }
                self.eval_terminal(node, dealt, p, reach, scratch, out);
            }
            MultiwayNodeKind::Chance { children, .. } => {
                self.chance_traverse(node, children, p, reach, dealt, out, |child, r, d, sc, o| {
                    self.cfr_traverse(child, p, r, d, disc, sc, o);
                });
            }
            MultiwayNodeKind::Decision { player, actions, data_offset } => {
                let actor = *player as usize;
                let na = actions.len();
                let nh_a = self.game.hands[actor].len();
                let mut sigma = vec![0.0f32; na * nh_a];
                self.current_strategy_into(actor, na, nh_a, *data_offset as usize, &mut sigma);

                if actor == p {
                    let nh = nh_a;
                    let mut vals = vec![0.0f32; na * nh];
                    let mut child_reach = vec![0.0f32; nh];
                    for (a, act) in actions.iter().enumerate() {
                        let sig = &sigma[a * nh..(a + 1) * nh];
                        for i in 0..nh {
                            child_reach[i] = reach[p][i] * sig[i];
                        }
                        let mut r_next = reach;
                        r_next[p] = &child_reach;
                        self.cfr_traverse(act.child, p, r_next, dealt, disc, scratch, &mut vals[a * nh..(a + 1) * nh]);
                    }
                    out.fill(0.0);
                    for a in 0..na {
                        let sig = &sigma[a * nh..(a + 1) * nh];
                        let v = &vals[a * nh..(a + 1) * nh];
                        for i in 0..nh {
                            out[i] += sig[i] * v[i];
                        }
                    }

                    // Update regrets and strategy sums in one pass with DCFR discounting.
                    let reg = unsafe { self.regrets[p].slice_mut(*data_offset as usize, na * nh) };
                    let ss = unsafe { self.strat_sum[p].slice_mut(*data_offset as usize, na * nh) };
                    for a in 0..na {
                        let base = a * nh;
                        let sig = &sigma[base..base + nh];
                        let v = &vals[base..base + nh];
                        for i in 0..nh {
                            let r = reg[base + i];
                            let d = if r > 0.0 { disc.pos } else { disc.neg };
                            reg[base + i] = r * d + (v[i] - out[i]);
                            ss[base + i] = ss[base + i] * disc.strat + reach[p][i] * sig[i];
                        }
                    }
                } else {
                    let nh = self.game.hands[p].len();
                    let mut child_reach = vec![0.0f32; nh_a];
                    let mut child_out = vec![0.0f32; nh];
                    out.fill(0.0);
                    for (a, act) in actions.iter().enumerate() {
                        let sig = &sigma[a * nh_a..(a + 1) * nh_a];
                        for j in 0..nh_a {
                            child_reach[j] = reach[actor][j] * sig[j];
                        }
                        let mut r_next = reach;
                        r_next[actor] = &child_reach;
                        self.cfr_traverse(act.child, p, r_next, dealt, disc, scratch, &mut child_out);
                        for i in 0..nh {
                            out[i] += child_out[i];
                        }
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn eval_traverse(
        &self,
        node_idx: u32,
        p: usize,
        reach: [&[f32]; NUM_PLAYERS],
        dealt: DealtCards,
        mode: EvalMode,
        scratch: &mut MultiwayScratch,
        out: &mut [f32],
    ) {
        if opponents_dead(p, &reach) {
            out.fill(0.0);
            return;
        }
        let node = &self.game.tree.nodes[node_idx as usize];
        match &node.kind {
            MultiwayNodeKind::Terminal(_) => {
                self.eval_terminal(node, dealt, p, reach, scratch, out);
            }
            MultiwayNodeKind::Chance { children, .. } => {
                self.chance_traverse(node, children, p, reach, dealt, out, |child, r, d, sc, o| {
                    self.eval_traverse(child, p, r, d, mode, sc, o);
                });
            }
            MultiwayNodeKind::Decision { player, actions, data_offset } => {
                let actor = *player as usize;
                let na = actions.len();
                let nh_a = self.game.hands[actor].len();
                let nh = self.game.hands[p].len();
                let mut sigma = vec![0.0f32; na * nh_a];
                self.average_strategy_into(actor, na, nh_a, *data_offset as usize, &mut sigma);

                if actor == p {
                    let mut child_out = vec![0.0f32; nh];
                    if mode == EvalMode::BestResponse {
                        for (a, act) in actions.iter().enumerate() {
                            self.eval_traverse(act.child, p, reach, dealt, mode, scratch, &mut child_out);
                            if a == 0 {
                                out.copy_from_slice(&child_out);
                            } else {
                                for i in 0..nh {
                                    if child_out[i] > out[i] {
                                        out[i] = child_out[i];
                                    }
                                }
                            }
                        }
                    } else {
                        out.fill(0.0);
                        for (a, act) in actions.iter().enumerate() {
                            self.eval_traverse(act.child, p, reach, dealt, mode, scratch, &mut child_out);
                            let sig = &sigma[a * nh..(a + 1) * nh];
                            for i in 0..nh {
                                out[i] += sig[i] * child_out[i];
                            }
                        }
                    }
                } else {
                    let mut child_reach = vec![0.0f32; nh_a];
                    let mut child_out = vec![0.0f32; nh];
                    out.fill(0.0);
                    for (a, act) in actions.iter().enumerate() {
                        let sig = &sigma[a * nh_a..(a + 1) * nh_a];
                        for j in 0..nh_a {
                            child_reach[j] = reach[actor][j] * sig[j];
                        }
                        let mut r_next = reach;
                        r_next[actor] = &child_reach;
                        self.eval_traverse(act.child, p, r_next, dealt, mode, scratch, &mut child_out);
                        for i in 0..nh {
                            out[i] += child_out[i];
                        }
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn chance_traverse<F>(
        &self,
        node: &MultiwayNode,
        children: &[(Card, u32)],
        p: usize,
        reach: [&[f32]; NUM_PLAYERS],
        dealt: DealtCards,
        out: &mut [f32],
        recurse: F,
    ) where
        F: Fn(u32, [&[f32]; NUM_PLAYERS], DealtCards, &mut MultiwayScratch, &mut [f32]) + Sync,
    {
        let nh = self.game.hands[p].len();
        // Conditional 3-player deal weight: each compatible hand triple holds 6 non-board cards.
        // Flop (3 board cards, 49 unseen) -> 43 valid turn cards; Turn (4 board, 48 unseen) -> 42.
        let unseen = match node.street {
            Street::Flop => 49.0f32,
            Street::Turn => 48.0f32,
            Street::River => unreachable!("river nodes have no chance children"),
        };
        let inv_weight = 1.0f32 / (unseen - 6.0);

        let run_one = |&(card, child): &(Card, u32)| -> (Card, Vec<f32>) {
            let cm = 1u64 << card;
            let filtered: [Vec<f32>; NUM_PLAYERS] = std::array::from_fn(|o| {
                self.game.hands[o]
                    .iter()
                    .enumerate()
                    .map(|(j, h)| if h.mask & cm != 0 { 0.0 } else { reach[o][j] })
                    .collect()
            });
            let mut local_scratch = MultiwayScratch::new();
            let mut child_out = vec![0.0f32; nh];
            recurse(
                child,
                [filtered[0].as_slice(), filtered[1].as_slice(), filtered[2].as_slice()],
                dealt.push(card),
                &mut local_scratch,
                &mut child_out,
            );
            (card, child_out)
        };

        #[cfg(feature = "parallel")]
        let results: Vec<(Card, Vec<f32>)> = children.par_iter().map(run_one).collect();
        #[cfg(not(feature = "parallel"))]
        let results: Vec<(Card, Vec<f32>)> = children.iter().map(run_one).collect();

        // Sequential reduction in ascending card order guarantees bit-identical determinism.
        out.fill(0.0);
        for (card, child_out) in results {
            let cm = 1u64 << card;
            for (i, h) in self.game.hands[p].iter().enumerate() {
                if h.mask & cm == 0 {
                    out[i] += child_out[i];
                }
            }
        }
        for v in out.iter_mut() {
            *v *= inv_weight;
        }
    }

    fn eval_terminal(
        &self,
        node: &MultiwayNode,
        dealt: DealtCards,
        p: usize,
        reach: [&[f32]; NUM_PLAYERS],
        scratch: &mut MultiwayScratch,
        out: &mut [f32],
    ) {
        let pay = payoff_table(node.put, node.live, self.game.tree.rake, p);
        let river_ranks = match node.kind {
            MultiwayNodeKind::Terminal(super::tree::MultiwayTerminalKind::Showdown) => {
                Some(self.game.river_table.get(dealt.as_slice()))
            }
            _ => None,
        };
        terminal_cfv_exact(p, &self.game.hands, &self.game.root_shared, river_ranks, reach, &pay, scratch, out);
    }
}

#[inline]
fn opponents_dead(p: usize, reach: &[&[f32]; NUM_PLAYERS]) -> bool {
    let (q, r) = other_seats(p);
    reach[q].iter().all(|&x| x == 0.0) || reach[r].iter().all(|&x| x == 0.0)
}
