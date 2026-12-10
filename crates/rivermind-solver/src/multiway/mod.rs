//! Experimental three-player (multiway) postflop solver (`P7.3`).
//!
//! Supports arbitrary per-seat stacks, exact main-pot and side-pot layering with uncalled
//! excess returned un-raked, cash rake, exact `O(52 * (N + M + K))` three-range card-removal
//! terminal sweeps, exact memory preflight ([`multiway_tree_stats`]), deterministic DCFR
//! solving ([`MultiwaySolver`]), and independent per-seat best-response convergence reporting
//! ([`MultiwayExploitReport`]).
//!
//! # General-sum & non-unique equilibrium notice
//!
//! Three-player poker is **general-sum**: Nash equilibria are non-unique and CFR convergence
//! does not carry the two-player zero-sum minimax guarantee. Every preflight and convergence
//! report carries [`EXPERIMENTAL_NOTICE`] and reports each seat's independent unilateral
//! best-response gain (`seat_gain[0..3]`) alongside total NashConv (`sum(seat_gain)`).

pub mod eval;
pub mod solver;
pub mod tree;

pub use eval::{root_triple_mass, MultiwayHand, MultiwayRiverRanks, MultiwayScratch};
pub use solver::{
    multiway_tree_stats, MultiwayActionView, MultiwayExploitReport, MultiwayGame, MultiwayGridCell, MultiwayNodeView,
    MultiwayProgress, MultiwayRiverTable, MultiwayRunOutcome, MultiwaySolver, MultiwayTreeStats,
};
pub use tree::{
    other_seats, payoff_table, resolve_side_pots, MultiwayAction, MultiwayConfig, MultiwayNode, MultiwayNodeCounts,
    MultiwayNodeKind, MultiwayTerminalKind, MultiwayTree, SidePotLayer, EXPERIMENTAL_NOTICE, NUM_PLAYERS,
};
