//! The Rust bundle reader against Python's recorded reports (P9.3, P9.3c).
//!
//! Opens a serving bundle through read-only memory maps (checking every
//! file's SHA-256 unless `--no-verify`), then compares two digests with the
//! ones Python's deleted reader wrote for the same bundle, recorded in
//! `bundle-digests.json` by its files' hashes (`bundle_identity`): the card buckets of every
//! hole-card pair on 200 seeded boards of each street (`buckets`), and 20,000
//! seeded blueprint lookups in each tree: node, bucket, action tokens and
//! served probability bytes (`lookups`). The recorded bundles are the kept
//! heads-up and six-seat champions and the synthetic bundles `bots-reference
//! synthetic` writes at seed 0. Exits non-zero on a difference, or on a bundle
//! with no recorded reports.
//!
//!   cargo run --release --bin bundle-parity -- <bundle> [--no-verify]

use std::process::ExitCode;
use std::time::Instant;

use rivermind_core::bundle::{
    RECORDED_BOARDS, RECORDED_LOOKUPS, RECORDED_SEED, ServingBundle, bucket_report, bundle_identity, lookup_report,
    recorded_reports,
};
use rivermind_core::history::dumps;
use serde_json::{Map, Value, json};

fn compare(name: &str, ours: &Value, theirs: &Value) -> Result<(), String> {
    if dumps(ours) != dumps(theirs) {
        return Err(format!("{name} differs:\n  python: {}\n  rust:   {}", dumps(theirs), dumps(ours)));
    }
    Ok(())
}

fn run(args: &[String]) -> Result<Value, String> {
    let mut bundle_path: Option<String> = None;
    let mut verify = true;
    for arg in args {
        match arg.as_str() {
            "--no-verify" => verify = false,
            "--" => {}
            other if !other.starts_with("--") && bundle_path.is_none() => bundle_path = Some(other.to_string()),
            other => return Err(format!("unknown option {other}")),
        }
    }
    let bundle_arg = bundle_path.ok_or("name a serving bundle")?;
    let path = std::fs::canonicalize(&bundle_arg).map_err(|e| format!("{bundle_arg}: {e}"))?;
    let identity = bundle_identity(&path).map_err(|e| e.to_string())?;
    let (recorded, buckets, lookups) = recorded_reports(&identity)
        .ok_or_else(|| format!("{bundle_arg} (identity {identity}) has no recorded reports in bundle-digests.json"))?;

    let started = Instant::now();
    let bundle = ServingBundle::open(&path, verify).map_err(|e| e.to_string())?;
    let opened = started.elapsed().as_secs_f64();

    compare("buckets", &bucket_report(&bundle.tables, RECORDED_BOARDS, RECORDED_SEED), &buckets)?;
    let ours_lookups = lookup_report(&bundle, RECORDED_LOOKUPS, RECORDED_SEED).map_err(|e| e.to_string())?;
    compare("lookups", &ours_lookups, &lookups)?;

    let mut report = Map::new();
    report.insert("parity".into(), "ok".into());
    report.insert("bundle".into(), bundle_arg.into());
    report.insert("recorded".into(), recorded.into());
    report.insert("format".into(), bundle.format.into());
    report.insert("verified".into(), verify.into());
    report.insert("open_seconds".into(), json!((opened * 100.0).round() / 100.0));
    report.insert("buckets".into(), json!({"boards_per_street": RECORDED_BOARDS}));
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
