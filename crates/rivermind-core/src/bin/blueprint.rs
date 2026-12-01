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
//!   blueprint nine-train <out> --bundle <six-seat bundle> --batches N
//!     [--chunks 16] [--per-chunk 125] [--seed 0] [--easy 0] [--threads N]
//!     Train the nine-seat model's early table on a six-seat bundle and write
//!     a checkpoint (P5.6, option 1): Python's `nine-train` run, byte for byte.
//!   blueprint evaluate <model> --name NAME [--out docs/evaluations] [--deals 20000]
//!     [--seed 0] [--against OPPONENT@STACK_BB]... [--level medium] [--seats N]
//!     [--aivat] [--threads N]
//!     Duplicate matches of a serving bundle or a nine-seat model against each
//!     opponent of a plan (the P5.4 plan by default), written to OUT/NAME.json
//!     and OUT/NAME.md: Python's `blueprint evaluate`, deal for deal.
//!   blueprint lbr <model> --name NAME [--out docs/evaluations] [--deals 10000]
//!     [--seed 0] [--stack 100] [--size 1/2]... [--samples 1000] [--seats N]
//!     [--threads N]
//!     Local best response against a serving bundle or a nine-seat model
//!     (P9.1): a lower bound on its exploitability, written to OUT/NAME.json
//!     and OUT/NAME.md. Heads-up LBR plays every decision; at a table it sits
//!     in one seat beside copies of the model and plays its local best
//!     response once one opponent is left. Python's `blueprint lbr`, deal for deal.
//!   blueprint gate <report.json> [--incumbent SPEC] [--lbr <report> --incumbent-lbr <report>]
//!     The P5.5 promotion gate on an evaluation report, and with both LBR
//!     reports the gate's LBR rule (P9.1); prints the verdict and exits 1
//!     when it fails.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rivermind_core::abstraction::{Abstraction, abstraction_named};
use rivermind_core::duplicate::{self, DEFAULT_PLAN, Spec, candidate_for, evaluate, render_markdown, shell_join};
use rivermind_core::export::export_any;
use rivermind_core::game::{Game, table_set};
use rivermind_core::lbr;
use rivermind_core::nine::{Settings, train_checkpoint};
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

fn nine_train(args: &[String]) -> Result<(), String> {
    let mut out: Option<PathBuf> = None;
    let mut bundle: Option<PathBuf> = None;
    let mut settings = Settings { batches: 0, chunks: 16, per_chunk: 125, seed: 0, easy: 0.0 };
    let mut threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let mut name: Option<String> = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        let number = |v: String| v.parse::<u64>().map_err(|e| format!("{arg}: {e}"));
        match arg.as_str() {
            "--bundle" => bundle = Some(PathBuf::from(value()?)),
            "--batches" => settings.batches = number(value()?)?,
            "--chunks" => settings.chunks = number(value()?)?,
            "--per-chunk" => settings.per_chunk = number(value()?)?,
            "--seed" => settings.seed = number(value()?)?,
            "--easy" => settings.easy = value()?.parse().map_err(|e| format!("--easy: {e}"))?,
            "--threads" => threads = number(value()?)? as usize,
            "--name" => name = Some(value()?),
            other if !other.starts_with("--") && out.is_none() => out = Some(PathBuf::from(other)),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let usage = "usage: blueprint nine-train <out> --bundle <six-seat bundle> --batches N";
    let (out, bundle) = (out.ok_or(usage)?, bundle.ok_or(usage)?);
    if settings.batches == 0 || settings.chunks == 0 || settings.per_chunk == 0 {
        return Err("--batches, --chunks and --per-chunk must be positive".into());
    }
    if out.exists() {
        return Err(format!("{} exists", out.display()));
    }
    let every = (settings.batches / 20).max(1);
    let batches = settings.batches;
    let deals = settings.chunks * settings.per_chunk;
    let manifest = train_checkpoint(&out, &bundle, &settings, threads, name.as_deref(), |b, rollouts, seconds| {
        if b % every == 0 || b == batches {
            eprintln!(
                "{}",
                json!({"batch": b, "deals": b * deals, "rollouts": rollouts, "seconds": (seconds * 10.0).round() / 10.0})
            );
        }
    })?;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"checkpoint": out.display().to_string(), "training": manifest["training"], "files": manifest["files"]}))
            .unwrap()
    );
    Ok(())
}

