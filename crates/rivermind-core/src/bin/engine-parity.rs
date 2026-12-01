//! Differential test of the Rust engine against the Python reference (P9.3),
//! the counterpart of `web/scripts/engine-parity.ts`.
//!
//! Runs `python -m rivermind.engine.differential` through uv from the
//! repository root, replays every hand it writes and checks that the hand
//! record, the final state document and the digest of every intermediate
//! state, legal-action set and text history are byte-identical, then compares
//! evaluator digests. Exits non-zero on the first difference.
//!
//!   cargo run --release --bin engine-parity -- [--hands 625] [--seats 2-9]
//!     [--seed 0] [--evaluator-hands 100000] [--all-five] [--skip-hands]

use std::io::{BufRead, BufReader, Read};
use std::path::PathBuf;
use std::process::{Child, Command, ExitCode, Stdio};
use std::time::Instant;

use rivermind_core::history::{dumps, replay_record};
use rivermind_core::parity::{all_five_card_hands, evaluator_report, hand_line, sample_hands};
use serde_json::{Map, Value, json};

struct Options {
    hands: String,
    seats: String,
    seed: String,
    evaluator_hands: usize,
    all_five: bool,
    skip_hands: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        hands: "625".into(),
        seats: "2-9".into(),
        seed: "0".into(),
        evaluator_hands: 100_000,
        all_five: false,
        skip_hands: false,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--hands" => options.hands = value()?,
            "--seats" => options.seats = value()?,
            "--seed" => options.seed = value()?,
            "--evaluator-hands" => options.evaluator_hands = value()?.parse().map_err(|e| format!("{e}"))?,
            "--all-five" => options.all_five = true,
            "--skip-hands" => options.skip_hands = true,
            "--" => {}
            other => return Err(format!("unknown option {other}")),
        }
    }
    Ok(options)
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn python(args: &[&str]) -> Child {
    Command::new("uv")
        .args(["run", "--locked", "python", "-m", "rivermind.engine.differential"])
        .args(args)
        .current_dir(root())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("uv starts")
}

fn first_difference(ours: &str, theirs: &str) -> String {
    let (a, b) = (ours.as_bytes(), theirs.as_bytes());
    let i = a.iter().zip(b).take_while(|(x, y)| x == y).count();
    let window = |s: &str| {
        let lo = s.floor_char_boundary(i.saturating_sub(60));
        let hi = s.ceil_char_boundary((i + 60).min(s.len()));
        s[lo..hi].to_string()
    };
    format!("at byte {i}:\n  python: {}\n  rust:   {}", window(theirs), window(ours))
}

// On a failure the program exits at once, so the child is not waited for.
#[allow(clippy::zombie_processes)]
fn check_hands(options: &Options) -> Result<u64, String> {
    let mut child = python(&["hands", "--hands", &options.hands, "--seats", &options.seats, "--seed", &options.seed]);
    let reader = BufReader::new(child.stdout.take().unwrap());
    let mut count = 0u64;
    for line in reader.lines() {
        let line = line.map_err(|e| e.to_string())?;
        let expected: Vec<&str> = line.split('\t').collect();
        if expected.len() != 3 {
            return Err(format!("line {} does not have three fields", count + 1));
        }
        let record: Value = serde_json::from_str(expected[0]).map_err(|e| e.to_string())?;
        let state =
            replay_record(&record).map_err(|e| format!("line {} did not replay: {e}\n  {}", count + 1, expected[0]))?;
        let actual = hand_line(&state);
        for (i, name) in ["hand record", "final state", "digest"].iter().enumerate() {
            if actual[i] != expected[i] {
                return Err(format!(
                    "line {}: {name} differs {}",
                    count + 1,
                    first_difference(&actual[i], expected[i])
                ));
            }
        }
        count += 1;
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("differential hands exited with {status}"));
    }
    if count == 0 {
        return Err("the reference wrote no hands".into());
    }
    Ok(count)
}

#[allow(clippy::zombie_processes)]
fn python_report(args: &[&str]) -> Result<Value, String> {
    let mut all = vec!["evaluator"];
    all.extend_from_slice(args);
    let mut child = python(&all);
    let mut text = String::new();
    child.stdout.take().unwrap().read_to_string(&mut text).map_err(|e| e.to_string())?;
    let status = child.wait().map_err(|e| e.to_string())?;
    if !status.success() {
        return Err(format!("differential evaluator exited with {status}"));
    }
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn check_evaluator(args: &[&str], ours: Value) -> Result<Value, String> {
    let expected = python_report(args)?;
    if dumps(&ours) != dumps(&expected) {
        return Err(format!(
            "evaluator {} differs:\n  python: {}\n  rust:   {}",
            args.join(" "),
            dumps(&expected),
            dumps(&ours)
        ));
    }
    Ok(ours)
}

fn run(options: &Options) -> Result<Value, String> {
    let started = Instant::now();
    let mut report = Map::new();
    report.insert("parity".into(), "ok".into());
    if !options.skip_hands {
        report.insert("hands".into(), check_hands(options)?.into());
    }
    let seed: u32 = options.seed.parse().map_err(|e| format!("--seed: {e}"))?;
    if options.evaluator_hands > 0 {
        let mut reports = Vec::new();
        for size in [5usize, 6, 7] {
            let (size_text, hands_text, seed_text) =
                (size.to_string(), options.evaluator_hands.to_string(), options.seed.clone());
            let mut description = Map::new();
            description.insert("size".into(), size.into());
            description.insert("seed".into(), seed.into());
            let ours = evaluator_report(sample_hands(size, options.evaluator_hands, seed), description);
            reports.push(check_evaluator(&["--size", &size_text, "--hands", &hands_text, "--seed", &seed_text], ours)?);
        }
        report.insert("evaluator".into(), Value::Array(reports));
    }
    if options.all_five {
        let mut description = Map::new();
        description.insert("all_five".into(), true.into());
        let ours = evaluator_report(all_five_card_hands(), description);
        report.insert("all_five".into(), check_evaluator(&["--all-five"], ours)?);
    }
    report.insert("seconds".into(), json!((started.elapsed().as_secs_f64() * 10.0).round() / 10.0));
    Ok(Value::Object(report))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = parse(&args).and_then(|options| run(&options));
    match result {
        Ok(report) => {
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("engine parity FAILED: {message}");
            ExitCode::FAILURE
        }
    }
}
