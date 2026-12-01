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

use std::io::{BufWriter, Write};
use std::process::ExitCode;
use std::time::Instant;

use rivermind_core::fuzz::{parse_seats, run};
use rivermind_core::history::dumps;
use rivermind_core::parity::{all_five_card_hands, evaluator_report, sample_hands, write_hands};
use serde_json::{Map, json};

fn usage() -> String {
    "usage: engine-reference hands|evaluator|fuzz [--hands N] [--seats 2-9] [--seed S] [--size 5|6|7] [--all-five]"
        .into()
}

struct Options {
    hands: Option<usize>,
    seats: String,
    seed: i64,
    size: usize,
    all_five: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options { hands: None, seats: "2-9".into(), seed: 0, size: 7, all_five: false };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--hands" => options.hands = Some(value()?.parse().map_err(|e| format!("--hands: {e}"))?),
            "--seats" => options.seats = value()?,
            "--seed" => options.seed = value()?.parse().map_err(|e| format!("--seed: {e}"))?,
            "--size" => {
                options.size = value()?.parse().map_err(|e| format!("--size: {e}"))?;
                if !(5..=7).contains(&options.size) {
                    return Err("--size must be 5, 6 or 7".into());
                }
            }
            "--all-five" => options.all_five = true,
            "--" => {}
            other => return Err(format!("unknown option {other}\n{}", usage())),
        }
    }
    Ok(options)
}

fn command(name: &str, options: &Options) -> Result<(), String> {
    match name {
        "hands" => {
            let seats = parse_seats(&options.seats)?;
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
            let seats = parse_seats(&options.seats)?;
            let started = Instant::now();
            let mut report = run(options.hands.unwrap_or(1_000), &seats, options.seed)?;
            report["seconds"] = json!((started.elapsed().as_secs_f64() * 10.0).round() / 10.0);
            println!("{}", serde_json::to_string_pretty(&report).unwrap());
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
