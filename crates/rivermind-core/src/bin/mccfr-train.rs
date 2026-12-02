//! Train a blueprint, heads-up or at six seats, with the Rust MCCFR trainer (P9.3b).
//!
//! The trees are compiled in Rust from `--abstraction` (P9.3c), or read from a
//! game file (`blueprint game`, `--game`); the cards come from a card table
//! set. Checkpoints are the deleted Python trainer's format (P9.3c), so its
//! runs resume here, and `blueprint export`, `evaluate`, `info` and
//! `strategy` read them.
//!
//!   cargo run --release --bin mccfr-train -- <run> --tables <dir> [--abstraction hu-m1 | --game <game.json>]
//!     --until <iterations> [--resume] [--workers N] [--checkpoint-every N] [--keep 2]
//!     [--seed 0] [--chunk-size 1000] [--chunks-per-batch 64] [--discount-every 1000000]
//!     [--discount-until 40000000] [--prune-after 20000000] [--prune-probability 0.95]
//!     [--prune-threshold -10000000] [--regret-floor -11000000] [--scheme linear|dcfr|pcfr+]
//!
//! Ctrl-C or SIGTERM stops at the end of the current batch and writes a
//! checkpoint; `--resume` continues from it, the same bytes as a run never
//! stopped. Run long trainings at `nice -n 19`.
//!
//! `--scheme dcfr` discounts as discounted CFR does, and `--scheme pcfr+` trains
//! as predictive CFR+ does (each measured better than linear on Kuhn poker;
//! linear stays the default until a real abstraction says otherwise).

use std::path::PathBuf;
use std::process::ExitCode;

use rivermind_core::abstraction::abstraction_named;
use rivermind_core::game::{Game, table_set};
use rivermind_core::mccfr::{CardDealer, TrainingGame};
use rivermind_core::train::{Scheme, Settings, Trainer, latest_checkpoint, stop_on_signals, stop_requested};
use serde_json::json;

fn run(args: &[String]) -> Result<(), String> {
    let mut run = None;
    let (mut game, mut tables, mut until) = (None, None, None);
    let mut abstraction: Option<String> = None;
    let mut resume = false;
    let mut workers = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let mut checkpoint_every = Some(10_000_000u64);
    let mut keep = 2usize;
    let mut s = Settings::default();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{arg} needs a value"));
        fn num<T: std::str::FromStr>(name: &str, v: String) -> Result<T, String> {
            v.parse().map_err(|_| format!("{name}: not a number: {v}"))
        }
        match arg.as_str() {
            "--game" => game = Some(PathBuf::from(value()?)),
            "--abstraction" => abstraction = Some(value()?),
            "--tables" => tables = Some(PathBuf::from(value()?)),
            "--until" => until = Some(num::<u64>(arg, value()?)?),
            "--resume" => resume = true,
            "--workers" => workers = num(arg, value()?)?,
            "--checkpoint-every" => checkpoint_every = Some(num(arg, value()?)?).filter(|&n: &u64| n > 0),
            "--keep" => keep = num(arg, value()?)?,
            "--seed" => s.seed = num(arg, value()?)?,
            "--chunk-size" => s.chunk_size = num(arg, value()?)?,
            "--chunks-per-batch" => s.chunks_per_batch = num(arg, value()?)?,
            "--discount-every" => s.discount_every = num(arg, value()?)?,
            "--discount-until" => s.discount_until = num(arg, value()?)?,
            "--prune-after" => s.prune_after = num(arg, value()?)?,
            "--prune-probability" => s.prune_probability = num(arg, value()?)?,
            "--prune-threshold" => s.prune_threshold = num(arg, value()?)?,
            "--regret-floor" => s.regret_floor = num(arg, value()?)?,
            "--scheme" => s.scheme = Scheme::named(&value()?)?,
            "--" => {}
            other if !other.starts_with("--") && run.is_none() => run = Some(PathBuf::from(other)),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let usage = "usage: mccfr-train <run> --tables <dir> --until <iterations> [--abstraction hu-m1 | --game <game.json>] [--resume] [options]";
    let (run, tables, until) = (run.ok_or(usage)?, tables.ok_or(usage)?, until.ok_or(usage)?);
    let game = match (game, abstraction) {
        (Some(_), Some(_)) => return Err("pass --game or --abstraction, not both".into()),
        (Some(path), None) => TrainingGame::read(&path)?,
        (None, name) => {
            let name = name.unwrap_or_else(|| "hu-m1".into());
            let chosen = abstraction_named(&name).ok_or(format!("unknown abstraction {name:?}"))?;
            let (buckets, cards) = table_set(&tables)?;
            TrainingGame::from_value(Game::compile(chosen, &[], buckets).training_document(cards)?)?
        }
    };
    let dealer = CardDealer::open(&tables).map_err(|e| e.0)?;
    if game.cards.get("sha256").is_some() && dealer_sha(&tables)? != game.cards["sha256"] {
        return Err("the card tables are not the set the game was written with".into());
    }
    let mut trainer = if resume {
        Trainer::resume(&run, &game, &dealer, workers)?
    } else {
        if latest_checkpoint(&run).is_some() {
            return Err(format!("{} already has checkpoints: pass --resume", run.display()));
        }
        Trainer::new(&run, s, &game, &dealer, workers)?
    };
    stop_on_signals();
    let progress = trainer.train(until, checkpoint_every, keep, |p| {
        let line = json!({
            "iteration": p.iteration,
            "batch": p.batch,
            "seconds": (p.seconds * 10.0).round() / 10.0,
            "iterations_per_second": if p.seconds > 0.0 { (p.iteration as f64 / p.seconds).round() } else { 0.0 },
            "checkpoint": p.checkpoint.as_ref().map(|c| c.display().to_string()),
        });
        if p.checkpoint.is_some() || p.batch % 100 == 0 {
            println!("{line}");
        }
    })?;
    if stop_requested() {
        eprintln!("mccfr-train: stopped at the end of a batch; continue with --resume");
    }
    println!(
        "{}",
        json!({"done": progress.iteration, "seconds": (progress.seconds * 10.0).round() / 10.0, "checkpoint": progress.checkpoint.map(|c| c.display().to_string())})
    );
    Ok(())
}

/// The table set's SHA-256s as its manifest records them (`CardTables.sha256`).
fn dealer_sha(tables: &std::path::Path) -> Result<serde_json::Value, String> {
    let text =
        std::fs::read_to_string(tables.join("manifest.json")).map_err(|e| format!("{}: {e}", tables.display()))?;
    let manifest: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let files = manifest["files"].as_object().ok_or("the table set's manifest lists no files")?;
    Ok(serde_json::Value::Object(files.iter().map(|(k, v)| (k.clone(), v["sha256"].clone())).collect()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("mccfr-train: {e}");
            ExitCode::FAILURE
        }
    }
}
