//! The Rust MCCFR trainer against the Python trainer, checkpoint for
//! checkpoint (P9.3b).
//!
//! Runs `python -m rivermind.bots.differential train`, which trains a short
//! heads-up run on one worker and prints each checkpoint's file hashes. Then
//! trains the same run in Rust twice: straight through on `--workers`
//! threads, and on one thread to the middle, stopped and resumed from its
//! checkpoint on `--workers` threads. Every checkpoint's `regrets.npy` and
//! `strategy.npy` must be the same bytes in all three. The default settings
//! are small so the run crosses linear-CFR discounts and the start of pruning.
//!
//!   cargo run --release --bin train-parity -- <card tables> [--until 51200]
//!     [--checkpoint-every 12800] [--workers 4] [--settings '<json>']

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

use rivermind_core::mccfr::{CardDealer, TrainingGame};
use rivermind_core::train::{Settings, Trainer, read_manifest};
use serde_json::{Value, json};

const SETTINGS: &str = r#"{"chunk_size": 200, "chunks_per_batch": 16, "discount_every": 6400, "discount_until": 32000, "prune_after": 19200}"#;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn python(args: &[String]) -> Result<String, String> {
    let output = Command::new("uv")
        .args(["run", "--locked", "python", "-m", "rivermind.bots.differential"])
        .args(args)
        .current_dir(root())
        .stdin(Stdio::null())
        .stderr(Stdio::inherit())
        .output()
        .map_err(|e| format!("uv: {e}"))?;
    if !output.status.success() {
        return Err(format!("differential {} exited with {}", args[0], output.status));
    }
    String::from_utf8(output.stdout).map_err(|e| e.to_string())
}

/// Each checkpoint's iteration and its regrets' and strategy's SHA-256s.
fn hashes(run: &Path) -> Result<BTreeMap<u64, (String, String)>, String> {
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(run.join("checkpoints")).map_err(|e| e.to_string())?.flatten() {
        let m = read_manifest(&entry.path(), true)?;
        let sha = |name: &str| m["files"][name]["sha256"].as_str().unwrap_or_default().to_string();
        out.insert(m["iteration"].as_u64().unwrap_or(0), (sha("regrets.npy"), sha("strategy.npy")));
    }
    Ok(out)
}

fn run(args: &[String]) -> Result<Value, String> {
    let mut tables = None;
    let (mut until, mut every, mut workers, mut settings) = (51_200u64, 12_800u64, 4usize, SETTINGS.to_string());
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--until" => until = value()?.parse().map_err(|_| "--until: not a number")?,
            "--checkpoint-every" => every = value()?.parse().map_err(|_| "--checkpoint-every: not a number")?,
            "--workers" => workers = value()?.parse().map_err(|_| "--workers: not a number")?,
            "--settings" => settings = value()?,
            "--" => {}
            other if !other.starts_with("--") && tables.is_none() => tables = Some(other.to_string()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let tables = tables.ok_or(
        "usage: train-parity <card tables> [--until N] [--checkpoint-every N] [--workers N] [--settings JSON]",
    )?;
    let tables = std::fs::canonicalize(&tables).map_err(|e| format!("{tables}: {e}"))?;
    let scratch = std::env::temp_dir().join(format!("rivermind-train-parity-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).map_err(|e| e.to_string())?;
    let result = (|| {
        let text = |p: &Path| p.display().to_string();
        let game_path = scratch.join("game.json");
        python(&["chunks".into(), text(&tables), text(&game_path), "--chunks".into(), "0".into()])?;
        let started = Instant::now();
        python(&[
            "train".into(),
            text(&tables),
            text(&scratch.join("python")),
            "--until".into(),
            until.to_string(),
            "--settings".into(),
            settings.clone(),
            "--checkpoint-every".into(),
            every.to_string(),
        ])?;
        let python_seconds = started.elapsed().as_secs_f64();
        let game = TrainingGame::read(&game_path)?;
        let dealer = CardDealer::open(&tables).map_err(|e| e.0)?;
        let parsed: Value = serde_json::from_str(&settings).map_err(|e| format!("--settings: {e}"))?;
        let s = Settings::from_json(&parsed, &game)?;
        let started = Instant::now();
        {
            let mut straight = Trainer::new(&scratch.join("rust"), s.clone(), &game, &dealer, workers)?;
            straight.train(until, Some(every), 1_000_000, |_| {})?;
        }
        let rust_seconds = started.elapsed().as_secs_f64();
        let batch = s.batch();
        let middle = (until / 2).div_ceil(batch) * batch;
        {
            let mut first = Trainer::new(&scratch.join("resumed"), s.clone(), &game, &dealer, 1)?;
            first.train(middle, Some(every), 1_000_000, |_| {})?;
        }
        {
            let mut second = Trainer::resume(&scratch.join("resumed"), &game, &dealer, workers)?;
            second.train(until, Some(every), 1_000_000, |_| {})?;
        }
        let reference = hashes(&scratch.join("python"))?;
        if reference.is_empty() {
            return Err("the Python run wrote no checkpoints".into());
        }
        let resumed = hashes(&scratch.join("resumed"))?;
        for (name, found) in [("straight", hashes(&scratch.join("rust"))?), ("resumed", resumed.clone())] {
            for (iteration, expected) in &reference {
                match found.get(iteration) {
                    Some(h) if h == expected => {}
                    Some(_) => {
                        return Err(format!("the {name} Rust run differs from Python's at iteration {iteration}"));
                    }
                    None => return Err(format!("the {name} Rust run has no checkpoint at iteration {iteration}")),
                }
            }
        }
        Ok(json!({
            "checkpoints": reference.keys().collect::<Vec<_>>(),
            "resumed_at": middle,
            "workers": workers,
            "settings": parsed,
            "python_seconds": (python_seconds * 10.0).round() / 10.0,
            "rust_seconds": (rust_seconds * 100.0).round() / 100.0,
            "last": reference.values().last().map(|(r, g)| json!({"regrets.npy": r, "strategy.npy": g})),
        }))
    })();
    let _ = std::fs::remove_dir_all(&scratch);
    result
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
