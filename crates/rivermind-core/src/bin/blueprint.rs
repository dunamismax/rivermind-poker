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
//!     [--seed 0] [--against OPPONENT@STACK_BB]... [--level medium|search|turn-search] [--seats N]
//!     [--aivat] [--tables DIR] [--threads N]
//!     Duplicate matches of a checkpoint (or a run's latest), a serving bundle
//!     or a nine-seat model against each opponent of a plan (the P5.4 plan by
//!     default), written to OUT/NAME.json and OUT/NAME.md: Python's `blueprint
//!     evaluate`, deal for deal. A checkpoint plays its average strategy,
//!     unrounded, on the card tables it records, or `--tables` when they have
//!     moved; opponents are simple bots, `blueprint:<checkpoint>`,
//!     `bundle:<directory>`, `nine:<directory>`, `search:<bundle>`,
//!     `turn-search:<bundle>` or `medium:` before any of them. `--level search`
//!     (or `turn-search`) plays a heads-up bundle with real-time search on the
//!     river (or the turn and river), deterministic, with no time limit (P5.8).
//!   blueprint lbr <model> --name NAME [--out docs/evaluations] [--deals 10000]
//!     [--seed 0] [--stack 100] [--size 1/2]... [--samples 1000] [--seats N]
//!     [--threads N] [--level search|turn-search]
//!     Local best response against a checkpoint, a serving bundle or a nine-seat model
//!     (P9.1), or a heads-up bundle searching its river (or turn and river) in real
//!     time with `--level` (P5.8): a lower bound on its exploitability, written to OUT/NAME.json
//!     and OUT/NAME.md. Heads-up LBR plays every decision; at a table it sits
//!     in one seat beside copies of the model and plays its local best
//!     response once one opponent is left. Python's `blueprint lbr`, deal for deal.
//!   blueprint gate <report.json> [--incumbent SPEC] [--lbr <report> --incumbent-lbr <report>]
//!     The P5.5 promotion gate on an evaluation report, and with both LBR
//!     reports the gate's LBR rule (P9.1); prints the verdict and exits 1
//!     when it fails.
//!   blueprint promote <report.json> [--served <report.json>] [--name NAME]
//!     [--checkpoint DIR] [--bundle DIR] [--lbr <report.json>] [--note TEXT]
//!     [--date YYYY-MM-DD] [--registry docs/models.json] [--page docs/models.md]
//!     [--site web/src/lib/champions.json] [--store artifacts/models]
//!     Put a report's candidate to the promotion gate (P5.5) and record the
//!     decision in the registry, its page and the site's extract, whatever
//!     the outcome; a promoted run's checkpoint and bundle are kept under
//!     STORE. Exits 1 unless the run was promoted.
//!   blueprint level <report.json> [--lbr <lbr.json>] [--date D] [--registry R] [--page P] [--site S]
//!     Record an evaluation made with `--level medium` as RiverMind Medium
//!     for the champion it was made from (P5.7), or one made with `--level
//!     search` or `turn-search` of the heads-up champion's served bundle,
//!     with `--lbr` its LBR report (`blueprint lbr <bundle> --level ...`), put
//!     to the raised gate: it must beat RiverMind Easy, the calling station and
//!     the blueprint alone, and be no more exploitable than the champion. A
//!     search level that passed is what the site plays as RiverMind Hard
//!     (P5.8). Exits 1 when a search level did not pass. With `--aivat D-n`,
//!     by that settled decision of the owner (D-38), each check reads the
//!     report's AIVAT interval instead of its plain one; both are recorded.
//!   blueprint record-lbr <report.json> [--date D] [--registry R] [--page P]
//!     Record an LBR report against the registered model it measured (P9.1).
//!   blueprint override NAME --by D-n --note TEXT --checkpoint DIR --bundle DIR
//!     [--lbr <report.json>] [--waive-lbr] [--date D] [--registry R] [--page P]
//!     [--site S] [--store DIR]
//!     Promote a run the gate found inconclusive against the champion alone,
//!     by the owner's settled decision (D-30).
//!   blueprint serve FORMAT (NAME | --champion) --by D-n --note TEXT [--date D]
//!     [--registry R] [--page P] [--site S]
//!     Pin what the site serves for a format to an earlier promoted model, or
//!     back to the champion, by the owner's settled decision (D-38). The gate
//!     keeps comparing candidates with the champion itself.
//!   blueprint info <checkpoint or run> [--verify]
//!     Summarize a checkpoint, or a run's latest: its iteration, settings,
//!     trees, card tables, stats and software; `--verify` checks every file
//!     against the manifest's SHA-256s.
//!   blueprint strategy <checkpoint or run> <hole> [<board>] [--history H] [--depth 100] [--tables DIR]
//!     The average and current strategies (the strategy sums normalized, and
//!     regret matching on the regrets) for HOLE on BOARD at the abstract
//!     history H (such as `r0c/kb1c/k`), with the info set's key.
//!   blueprint champions [--registry R] [--verify artifacts/models]
//!     List each format's champion; with `--verify`, check its kept files'
//!     hashes. Exits 1 on a mismatch.
//!
//! An empty `--site` skips the site's extract.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use rivermind_core::abstraction::{Abstraction, abstraction_named};
use rivermind_core::cards::cards;
use rivermind_core::dict;
use rivermind_core::duplicate::{
    self, DEFAULT_PLAN, Spec, candidate_for_with_options, evaluate_on, render_markdown, shell_join,
};
use rivermind_core::export::{export_any, numpy_pairwise_sum, open_checkpoint};
use rivermind_core::game::{Game, table_set};
use rivermind_core::lbr;
use rivermind_core::mccfr::Regrets;
use rivermind_core::nine::{Settings, train_checkpoint};
use rivermind_core::pyjson::Py;
use rivermind_core::registry::{self, Candidate, Override, Published};
use rivermind_core::suite::{self, ALL_CHECKS, SuiteConfig, SuiteProfile};
use rivermind_core::train::{latest_checkpoint, read_manifest};
use rivermind_core::tree::{compile_tree, compile_tree_bounded};
use serde_json::{Value, json};