fn evaluate_command(args: &[String]) -> Result<(), String> {
    let mut model: Option<PathBuf> = None;
    let mut name: Option<String> = None;
    let mut out = PathBuf::from("docs/evaluations");
    let (mut deals, mut seed) = (20_000u64, 0u64);
    let mut against: Vec<String> = Vec::new();
    let mut level: Option<String> = None;
    let mut seats: Option<usize> = None;
    let mut aivat = false;
    let mut threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        let number = |v: String| v.parse::<u64>().map_err(|e| format!("{arg}: {e}"));
        match arg.as_str() {
            "--name" => name = Some(value()?),
            "--out" => out = PathBuf::from(value()?),
            "--deals" => deals = number(value()?)?,
            "--seed" => seed = number(value()?)?,
            "--against" => against.push(value()?),
            "--level" => level = Some(value()?),
            "--seats" => seats = Some(number(value()?)? as usize),
            "--threads" => threads = number(value()?)? as usize,
            "--aivat" => aivat = true,
            other if !other.starts_with("--") && model.is_none() => model = Some(PathBuf::from(other)),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let usage = "usage: blueprint evaluate <model> --name NAME [--against OPPONENT@STACK_BB]...";
    let (model, name) = (model.ok_or(usage)?, name.ok_or(usage)?);
    if deals == 0 {
        return Err("--deals must be positive".into());
    }
    let candidate = candidate_for(&model, level.as_deref())?;
    let mut plan = Vec::new();
    for item in &against {
        let (opponent, stack) =
            item.rsplit_once('@').ok_or(format!("--against takes OPPONENT@STACK_BB, not {item:?}"))?;
        let stack: i64 = stack.parse().map_err(|_| format!("--against takes OPPONENT@STACK_BB, not {item:?}"))?;
        plan.push((Spec::parse(opponent)?, stack));
    }
    if plan.is_empty() {
        plan = DEFAULT_PLAN.iter().map(|&(o, s)| (Spec::parse(o).expect("a simple bot"), s)).collect();
    }
    let started = std::time::Instant::now();
    let mut report = evaluate(&candidate, &plan, duplicate::Settings { deals, seed, seats, aivat, threads }, |r| {
        let (lo, hi) =
            (r["ci95_bb_per_100"][0].as_f64().unwrap_or(0.0), r["ci95_bb_per_100"][1].as_f64().unwrap_or(0.0));
        eprintln!(
            "{} at {} bb: {:+.2} bb/100 ({lo:+.2} to {hi:+.2})",
            r["opponent"].as_str().unwrap_or(""),
            r["stack_bb"],
            r["bb_per_100"].as_f64().unwrap_or(0.0)
        );
    })?;
    let mut argv: Vec<String> = ["crates/target/release/blueprint", "evaluate"].map(String::from).to_vec();
    argv.extend([
        model.display().to_string(),
        "--name".into(),
        name.clone(),
        "--out".into(),
        out.display().to_string(),
    ]);
    argv.extend(["--deals".into(), deals.to_string(), "--seed".into(), seed.to_string()]);
    for item in &against {
        argv.extend(["--against".into(), item.clone()]);
    }
    if let Some(level) = &level {
        argv.extend(["--level".into(), level.clone()]);
    }
    if let Some(seats) = seats {
        argv.extend(["--seats".into(), seats.to_string()]);
    }
    if aivat {
        argv.push("--aivat".into());
    }
    let command = shell_join(&argv);
    report["command"] = json!(command);
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let json_path = out.join(format!("{name}.json"));
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())? + "\n";
    std::fs::write(&json_path, text).map_err(|e| format!("{}: {e}", json_path.display()))?;
    let md_path = out.join(format!("{name}.md"));
    std::fs::write(&md_path, render_markdown(&report, &name, &command))
        .map_err(|e| format!("{}: {e}", md_path.display()))?;
    let seconds = (started.elapsed().as_secs_f64() * 10.0).round() / 10.0;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"report": md_path.display().to_string(), "seconds": seconds})).unwrap()
    );
    Ok(())
}

