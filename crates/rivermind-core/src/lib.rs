//! RiverMind Poker's Rust core (P9.3).
//!
//! The no-limit hold'em engine, ported from Python's `rivermind/engine` and
//! since P9.3c the engine's reference: `engine-reference` writes the fuzzed
//! hands and evaluator digests (`fuzz`, `parity`) that the TypeScript engine
//! replays byte for byte (`pnpm engine:parity`), the hands Python's
//! differential writer wrote.
//! The serving-bundle reader (`bundle`) maps a bundle's files read-only and
//! looks up card buckets and served probabilities exactly as Python's deleted
//! reader did (`cargo run --release --bin bundle-parity -- <bundle>`, against
//! the digests it recorded).
//! The heads-up blueprint policy (`policy`) plays a bundle as Python's
//! deleted `BlueprintPolicy` did, decision for decision, drawing from a port of
//! CPython's generator (`pyrandom`); `pnpm bots:parity` holds the TypeScript
//! policy to it. It is where real-time search (P5.8) starts:
//! `search` re-solves each river decision over every hand from the
//! blueprint's ranges, `turn` solves the turn to a depth limit with the
//! blueprint's continuations at its leaves, and `cargo run --release --bin search-match -- <bundle>`
//! plays it against the blueprint.
//! The heads-up MCCFR trainer (`mccfr`, `train`, with NumPy's generator in
//! `nprandom`) computes the Python trainer's run byte for byte, much faster
//! (`chunk-parity`, `train-parity`, `mccfr-train`; P9.3b).
//! The betting trees and merged graphs compile here too (`tree`, `game`;
//! P9.3c), with the hashes Python pinned (`blueprint tree`), and a checkpoint
//! exports as a serving bundle with Python's file hashes (`export`,
//! `blueprint export`). Kuhn poker (`kuhn`) checks the trainer by exact
//! exploitability. The simple bots (`simple`, RiverMind Easy among them), the
//! six-seat policy and the nine-seat model (`multiway`) and Medium (`levels`) play as Python's did,
//! hand for hand, and write the bots' differential reference (`reference`,
//! `bots-reference`) that the TypeScript bots are held to, with the synthetic
//! bundles it plays on; the nine-seat early table trains here
//! (`nine`, `blueprint nine-train`), Python's run byte for byte.
//! Card tables build here (`tables`, `tables build`), the files Python's
//! build wrote, byte for byte.
//! The evaluation tools are here too: the duplicate match with AIVAT
//! (`duplicate`, `aivat`) and local best response (`lbr`), behind
//! `blueprint evaluate` and `blueprint lbr`, reproducing Python's reports, and
//! the model registry (`registry`, written byte for byte as Python wrote it
//! through `pyjson`) behind `blueprint promote`, `level`, `record-lbr`,
//! `override` and `champions`.
//! A rule change lands here and in TypeScript in the same commit, with a
//! hand-worked rule hand in `rule-hands.toml` (`rules`), which
//! `engine-reference rules` exports to `rules.json`.

pub mod abstraction;
pub mod adaptive;
pub mod aivat;
pub mod bundle;
pub mod cards;
pub mod coach;
pub mod coach_solver;
pub mod duplicate;
pub mod evaluator;
pub mod export;
pub mod flop;
pub mod fuzz;
pub mod game;
pub mod history;
pub mod human_prior;
pub mod icm;
pub mod iso;
pub mod kuhn;
pub mod lbr;
pub mod levels;
pub mod mccfr;
pub mod multiway;
pub mod multiway_search;
pub mod nine;
pub mod nprandom;
pub mod parity;
pub mod pbs;
pub mod phh;
pub mod pikl;
pub mod policy;
pub mod pots;
pub mod pyjson;
pub mod pyrandom;
pub mod reference;
pub mod registry;
pub mod rules;
pub mod search;
pub mod seating;
pub mod serve;
pub mod simple;
pub mod state;
pub mod suite;
pub mod tables;
pub mod train;
pub mod tree;
pub mod turn;
pub mod view;
