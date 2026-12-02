//! The engine's reference outputs (P9.3c), which `web/scripts/engine-parity.ts`
//! (`pnpm engine:parity`) holds the TypeScript engine to, and the long fuzz.
//! Ported from Python's `rivermind.engine.differential` and `fuzz`, whose
//! bytes and counts it reproduces.
//!
//!   engine-reference hands [--hands 625] [--seats 2-9] [--seed 0]
//!       one line per fuzzed hand: the hand record, the final state document
//!       and the SHA-256 of every state, legal-action set and text history,
//!       tab-separated
//!   engine-reference evaluator [--size 7] [--hands 100000] [--seed 0] [--all-five]
//!       a digest of the evaluator's ranks for a SplitMix32 sample of five-,
//!       six- or seven-card hands, or for every five-card hand, as JSON
//!   engine-reference fuzz [--hands 1000] [--seats 2-9] [--seed 0]
//!       random legal play with every invariant checked after every action
//!       and nearby illegal actions refused, summarized as JSON; the long run
//!       after an engine change is `--hands 100000`
//!   engine-reference bench [--hands 20000] [--seats 2,6,9] [--repeats 5] [--seed 0] [--view]
//!       random self-play speed on one core, as Python's deleted `bench.py`
//!       measured it: hands and actions a second at each seat count (with
//!       `--view`, a seat view built for every decision too)
//!   engine-reference rules [--out PATH] [--check]
//!       `rules.json` from the hand-worked rule hands of
//!       `crates/rivermind-core/rule-hands.toml` (`rivermind_core::rules`),
//!       written to `web/src/lib/server/engine/rules.json`, or with `--check`
//!       compared with it (exit 1 when it is stale)

use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use rivermind_core::fuzz::{bench, parse_seats, run};
use rivermind_core::history::dumps;
use rivermind_core::parity::{all_five_card_hands, evaluator_report, sample_hands, write_hands};
use rivermind_core::rules::{HANDS, RULES_JSON, read_hands, rules_json};
use serde_json::{Map, json};

fn usage() -> String {
    "usage: engine-reference hands|evaluator|fuzz|bench|rules [--hands N] [--seats 2-9] [--seed S] \
     [--size 5|6|7] [--all-five] [--repeats N] [--view] [--out PATH] [--check]"
        .into()
}

struct Options {
    hands: Option<usize>,
    seats: Option<String>,
    seed: i64,
    size: usize,
    all_five: bool,
    repeats: usize,
    view: bool,
    out: Option<PathBuf>,
    check: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options {
        hands: None,
        seats: None,
        seed: 0,
        size: 7,
        all_five: false,
        repeats: 5,
        view: false,
        out: None,
        check: false,
    };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--hands" => options.hands = Some(value()?.parse().map_err(|e| format!("--hands: {e}"))?),
            "--seats" => options.seats = Some(value()?),
            "--seed" => options.seed = value()?.parse().map_err(|e| format!("--seed: {e}"))?,
            "--size" => {
                options.size = value()?.parse().map_err(|e| format!("--size: {e}"))?;
                if !(5..=7).contains(&options.size) {
                    return Err("--size must be 5, 6 or 7".into());
                }
            }
            "--all-five" => options.all_five = true,
            "--repeats" => options.repeats = value()?.parse().map_err(|e| format!("--repeats: {e}"))?,
            "--view" => options.view = true,
            "--out" => options.out = Some(PathBuf::from(value()?)),
            "--check" => options.check = true,
            "--" => {}
            other => return Err(format!("unknown option {other}\n{}", usage())),
        }
    }
    Ok(options)
}

fn command(name: &str, options: &Options) -> Result<(), String> {
    match name {
        "hands" => {
            let seats = parse_seats(options.seats.as_deref().unwrap_or("2-9"))?;
            let stdout = std::io::stdout();
            let mut out = BufWriter::new(stdout.lock());
            write_hands(&mut out, options.hands.unwrap_or(625), &seats, options.seed).map_err(|e| e.to_string())?;
            out.flush().map_err(|e| e.to_string())
        }
        "evaluator" => {
            let mut description = Map::new();
            let report = if options.all_five {
                description.insert("all_five".into(), true.into());
                evaluator_report(all_five_card_hands(), description)
            } else {
                // SplitMix32 takes the seed's low 32 bits, as Python's masks it.
                let seed = options.seed as u32;
                description.insert("size".into(), options.size.into());
                description.insert("seed".into(), options.seed.into());
                evaluator_report(sample_hands(options.size, options.hands.unwrap_or(100_000), seed), description)
            };
            println!("{}", dumps(&report));
            Ok(())
        }
        "fuzz" => {
            let seats = parse_seats(options.seats.as_deref().unwrap_or("2-9"))?;
            let started = Instant::now();
            let mut report = run(options.hands.unwrap_or(1_000), &seats, options.seed)?;
            report["seconds"] = json!((started.elapsed().as_secs_f64() * 10.0).round() / 10.0);
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
            Ok(())
        }
        "bench" => {
            let seats = parse_seats(options.seats.as_deref().unwrap_or("2,6,9"))?;
            let hands = options.hands.unwrap_or(20_000);
            let report = bench(&seats, hands, options.repeats.max(1), options.seed.max(0) as u64, options.view);
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
            Ok(())
        }
        "rules" => {
            let path = options
                .out
                .clone()
                .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(RULES_JSON));
            let hands = read_hands(HANDS)?;
            let text = rules_json(&hands)?;
            if options.check {
                let current = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
                if current != text {
                    return Err(format!("{} is stale: run engine-reference rules", path.display()));
                }
                println!("{} is current ({} rule hands)", path.display(), hands.len());
            } else {
                std::fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))?;
                println!("wrote {} rule hands to {}", hands.len(), path.display());
            }
            Ok(())
        }
        _ => Err(usage()),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((name, rest)) = args.split_first() else {
        eprintln!("{}", usage());
        return ExitCode::from(2);
    };
    match parse(rest).and_then(|options| command(name, &options)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("engine-reference: {message}");
            ExitCode::FAILURE
        }
    }
}