fn lbr_command(args: &[String]) -> Result<(), String> {
    let mut model: Option<PathBuf> = None;
    let mut name: Option<String> = None;
    let mut out = PathBuf::from("docs/evaluations");
    let mut settings = lbr::LbrSettings { deals: 10_000, ..lbr::LbrSettings::default() };
    let mut sizes: Vec<(i64, i64)> = Vec::new();
    let mut seats: Option<usize> = None;
    let mut threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        let number = |v: String| v.parse::<u64>().map_err(|e| format!("{arg}: {e}"));
        match arg.as_str() {
            "--name" => name = Some(value()?),
            "--out" => out = PathBuf::from(value()?),
            "--deals" => settings.deals = number(value()?)?,
            "--seed" => settings.seed = number(value()?)?,
            "--stack" => settings.stack_bb = number(value()?)? as i64,
            "--size" => sizes.push(lbr::parse_fraction(&value()?)?),
            "--samples" => settings.samples = number(value()?)? as usize,
            "--seats" => seats = Some(number(value()?)? as usize),
            "--threads" => threads = number(value()?)? as usize,
            other if !other.starts_with("--") && model.is_none() => model = Some(PathBuf::from(other)),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let usage = "usage: blueprint lbr <model> --name NAME [--deals N] [--size 1/2]... [--seats N]";
    let (model, name) = (model.ok_or(usage)?, name.ok_or(usage)?);
    if settings.deals == 0 {
        return Err("--deals must be positive".into());
    }
    if sizes.iter().any(|&(p, _)| p <= 0) {
        return Err("--size takes a positive fraction of the pot".into());
    }
    if !sizes.is_empty() {
        settings.sizes = sizes;
    }
    let spec = candidate_for(&model, None)?;
    let own = spec.seats()?;
    settings.seats = seats.unwrap_or(own);
    if settings.seats < 2 || settings.seats > own || (settings.seats == 2) != (own == 2) {
        let plays = if own == 2 { "heads-up".to_string() } else { format!("three to {own} seats") };
        return Err(format!("this model plays {plays}, not {}", settings.seats));
    }
    let described = duplicate::describe(&spec)?; // checks the files' hashes before anything is played
    let mut models = duplicate::Models::default();
    models.load(&spec)?;
    let started = std::time::Instant::now();
    let mut shown = 0u64;
    let result = lbr::run_lbr(&spec, &models, &settings, threads, |r| {
        if r.deals >= shown + 1_000.min(settings.deals) || r.deals == settings.deals {
            shown = r.deals;
            let s = r.summary(&settings);
            let (lo, hi) =
                (s["ci95_bb_per_100"][0].as_f64().unwrap_or(0.0), s["ci95_bb_per_100"][1].as_f64().unwrap_or(0.0));
            eprintln!(
                "{} deals: LBR {:+.2} bb/100 ({lo:+.2} to {hi:+.2})",
                r.deals,
                s["lbr_bb_per_100"].as_f64().unwrap_or(0.0)
            );
        }
    })?;
    let mut report = lbr::lbr_report(described, &settings, &result)?;
    let mut argv: Vec<String> = ["crates/target/release/blueprint", "lbr"].map(String::from).to_vec();
    argv.extend([
        model.display().to_string(),
        "--name".into(),
        name.clone(),
        "--out".into(),
        out.display().to_string(),
    ]);
    argv.extend(["--deals".into(), settings.deals.to_string(), "--seed".into(), settings.seed.to_string()]);
    argv.extend(["--stack".into(), settings.stack_bb.to_string(), "--samples".into(), settings.samples.to_string()]);
    for &size in &settings.sizes {
        argv.extend(["--size".into(), lbr::fraction_text(size)]);
    }
    if settings.seats != own {
        argv.extend(["--seats".into(), settings.seats.to_string()]);
    }
    let command = shell_join(&argv);
    report["command"] = json!(command);
    std::fs::create_dir_all(&out).map_err(|e| format!("{}: {e}", out.display()))?;
    let json_path = out.join(format!("{name}.json"));
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())? + "\n";
    std::fs::write(&json_path, text).map_err(|e| format!("{}: {e}", json_path.display()))?;
    let md_path = out.join(format!("{name}.md"));
    std::fs::write(&md_path, lbr::render_markdown(&report, &name, &command))
        .map_err(|e| format!("{}: {e}", md_path.display()))?;
    let seconds = (started.elapsed().as_secs_f64() * 10.0).round() / 10.0;
    println!(
        "{}",
        serde_json::to_string_pretty(&json!({"report": md_path.display().to_string(), "seconds": seconds})).unwrap()
    );
    Ok(())
}

fn gate_command(args: &[String]) -> Result<bool, String> {
    let (mut report, mut incumbent, mut lbr, mut incumbent_lbr) = (None, None, None, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--incumbent" => incumbent = Some(value()?),
            "--lbr" => lbr = Some(PathBuf::from(value()?)),
            "--incumbent-lbr" => incumbent_lbr = Some(PathBuf::from(value()?)),
            other if !other.starts_with("--") && report.is_none() => report = Some(PathBuf::from(other)),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let report = report.ok_or("usage: blueprint gate <report.json> [--incumbent SPEC] [--lbr R --incumbent-lbr R]")?;
    let pair = match (lbr, incumbent_lbr) {
        (None, None) => None,
        (Some(a), Some(b)) => Some((read_json(&a)?, read_json(&b)?)),
        _ => return Err("the LBR rule needs both --lbr and --incumbent-lbr".into()),
    };
    let data = read_json(&report).map_err(|_| format!("{} is not a readable report", report.display()))?;
    let result = lbr::gate_with_lbr(&data, incumbent.as_deref(), pair.as_ref().map(|(a, b)| (a, b)))?;
    println!("{}", serde_json::to_string_pretty(&result).map_err(|e| e.to_string())?);
    Ok(result["passed"] == true)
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
        Some("nine-train") => nine_train(&args[1..]),
        Some("evaluate") => evaluate_command(&args[1..]),
        Some("lbr") => lbr_command(&args[1..]),
        Some("gate") => match gate_command(&args[1..]) {
            Ok(true) => Ok(()),
            Ok(false) => return ExitCode::FAILURE,
            Err(e) => Err(e),
        },
        _ => Err("usage: blueprint tree [--abstraction NAME] [--against BUNDLE] | blueprint game OUT --tables DIR \
                      | blueprint export CHECKPOINT --out DIR [--tables DIR] \
                      | blueprint nine-train OUT --bundle DIR --batches N \
                      | blueprint evaluate MODEL --name NAME [--against OPPONENT@STACK_BB]... \
                      | blueprint lbr MODEL --name NAME [--deals N] [--seats N] \
                      | blueprint gate REPORT [--incumbent SPEC] [--lbr R --incumbent-lbr R]"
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
