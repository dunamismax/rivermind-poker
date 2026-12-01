//! The Rust bots against the Python reference (P9.3c).
//!
//! Runs one of `python -m rivermind.bots.differential`'s existing writers and
//! plays each recorded hand again with the Rust bots, every seat drawing from
//! one `PythonRandom` seeded as Python's was. The hand record must come out
//! byte for byte the same, and for a blueprint its probabilities at every
//! decision and its statistics after each hand. Exits non-zero on the first
//! difference.
//!
//!   bots-parity policies [--hands 300] [--seats 2-9] [--seed 0]
//!   bots-parity blueprint <heads-up bundle> [--decisions 20000] [--seed 0]
//!   bots-parity multiway <six-seat bundle> [--decisions 20000] [--seed 0]
//!   bots-parity nine <nine-seat model> [--six <six-seat bundle>] [--decisions 20000] [--seed 0]
//!   bots-parity medium <bundle or nine-seat model> [--decisions 20000] [--seed 0]
//!
//! A nine-seat model names its six-seat bundle by a path from the repository's
//! root, so run `nine` and a nine-seat `medium` from there, or give `--six`.

use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::time::Instant;

use std::collections::HashMap;

use rivermind_core::bundle::ServingBundle;
use rivermind_core::history::{dumps, hand_record, history_from_dict};
use rivermind_core::levels::medium;
use rivermind_core::multiway::{MultiwayPolicy, load_nine};
use rivermind_core::policy::{BlueprintPolicy, coverage};
use rivermind_core::pyrandom::PythonRandom;
use rivermind_core::simple::{Bot, simple_bot};
use rivermind_core::state::{apply, start_hand};
use rivermind_core::view::seat_view;
use serde_json::{Map, Value, json};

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

const MAX_ACTIONS: usize = 4_000;

/// The bots that keep state across hands: the blueprint and Medium, which
/// the reference plays from one object each for the whole run.
struct Table {
    bots: HashMap<&'static str, Box<dyn Bot>>,
    /// The bot whose decisions the reference records: `blueprint` or `medium`.
    main: Option<&'static str>,
}

/// Play one line's hand again; the number of the main bot's decisions in it.
fn check_hand(number: usize, line: &str, table: &mut Table) -> Result<usize, String> {
    let fail = |what: String| format!("hand {number} (line {}): {what}", number + 1);
    let (meta_text, record_text) = line.split_once('\t').ok_or("a line without a tab")?;
    let meta: Value = serde_json::from_str(meta_text).map_err(|e| e.to_string())?;
    let record: Value = serde_json::from_str(record_text).map_err(|e| e.to_string())?;
    let history = history_from_dict(&record).map_err(|e| e.to_string())?;
    let names: Vec<String> =
        meta["bots"].as_array().ok_or("no bots")?.iter().filter_map(|v| v.as_str().map(String::from)).collect();
    let seed: u64 = meta["seed"].as_str().ok_or("no seed")?.parse().map_err(|e| format!("seed: {e}"))?;
    let mut rng = PythonRandom::new(seed);
    let mut simple: Vec<Option<Box<dyn Bot>>> = names.iter().map(|n| simple_bot(n)).collect();
    for bot in table.bots.values_mut() {
        bot.new_hand();
    }
    let mut state = start_hand(history.config, &history.starting_stacks, history.button, &history.deck)
        .map_err(|e| fail(e.to_string()))?;
    let (mut probabilities, mut strong) = (Vec::new(), Vec::new());
    let mut steps = 0;
    while !state.is_over() {
        let seat = state.to_act.ok_or_else(|| fail("no seat to act".into()))?;
        let view = seat_view(&state, seat);
        let name = names[seat].as_str();
        let action = if let Some(bot) = table.bots.get_mut(name) {
            let action = bot.act(&view, &mut rng).map_err(|e| fail(e.to_string()))?;
            if Some(name) == table.main {
                probabilities.push(match bot.last_probabilities() {
                    Some(p) => json!(p),
                    None => Value::Null,
                });
            }
            action
        } else {
            let bot = simple[seat].as_mut().ok_or_else(|| fail(format!("unknown bot {name:?}")))?;
            bot.act(&view, &mut rng).map_err(|e| fail(e.to_string()))?
        };
        if name == "medium" && table.main == Some("medium") {
            strong.push(table.bots["medium"].last_strong().map_or(Value::Null, Value::from));
        }
        state = apply(&state, action).map_err(|e| fail(format!("{action:?}: {e}")))?;
        steps += 1;
        if steps > MAX_ACTIONS {
            return Err(fail("the hand did not end".into()));
        }
    }
    let ours = dumps(&hand_record(&state));
    let theirs = dumps(&record);
    if ours != theirs {
        return Err(fail(format!("records differ\npython {theirs}\nrust   {ours}")));
    }
    let Some(main) = table.main else { return Ok(0) };
    let expected = &meta["probabilities"];
    if Value::Array(probabilities.clone()) != *expected {
        return Err(fail(format!("probabilities: python {expected}, rust {}", Value::Array(probabilities))));
    }
    if main == "medium" && Value::Array(strong.clone()) != meta["strong"] {
        return Err(fail(format!("strong: python {}, rust {}", meta["strong"], Value::Array(strong))));
    }
    let stats = json!(table.bots[main].stats().unwrap_or_default());
    if dumps(&stats) != dumps(&meta["stats"]) {
        return Err(fail(format!("statistics: python {}, rust {}", dumps(&meta["stats"]), dumps(&stats))));
    }
    Ok(probabilities.len())
}

