//! Blueprint tools in Rust (P9.3c), replacing `rivermind-poker blueprint`'s
//! commands one by one.
//!
//!   blueprint tree [--abstraction hu-m1] [--depths 50,100] [--against <bundle>]
//!     Compile each depth class's tree or graph (the abstraction's own depth
//!     classes unless `--depths` names some) and print its nodes, widths and
//!     SHA-256. With `--against`, check every tree against a bundle's
//!     `trees.json`, field for field (sizes and stack-to-pot ratios included).
//!   blueprint game <out> --tables <dir> [--abstraction hu-m1]
//!     Write the heads-up game for `mccfr-train --game` (it compiles the same
//!     game itself from `--tables` when no game is given).
//!   blueprint export <checkpoint> --out <dir> [--tables <dir>]
//!     Export a checkpoint and the card tables it was trained with as a
//!     serving bundle, with the file hashes Python's export writes; `--tables`
//!     names a copy of the tables when they have moved. A nine-seat
//!     checkpoint (`nine-train`) exports as its early table, `early.u8`.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rivermind_core::abstraction::{Abstraction, abstraction_named};
use rivermind_core::export::export_any;
use rivermind_core::game::{Game, table_set};
use serde_json::{Value, json};

fn abstraction(name: &str) -> Result<&'static Abstraction, String> {
    abstraction_named(name).ok_or(format!("unknown abstraction {name:?}; use hu-m1 or 6max-s1"))
}

fn tree(args: &[String]) -> Result<(), String> {
    let mut chosen = "hu-m1".to_string();
    let mut against: Option<PathBuf> = None;
    let mut depths: Vec<i64> = Vec::new();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--abstraction" => chosen = it.next().ok_or("--abstraction needs a value")?.clone(),
            "--against" => against = Some(PathBuf::from(it.next().ok_or("--against needs a bundle")?)),
            "--depths" => {
                let list = it.next().ok_or("--depths needs a list such as 50,100")?;
                depths = list
                    .split(',')
                    .map(|d| d.trim().parse().map_err(|_| format!("--depths: not a number: {d}")))
                    .collect::<Result<_, _>>()?;
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let abstraction = abstraction(&chosen)?;
    let trees = Game::compile(abstraction, &depths, [0; 4]).trees;
    let summaries: Vec<Value> = trees.iter().map(|t| t.summary()).collect();
    println!("{}", serde_json::to_string_pretty(&summaries).unwrap());
    if let Some(bundle) = against {
        let recorded = read_json(&bundle.join("trees.json"))?;
        let recorded = recorded.as_array().ok_or("trees.json is not a list of trees")?;
        if recorded.len() != trees.len() {
            return Err(format!("the bundle has {} trees, {chosen} compiles {}", recorded.len(), trees.len()));
        }
        for (tree, theirs) in trees.iter().zip(recorded) {
            let ours = tree.document();
            let fields = ours.as_object().unwrap();
            for (key, value) in fields {
                if theirs.get(key) != Some(value) {
                    return Err(format!(
                        "{} at {} big blinds differs from the bundle in {key:?}",
                        tree.abstraction, tree.depth
                    ));
                }
            }
            if theirs.as_object().map(|o| o.len()) != Some(fields.len()) {
                return Err(format!("the bundle's tree at {} big blinds has fields this one has not", tree.depth));
            }
        }
        println!("{}", json!({"against": bundle.display().to_string(), "trees": trees.len(), "identical": true}));
    }
    Ok(())
}

fn game(args: &[String]) -> Result<(), String> {
    let mut out = None;
    let mut tables = None;
    let mut chosen = "hu-m1".to_string();
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--tables" => tables = Some(PathBuf::from(it.next().ok_or("--tables needs a directory")?)),
            "--abstraction" => chosen = it.next().ok_or("--abstraction needs a value")?.clone(),
            other if !other.starts_with("--") && out.is_none() => out = Some(PathBuf::from(other)),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let usage = "usage: blueprint game <out> --tables <dir> [--abstraction hu-m1]";
    let (out, tables) = (out.ok_or(usage)?, tables.ok_or(usage)?);
    let (buckets, cards) = table_set(&tables)?;
    let game = Game::compile(abstraction(&chosen)?, &[], buckets);
    let doc = game.training_document(cards)?;
    let text = serde_json::to_string(&doc).map_err(|e| e.to_string())? + "\n";
    std::fs::write(&out, text).map_err(|e| format!("{}: {e}", out.display()))?;
    let shas: Vec<String> = game.trees.iter().map(|t| t.sha256()).collect();
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"out": out.display().to_string(), "size": game.size(), "trees": shas}))
            .unwrap()
    );
    Ok(())
}

fn export(args: &[String]) -> Result<(), String> {
    let (mut checkpoint, mut out, mut tables) = (None, None, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--out" => out = Some(PathBuf::from(it.next().ok_or("--out needs a directory")?)),
            "--tables" => tables = Some(PathBuf::from(it.next().ok_or("--tables needs a directory")?)),
            other if !other.starts_with("--") && checkpoint.is_none() => checkpoint = Some(PathBuf::from(other)),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let usage = "usage: blueprint export <checkpoint> --out <dir> [--tables <dir>]";
    let (checkpoint, out) = (checkpoint.ok_or(usage)?, out.ok_or(usage)?);
    let manifest = export_any(&checkpoint, &out, tables.as_deref())?;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({
            "out": out.display().to_string(),
            "format": manifest["format"],
            "kind": manifest["kind"],
            "files": manifest["files"],
        }))
        .unwrap()
    );
    Ok(())
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("tree") => tree(&args[1..]),
        Some("game") => game(&args[1..]),
        Some("export") => export(&args[1..]),
        _ => Err("usage: blueprint tree [--abstraction NAME] [--against BUNDLE] | blueprint game OUT --tables DIR \
                      | blueprint export CHECKPOINT --out DIR [--tables DIR]"
            .into()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("blueprint: {e}");
            ExitCode::FAILURE
        }
    }
}
