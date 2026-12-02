//! The Rust MCCFR trainer against Python's recorded runs, checkpoint for
//! checkpoint (P9.3b, P9.3c).
//!
//! Python's trainer is deleted (P9.3c). Before it went, it trained short runs
//! on the synthetic table set (`tables synthetic`, seed 0): heads-up on one
//! worker and six seats (`6max-s1`) on two processes, their checkpoints'
//! file hashes recorded in `trainer-digests.json`. This trains each recorded
//! run on these tables and abstraction in Rust twice: straight through on
//! `--workers` threads, and on one thread to the middle, stopped and resumed
//! from its checkpoint on `--workers` threads. Every checkpoint's
//! `regrets.npy` and `strategy.npy` must be Python's bytes in both. The
//! recorded settings are small, so the runs cross linear-CFR discounts and
//! the start of pruning.
//!
//!   cargo run --release --bin train-parity -- <card tables> [--abstraction hu-m1] [--workers 4]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use rivermind_core::abstraction::abstraction_named;
use rivermind_core::game::{Game, table_set};
use rivermind_core::mccfr::{CardDealer, TrainingGame};
use rivermind_core::train::{Settings, Trainer, read_manifest, recorded, table_set_id};
use serde_json::{Value, json};

/// Each checkpoint's iteration and its regrets' and strategy's SHA-256s.
fn hashes(run: &Path) -> Result<BTreeMap<String, (String, String)>, String> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(run.join("checkpoints")).map_err(|e| e.to_string())?.flatten() {
        let m = read_manifest(&entry.path(), true)?;
        let sha = |name: &str| m["files"][name]["sha256"].as_str().unwrap_or_default().to_string();
        out.insert(m["iteration"].to_string(), (sha("regrets.npy"), sha("strategy.npy")));
    }
    Ok(out)
}

fn check(
    recording: &Value,
    tables: &Path,
    game: &TrainingGame,
    dealer: &CardDealer,
    workers: usize,
    scratch: &Path,
) -> Result<Value, String> {
    let s = Settings::from_json(&recording["settings"], game)?;
    if s.to_json(game) != recording["settings"] {
        return Err(format!("{}: this trainer reads the recorded settings differently", tables.display()));
    }
    let every = recording["checkpoint_every"].as_u64().ok_or("a recording without checkpoint_every")?;
    let expected = recording["checkpoints"].as_object().ok_or("a recording without checkpoints")?;
    let until = expected.keys().filter_map(|k| k.parse::<u64>().ok()).max().ok_or("a recording without checkpoints")?;
    let started = Instant::now();
    {
        let mut straight = Trainer::new(&scratch.join("straight"), s.clone(), game, dealer, workers)?;
        straight.train(until, Some(every), 1_000_000, |_| {})?;
    }
    let rust_seconds = started.elapsed().as_secs_f64();
    let batch = s.batch();
    let middle = (until / 2).div_ceil(batch) * batch;
    {
        let mut first = Trainer::new(&scratch.join("resumed"), s.clone(), game, dealer, 1)?;
        first.train(middle, Some(every), 1_000_000, |_| {})?;
    }
    {
        let mut second = Trainer::resume(&scratch.join("resumed"), game, dealer, workers)?;
        second.train(until, Some(every), 1_000_000, |_| {})?;
    }
    for name in ["straight", "resumed"] {
        let found = hashes(&scratch.join(name))?;
        for (iteration, want) in expected {
            let want =
                (want["regrets.npy"].as_str().unwrap_or_default(), want["strategy.npy"].as_str().unwrap_or_default());
            match found.get(iteration) {
                Some((r, g)) if (r.as_str(), g.as_str()) == want => {}
                Some(_) => {
                    return Err(format!(
                        "{}: the {name} Rust run differs from Python's at iteration {iteration}",
                        recording["name"]
                    ));
                }
                None => {
                    return Err(format!(
                        "{}: the {name} Rust run has no checkpoint at iteration {iteration}",
                        recording["name"]
                    ));
                }
            }
        }
    }
    Ok(json!({
        "recording": recording["name"],
        "checkpoints": expected.keys().collect::<Vec<_>>(),
        "resumed_at": middle,
        "rust_seconds": (rust_seconds * 100.0).round() / 100.0,
    }))
}

fn run(args: &[String]) -> Result<Value, String> {
    let mut tables = None;
    let mut abstraction = "hu-m1".to_string();
    let mut workers = 4usize;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--abstraction" => abstraction = value()?,
            "--workers" => workers = value()?.parse().map_err(|_| "--workers: not a number")?,
            "--" => {}
            other if !other.starts_with("--") && tables.is_none() => tables = Some(PathBuf::from(other)),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let tables = tables.ok_or("usage: train-parity <card tables> [--abstraction hu-m1] [--workers N]")?;
    let identity = table_set_id(&tables)?;
    let doc = recorded();
    let recordings: Vec<&Value> = doc["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| r["tables"] == identity && r["settings"]["abstraction"] == abstraction.as_str())
        .collect();
    if recordings.is_empty() {
        return Err(format!(
            "Python recorded no {abstraction} run on these tables ({identity}) in trainer-digests.json"
        ));
    }
    let chosen = abstraction_named(&abstraction).ok_or(format!("unknown abstraction {abstraction}"))?;
    let (buckets, cards) = table_set(&tables)?;
    let game = TrainingGame::from_value(Game::compile(chosen, &[], buckets).training_document(cards)?)?;
    let dealer = CardDealer::open(&tables).map_err(|e| e.0)?;
    let mut reports = Vec::new();
    for (k, recording) in recordings.into_iter().enumerate() {
        let scratch = std::env::temp_dir().join(format!("rivermind-train-parity-{}-{k}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).map_err(|e| e.to_string())?;
        let report = check(recording, &tables, &game, &dealer, workers, &scratch);
        let _ = std::fs::remove_dir_all(&scratch);
        reports.push(report?);
    }
    Ok(json!({"workers": workers, "runs": reports}))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(report) => {
            println!("{}", serde_json::to_string_pretty(&report).unwrap_or_default());
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("train-parity: {e}");
            ExitCode::FAILURE
        }
    }
}
