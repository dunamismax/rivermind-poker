//! The Rust heads-up policy against the Python reference (P5.8).
//!
//! Runs `python -m rivermind.bots.differential decisions`, which plays
//! heads-up hands of a serving bundle's blueprint against the simple bots and
//! itself, the blueprint drawing from a generator of its own. For each hand it
//! replays the deal through the Rust engine: the opponents' actions as
//! recorded, and the blueprint's from the Rust `BlueprintPolicy` with a
//! `PythonRandom` seeded as Python's was. Every blueprint action and its
//! probabilities, and the policy's statistics after each hand, must be the
//! same. Exits non-zero on the first difference, and reports the Rust
//! policy's speed.
//!
//!   cargo run --release --bin policy-parity -- <bundle> [--decisions 20000]
//!     [--seed 0] [--no-verify]

use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use rivermind_core::bundle::ServingBundle;
use rivermind_core::history::{dumps, history_from_dict};
use rivermind_core::policy::{BlueprintPolicy, coverage};
use rivermind_core::pyrandom::PythonRandom;
use rivermind_core::state::{apply, start_hand};
use rivermind_core::view::seat_view;
use serde_json::{Map, Value, json};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn python(args: &[&str]) -> Result<String, String> {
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

fn probabilities_doc(probabilities: &Option<Vec<f64>>) -> Value {
    match probabilities {
        Some(p) => json!(p),
        None => Value::Null,
    }
}

/// Replay one line; the number of blueprint decisions it held.
fn check_hand(number: usize, line: &str, policy: &mut BlueprintPolicy, spent: &mut Duration) -> Result<usize, String> {
    let (meta_text, record_text) = line.split_once('\t').ok_or("a line without a tab")?;
    let meta: Value = serde_json::from_str(meta_text).map_err(|e| e.to_string())?;
    let record: Value = serde_json::from_str(record_text).map_err(|e| e.to_string())?;
    let history = history_from_dict(&record).map_err(|e| e.to_string())?;
    let bots: Vec<&str> = meta["bots"].as_array().ok_or("no bots")?.iter().filter_map(Value::as_str).collect();
    let seed: u64 = meta["seed"].as_str().ok_or("no seed")?.parse().map_err(|e| format!("seed: {e}"))?;
    let expected = meta["probabilities"].as_array().ok_or("no probabilities")?;
    let mut rng = PythonRandom::new(seed);
    let fail = |what: String| format!("hand {number} (line {}): {what}", number + 1);

    policy.new_hand();
    let mut state = start_hand(history.config, &history.starting_stacks, history.button, &history.deck)
        .map_err(|e| fail(e.to_string()))?;
    let mut made = 0;
    for (k, recorded) in history.actions.iter().enumerate() {
        let seat = state.to_act.ok_or_else(|| fail("the hand ended early".into()))?;
        if bots[seat] == "blueprint" {
            let view = seat_view(&state, seat);
            let started = Instant::now();
            let action = policy.act(&view, &mut rng).map_err(|e| fail(e.to_string()))?;
            *spent += started.elapsed();
            if action != *recorded {
                return Err(fail(format!("action {k}: python {recorded:?}, rust {action:?}")));
            }
            let theirs = expected.get(made).ok_or_else(|| fail("more blueprint decisions than python made".into()))?;
            let ours = probabilities_doc(&policy.last_probabilities);
            if ours != *theirs {
                return Err(fail(format!("probabilities of action {k}: python {theirs}, rust {ours}")));
            }
            made += 1;
        }
        state = apply(&state, *recorded).map_err(|e| fail(e.to_string()))?;
    }
    if made != expected.len() {
        return Err(fail(format!("python made {} blueprint decisions, rust {made}", expected.len())));
    }
    let stats = json!(policy.stats);
    if dumps(&stats) != dumps(&meta["stats"]) {
        return Err(fail(format!("statistics: python {}, rust {}", dumps(&meta["stats"]), dumps(&stats))));
    }
    Ok(made)
}

fn run(args: &[String]) -> Result<Value, String> {
    let mut bundle_path: Option<String> = None;
    let (mut decisions, mut seed, mut verify) = ("20000".to_string(), "0".to_string(), true);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--decisions" => decisions = value()?,
            "--seed" => seed = value()?,
            "--no-verify" => verify = false,
            "--" => {}
            other if !other.starts_with("--") && bundle_path.is_none() => bundle_path = Some(other.to_string()),
            other => return Err(format!("unknown option {other}")),
        }
    }
    let bundle_arg = bundle_path.ok_or("name a heads-up serving bundle")?;
    let path = std::fs::canonicalize(&bundle_arg).map_err(|e| format!("{bundle_arg}: {e}"))?;
    let path_text = path.to_string_lossy().into_owned();
    decisions.parse::<usize>().map_err(|e| format!("--decisions: {e}"))?;
    seed.parse::<u64>().map_err(|e| format!("--seed: {e}"))?;

    let started = Instant::now();
    let bundle = ServingBundle::open(&path, verify).map_err(|e| e.to_string())?;
    let mut policy = BlueprintPolicy::new(&bundle).map_err(|e| e.to_string())?;
    let reference = python(&["decisions", &path_text, "--decisions", &decisions, "--seed", &seed])?;
    let mut spent = Duration::ZERO;
    let (mut hands, mut made) = (0usize, 0usize);
    for (number, line) in reference.lines().enumerate() {
        made += check_hand(number, line, &mut policy, &mut spent)?;
        hands += 1;
    }
    if hands == 0 {
        return Err("the reference wrote no hands".into());
    }
    let mut report = Map::new();
    report.insert("parity".into(), "ok".into());
    report.insert("bundle".into(), bundle_arg.into());
    report.insert("verified".into(), verify.into());
    report.insert("hands".into(), hands.into());
    report.insert("decisions".into(), made.into());
    report.insert("stats".into(), coverage(&policy.stats));
    report.insert("microseconds_per_decision".into(), json!((spent.as_secs_f64() * 1e7 / made as f64).round() / 10.0));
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
            eprintln!("policy parity FAILED: {message}");
            ExitCode::FAILURE
        }
    }
}
