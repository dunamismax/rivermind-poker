//! The Rust bundle reader against the Python reference (P9.3).
//!
//! Opens a serving bundle through read-only memory maps (checking every
//! file's SHA-256 unless `--no-verify`), then compares two digests with
//! `python -m rivermind.bots.differential`: the card buckets of every
//! hole-card pair on seeded boards of each street (`buckets`), and seeded
//! blueprint lookups in each tree: node, bucket, action tokens and served
//! probability bytes (`lookups`). Exits non-zero on the first difference.
//!
//!   cargo run --release --bin bundle-parity -- <bundle> [--boards 200]
//!     [--lookups 20000] [--seed 0] [--no-verify]

use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

use rivermind_core::bundle::{ServingBundle, bucket_report, lookup_report};
use rivermind_core::history::dumps;
use serde_json::{Map, Value, json};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn python(args: &[&str]) -> Result<Value, String> {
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
    serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())
}

fn compare(name: &str, ours: &Value, theirs: &Value) -> Result<(), String> {
    if dumps(ours) != dumps(theirs) {
        return Err(format!("{name} differs:\n  python: {}\n  rust:   {}", dumps(theirs), dumps(ours)));
    }
    Ok(())
}

fn run(args: &[String]) -> Result<Value, String> {
    let mut bundle_path: Option<String> = None;
    let (mut boards, mut lookups, mut seed, mut verify) =
        ("200".to_string(), "20000".to_string(), "0".to_string(), true);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--boards" => boards = value()?,
            "--lookups" => lookups = value()?,
            "--seed" => seed = value()?,
            "--no-verify" => verify = false,
            "--" => {}
            other if !other.starts_with("--") && bundle_path.is_none() => bundle_path = Some(other.to_string()),
            other => return Err(format!("unknown option {other}")),
        }
    }
    let bundle_arg = bundle_path.ok_or("name a serving bundle")?;
    let path = std::fs::canonicalize(&bundle_arg).map_err(|e| format!("{bundle_arg}: {e}"))?;
    let path_text = path.to_string_lossy().into_owned();
    let (boards_n, lookups_n): (usize, usize) = (
        boards.parse().map_err(|e| format!("--boards: {e}"))?,
        lookups.parse().map_err(|e| format!("--lookups: {e}"))?,
    );
    let seed_n: u32 = seed.parse().map_err(|e| format!("--seed: {e}"))?;

    let started = Instant::now();
    let bundle = ServingBundle::open(&path, verify).map_err(|e| e.to_string())?;
    let opened = started.elapsed().as_secs_f64();

    let ours = bucket_report(&bundle.tables, boards_n, seed_n);
    compare("buckets", &ours, &python(&["buckets", &path_text, "--boards", &boards, "--seed", &seed])?)?;
    let ours_lookups = lookup_report(&bundle, lookups_n, seed_n).map_err(|e| e.to_string())?;
    compare("lookups", &ours_lookups, &python(&["lookups", &path_text, "--lookups", &lookups, "--seed", &seed])?)?;

    let mut report = Map::new();
    report.insert("parity".into(), "ok".into());
    report.insert("bundle".into(), bundle_arg.into());
    report.insert("format".into(), bundle.format.into());
    report.insert("verified".into(), verify.into());
    report.insert("open_seconds".into(), json!((opened * 100.0).round() / 100.0));
    report.insert("buckets".into(), json!({"boards_per_street": boards_n}));
    report.insert("lookups".into(), ours_lookups);
    report.insert("seconds".into(), json!((started.elapsed().as_secs_f64() * 10.0).round() / 10.0));
    Ok(Value::Object(report))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(report) => {
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("bundle parity FAILED: {message}");
            ExitCode::FAILURE
        }
    }
}