fn leak<T>(value: T) -> &'static T {
    Box::leak(Box::new(value))
}

fn is_nine(path: &std::path::Path) -> bool {
    std::fs::read_to_string(path.join("manifest.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|m| m["kind"].as_str().map(|k| k.starts_with("rivermind-nine")))
        .unwrap_or(false)
}

/// The blueprint of a bundle or nine-seat model: heads-up, six-seat or nine-seat.
fn blueprint_of(path: &std::path::Path, six: Option<&str>) -> Result<Box<dyn Bot>, String> {
    if is_nine(path) {
        let (bundle, early) = load_nine(path, six.map(std::path::Path::new))?;
        return Ok(Box::new(MultiwayPolicy::new(leak(bundle), Some(early)).map_err(|e| e.to_string())?));
    }
    let bundle = leak(ServingBundle::open(path, true).map_err(|e| e.to_string())?);
    if bundle.manifest["abstraction"] == "hu-m1" {
        Ok(Box::new(BlueprintPolicy::new(bundle).map_err(|e| e.to_string())?))
    } else {
        Ok(Box::new(MultiwayPolicy::new(bundle, None).map_err(|e| e.to_string())?))
    }
}

fn run(args: &[String]) -> Result<Value, String> {
    let mode = args.first().ok_or("name a mode: policies, blueprint, multiway, nine or medium")?.clone();
    let mut target: Option<String> = None;
    let mut six: Option<String> = None;
    let mut options: Vec<String> = Vec::new();
    let mut it = args[1..].iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--hands" | "--seats" | "--seed" | "--decisions" => {
                options.push(arg.clone());
                options.push(it.next().cloned().ok_or_else(|| format!("{arg} needs a value"))?);
            }
            "--six" => six = Some(it.next().cloned().ok_or("--six needs a value")?),
            "--" => {}
            other if !other.starts_with("--") && target.is_none() => target = Some(other.to_string()),
            other => return Err(format!("unknown option {other}")),
        }
    }
    let started = Instant::now();
    let mut table = Table { bots: HashMap::new(), main: None };
    let mut reference_args = vec![mode.clone()];
    if mode != "policies" {
        let given = target.as_deref().ok_or("name a bundle or a nine-seat model")?;
        let path = std::fs::canonicalize(given).map_err(|e| format!("{given}: {e}"))?;
        let nine = is_nine(&path);
        match mode.as_str() {
            "blueprint" | "multiway" | "nine" => {
                table.bots.insert("blueprint", blueprint_of(&path, six.as_deref())?);
                table.main = Some("blueprint");
            }
            "medium" => {
                table.bots.insert("blueprint", blueprint_of(&path, six.as_deref())?);
                table.bots.insert("medium", Box::new(medium(blueprint_of(&path, six.as_deref())?)));
                table.main = Some("medium");
                if nine {
                    reference_args = vec!["nine".into(), "--medium".into()];
                }
            }
            other => return Err(format!("unknown mode {other}")),
        }
        reference_args.push(path.to_string_lossy().into_owned());
    }
    reference_args.extend(options);
    let reference = python(&reference_args)?;
    let (mut hands, mut made) = (0usize, 0usize);
    for (number, line) in reference.lines().enumerate() {
        made += check_hand(number, line, &mut table)?;
        hands += 1;
    }
    if hands == 0 {
        return Err("the reference wrote no hands".into());
    }
    let mut report = Map::new();
    report.insert("parity".into(), "ok".into());
    report.insert("mode".into(), mode.into());
    report.insert("hands".into(), hands.into());
    if let Some(main) = table.main {
        report.insert("decisions".into(), made.into());
        report.insert("stats".into(), coverage(&table.bots[main].stats().unwrap_or_default()));
    }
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
            eprintln!("bots-parity: {message}");
            ExitCode::FAILURE
        }
    }
}
