//! The Rust MCCFR chunk against the Python trainer's (P9.3b).
//!
//! Runs `python -m rivermind.bots.differential chunks`, which writes the
//! heads-up game for the Rust trainer and runs MCCFR chunks from the given
//! regrets as the trainer does, printing SHA-256s of each chunk's regret and
//! strategy changes. Runs the same chunks in Rust and requires the same
//! bytes: the same info sets in the same order, the same rounded regret
//! changes and the same strategy sums. Exits non-zero on the first difference,
//! and reports each side's time.
//!
//!   cargo run --release --bin chunk-parity -- <card tables> [--regrets <regrets.npy>]
//!     [--chunks 4] [--size 1000] [--first 0] [--seed 0] [--prune-after 0]

use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

use rivermind_core::mccfr::{CardDealer, Chunk, Regrets, TrainingGame, run_chunk};
use serde_json::{Value, json};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn absolute(path: &str) -> PathBuf {
    let p = PathBuf::from(path);
    if p.is_absolute() { p } else { std::env::current_dir().unwrap_or_default().join(p) }
}

fn run(args: &[String]) -> Result<Value, String> {
    let mut tables = None;
    let mut regrets = None;
    let (mut chunks, mut size, mut first, mut seed, mut prune_after) =
        ("4".to_string(), "1000".to_string(), "0".to_string(), "0".to_string(), "0".to_string());
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--regrets" => regrets = Some(value()?),
            "--chunks" => chunks = value()?,
            "--size" => size = value()?,
            "--first" => first = value()?,
            "--seed" => seed = value()?,
            "--prune-after" => prune_after = value()?,
            "--" => {}
            other if !other.starts_with("--") && tables.is_none() => tables = Some(other.to_string()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let tables = absolute(&tables.ok_or("usage: chunk-parity <card tables> [--regrets <regrets.npy>] [--chunks N] [--size N] [--first N] [--seed N] [--prune-after N]")?);
    let parse = |name: &str, v: &str| v.parse::<u64>().map_err(|e| format!("--{name}: {e}"));
    let (n_chunks, n_size, n_first, n_seed, n_prune) = (
        parse("chunks", &chunks)?,
        parse("size", &size)?,
        parse("first", &first)?,
        parse("seed", &seed)?,
        parse("prune-after", &prune_after)?,
    );

    let game_path = std::env::temp_dir().join(format!("rivermind-chunk-parity-{}.json", std::process::id()));
    let tables_text = tables.display().to_string();
    let game_text = game_path.display().to_string();
    let mut python_args = vec!["chunks".to_string(), tables_text, game_text];
    if let Some(r) = &regrets {
        python_args.extend(["--regrets".to_string(), absolute(r).display().to_string()]);
    }
    for (flag, v) in [
        ("--chunks", &chunks),
        ("--size", &size),
        ("--first", &first),
        ("--seed", &seed),
        ("--prune-after", &prune_after),
    ] {
        python_args.extend([flag.to_string(), v.clone()]);
    }
    let output = Command::new("uv")
        .args(["run", "--locked", "python", "-m", "rivermind.bots.differential"])
        .args(&python_args)
        .current_dir(root())
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("uv: {e}"))?;
    if !output.status.success() {
        return Err(format!("differential chunks exited with {}", output.status));
    }
    let reference = String::from_utf8(output.stdout).map_err(|e| e.to_string())?;
    let game = TrainingGame::read(&game_path);
    let _ = std::fs::remove_file(&game_path);
    let game = game?;
    let dealer = CardDealer::open(&tables).map_err(|e| e.0)?;
    let zeros;
    let mapped;
    let values: &[i32] = match &regrets {
        Some(r) => {
            mapped = Regrets::open(&absolute(r)).map_err(|e| e.0)?;
            mapped.as_slice()
        }
        None => {
            zeros = vec![0i32; game.size];
            &zeros
        }
    };
    let (mut python_seconds, mut rust_seconds, mut nodes) = (0.0, 0.0, 0u64);
    let mut checked = 0;
    for (k, line) in reference.lines().enumerate() {
        let expected: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let chunk = Chunk {
            index: n_first + k as u64,
            first: (n_first + k as u64) * n_size,
            size: n_size as usize,
            seed: n_seed,
            prune_after: n_prune,
            prune_probability: 0.95,
            prune_threshold: -10_000_000,
        };
        let started = Instant::now();
        let result = run_chunk(&game, values, &dealer, &chunk)?;
        rust_seconds += started.elapsed().as_secs_f64();
        python_seconds += expected["seconds"].as_f64().unwrap_or(0.0);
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
        checked += 1;
    }
    if checked as u64 != n_chunks {
        return Err(format!("Python wrote {checked} chunks of {n_chunks}"));
    }
    let iterations = n_chunks * n_size;
    Ok(json!({
        "chunks": checked,
        "iterations": iterations,
        "nodes": nodes,
        "python_iterations_per_second": (iterations as f64 / python_seconds).round(),
        "rust_iterations_per_second": (iterations as f64 / rust_seconds).round(),
        "speedup": ((python_seconds / rust_seconds) * 10.0).round() / 10.0,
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
