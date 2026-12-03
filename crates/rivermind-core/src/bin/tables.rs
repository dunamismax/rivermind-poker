//! Card tables in Rust (P9.3c), replacing `rivermind-poker tables`.
//!
//!   tables build [--out artifacts/tables/hu-m1] [--name hu-m1] [--seed 0]
//!     [--method equity|emd] [--emd_river_clusters 50] [--emd_turn_clusters 32]
//!     [--flop_buckets 1000] [--turn_buckets 1000] [--river_buckets 1000]
//!     [--sample 500000] [--max_iter 300] [--threads N] [--limit N]
//!     Build a table set with exact equities and seeded k-means (`--method equity`
//!     writes the files Python's `tables build` wrote, byte for byte; `--method emd`
//!     builds Ganzfried & Sandholm (2014) potential-aware EMD tables, P9.13).
//!     `--limit` builds only the first classes of each street, for tests.
//!   tables verify <dir>
//!     Check every file against the manifest's SHA-256s; exits 1 on a missing,
//!     extra or changed file.
//!   tables bucket <dir> <hole> [<board>]
//!     Print the bucket of HOLE (such as AsKd) on BOARD (such as Qh7c2s).
//!   tables synthetic <out> [--seed 0] [--buckets 40] [--classes 7]
//!     A synthetic set with random buckets, for the trainer's checks (P9.3b):
//!     the files Python's `differential synthetic-tables` wrote.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rivermind_core::bundle::BundleTables;
use rivermind_core::cards::cards;
use rivermind_core::tables::{Method, Settings, build, verify, write_synthetic};
use serde_json::json;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("build") => build_command(&args[1..]),
        Some("verify") => verify_command(&args[1..]),
        Some("bucket") => bucket_command(&args[1..]),
        Some("synthetic") => synthetic_command(&args[1..]),
        _ => Err("usage: tables build|verify|bucket|synthetic (see the source's header)".into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn build_command(args: &[String]) -> Result<(), String> {
    let mut settings = Settings::default();
    let mut out = PathBuf::from("artifacts/tables/hu-m1");
    let mut threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{arg} needs a value"));
        let number = |v: String| v.parse::<usize>().map_err(|_| format!("{arg}: not a whole number: {v}"));
        match arg.as_str() {
            "--out" => out = PathBuf::from(value()?),
            "--name" => settings.abstraction = value()?,
            "--method" => settings.method = Method::named(&value()?)?,
            "--emd_river_clusters" => settings.emd_river_clusters = number(value()?)?,
            "--emd_turn_clusters" => settings.emd_turn_clusters = number(value()?)?,
            "--seed" => settings.seed = number(value()?)? as u64,
            "--flop_buckets" => settings.flop_buckets = number(value()?)?,
            "--turn_buckets" => settings.turn_buckets = number(value()?)?,
            "--river_buckets" => settings.river_buckets = number(value()?)?,
            "--sample" => settings.sample = number(value()?)?,
            "--max_iter" => settings.max_iter = number(value()?)?,
            "--threads" => threads = number(value()?)?,
            "--limit" => settings.limit = Some(number(value()?)?),
            other => return Err(format!("unknown option {other}")),
        }
    }
    let manifest = build(&out, &settings, threads.max(1))?;
    let shown = json!({"out": out.display().to_string(), "build": manifest["build"], "files": manifest["files"]});
    println!("{}", serde_json::to_string_pretty(&shown).map_err(|e| e.to_string())?);
    Ok(())
}

fn verify_command(args: &[String]) -> Result<(), String> {
    let [path] = args else { return Err("usage: tables verify <dir>".into()) };
    let bad = verify(Path::new(path))?;
    if !bad.is_empty() {
        return Err(format!("differ from the manifest: {}", bad.join(", ")));
    }
    println!("{path}: every file matches its manifest");
    Ok(())
}

fn bucket_command(args: &[String]) -> Result<(), String> {
    let (path, hole, board) = match args {
        [path, hole] => (path, hole, ""),
        [path, hole, board] => (path, hole, board.as_str()),
        _ => return Err("usage: tables bucket <dir> <hole> [<board>]".into()),
    };
    let hole = cards(hole).filter(|h| h.len() == 2).ok_or(format!("not two hole cards: {hole}"))?;
    let board = if board.is_empty() { Vec::new() } else { cards(board).ok_or(format!("not a board: {board}"))? };
    let tables = BundleTables::open_table_set(Path::new(path)).map_err(|e| e.0)?;
    let found = tables.bucket([hole[0], hole[1]], &board).map_err(|e| e.0)?;
    println!("{found}");
    Ok(())
}

fn synthetic_command(args: &[String]) -> Result<(), String> {
    let (mut out, mut seed, mut buckets, mut classes) = (None, 0u64, 40usize, 7usize);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{arg} needs a value"));
        let number = |v: String| v.parse::<usize>().map_err(|_| format!("{arg}: not a whole number: {v}"));
        match arg.as_str() {
            "--seed" => seed = number(value()?)? as u64,
            "--buckets" => buckets = number(value()?)?,
            "--classes" => classes = number(value()?)?,
            other if !other.starts_with("--") && out.is_none() => out = Some(PathBuf::from(other)),
            other => return Err(format!("unknown option {other}")),
        }
    }
    let out = out.ok_or("usage: tables synthetic <out> [--seed 0] [--buckets 40] [--classes 7]")?;
    write_synthetic(&out, seed, buckets, classes)?;
    println!("{}", out.display());
    Ok(())
}
