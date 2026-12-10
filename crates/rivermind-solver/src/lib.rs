#![warn(missing_docs)]
//! Pure-Rust heads-up no-limit Texas hold'em (NLHE) postflop GTO solver engine.
//!
//! `rivermind-solver` is the standalone postflop GTO solver library inside RiverMind Poker.
//! It has zero HTTP, async, or database dependencies and guarantees deterministic,
//! bit-identical results across thread counts.
//!
//! # Core workflow
//!
//! 1. **Configure and preflight** — build or parse a [`config::SolveConfig`], validate
//!    it, and inspect exact node counts and `f32`/`i16` RAM budgets with
//!    [`query::tree_stats`] before allocating solver arrays.
//! 2. **Build and solve** — construct an [`nlhe::NlheGame`] and run Discounted CFR,
//!    CFR+, or PCFR+ through [`cfr::Solver`] with lock-free cancellation and structured
//!    [`cfr::SolveProgress`] callbacks.
//! 3. **Measure convergence** — every exploitability (ChipEV) and NashConv (Tournament
//!    ICM) figure is computed by the independent best-response walk in [`br`], never
//!    estimated from internal regret magnitude.
//! 4. **Inspect, lock, and persist** — snapshot into [`solution::Solution`], wrap it in
//!    [`query::SolutionView`] for 13×13 strategy grids, combo EVs (`combo_ev_weights`),
//!    blockers, runout matrices, max-exploit previews, and node-lock fitting, and serialize
//!    to JSON v1/v2/v3.
//!
//! # Examples
//!
//! ## Solving a river spot
//!
//! ```rust
//! use std::sync::atomic::AtomicBool;
//!
//! use rivermind_solver::cfr::{DcfrParams, Solver};
//! use rivermind_solver::config::{Sizings, SolveConfig};
//! use rivermind_solver::nlhe::NlheGame;
//! use rivermind_solver::query::{tree_stats, SolutionView};
//! use rivermind_solver::solution::Solution;
//!
//! let mut cfg = SolveConfig {
//!     board: "Ks 7d 2c 8h 3d".into(),
//!     oop_range: "KK,A4s,A5s".into(),
//!     ip_range: "TT,JJ".into(),
//!     effective_stack: 10.0,
//!     starting_pot: 10.0,
//!     raise_cap: 0,
//!     ..SolveConfig::default()
//! };
//! cfg.sizings.oop.river.bet = Sizings::new(&[100.0], false);
//! cfg.sizings.ip.river.bet = Sizings::new(&[100.0], false);
//! cfg.validate().unwrap();
//!
//! // Preflight exact node counts and RAM before allocating solver arrays.
//! let stats = tree_stats(&cfg).unwrap();
//! assert!(stats.nodes.decision > 0);
//! assert!(stats.f32_total_bytes > 0);
//!
//! // Build the game and run Discounted CFR with a cancel flag and progress callback.
//! let game = NlheGame::new(&cfg).unwrap();
//! let mut solver = Solver::new(game);
//! let cancel = AtomicBool::new(false);
//! let outcome = solver.run_with_cancel(
//!     200,
//!     &DcfrParams::from_config(&cfg),
//!     50,
//!     Some(0.5),
//!     &cancel,
//!     |_| {},
//! );
//! assert!(!outcome.cancelled);
//! assert!(solver.exploitability().pct_of_pot < 1.0);
//!
//! // Snapshot and inspect the root decision node.
//! let sol = Solution::from_solver(&solver, 0.0);
//! let view = SolutionView::new(sol).unwrap();
//! let root = view.node(0).unwrap();
//! assert_eq!(root.actions.unwrap().len(), 2);
//! ```
//!
//! ## Node-locked re-solve
//!
//! ```rust
//! use rivermind_solver::cfr::{DcfrParams, Solver};
//! use rivermind_solver::config::{NodeLock, Sizings, SolveConfig};
//! use rivermind_solver::nlhe::NlheGame;
//!
//! let mut cfg = SolveConfig {
//!     board: "Ks 7d 2c 8h 3d".into(),
//!     oop_range: "KK,A4s,A5s".into(),
//!     ip_range: "TT,JJ".into(),
//!     effective_stack: 10.0,
//!     starting_pot: 10.0,
//!     raise_cap: 0,
//!     ..SolveConfig::default()
//! };
//! cfg.sizings.oop.river.bet = Sizings::new(&[100.0], false);
//! cfg.sizings.ip.river.bet = Sizings::new(&[100.0], false);
//!
//! // Lock OOP at the root node ("") to always check (100% action 0, 0% action 1).
//! cfg.locks.push(NodeLock {
//!     line: String::new(),
//!     player: 0,
//!     freqs: Some(vec![1.0, 0.0]),
//!     strategy: None,
//! });
//!
//! let game = NlheGame::new(&cfg).unwrap();
//! let mut solver = Solver::new(game);
//! solver.run(100, &DcfrParams::from_config(&cfg), 0, |_, _, _| {});
//!
//! // OOP's root strategy stays frozen at 100% check across every live combo.
//! let root_strat = solver.average_strategy(0);
//! let nh = root_strat.len() / 2;
//! assert!(root_strat[..nh].iter().all(|&p| (p - 1.0).abs() < 1e-6));
//! assert!(root_strat[nh..].iter().all(|&p| p.abs() < 1e-6));
//! ```
pub mod br;
pub mod cards;
pub mod cfr;
pub mod config;
pub mod evaluator;
pub(crate) mod fit;
pub mod game;
#[cfg(test)]
pub(crate) mod games;
pub mod hh;
pub mod icm;
pub mod iso;
pub mod multiway;
pub mod nlhe;
pub mod preflop;
pub mod query;
pub mod range;
pub mod report;
pub mod rnr;
pub mod solution;
pub mod subsets;
pub mod terminal;
pub mod tree;

/// This engine build's version (`CARGO_PKG_VERSION`), as stamped into every solution.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
