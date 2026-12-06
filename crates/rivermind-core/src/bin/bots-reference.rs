//! The bots' differential reference (P9.3c): what `pnpm bots:parity` holds
//! the TypeScript bots to, the bytes Python's deleted writers wrote.
//!
//!   bots-reference policies [--hands 250] [--seats 2-9] [--seed 0]
//!   bots-reference blueprint <heads-up bundle> [--decisions 2000] [--seed 0]
//!   bots-reference multiway <six-seat bundle> [--decisions 2000] [--seed 0]
//!   bots-reference nine <nine-seat model> [--medium] [--six <bundle>] [--decisions 2000] [--seed 0]
//!   bots-reference medium <bundle or nine-seat model> [--six <bundle>] [--decisions 2000] [--seed 0]
//!   bots-reference search <heads-up bundle> [--settings '{"iterations": 400}'] [--decisions 2000] [--seed 0]
//!   bots-reference buckets <bundle> [--tables <dir>] [--boards 200] [--seed 0]
//!   bots-reference synthetic <out> [--seed 0] [--abstraction hu-m1] [--depths 50,100]
//!   bots-reference synthetic-nine <out> <six-seat bundle> [--seed 0]
//!
//! The hands go to standard output, one a line (`reference.rs`). `search`
//! records the searching heads-up bot (P5.8) with its settings as the server
//! passes them (`serve.rs`), against the simple bots and the blueprint. A nine-seat
//! model names its six-seat bundle by the path it was made with, so run `nine`
//! from where that path holds, or give `--six`.

use std::collections::BTreeMap;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rivermind_core::abstraction::abstraction_named;
use rivermind_core::bundle::{BundleTables, ServingBundle, bucket_report};
use rivermind_core::fuzz::parse_seats;
use rivermind_core::levels::medium;
use rivermind_core::multiway::{MultiwayPolicy, SEATS, load_nine};
use rivermind_core::policy::BlueprintPolicy;
use rivermind_core::reference::{Players, Table, synthetic_bundle, synthetic_nine, write_main, write_policies};
use rivermind_core::search::SearchPolicy;
use rivermind_core::serve::{settings_from, shared_bundle};
use rivermind_core::simple::Bot;

fn leak<T>(value: T) -> &'static T {
    Box::leak(Box::new(value))
}

fn is_nine(path: &Path) -> bool {
    std::fs::read_to_string(path.join("manifest.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
        .and_then(|m| m["kind"].as_str().map(|k| k.starts_with("rivermind-nine")))
        .unwrap_or(false)
}

/// The blueprint of a bundle or nine-seat model, and the table it plays at.
fn blueprint_of(path: &Path, six: Option<&Path>) -> Result<(Box<dyn Bot>, Table), String> {
    if is_nine(path) {
        let (bundle, early) = load_nine(path, six)?;
        let bot = MultiwayPolicy::new(leak(bundle), Some(early)).map_err(|e| e.to_string())?;
        return Ok((Box::new(bot), Table::Multiway(SEATS)));
    }
    let bundle = leak(ServingBundle::open(path, true).map_err(|e| e.to_string())?);
    if abstraction_named(bundle.manifest["abstraction"].as_str().unwrap_or("hu-m1")).map(|a| a.seats) == Some(2) {
        Ok((Box::new(BlueprintPolicy::new(bundle).map_err(|e| e.to_string())?), Table::HeadsUp))
    } else {
        let bot = MultiwayPolicy::new(bundle, None).map_err(|e| e.to_string())?;
        let seats = bot.table();
        Ok((Box::new(bot), Table::Multiway(seats)))
    }
}

struct Options {
    positional: Vec<String>,
    named: BTreeMap<String, String>,
    medium: bool,
}

fn parse(args: &[String]) -> Result<Options, String> {
    let mut options = Options { positional: Vec::new(), named: BTreeMap::new(), medium: false };
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--medium" => options.medium = true,
            "--" => {}
            flag if flag.starts_with("--") => {
                let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
                options.named.insert(flag[2..].to_string(), value.clone());
            }
            _ => options.positional.push(arg.clone()),
        }
    }
    Ok(options)
}

fn number<T: std::str::FromStr>(options: &Options, name: &str, default: T) -> Result<T, String> {
    options.named.get(name).map_or(Ok(default), |v| v.parse().map_err(|_| format!("--{name} takes a number")))
}