fn abstraction(name: &str) -> Result<&'static Abstraction, String> {
    abstraction_named(name)
        .ok_or(format!("unknown abstraction {name:?}; use hu-m1, hu-m2, 6max-s1, 6max-s2 or 9max-s2"))
}

fn tree(args: &[String]) -> Result<(), String> {
    let mut chosen = "hu-m1".to_string();
    let mut against: Option<PathBuf> = None;
    let mut depths: Vec<i64> = Vec::new();
    let mut max_nodes: Option<usize> = None;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--abstraction" => chosen = it.next().ok_or("--abstraction needs a value")?.clone(),
            "--against" => against = Some(PathBuf::from(it.next().ok_or("--against needs a bundle")?)),
            "--max-nodes" => {
                let n = it.next().ok_or("--max-nodes needs a number")?;
                max_nodes = Some(n.parse().map_err(|_| format!("--max-nodes: not a number: {n}"))?);
            }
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
    let target_depths = if depths.is_empty() { abstraction.depths } else { &depths };
    let trees: Vec<_> = if let Some(limit) = max_nodes {
        let mut out = Vec::with_capacity(target_depths.len());
        for &d in target_depths {
            out.push(
                compile_tree_bounded(d, abstraction, Some(limit))
                    .map_err(|n| format!("{chosen} at {d} bb exceeded --max-nodes {n}"))?,
            );
        }
        out
    } else {
        Game::compile(abstraction, &depths, [0; 4]).trees
    };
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
    let mut value_net: Option<PathBuf> = None;
    let mut flop_value_net: Option<PathBuf> = None;
    let mut turn_sizes: Option<String> = None;
    let mut seats: Option<usize> = None;
    let mut aivat = false;
    let mut tables: Option<PathBuf> = None;
    let mut threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        let number = |v: String| v.parse::<u64>().map_err(|e| format!("{arg}: {e}"));
        match arg.as_str() {
            "--name" => name = Some(value()?),
            "--out" => out = PathBuf::from(value()?),
            "--tables" => tables = Some(PathBuf::from(value()?)),
            "--deals" => deals = number(value()?)?,
            "--seed" => seed = number(value()?)?,
            "--against" => against.push(value()?),
            "--level" => level = Some(value()?),
            "--value-net" => value_net = Some(PathBuf::from(value()?)),
            "--flop-value-net" => flop_value_net = Some(PathBuf::from(value()?)),
            "--turn-sizes" => turn_sizes = Some(value()?),
            "--seats" => seats = Some(number(value()?)? as usize),
            "--threads" => threads = number(value()?)? as usize,
            "--aivat" => aivat = true,
            other if !other.starts_with("--") && model.is_none() => model = Some(PathBuf::from(other)),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let usage = "usage: blueprint evaluate <model> --name NAME [--against OPPONENT@STACK_BB]... [--level LEVEL] [--value-net NET.json] [--flop-value-net NET.json] [--turn-sizes NAME]";
    let (model, name) = (model.ok_or(usage)?, name.ok_or(usage)?);
    if deals == 0 {
        return Err("--deals must be positive".into());
    }
    // A training run stands for its latest checkpoint.
    let model = if model.join("manifest.json").exists() {
        model
    } else {
        rivermind_core::train::latest_checkpoint(&model)
            .ok_or(format!("{} is neither a model nor a run with a checkpoint", model.display()))?
    };
    let candidate = candidate_for_with_options(
        &model,
        level.as_deref(),
        value_net.as_deref(),
        flop_value_net.as_deref(),
        turn_sizes.as_deref(),
    )?;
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
    let settings = duplicate::Settings { deals, seed, seats, aivat, threads };
    let mut report = evaluate_on(&candidate, &plan, settings, tables.as_deref(), |r| {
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
    if let Some(tables) = &tables {
        argv.extend(["--tables".into(), tables.display().to_string()]);
    }
    for item in &against {
        argv.extend(["--against".into(), item.clone()]);
    }
    if let Some(level) = &level {
        argv.extend(["--level".into(), level.clone()]);
    }
    if let Some(vn) = &value_net {
        argv.extend(["--value-net".into(), vn.display().to_string()]);
    }
    if let Some(fvn) = &flop_value_net {
        argv.extend(["--flop-value-net".into(), fvn.display().to_string()]);
    }
    if let Some(ts) = &turn_sizes {
        argv.extend(["--turn-sizes".into(), ts.clone()]);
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
    let mut level: Option<String> = None;
    let mut value_net: Option<PathBuf> = None;
    let mut flop_value_net: Option<PathBuf> = None;
    let mut turn_sizes: Option<String> = None;
    let mut threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        let number = |v: String| v.parse::<u64>().map_err(|e| format!("{arg}: {e}"));
        match arg.as_str() {
            "--name" => name = Some(value()?),
            "--out" => out = PathBuf::from(value()?),
            "--level" => level = Some(value()?),
            "--value-net" => value_net = Some(PathBuf::from(value()?)),
            "--flop-value-net" => flop_value_net = Some(PathBuf::from(value()?)),
            "--turn-sizes" => turn_sizes = Some(value()?),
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
    let usage = "usage: blueprint lbr <model> --name NAME [--deals N] [--size 1/2]... [--seats N] [--level search|turn-search] [--value-net NET.json]";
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
    if level.as_deref().is_some_and(|l| {
        !matches!(
            l,
            "search"
                | "search-resolve"
                | "search-maxmargin"
                | "turn-search"
                | "turn-search-resolve"
                | "turn-search-maxmargin"
                | "flop-search"
                | "flop-search-resolve"
                | "flop-search-maxmargin"
                | "multiway-search"
                | "multiway-turn-search"
                | "multiway-flop-search"
        )
    }) {
        return Err(
            "LBR's --level is search, search-resolve, search-maxmargin, turn-search, turn-search-resolve, turn-search-maxmargin, flop-search, flop-search-resolve, flop-search-maxmargin, multiway-search, multiway-turn-search or multiway-flop-search"
                .into(),
        );
    }
    let spec = candidate_for_with_options(
        &model,
        level.as_deref(),
        value_net.as_deref(),
        flop_value_net.as_deref(),
        turn_sizes.as_deref(),
    )?;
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
    if level.is_some() {
        report["search_model"] = json!(lbr::SEARCH_MODEL);
    }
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
    if let Some(level) = &level {
        argv.extend(["--level".into(), level.clone()]);
    }
    if let Some(vn) = &value_net {
        argv.extend(["--value-net".into(), vn.display().to_string()]);
    }
    if let Some(fvn) = &flop_value_net {
        argv.extend(["--flop-value-net".into(), fvn.display().to_string()]);
    }
    if let Some(ts) = &turn_sizes {
        argv.extend(["--turn-sizes".into(), ts.clone()]);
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

/// Options of the registry's commands: `--key value` pairs, flags, and positional arguments.
struct Options {
    positional: Vec<String>,
    values: Vec<(String, String)>,
    flags: Vec<String>,
}

impl Options {
    fn parse(args: &[String], takes: &[&str], flags: &[&str]) -> Result<Options, String> {
        let mut o = Options { positional: Vec::new(), values: Vec::new(), flags: Vec::new() };
        let mut it = args.iter();
        while let Some(arg) = it.next() {
            if flags.contains(&arg.as_str()) {
                o.flags.push(arg.clone());
            } else if takes.contains(&arg.as_str()) {
                let value = it.next().ok_or_else(|| format!("{arg} needs a value"))?;
                o.values.push((arg.clone(), value.clone()));
            } else if arg.starts_with("--") {
                return Err(format!("unknown option {arg}"));
            } else {
                o.positional.push(arg.clone());
            }
        }
        Ok(o)
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.values.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    fn path(&self, key: &str, default: &str) -> PathBuf {
        PathBuf::from(self.get(key).unwrap_or(default))
    }

    /// `--site`, where an empty value skips the extract.
    fn site(&self) -> Option<PathBuf> {
        Some(self.path("--site", registry::SITE)).filter(|p| !p.as_os_str().is_empty())
    }

    fn date(&self) -> String {
        self.get("--date").map_or_else(today, str::to_string)
    }

    fn one(&self, usage: &str) -> Result<&str, String> {
        match self.positional.as_slice() {
            [one] => Ok(one),
            _ => Err(format!("usage: {usage}")),
        }
    }
}

/// Today's date where this runs, as `time.strftime("%Y-%m-%d")` gave it.
fn today() -> String {
    std::process::Command::new("date")
        .arg("+%Y-%m-%d")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

const STORE_OPTIONS: [&str; 4] = ["--registry", "--page", "--site", "--store"];

fn promote_command(args: &[String]) -> Result<bool, String> {
    let takes = ["--served", "--name", "--checkpoint", "--bundle", "--date", "--note", "--lbr"];
    let o = Options::parse(args, &[&takes[..], &STORE_OPTIONS[..]].concat(), &[])?;
    let report_path = PathBuf::from(o.one("blueprint promote REPORT [--served REPORT] [--lbr REPORT] ...")?);
    let registry_path = o.path("--registry", registry::REGISTRY);
    let report = Published::evaluation(&report_path, &registry_path)?;
    let served = o.get("--served").map(|p| Published::evaluation(Path::new(p), &registry_path)).transpose()?;
    let named = |described: &Py, key: &str| -> PathBuf {
        PathBuf::from(described[key].as_str().or(described["model"].as_str()).unwrap_or(""))
    };
    let checkpoint =
        o.get("--checkpoint").map_or_else(|| named(&report.report["candidate"], "checkpoint"), PathBuf::from);
    let described = registry::describe_checkpoint(&checkpoint)?;
    let mut bundle_path = None;
    let mut bundle = None;
    if let Some(served) = &served {
        let path = o.get("--bundle").map_or_else(|| named(&served.report["candidate"], "bundle"), PathBuf::from);
        bundle = Some(registry::describe_bundle(&path, &checkpoint)?);
        bundle_path = Some(path);
    }
    let mut reg = registry::load(&registry_path)?;
    let lbr = o.get("--lbr").map(|p| Published::lbr(Path::new(p), &registry_path)).transpose()?;
    let default_name = report_path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let date = o.date();
    let docs = registry_path.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let decision = registry::decide(
        &mut reg,
        &Candidate {
            name: o.get("--name").unwrap_or(&default_name),
            date: &date,
            report: &report,
            checkpoint: &described,
            served: served.as_ref().zip(bundle.as_ref()),
            note: o.get("--note"),
            lbr: lbr.as_ref(),
            docs: &docs,
        },
    )?;
    let mut kept = Py::Null;
    if decision["outcome"].str() == "promoted" {
        let bundle_path = bundle_path.ok_or("a promoted run has a bundle")?;
        let home = registry::keep(&decision, &checkpoint, &bundle_path, &o.path("--store", registry::STORE))?;
        kept = Py::Str(home.display().to_string());
    }
    registry::write(&reg, &registry_path, &o.path("--page", registry::PAGE), o.site().as_deref())?;
    let evaluations: Vec<Py> = decision["evaluations"]
        .list()
        .iter()
        .map(|e| {
            dict![
                ("candidate", e["candidate"].clone()),
                ("report", e["report"].clone()),
                ("outcome", e["outcome"].clone()),
                ("checks", e["checks"].clone()),
            ]
        })
        .collect();
    let shown = dict![
        ("name", decision["name"].clone()),
        ("format", decision["format"].clone()),
        ("outcome", decision["outcome"].clone()),
        ("incumbent", decision["incumbent"].clone()),
        ("evaluations", Py::List(evaluations)),
        ("lbr", decision["lbr"].clone()),
        ("kept", kept),
        ("registry", registry_path.display().to_string()),
        ("page", o.path("--page", registry::PAGE).display().to_string()),
    ];
    println!("{}", shown.dumps_indented());
    Ok(decision["outcome"].str() == "promoted")
}

fn level_command(args: &[String]) -> Result<bool, String> {
    let o = Options::parse(args, &["--registry", "--page", "--site", "--date", "--lbr", "--aivat"], &[])?;
    let report_path = PathBuf::from(
        o.one("blueprint level REPORT [--lbr LBR] [--aivat D-n] [--registry R] [--page P] [--site S] [--date D]")?,
    );
    let registry_path = o.path("--registry", registry::REGISTRY);
    let report = Published::evaluation(&report_path, &registry_path)?;
    let mut reg = registry::load(&registry_path)?;
    let date = o.date();
    let docs = registry_path.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let search = registry::SEARCH_LEVELS.contains(&report.report["candidate"]["spec"].str());
    let entry = if search {
        let lbr = o.get("--lbr").map(|p| Published::lbr(Path::new(p), &registry_path)).transpose()?;
        let level = registry::SearchLevel {
            date: &date,
            report: &report,
            lbr: lbr.as_ref(),
            docs: &docs,
            aivat_by: o.get("--aivat"),
        };
        registry::record_search_level(&mut reg, &level)?
    } else {
        if o.get("--lbr").is_some() || o.get("--aivat").is_some() {
            return Err("--lbr and --aivat are for a search level; a Medium is not measured by LBR".into());
        }
        registry::record_level(&mut reg, &date, &report)?
    };
    registry::write(&reg, &registry_path, &o.path("--page", registry::PAGE), o.site().as_deref())?;
    let mut shown = Py::Dict(vec![]);
    for key in ["format", "level", "champion", "share", "settings", "report", "results", "lbr", "outcome", "gate"] {
        if entry.contains(key) {
            shown.set(key, entry[key].clone());
        }
    }
    println!("{}", shown.dumps_indented());
    Ok(!search || entry["outcome"].str() == "passed")
}

fn record_lbr_command(args: &[String]) -> Result<(), String> {
    let o = Options::parse(args, &["--registry", "--page", "--date"], &[])?;
    let report_path = PathBuf::from(o.one("blueprint record-lbr REPORT [--registry R] [--page P] [--date D]")?);
    let registry_path = o.path("--registry", registry::REGISTRY);
    let report = Published::lbr(&report_path, &registry_path)?;
    let mut reg = registry::load(&registry_path)?;
    let entry = registry::record_lbr(&mut reg, &o.date(), &report)?;
    // The site's extract does not carry LBR, so it does not change.
    registry::write(&reg, &registry_path, &o.path("--page", registry::PAGE), None)?;
    println!("{}", entry.dumps_indented());
    Ok(())
}

fn override_command(args: &[String]) -> Result<(), String> {
    let takes = ["--by", "--note", "--checkpoint", "--bundle", "--lbr", "--date"];
    let o = Options::parse(args, &[&takes[..], &STORE_OPTIONS[..]].concat(), &["--waive-lbr"])?;
    let usage =
        "blueprint override NAME --by D-n --note TEXT --checkpoint DIR --bundle DIR [--lbr REPORT] [--waive-lbr]";
    let name = o.one(usage)?;
    let need = |key: &str| o.get(key).ok_or_else(|| format!("{key} is required: {usage}"));
    let (by, note, checkpoint, bundle) = (need("--by")?, need("--note")?, need("--checkpoint")?, need("--bundle")?);
    let registry_path = o.path("--registry", registry::REGISTRY);
    let mut reg = registry::load(&registry_path)?;
    let lbr = o.get("--lbr").map(|p| Published::lbr(Path::new(p), &registry_path)).transpose()?;
    let date = o.date();
    let docs = registry_path.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf);
    let decision = registry::override_gate(
        &mut reg,
        &Override {
            name,
            by,
            date: &date,
            note,
            lbr: lbr.as_ref(),
            waive_lbr: o.flags.iter().any(|f| f == "--waive-lbr"),
            docs: &docs,
        },
    )?;
    let kept =
        registry::keep(&decision, Path::new(checkpoint), Path::new(bundle), &o.path("--store", registry::STORE))?;
    registry::write(&reg, &registry_path, &o.path("--page", registry::PAGE), o.site().as_deref())?;
    let mut shown = Py::Dict(vec![]);
    for key in ["name", "format", "outcome", "incumbent", "override", "lbr"] {
        shown.set(key, decision[key].clone());
    }
    shown.set("kept", kept.display().to_string());
    shown.set("registry", registry_path.display().to_string());
    shown.set("page", o.path("--page", registry::PAGE).display().to_string());
    println!("{}", shown.dumps_indented());
    Ok(())
}

fn serve_command(args: &[String]) -> Result<(), String> {
    let usage = "blueprint serve FORMAT (NAME | --champion) --by D-n --note TEXT [--date D] [--registry R] [--page P] [--site S]";
    let o = Options::parse(args, &["--by", "--note", "--date", "--registry", "--page", "--site"], &["--champion"])?;
    let back = o.flags.iter().any(|f| f == "--champion");
    let (fmt, model) = match (o.positional.as_slice(), back) {
        ([fmt], true) => (fmt.as_str(), None),
        ([fmt, name], false) => (fmt.as_str(), Some(name.as_str())),
        _ => return Err(usage.into()),
    };
    let need = |key: &str| o.get(key).ok_or_else(|| format!("{key} is required: {usage}"));
    let (by, note) = (need("--by")?, need("--note")?);
    let registry_path = o.path("--registry", registry::REGISTRY);
    let mut reg = registry::load(&registry_path)?;
    let entry = registry::pin_served(&mut reg, fmt, model, by, &o.date(), note)?;
    registry::write(&reg, &registry_path, &o.path("--page", registry::PAGE), o.site().as_deref())?;
    println!("{}", entry.dumps_indented());
    Ok(())
}

fn champions_command(args: &[String]) -> Result<bool, String> {
    let o = Options::parse(args, &["--registry", "--verify"], &[])?;
    if !o.positional.is_empty() {
        return Err("usage: blueprint champions [--registry R] [--verify DIR]".into());
    }
    let reg = registry::load(&o.path("--registry", registry::REGISTRY))?;
    let mut shown = Vec::new();
    let mut bad = false;
    let mut listed = registry::champions(&reg);
    // A model the owner pinned as served in a champion's place (D-38) is listed, and checked, too.
    for (fmt, d) in registry::served_models(&reg) {
        if !listed.iter().any(|(_, c)| c["name"] == d["name"]) {
            listed.push((fmt, d));
        }
    }
    for (fmt, d) in listed {
        let files = &d["bundle"]["files"];
        let served =
            if files.contains("strategy.u8") { files["strategy.u8"].clone() } else { files["early.u8"].clone() };
        let mut entry = dict![
            ("format", fmt),
            ("name", d["name"].clone()),
            ("promoted", d["date"].clone()),
            ("iteration", d["checkpoint"]["iteration"].clone()),
            ("strategy.npy", d["checkpoint"]["files"]["strategy.npy"].clone()),
            ("strategy.u8", served),
            ("table_set", d["checkpoint"]["cards"]["table_set"].clone()),
            ("evaluations", Py::List(d["evaluations"].list().iter().map(|e| e["report"].clone()).collect())),
        ];
        if let Some(store) = o.get("--verify") {
            let home = Path::new(store).join(d["name"].str());
            let mut problems = registry::verify_kept(d, &home);
            problems.extend(registry::verify_kept_search(&reg, d, &home));
            bad |= !problems.is_empty();
            entry.set("kept", home.display().to_string());
            entry.set("problems", Py::List(problems.into_iter().map(Py::Str).collect()));
        }
        shown.push(entry);
    }
    println!("{}", Py::List(shown).dumps_indented());
    Ok(!bad)
}

thread_local! {
    /// A command that ran and printed its verdict, but whose verdict fails (the gate, a promotion, a kept file).
    static FAILED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A command's verdict: printed either way, and the exit status 1 when it did not pass.
fn passed(result: Result<bool, String>) -> Result<(), String> {
    result.map(|ok| FAILED.with(|f| f.set(!ok)))
}

/// A checkpoint, or a run's latest checkpoint.
fn checkpoint_of(path: &str) -> Result<PathBuf, String> {
    let given = PathBuf::from(path);
    if given.join("manifest.json").exists() {
        return Ok(given);
    }
    latest_checkpoint(&given).ok_or(format!("{path} is neither a checkpoint nor a run with one"))
}

fn info_command(args: &[String]) -> Result<(), String> {
    let (mut path, mut verify) = (None, false);
    for arg in args {
        match arg.as_str() {
            "--verify" => verify = true,
            other if !other.starts_with("--") && path.is_none() => path = Some(other.to_string()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let target = checkpoint_of(&path.ok_or("usage: blueprint info <checkpoint or run> [--verify]")?)?;
    let m = read_manifest(&target, verify)?;
    let trees: Vec<Value> = m["game"]["trees"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| json!({"depth": t["depth"], "decision_nodes": t["decision_nodes"], "info_sets": t["info_sets"], "sha256": t["sha256"]}))
        .collect();
    let shown = json!({
        "checkpoint": target.display().to_string(),
        "iteration": m["iteration"],
        "settings": m["settings"],
        "trees": trees,
        "cards": {"path": m["cards"]["path"], "abstraction": m["cards"]["abstraction"], "seed": m["cards"]["seed"]},
        "stats": m["stats"],
        "software": m["software"],
        "verified": verify,
    });
    println!("{}", serde_json::to_string_pretty(&shown).map_err(|e| e.to_string())?);
    Ok(())
}

/// Each action's share of `values` (floored at zero for regrets), added as NumPy adds a row.
fn shares(tokens: &[String], values: &[f64]) -> Option<serde_json::Map<String, Value>> {
    let total = numpy_pairwise_sum(values);
    (total > 0.0).then(|| tokens.iter().zip(values).map(|(t, &x)| (t.clone(), json!(x / total))).collect())
}

fn strategy_command(args: &[String]) -> Result<(), String> {
    let (mut positional, mut history, mut depth, mut tables) = (Vec::new(), String::new(), 100i64, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--history" => history = value()?,
            "--depth" => depth = value()?.parse().map_err(|_| "--depth: not a number")?,
            "--tables" => tables = Some(PathBuf::from(value()?)),
            other if !other.starts_with("--") => positional.push(other.to_string()),
            other => return Err(format!("unknown argument {other}")),
        }
    }
    let usage =
        "usage: blueprint strategy <checkpoint or run> <hole> [<board>] [--history H] [--depth 100] [--tables DIR]";
    let (path, hole, board) = match positional.as_slice() {
        [p, h] => (p, h, ""),
        [p, h, b] => (p, h, b.as_str()),
        _ => return Err(usage.into()),
    };
    let target = checkpoint_of(path)?;
    let model = open_checkpoint(&target, tables.as_deref())?;
    let manifest = read_manifest(&target, false)?;
    let chosen = abstraction(manifest["settings"]["abstraction"].as_str().unwrap_or("hu-m1"))?;
    let d = model.depth_index(depth).ok_or(format!("no tree for {depth} big blinds"))?;
    let tree = compile_tree(depth, chosen);
    let node = tree.node(&history).ok_or(format!("no decision node has history {history:?}"))?;
    let street = tree.street[node] as usize;
    let hole = cards(hole).filter(|h| h.len() == 2).ok_or(format!("not two hole cards: {hole}"))?;
    let board = if board.is_empty() { Vec::new() } else { cards(board).ok_or(format!("not a board: {board}"))? };
    if board.len() != [0, 3, 4, 5][street] {
        return Err(format!("the history {history:?} is on a street with {} board cards", [0, 3, 4, 5][street]));
    }
    let bucket = model.tables.bucket([hole[0], hole[1]], &board).map_err(|e| e.0)? as usize;
    let slot = model.slot(d, node, bucket).map_err(|e| e.0)?;
    let tokens = model.trees[d].actions(node);
    let sums: Vec<f64> = (slot..slot + tokens.len()).map(|i| model.strategy.value(i)).collect();
    let regrets = Regrets::open(&target.join("regrets.npy")).map_err(|e| e.0)?;
    let positive: Vec<f64> =
        regrets.as_slice()[slot..slot + tokens.len()].iter().map(|&r| f64::from(r.max(0))).collect();
    let current = shares(tokens, &positive)
        .unwrap_or_else(|| tokens.iter().map(|t| (t.clone(), json!(1.0 / tokens.len() as f64))).collect());
    let shown = json!({
        "key": format!("{}|{depth}|{}|{bucket}|{}", tree.abstraction, &"PFTR"[street..=street], tree.history_of(node)),
        "iteration": manifest["iteration"],
        "average": shares(tokens, &sums),
        "current": current,
    });
    println!("{}", serde_json::to_string_pretty(&shown).map_err(|e| e.to_string())?);
    Ok(())
}

fn suite_command(args: &[String]) -> Result<bool, String> {
    let mut cfg = SuiteConfig {
        threads: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        ..SuiteConfig::default()
    };
    let mut out: Option<PathBuf> = None;
    let mut no_fail = false;
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        let mut value = || it.next().cloned().ok_or_else(|| format!("{arg} needs a value"));
        match arg.as_str() {
            "--hu" => cfg.hu = Some(PathBuf::from(value()?)),
            "--six" => cfg.six = Some(PathBuf::from(value()?)),
            "--nine" => cfg.nine = Some(PathBuf::from(value()?)),
            "--nine-base" => cfg.nine_base = Some(PathBuf::from(value()?)),
            "--profile" => cfg.profile = SuiteProfile::parse(&value()?)?,
            "--seed" => cfg.seed = value()?.parse().map_err(|e| format!("--seed: {e}"))?,
            "--threads" => cfg.threads = value()?.parse().map_err(|e| format!("--threads: {e}"))?,
            "--deals" => cfg.deals = Some(value()?.parse().map_err(|e| format!("--deals: {e}"))?),
            "--lbr-deals" => cfg.lbr_deals = Some(value()?.parse().map_err(|e| format!("--lbr-deals: {e}"))?),
            "--lbr-samples" => cfg.lbr_samples = Some(value()?.parse().map_err(|e| format!("--lbr-samples: {e}"))?),
            "--name" => cfg.name = value()?,
            "--out" => out = Some(PathBuf::from(value()?)),
            "--no-fail" => no_fail = true,
            "--checks" => {
                let raw = value()?;
                cfg.checks = raw.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
                if cfg.checks.is_empty() {
                    return Err(format!("--checks needs one or more of: {}", ALL_CHECKS.join(", ")));
                }
            }
            other => return Err(format!("unknown argument {other}")),
        }
    }

    let mut argv: Vec<String> = ["crates/target/release/blueprint", "suite"].map(String::from).to_vec();
    argv.extend(args.iter().cloned());
    cfg.command = shell_join(&argv);

    let report = suite::run_suite(&cfg)?;
    let json_text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())? + "\n";
    let md_text = suite::render_markdown(&report);

    if let Some(out_dir) = out {
        std::fs::create_dir_all(&out_dir).map_err(|e| format!("{}: {e}", out_dir.display()))?;
        let json_path = out_dir.join(format!("{}.json", cfg.name));
        let md_path = out_dir.join(format!("{}.md", cfg.name));
        std::fs::write(&json_path, &json_text).map_err(|e| format!("{}: {e}", json_path.display()))?;
        std::fs::write(&md_path, &md_text).map_err(|e| format!("{}: {e}", md_path.display()))?;
        println!(
            "{}",
            serde_json::to_string_pretty(&json!({
                "passed": report.passed,
                "counts": report.counts,
                "json": json_path.display().to_string(),
                "markdown": md_path.display().to_string(),
                "elapsed_ms": report.elapsed_ms,
            }))
            .unwrap()
        );
    } else {
        print!("{json_text}");
    }
    Ok(report.passed || no_fail)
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
        Some("gate") => passed(gate_command(&args[1..])),
        Some("promote") => passed(promote_command(&args[1..])),
        Some("champions") => passed(champions_command(&args[1..])),
        Some("info") => info_command(&args[1..]),
        Some("strategy") => strategy_command(&args[1..]),
        Some("level") => passed(level_command(&args[1..])),
        Some("record-lbr") => record_lbr_command(&args[1..]),
        Some("override") => override_command(&args[1..]),
        Some("serve") => serve_command(&args[1..]),
        Some("suite") => passed(suite_command(&args[1..])),
        _ => Err("usage: blueprint tree [--abstraction NAME] [--against BUNDLE] | blueprint game OUT --tables DIR \
                      | blueprint export CHECKPOINT --out DIR [--tables DIR] \
                      | blueprint nine-train OUT --bundle DIR --batches N \
                      | blueprint evaluate MODEL --name NAME [--against OPPONENT@STACK_BB]... \
                      | blueprint lbr MODEL --name NAME [--deals N] [--seats N] \
                      | blueprint gate REPORT [--incumbent SPEC] [--lbr R --incumbent-lbr R] \
                      | blueprint promote REPORT [--served REPORT] [--lbr REPORT] \
                      | blueprint level REPORT | blueprint record-lbr REPORT \
                      | blueprint override NAME --by D-n --note TEXT --checkpoint DIR --bundle DIR \
                      | blueprint info CHECKPOINT [--verify] | blueprint strategy CHECKPOINT HOLE [BOARD] [--history H] \
                      | blueprint serve FORMAT (NAME | --champion) --by D-n --note TEXT \
                      | blueprint suite [--hu BUNDLE] [--six BUNDLE] [--nine BUNDLE] [--profile quick|full] [--seed N] [--out DIR] \
                      | blueprint champions [--verify DIR]"
            .into()),
    };
    match result {
        Ok(()) if FAILED.with(std::cell::Cell::get) => ExitCode::FAILURE,
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("blueprint: {e}");
            ExitCode::FAILURE
        }
    }
}
