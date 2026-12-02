//! The Rust MCCFR chunk against Python's recorded chunks (P9.3b, P9.3c).
//!
//! Python's trainer is deleted (P9.3c). Before it went, its `differential
//! chunks` wrote SHA-256s of each chunk's regret and strategy changes on the
//! synthetic table set and on `hu-m1`, from zeros and from saved regrets;
//! they are recorded in `trainer-digests.json`. This runs the chunks a
//! recording names in Rust and requires the same bytes: the same info sets in
//! the same order, the same rounded regret changes and the same strategy
//! sums. The game is compiled in Rust (`--abstraction`, as `mccfr-train`
//! does). Exits non-zero on the first difference, or when nothing was
//! recorded for these tables, regrets and settings.
//!
//!   cargo run --release --bin chunk-parity -- <card tables> [--regrets <regrets.npy>]
//!     [--chunks 4] [--size 1000] [--first 0] [--seed 0] [--prune-after 0]
//!
//! Recorded: synthetic seed 0 from zeros (`--chunks 4`, and `--chunks 3
//! --size 500`), and from the synthetic heads-up run's checkpoint 51200
//! (`train-parity`'s settings, `--first 40`); `hu-m1` from zeros, and from
//! `hu-m1-s0-1024m`'s regrets (`--first 1000000`).

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use rivermind_core::abstraction::abstraction_named;
use rivermind_core::game::{Game, table_set};
use rivermind_core::mccfr::{CardDealer, Chunk, Regrets, TrainingGame, run_chunk};
use rivermind_core::train::{file_sha256, recorded, table_set_id};
use serde_json::{Value, json};

fn run(args: &[String]) -> Result<Value, String> {
    let mut tables = None;
    let mut regrets = None;
    let (mut chunks, mut size, mut first, mut seed, mut prune_after) = (4u64, 1000u64, 0u64, 0u64, 0u64);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{arg} needs a value"));
        let mut number = || -> Result<u64, String> { value()?.parse().map_err(|e| format!("{arg}: {e}")) };
        match arg.as_str() {
            "--regrets" => regrets = Some(PathBuf::from(value()?)),
            "--chunks" => chunks = number()?,
            "--size" => size = number()?,
            "--first" => first = number()?,
            "--seed" => seed = number()?,
            "--prune-after" => prune_after = number()?,
            "--" => {}
            other if !other.starts_with("--") && tables.is_none() => tables = Some(PathBuf::from(other)),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let tables = tables.ok_or("usage: chunk-parity <card tables> [--regrets <regrets.npy>] [--chunks N] [--size N] [--first N] [--seed N] [--prune-after N]")?;
    let identity = table_set_id(&tables)?;
    let regrets_sha = regrets.as_ref().map(|r| file_sha256(r)).transpose()?;
    let doc = recorded();
    let wanted = json!({"tables": identity, "seed": seed, "size": size, "first": first, "prune_after": prune_after, "regrets": regrets_sha});
    let recording = doc["chunks"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| ["tables", "seed", "size", "first", "prune_after", "regrets"].iter().all(|k| r[*k] == wanted[*k]))
        .ok_or_else(|| format!("Python recorded no chunks for {wanted} in trainer-digests.json"))?;
    let expected = recording["chunks"].as_array().ok_or("a recording without chunks")?;
    if chunks as usize > expected.len() {
        return Err(format!("Python recorded {} chunks of these, not {chunks}", expected.len()));
    }

    let abstraction = recording["abstraction"].as_str().unwrap_or("hu-m1");
    let chosen = abstraction_named(abstraction).ok_or(format!("unknown abstraction {abstraction}"))?;
    let (buckets, cards) = table_set(&tables)?;
    let game = TrainingGame::from_value(Game::compile(chosen, &[], buckets).training_document(cards)?)?;
    let dealer = CardDealer::open(&tables).map_err(|e| e.0)?;
    let zeros;
    let mapped;
    let values: &[i32] = match &regrets {
        Some(r) => {
            mapped = Regrets::open(r).map_err(|e| e.0)?;
            mapped.as_slice()
        }
        None => {
            zeros = vec![0i32; game.size];
            &zeros
        }
    };
    if values.len() != game.size {
        return Err(format!("the regrets hold {} values, not this game's {}", values.len(), game.size));
    }
    let (mut rust_seconds, mut nodes) = (0.0, 0u64);
    for (k, expected) in expected.iter().take(chunks as usize).enumerate() {
        let chunk = Chunk {
            index: first + k as u64,
            first: (first + k as u64) * size,
            size: size as usize,
            seed,
            prune_after,
            prune_probability: 0.95,
            prune_threshold: -10_000_000,
        };
        let started = Instant::now();
        let result = run_chunk(&game, values, &dealer, &chunk)?;
        rust_seconds += started.elapsed().as_secs_f64();
        nodes += result.nodes;
        let [rs, rd, ss, sd] = result.digests();
        let found = json!({
            "index": chunk.index,
            "nodes": result.nodes,
            "regret_slots": [result.regret_slots.len(), rs],
            "regret_deltas": rd,
            "strategy_slots": [result.strategy_slots.len(), ss],
            "strategy_deltas": sd,
        });
        for key in ["index", "nodes", "regret_slots", "regret_deltas", "strategy_slots", "strategy_deltas"] {
            if found[key] != expected[key] {
                return Err(format!(
                    "chunk {}: {key} differs: Python {} and Rust {}",
                    chunk.index, expected[key], found[key]
                ));
            }
        }
    }
    let iterations = chunks * size;
    let python_seconds = recording["python_seconds"].as_f64().unwrap_or(0.0) * chunks as f64 / expected.len() as f64;
    Ok(json!({
        "recording": recording["name"],
        "chunks": chunks,
        "iterations": iterations,
        "nodes": nodes,
        "rust_iterations_per_second": (iterations as f64 / rust_seconds).round(),
        "speedup_over_recorded_python": ((python_seconds / rust_seconds) * 10.0).round() / 10.0,
    }))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(report) => {
            println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("chunk-parity: {e}");
            ExitCode::FAILURE
        }
    }
}