fn run(args: &[String]) -> Result<(), String> {
    let mode = args.first().ok_or(
        "name a mode: policies, blueprint, multiway, nine, medium, search, buckets, synthetic or synthetic-nine",
    )?;
    let options = parse(&args[1..])?;
    let seed: u64 = number(&options, "seed", 0)?;
    let decisions: usize = number(&options, "decisions", 2_000)?;
    let target = || options.positional.first().map(PathBuf::from).ok_or_else(|| format!("{mode} needs a path"));
    let six = options.named.get("six").map(PathBuf::from);
    let stdout = std::io::stdout();
    let mut out = BufWriter::new(stdout.lock());
    match mode.as_str() {
        "policies" => {
            let seats = parse_seats(options.named.get("seats").map_or("2-9", String::as_str))?;
            write_policies(&mut out, number(&options, "hands", 250)?, &seats, seed)?;
        }
        "blueprint" | "multiway" | "nine" | "medium" => {
            let path = target()?;
            let (blueprint, table) = blueprint_of(&path, six.as_deref())?;
            let wanted = match mode.as_str() {
                "blueprint" => Some(Table::HeadsUp),
                "multiway" => (table != Table::HeadsUp && !is_nine(&path)).then_some(table),
                "nine" => is_nine(&path).then_some(table),
                _ => Some(table),
            };
            if wanted != Some(table) {
                return Err(format!("{} is not a model for {mode}", path.display()));
            }
            let mut kept: BTreeMap<&'static str, Box<dyn Bot>> = BTreeMap::new();
            kept.insert("blueprint", blueprint);
            let main = if mode == "medium" || options.medium {
                kept.insert("medium", Box::new(medium(blueprint_of(&path, six.as_deref())?.0)));
                "medium"
            } else {
                "blueprint"
            };
            write_main(&mut out, &mut Players { kept, main: Some(main) }, table, decisions, seed)?;
        }
        "search" => {
            let bundle = shared_bundle(&target()?)?;
            let settings = settings_from(options.named.get("settings").map_or("{}", String::as_str))?;
            let mut kept: BTreeMap<&'static str, Box<dyn Bot>> = BTreeMap::new();
            kept.insert(
                "blueprint",
                Box::new(BlueprintPolicy::new(std::sync::Arc::clone(&bundle)).map_err(|e| e.to_string())?),
            );
            kept.insert("search", Box::new(SearchPolicy::new(bundle, settings).map_err(|e| e.to_string())?));
            write_main(&mut out, &mut Players { kept, main: Some("search") }, Table::HeadsUp, decisions, seed)?;
        }
        "buckets" => {
            let path = target()?;
            let boards: usize = number(&options, "boards", 200)?;
            let report = match options.named.get("tables") {
                Some(tables) => {
                    let tables = BundleTables::open_table_set(Path::new(tables)).map_err(|e| e.to_string())?;
                    bucket_report(&tables, boards, seed as u32)
                }
                None => {
                    let bundle = ServingBundle::open(&path, true).map_err(|e| e.to_string())?;
                    bucket_report(&bundle.tables, boards, seed as u32)
                }
            };
            writeln!(out, "{}", serde_json::to_string(&report).map_err(|e| e.to_string())?)
                .map_err(|e| e.to_string())?;
        }
        "synthetic" => {
            let abstraction = options.named.get("abstraction").map_or("hu-m1", String::as_str);
            let depths: Vec<i64> = options
                .named
                .get("depths")
                .map_or("50,100", String::as_str)
                .split(',')
                .map(|d| d.trim().parse().map_err(|_| format!("depth {d:?}")))
                .collect::<Result<_, _>>()?;
            synthetic_bundle(&target()?, seed, abstraction, &depths)?;
        }
        "synthetic-nine" => {
            let six = options.positional.get(1).ok_or("synthetic-nine needs a six-seat bundle")?;
            let six = std::fs::canonicalize(six).map_err(|e| format!("{six}: {e}"))?;
            synthetic_nine(&target()?, &six, seed)?;
        }
        other => return Err(format!("unknown mode {other}")),
    }
    out.flush().map_err(|e| e.to_string())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("bots-reference: {message}");
            ExitCode::FAILURE
        }
    }
}
