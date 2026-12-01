//! RiverMind Poker's Rust core (P9.3).
//!
//! The no-limit hold'em engine, ported from the Python reference in
//! `rivermind/engine` and held to it byte for byte by the differential check
//! (`cargo run --release --bin engine-parity`), as the TypeScript engine is.
//! The serving-bundle reader (`bundle`) maps a bundle's files read-only and
//! looks up card buckets and served probabilities exactly as Python does
//! (`cargo run --release --bin bundle-parity -- <bundle>`).
//! Python stays the reference: a rule changes there first, with a hand-worked
//! fixture, and lands here in the same commit.

pub mod bundle;
pub mod cards;
pub mod evaluator;
pub mod history;
pub mod iso;
pub mod parity;
pub mod pots;
pub mod seating;
pub mod state;
