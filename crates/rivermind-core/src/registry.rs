//! The model registry in Rust (P9.3c): which evaluated model is each
//! format's champion (P5.5, `docs/models.md`), ported from the deleted
//! `rivermind/bots/registry.py`, behind `blueprint promote`, `level`,
//! `record-lbr`, `override` and `champions`.
//!
//! A **decision** records one run put to the promotion gate, whatever came of
//! it. The gate (`gate`) needs the 95% interval's lower bound above zero
//! against RiverMind Easy and the calling station, and against the format's
//! champion when there is one. A run is **promoted** when the gate holds
//! twice, for the checkpoint and for the serving bundle exported from it,
//! because the bundle's rounded strategy is what the site plays. It
//! **failed** when some interval lies wholly below zero, and is
//! **inconclusive** otherwise; either way the format keeps its champion.
//!
//! The owner may **override** the gate once for a run that was inconclusive
//! against the champion alone and passed everything else (`override_gate`):
//! the decision is recorded as promoted, citing the owner's settled decision
//! and its reason, beside the gate's own result (D-30).
//!
//! A **level** records the evaluation of a champion's difficulty level
//! (P5.7): RiverMind Medium, the champion's served bundle mixed with
//! RiverMind Easy a hand at a time. It is not put to a gate, and belongs to
//! the champion it was made from.
//!
//! An **LBR** entry records a published local best response report (P9.1,
//! `blueprint lbr`) against a model the registry names. The gate reads it:
//! when the format's champion has an LBR entry for its served bundle, a
//! replacement's served bundle must be measured the same way, and its result
//! may not lie above the champion's 95% interval (`check`).
//!
//! `docs/models.json` is the registry, `docs/models.md` shows it (the part
//! between the two markers is generated) and `web/src/lib/champions.json` is
//! the site's extract. All three are written as Python wrote them, byte for
//! byte (`pyjson`): this module re-renders the published registry to the
//! same bytes, and replays every recorded decision, level and LBR entry from
//! its reports to the same registry (see the tests).

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::bundle::ServingBundle;
use crate::dict;
use crate::export::{NINE_BUNDLE_KIND, NINE_CHECKPOINT_KIND, served_nine, served_strategy, table_set_digest};
use crate::parity::hex;
use crate::pyjson::{Py, py_str, thousands};
use crate::train::read_manifest;

pub const FORMAT: i64 = 1;
pub const KIND: &str = "rivermind-model-registry";
pub const REGISTRY: &str = "docs/models.json";
pub const PAGE: &str = "docs/models.md";
/// What the site needs of the registry: each champion, its bundle's hashes and its evaluations' results (P5.7a).
pub const SITE: &str = "web/src/lib/champions.json";
pub const SITE_KIND: &str = "rivermind-site-champions";
pub const STORE: &str = "artifacts/models";
pub const START: &str =
    "<!-- registry:start · generated from models.json by `rivermind-poker blueprint promote`; do not edit by hand -->";
pub const END: &str = "<!-- registry:end -->";

/// A format is a table size; a champion is the best evaluated bot for one.
pub const FORMATS: [(i64, &str); 3] = [(2, "heads-up"), (6, "6-max"), (9, "9-max")];
/// The gate plays at 100 big blinds against these two (`match.GATE_OPPONENTS`).
pub const GATE_STACK_BB: i64 = 100;
pub const GATE_OPPONENTS: [&str; 2] = ["heuristic", "calling_station"];
pub const LBR_KIND: &str = "rivermind-lbr";
pub const MEDIUM: &str = "medium";
pub const MEDIUM_SHARE: f64 = 0.5;
/// What a level's report must have played at the gate's stacks: the two gate bots and its own champion.
pub const LEVEL_OPPONENTS: [&str; 3] = ["heuristic", "calling_station", "hard"];

type Result<T> = std::result::Result<T, String>;

fn opponent_name(opponent: &str) -> &str {
    match opponent {
        "heuristic" => "RiverMind Easy",
        "heuristic_v1" => "RiverMind Easy (legacy v1)",
        "calling_station" => "the calling station",
        other => other,
    }
}

fn level_opponent_name(opponent: &str) -> &str {
    match opponent {
        "hard" => "RiverMind Hard, the champion itself",
        other => opponent_name(other),
    }
}

fn seats_of_format(fmt: &str) -> i64 {
    FORMATS.iter().find(|(_, f)| *f == fmt).map_or(0, |(n, _)| *n)
}

fn io(path: &Path, e: impl std::fmt::Display) -> String {
    format!("{}: {e}", path.display())
}

pub fn sha256_file(path: &Path) -> Result<String> {
    let mut h = Sha256::new();
    let mut f = fs::File::open(path).map_err(|e| io(path, e))?;
    std::io::copy(&mut f, &mut h).map_err(|e| io(path, e))?;
    Ok(hex(&h.finalize()))
}

fn read_py(path: &Path) -> Result<Py> {
    let text = fs::read_to_string(path).map_err(|e| io(path, e))?;
    Py::parse(&text).map_err(|e| io(path, e))
}

pub fn empty() -> Py {
    dict![("format", FORMAT), ("kind", KIND), ("decisions", Py::List(vec![]))]
}

/// The registry at `path`, or an empty one when the file does not exist yet.
pub fn load(path: &Path) -> Result<Py> {
    if !path.exists() {
        return Ok(empty());
    }
    let registry = read_py(path).map_err(|_| format!("{} is not a readable registry", path.display()))?;
    if registry["kind"].as_str() != Some(KIND) || registry["format"].as_i64() != Some(FORMAT) {
        return Err(format!("{} is not a format {FORMAT} model registry", path.display()));
    }
    Ok(registry)
}

/// The newest promoted decision for a format.
pub fn champion<'a>(registry: &'a Py, fmt: &str) -> Option<&'a Py> {
    registry["decisions"].list().iter().rev().find(|d| d["format"].str() == fmt && d["outcome"].str() == "promoted")
}

/// Each format's champion, in the order of `FORMATS`.
pub fn champions(registry: &Py) -> Vec<(&'static str, &Py)> {
    FORMATS.iter().filter_map(|(_, fmt)| champion(registry, fmt).map(|d| (*fmt, d))).collect()
}

/// The pin the owner set on what the site serves for a format (`blueprint serve`), if any.
fn pin_of<'a>(registry: &'a Py, fmt: &str) -> Option<&'a Py> {
    registry.get("served")?.list().iter().rev().find(|p| p["format"].str() == fmt)
}

/// The model the site serves for a format: the champion, unless a settled
/// decision of the owner pins an earlier promoted model there (`blueprint serve`,
/// D-38). The gate always compares candidates with the champion itself.
pub fn served<'a>(registry: &'a Py, fmt: &str) -> Option<&'a Py> {
    match pin_of(registry, fmt) {
        Some(pin) if pin["model"].truthy() => registry["decisions"]
            .list()
            .iter()
            .rev()
            .find(|d| d["format"].str() == fmt && d["outcome"].str() == "promoted" && d["name"] == pin["model"]),
        _ => champion(registry, fmt),
    }
}

/// What the site serves for each format, in the order of `FORMATS`.
pub fn served_models(registry: &Py) -> Vec<(&'static str, &Py)> {
    FORMATS.iter().filter_map(|(_, fmt)| served(registry, fmt).map(|d| (*fmt, d))).collect()
}

/// Pin what the site serves for `fmt` to the promoted model `model`, or with
/// `None` back to the champion, by the owner's settled decision `by` (D-38).
pub fn pin_served(registry: &mut Py, fmt: &str, model: Option<&str>, by: &str, date: &str, note: &str) -> Result<Py> {
    if !FORMATS.iter().any(|(_, f)| *f == fmt) {
        return Err(format!("no format is called {fmt}"));
    }
    if !settled(by) {
        return Err(format!("a pin cites the owner's settled decision, D-n in BUILD.md, not '{by}'"));
    }
    if note.trim().is_empty() {
        return Err("a pin says why, in its note".into());
    }
    if let Some(name) = model {
        let promoted = registry["decisions"]
            .list()
            .iter()
            .any(|d| d["format"].str() == fmt && d["outcome"].str() == "promoted" && d["name"].str() == name);
        if !promoted {
            return Err(format!("{name} was never promoted as the {fmt} champion"));
        }
    }
    let champion_name = champion(registry, fmt).map(|c| c["name"].clone()).unwrap_or(Py::Null);
    let entry = dict![
        ("format", fmt),
        ("model", model.map_or(Py::Null, Py::from)),
        ("champion", champion_name),
        ("by", by),
        ("date", date),
        ("note", note),
    ];
    let mut pins: Vec<Py> = registry.get("served").map(|p| p.list().to_vec()).unwrap_or_default();
    pins.push(entry.clone());
    registry.set("served", Py::List(pins));
    Ok(entry)
}

fn format_of(report: &Py) -> Result<&'static str> {
    let seats = &report["game"]["seats"];
    FORMATS
        .iter()
        .find(|(n, _)| seats.as_i64() == Some(*n))
        .map(|(_, f)| *f)
        .ok_or_else(|| format!("no format is defined for {} seats", py_str(seats)))
}

/// The report's name for the incumbent: an opponent whose files are the champion's checkpoint or bundle.
fn incumbent_spec(report: &Py, incumbent: &Py) -> Option<String> {
    let checkpoint = &incumbent["checkpoint"]["files"];
    let bundle = &incumbent["bundle"]["files"];
    for (spec, described) in report["opponents"].pairs() {
        let files = described.get("files");
        let kind = described["spec"].str();
        let found = match kind {
            "blueprint" => files == Some(checkpoint),
            "bundle" => incumbent["bundle"].truthy() && files == Some(bundle),
            "nine" => files.is_some_and(|f| f == checkpoint || f == bundle),
            _ => false,
        };
        if found {
            return Some(spec.clone());
        }
    }
    None
}

/// The P5.5 promotion gate on a report (`match.gate`): the 95% interval's lower
/// bound above zero against each gate opponent, and the incumbent when named.
pub fn gate(report: &Py, incumbent: Option<&str>) -> Py {
    let mut wanted: Vec<&str> = GATE_OPPONENTS.to_vec();
    wanted.extend(incumbent);
    let mut checks = Vec::new();
    for opponent in wanted {
        let found = report["results"]
            .list()
            .iter()
            .find(|r| r["opponent"].str() == opponent && r["stack_bb"].as_i64() == Some(GATE_STACK_BB));
        let Some(r) = found else {
            checks.push(dict![
                ("opponent", opponent),
                ("stack_bb", GATE_STACK_BB),
                ("passed", false),
                ("outcome", "missing"),
                ("reason", "not in the report"),
            ]);
            continue;
        };
        let (lower, upper) = (r["ci95_bb_per_100"][0].f(), r["ci95_bb_per_100"][1].f());
        let outcome = if lower > 0.0 {
            "passed"
        } else if upper < 0.0 {
            "failed"
        } else {
            "inconclusive"
        };
        checks.push(dict![
            ("opponent", opponent),
            ("stack_bb", GATE_STACK_BB),
            ("bb_per_100", r["bb_per_100"].clone()),
            ("ci95_bb_per_100", r["ci95_bb_per_100"].clone()),
            ("passed", lower > 0.0),
            ("outcome", outcome),
        ]);
    }
    let outcome = ["missing", "failed", "inconclusive", "passed"]
        .into_iter()
        .find(|o| checks.iter().any(|c| c["outcome"].str() == *o))
        .unwrap_or("passed");
    let passed = checks.iter().all(|c| c["passed"] == Py::Bool(true));
    dict![("passed", passed), ("outcome", outcome), ("checks", Py::List(checks))]
}

/// The gate on one report, with the incumbent found by its hashes and named by its registry name.
pub fn assess(report: &Py, incumbent: Option<&Py>) -> Result<Py> {
    let mut spec = None;
    if let Some(incumbent) = incumbent {
        spec = incumbent_spec(report, incumbent);
        if spec.is_none() {
            return Err(format!(
                "a replacement must be evaluated against the champion, {}: add --against bundle:<its bundle>@{GATE_STACK_BB} \
                 (or nine:<its model>@{GATE_STACK_BB}) and evaluate again",
                incumbent["name"].str()
            ));
        }
    }
    let mut result = gate(report, spec.as_deref());
    let missing: Vec<&str> = result["checks"]
        .list()
        .iter()
        .filter(|c| c["outcome"].str() == "missing")
        .map(|c| c["opponent"].str())
        .collect();
    if !missing.is_empty() {
        return Err(format!("the report has no match against {} at {GATE_STACK_BB} big blinds", missing.join(", ")));
    }
    let mut checks = result["checks"].list().to_vec();
    if let (Some(spec), Some(incumbent)) = (&spec, incumbent) {
        for c in checks.iter_mut().filter(|c| c["opponent"].str() == spec) {
            c.set("opponent", "incumbent");
            c.set("incumbent", incumbent["name"].clone());
        }
    }
    result.set("checks", Py::List(checks));
    Ok(dict![
        ("outcome", result["outcome"].clone()),
        ("deals", report["deals_per_matchup"].clone()),
        ("seed", report["seed"].clone()),
        ("checks", result["checks"].clone()),
    ])
}

pub fn read_report(path: &Path) -> Result<Py> {
    let report = read_py(path).map_err(|_| format!("{} is not a readable report", path.display()))?;
    if report["kind"].as_str() != Some("rivermind-evaluation") {
        return Err(format!("{} is not an evaluation report", path.display()));
    }
    Ok(report)
}

/// A report's path as the registry and its page link to it: relative to the registry's directory.
pub fn published(report: &Path, registry: &Path) -> Result<String> {
    let beside =
        || format!("{} must be published beside the registry, under {}/", report.display(), parent(registry).display());
    let docs = parent(registry).canonicalize().map_err(|_| beside())?;
    let found = report.canonicalize().map_err(|e| io(report, e))?;
    let relative = found.strip_prefix(&docs).map_err(|_| beside())?;
    Ok(relative.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/"))
}

fn parent(path: &Path) -> PathBuf {
    match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
        _ => PathBuf::from("."),
    }
}

/// `{name: sha256}` of a manifest's `files`, sorted by name.
fn file_shas(files: &Py) -> Py {
    Py::Dict(files.pairs().iter().map(|(k, v)| (k.clone(), v["sha256"].clone())).collect()).sorted()
}

fn digest(sha256: &Py) -> String {
    let map: Map<String, Value> =
        sha256.pairs().iter().map(|(k, v)| (k.clone(), Value::String(v.str().to_string()))).collect();
    table_set_digest(&map)
}

fn is_nine(directory: &Path) -> bool {
    read_py(&directory.join("manifest.json"))
        .is_ok_and(|m| matches!(m["kind"].as_str(), Some(NINE_CHECKPOINT_KIND | NINE_BUNDLE_KIND)))
}

/// A nine-seat checkpoint's or bundle's manifest; with `verify`, every listed file is checked (`nine.read_manifest`).
fn read_nine(directory: &Path, verify: bool) -> Result<Py> {
    let manifest = read_py(&directory.join("manifest.json"))?;
    if !matches!(manifest["kind"].as_str(), Some(NINE_CHECKPOINT_KIND | NINE_BUNDLE_KIND)) {
        return Err(format!("{} is not a nine-seat checkpoint or bundle", directory.display()));
    }
    if verify {
        for (name, entry) in manifest["files"].pairs() {
            if sha256_file(&directory.join(name))? != entry["sha256"].str() {
                return Err(format!("{} does not match its manifest", directory.join(name).display()));
            }
        }
    }
    Ok(manifest)
}

/// What the registry records about a checkpoint, after checking every file against its manifest.
pub fn describe_checkpoint(checkpoint: &Path) -> Result<Py> {
    if is_nine(checkpoint) {
        let m = read_nine(checkpoint, true)?;
        if m["kind"].as_str() != Some(NINE_CHECKPOINT_KIND) {
            return Err(format!("{} is not a nine-seat checkpoint", checkpoint.display()));
        }
        let builds_on = &m["builds_on"];
        return Ok(dict![
            ("abstraction", m["abstraction"].clone()),
            ("iteration", m["iteration"].clone()),
            ("manifest_sha256", sha256_file(&checkpoint.join("manifest.json"))?),
            ("files", file_shas(&m["files"])),
            ("settings", m["settings"].clone()),
            ("trained_by", m["software"]["commit"].clone()),
            ("builds_on", dict![("files", builds_on["files"].clone()), ("table_set", builds_on["table_set"].clone())]),
            ("cards", dict![("table_set", builds_on["table_set"].clone())]),
        ]);
    }
    read_manifest(checkpoint, true)?;
    let m = read_py(&checkpoint.join("manifest.json"))?;
    let trees: Vec<Py> = m["game"]["trees"]
        .list()
        .iter()
        .map(|t| dict![("depth", t["depth"].clone()), ("sha256", t["sha256"].clone())])
        .collect();
    let cards = &m["cards"];
    Ok(dict![
        ("abstraction", m["abstraction"].clone()),
        ("iteration", m["iteration"].clone()),
        ("manifest_sha256", sha256_file(&checkpoint.join("manifest.json"))?),
        ("files", file_shas(&m["files"])),
        ("trees", Py::List(trees)),
        ("settings", m["settings"].clone()),
        ("engine", m["engine"].clone()),
        ("trained_by", m["software"]["commit"].clone()),
        (
            "cards",
            dict![
                ("seed", cards["seed"].clone()),
                ("table_set", digest(&cards["sha256"])),
                ("sha256", cards["sha256"].sorted()),
            ]
        ),
    ])
}

/// What the registry records about a serving bundle, after checking it is `checkpoint`'s export.
///
/// Every file is checked against the bundle's manifest, the manifest against
/// the checkpoint's hashes, and the served strategy against a fresh rounding
/// of the checkpoint's.
pub fn describe_bundle(bundle: &Path, checkpoint: &Path) -> Result<Py> {
    let not_exported = || format!("{} was not exported from {}", bundle.display(), checkpoint.display());
    if is_nine(bundle) {
        let served = read_nine(bundle, true)?;
        let manifest = read_nine(checkpoint, false)?;
        if served["kind"].as_str() != Some(NINE_BUNDLE_KIND)
            || served["checkpoint"]["manifest_sha256"].as_str()
                != Some(sha256_file(&checkpoint.join("manifest.json"))?.as_str())
        {
            return Err(not_exported());
        }
        if served["builds_on"]["files"] != manifest["builds_on"]["files"] {
            return Err(format!(
                "{} builds on another six-seat bundle than {}",
                bundle.display(),
                checkpoint.display()
            ));
        }
        let early = fs::read(bundle.join("early.u8")).map_err(|e| io(bundle, e))?;
        if early != served_nine(checkpoint)? {
            return Err(format!(
                "{}'s early table is not the rounding of {}'s",
                bundle.display(),
                checkpoint.display()
            ));
        }
        return Ok(dict![
            ("levels", served["strategy"]["levels"].clone()),
            ("table_set", served["builds_on"]["table_set"].clone()),
            ("files", file_shas(&served["files"])),
        ]);
    }
    let opened = ServingBundle::open(bundle, true).map_err(|e| e.0)?;
    let manifest = read_manifest(checkpoint, false)?;
    let served = read_py(&bundle.join("manifest.json"))?;
    let source = &served["checkpoint"];
    if source["manifest_sha256"].as_str() != Some(sha256_file(&checkpoint.join("manifest.json"))?.as_str())
        || source["strategy_sha256"].as_str() != manifest["files"]["strategy.npy"]["sha256"].as_str()
    {
        return Err(not_exported());
    }
    let checkpoint_cards = &read_py(&checkpoint.join("manifest.json"))?["cards"]["sha256"];
    if &served["cards"]["sha256"] != checkpoint_cards {
        return Err(format!(
            "{} carries other card tables than {} was trained with",
            bundle.display(),
            checkpoint.display()
        ));
    }
    if opened.strategy.served() != Some(served_strategy(checkpoint)?.as_slice()) {
        return Err(format!("{}'s strategy is not the rounding of {}'s", bundle.display(), checkpoint.display()));
    }
    Ok(dict![
        ("levels", served["strategy"]["levels"].clone()),
        ("table_set", served["cards"]["table_set"].clone()),
        ("files", file_shas(&served["files"])),
    ])
}

// LBR

pub fn lbr_entries(registry: &Py) -> &[Py] {
    registry["lbr"].list()
}

/// The newest LBR entry for the model named `name`, of its served bundle or its checkpoint.
pub fn lbr_of<'a>(registry: &'a Py, name: &str, candidate: &str) -> Option<&'a Py> {
    lbr_entries(registry).iter().rev().find(|e| e["model"].str() == name && e["candidate"].str() == candidate)
}

/// The table size an LBR report measured (heads-up reports do not say).
pub fn seats_of(report: &Py) -> i64 {
    report["settings"]["seats"].as_i64().unwrap_or(2)
}

/// What makes two LBR reports measure differently, apart from their deals and seeds; empty when they can be compared.
pub fn comparable(a: &Py, b: &Py) -> Vec<&'static str> {
    if a["kind"].as_str() != Some(LBR_KIND) || b["kind"].as_str() != Some(LBR_KIND) {
        return vec!["not both LBR reports"];
    }
    let mut differ = Vec::new();
    if seats_of(a) != seats_of(b) {
        differ.push("seats");
    }
    if a["method"] != b["method"] {
        differ.push("method");
    }
    for key in ["blinds", "stack_bb"] {
        if a["game"].get(key) != b["game"].get(key) {
            differ.push(key);
        }
    }
    for key in ["sizes", "samples"] {
        if a["settings"].get(key) != b["settings"].get(key) {
            differ.push(key);
        }
    }
    differ
}

/// The promotion gate's LBR rule (P9.1): a replacement may not be more exploitable than the incumbent's interval allows.
///
/// `passed` when the candidate's LBR result is at most the upper end of the
/// incumbent's 95% interval, `failed` when the candidate's whole interval lies
/// above it, and `inconclusive` otherwise. The two reports must measure the
/// same way (`comparable`).
pub fn check(candidate: &Py, incumbent: &Py) -> Result<Py> {
    let differ = comparable(candidate, incumbent);
    if !differ.is_empty() {
        return Err(format!("the LBR reports were not measured alike: {} differ", differ.join(", ")));
    }
    let value = &candidate["result"]["lbr_bb_per_100"];
    let interval = &candidate["result"]["ci95_bb_per_100"];
    let ceiling = incumbent["result"]["ci95_bb_per_100"][1].f();
    let outcome = if value.f() <= ceiling {
        "passed"
    } else if interval[0].f() > ceiling {
        "failed"
    } else {
        "inconclusive"
    };
    Ok(dict![
        ("lbr_bb_per_100", value.clone()),
        ("ci95_bb_per_100", Py::List(vec![interval[0].clone(), interval[1].clone()])),
        ("incumbent_lbr_bb_per_100", incumbent["result"]["lbr_bb_per_100"].clone()),
        ("incumbent_ci95_bb_per_100", incumbent["result"]["ci95_bb_per_100"].clone()),
        ("passed", outcome == "passed"),
        ("outcome", outcome),
    ])
}

pub fn read_lbr(path: &Path) -> Result<Py> {
    let report = read_py(path).map_err(|_| format!("{} is not a readable report", path.display()))?;
    if report["kind"].as_str() != Some(LBR_KIND) {
        return Err(format!("{} is not an LBR report (blueprint lbr)", path.display()));
    }
    Ok(report)
}

/// The decision whose checkpoint or bundle an LBR report measured, and which of the two.
fn measured<'a>(registry: &'a Py, report: &Py) -> Result<(&'a Py, &'static str)> {
    let files = report["policy"].get("files");
    for decision in registry["decisions"].list() {
        for candidate in ["checkpoint", "bundle"] {
            if files.is_some() && files == decision[candidate].get("files") {
                let seats = seats_of_format(decision["format"].str());
                if seats_of(report) != seats {
                    return Err(format!(
                        "the report measured {} seats; the {} format plays {seats}",
                        seats_of(report),
                        decision["format"].str()
                    ));
                }
                return Ok((decision, candidate));
            }
        }
    }
    Err("the report did not measure a model the registry names: record a model by blueprint promote first".into())
}

/// A published report: what it says, where the registry links to it and its SHA-256.
#[derive(Clone, Debug)]
pub struct Published {
    pub report: Py,
    pub path: String,
    pub sha256: String,
}

impl Published {
    /// Read the evaluation report at `path`, published beside `registry`.
    pub fn evaluation(path: &Path, registry: &Path) -> Result<Published> {
        Ok(Published { report: read_report(path)?, path: published(path, registry)?, sha256: sha256_file(path)? })
    }

    /// Read the LBR report at `path`, published beside `registry`.
    pub fn lbr(path: &Path, registry: &Path) -> Result<Published> {
        Ok(Published { report: read_lbr(path)?, path: published(path, registry)?, sha256: sha256_file(path)? })
    }
}

/// Record an LBR report against the model it measured, appended to `registry`. Errs when it does not belong.
pub fn record_lbr(registry: &mut Py, date: &str, lbr: &Published) -> Result<Py> {
    let (decision, candidate) = measured(registry, &lbr.report)?;
    if lbr_entries(registry).iter().any(|e| e["sha256"].str() == lbr.sha256) {
        return Err("this report has already been recorded".into());
    }
    let r = &lbr.report["result"];
    let entry = dict![
        ("date", date),
        ("format", decision["format"].clone()),
        ("model", decision["name"].clone()),
        ("candidate", candidate),
        ("report", lbr.path.as_str()),
        ("sha256", lbr.sha256.as_str()),
        ("seats", seats_of(&lbr.report)),
        ("deals", r["deals"].clone()),
        ("seed", lbr.report["seed"].clone()),
        ("method", lbr.report["method"]["name"].clone()),
        ("lbr_bb_per_100", r["lbr_bb_per_100"].clone()),
        ("ci95_bb_per_100", r["ci95_bb_per_100"].clone()),
        ("after_decisions", registry["decisions"].list().len() as i64),
    ];
    if !registry.contains("lbr") {
        registry.set("lbr", Py::List(vec![]));
    }
    if let Some(Py::List(entries)) = match registry {
        Py::Dict(pairs) => pairs.iter_mut().find(|(k, _)| k == "lbr").map(|(_, v)| v),
        _ => None,
    } {
        entries.push(entry.clone());
    }
    Ok(entry)
}

/// The gate's LBR check of a candidate's served bundle against the incumbent's
/// recorded LBR, or `None` when the incumbent has none. `docs` is the
/// registry's directory, where the incumbent's report is. Without a report it
/// errs, unless not `required`: a run that already misses the gate is
/// recorded without one.
pub fn lbr_gate(
    registry: &Py,
    incumbent: Option<&Py>,
    lbr: Option<&Published>,
    docs: &Path,
    required: bool,
) -> Result<Option<Py>> {
    let Some(incumbent) = incumbent else { return Ok(None) };
    let Some(entry) = lbr_of(registry, incumbent["name"].str(), "bundle") else { return Ok(None) };
    let Some(lbr) = lbr else {
        if !required {
            return Ok(None);
        }
        return Err(format!(
            "the champion, {}, has a published LBR ({}): a replacement's served bundle must be measured the same way \
             (crates/target/release/blueprint lbr <bundle> with the champion's settings) and passed as --lbr",
            incumbent["name"].str(),
            entry["report"].str()
        ));
    };
    let path = docs.join(entry["report"].str());
    if sha256_file(&path)? != entry["sha256"].str() {
        return Err(format!("{} changed after it was recorded", path.display()));
    }
    let mut found = check(&lbr.report, &read_lbr(&path)?)?;
    found.set("incumbent", incumbent["name"].clone());
    found.set("incumbent_report", entry["report"].clone());
    Ok(Some(found))
}

fn with_lbr(check: Py, lbr: &Published) -> Py {
    let mut out = dict![("report", lbr.path.as_str()), ("sha256", lbr.sha256.as_str())];
    for (k, v) in check.pairs() {
        out.set(k, v.clone());
    }
    out
}

fn evaluation(candidate: &str, published: &Published, assessed: Py) -> Py {
    let mut out =
        dict![("candidate", candidate), ("report", published.path.as_str()), ("sha256", published.sha256.as_str())];
    for (k, v) in assessed.pairs() {
        out.set(k, v.clone());
    }
    out
}

fn push(registry: &mut Py, key: &str, value: Py) {
    if !registry.contains(key) {
        registry.set(key, Py::List(vec![]));
    }
    if let Py::Dict(pairs) = registry
        && let Some((_, Py::List(items))) = pairs.iter_mut().find(|(k, _)| k == key)
    {
        items.push(value);
    }
}

/// One candidate put to the gate (`blueprint promote`).
pub struct Candidate<'a> {
    pub name: &'a str,
    pub date: &'a str,
    /// The checkpoint's report.
    pub report: &'a Published,
    /// `describe_checkpoint` of the evaluated checkpoint.
    pub checkpoint: &'a Py,
    /// The served bundle's report, and `describe_bundle` of the bundle.
    pub served: Option<(&'a Published, &'a Py)>,
    pub note: Option<&'a str>,
    /// An LBR report of the served bundle; the gate needs it when the champion has one.
    pub lbr: Option<&'a Published>,
    /// The registry's directory, where its reports are.
    pub docs: &'a Path,
}

/// The decision on one candidate, appended to `registry`. Errs when the inputs do not belong together.
pub fn decide(registry: &mut Py, c: &Candidate) -> Result<Py> {
    let report = &c.report.report;
    let fmt = format_of(report)?;
    let described = &report["candidate"];
    let model = described["spec"].str() == "blueprint"
        || (described["spec"].str() == "nine" && described["kind"].str() == "checkpoint");
    if !model || described.get("files") != Some(&c.checkpoint["files"]) {
        return Err("the report did not evaluate this checkpoint".into());
    }
    let mut builds_on = None;
    if c.checkpoint.contains("builds_on") {
        match champion(registry, "6-max") {
            Some(six) if six["bundle"]["files"] == c.checkpoint["builds_on"]["files"] => {
                builds_on = Some(six["name"].clone());
            }
            _ => return Err("a nine-seat model must build on the six-seat champion's served bundle".into()),
        }
    }
    let incumbent = champion(registry, fmt).cloned();
    if let Some(i) = &incumbent
        && i["checkpoint"]["files"] == c.checkpoint["files"]
    {
        return Err(format!("this checkpoint is already the {fmt} champion, {}", i["name"].str()));
    }
    let recorded = |sha: &str| {
        registry["decisions"].list().iter().any(|d| d["evaluations"].list().iter().any(|e| e["sha256"].str() == sha))
    };
    if recorded(&c.report.sha256) {
        return Err("this report has already been recorded".into());
    }
    let mut evaluations = vec![evaluation("checkpoint", c.report, assess(report, incumbent.as_ref())?)];
    if let Some((served, bundle)) = c.served {
        let s = &served.report["candidate"];
        let served_model = s["spec"].str() == "bundle" || (s["spec"].str() == "nine" && s["kind"].str() == "bundle");
        if format_of(&served.report)? != fmt || !served_model || s.get("files") != Some(&bundle["files"]) {
            return Err("the served report did not evaluate this bundle".into());
        }
        evaluations.push(evaluation("bundle", served, assess(&served.report, incumbent.as_ref())?));
    }
    if let Some(lbr) = c.lbr {
        match c.served {
            Some((_, bundle))
                if lbr.report["kind"].as_str() == Some(LBR_KIND)
                    && lbr.report["policy"].get("files") == Some(&bundle["files"]) => {}
            _ => return Err("the LBR report did not measure this run's served bundle".into()),
        }
        if lbr_entries(registry).iter().any(|e| e["sha256"].str() == lbr.sha256) {
            return Err("this LBR report has already been recorded".into());
        }
    }
    let passing = c.served.is_some() && evaluations.iter().all(|e| e["outcome"].str() == "passed");
    let lbr_check = lbr_gate(registry, incumbent.as_ref(), c.lbr, c.docs, passing)?;
    let mut outcomes: Vec<&str> = evaluations.iter().map(|e| e["outcome"].str()).collect();
    if let Some(found) = &lbr_check {
        outcomes.push(found["outcome"].str());
    }
    let outcome = if outcomes.contains(&"failed") {
        "failed"
    } else if outcomes.contains(&"inconclusive") {
        "inconclusive"
    } else if c.served.is_none() {
        return Err("the checkpoint passes the gate; promotion also needs the gate on what the site serves: \
                    export a bundle (blueprint export), evaluate it (blueprint evaluate <bundle>) and pass its report as --served"
            .into());
    } else {
        "promoted"
    };
    let mut decision = dict![
        ("date", c.date),
        ("format", fmt),
        ("name", c.name),
        ("outcome", outcome),
        ("incumbent", incumbent.as_ref().map_or(Py::Null, |i| i["name"].clone())),
        ("checkpoint", c.checkpoint.clone()),
        ("bundle", c.served.map_or(Py::Null, |(_, b)| b.clone())),
        ("evaluations", Py::List(evaluations)),
        ("note", c.note),
    ];
    if let Some(name) = builds_on {
        decision.set("builds_on", name);
    }
    if let (Some(found), Some(lbr)) = (lbr_check, c.lbr) {
        decision.set("lbr", with_lbr(found, lbr));
    }
    push(registry, "decisions", decision.clone());
    if let Some(lbr) = c.lbr {
        record_lbr(registry, c.date, lbr)?;
    }
    Ok(decision)
}

/// How BUILD.md names a settled decision of the owner's, which an override cites: `D-n`.
fn settled(by: &str) -> bool {
    by.strip_prefix("D-").is_some_and(|n| !n.is_empty() && !n.starts_with('0') && n.bytes().all(|b| b.is_ascii_digit()))
}

/// The owner's promotion of a run the gate found inconclusive against the champion alone (`blueprint override`).
pub struct Override<'a> {
    pub name: &'a str,
    /// The owner's settled decision, `D-n` in BUILD.md.
    pub by: &'a str,
    pub date: &'a str,
    pub note: &'a str,
    pub lbr: Option<&'a Published>,
    /// The owner's decision waives the LBR rule too (D-30).
    pub waive_lbr: bool,
    pub docs: &'a Path,
}

/// The owner's promotion of a run the gate found inconclusive against the champion alone, appended to `registry`.
///
/// The gate stays the rule; this records the one exception the owner may make,
/// by a settled decision whose reason is the note. It passes over only the
/// head-to-head check against the champion the run was put to the gate
/// against, and only when that check was inconclusive: every other check of the
/// checkpoint and of the served bundle must have passed, the champion must not
/// have changed since, and where the champion has a recorded LBR the run's
/// served bundle must pass that check now, unless the owner's decision waives
/// that rule too (D-30). The decision keeps the earlier one's evaluations.
pub fn override_gate(registry: &mut Py, o: &Override) -> Result<Py> {
    if !settled(o.by) {
        return Err(format!("an override cites the owner's settled decision, D-n in BUILD.md, not '{}'", o.by));
    }
    if o.note.trim().is_empty() {
        return Err("an override says why, in its note".into());
    }
    let name = o.name;
    let earlier = registry["decisions"]
        .list()
        .iter()
        .rev()
        .find(|d| d["name"].str() == name)
        .cloned()
        .ok_or_else(|| format!("no run named {name} has been put to the gate"))?;
    if earlier["outcome"].str() != "inconclusive" {
        return Err(format!(
            "{name} was {}; the owner may promote only a run that was inconclusive against the champion",
            earlier["outcome"].str()
        ));
    }
    let candidates: Vec<&str> = earlier["evaluations"].list().iter().map(|e| e["candidate"].str()).collect();
    if candidates != ["checkpoint", "bundle"] || earlier["bundle"].is_null() {
        return Err(format!("{name} was not evaluated as served: promotion needs the gate on the bundle too"));
    }
    for e in earlier["evaluations"].list() {
        for c in e["checks"].list() {
            let wanted = if c["opponent"].str() == "incumbent" { "inconclusive" } else { "passed" };
            if c["outcome"].str() != wanted {
                return Err(format!(
                    "{name}'s {} was {} against {}: an override passes over only an inconclusive result against the champion",
                    e["candidate"].str(),
                    c["outcome"].str(),
                    c["opponent"].str()
                ));
            }
        }
    }
    if earlier["lbr"].truthy() && earlier["lbr"]["outcome"].str() != "passed" {
        return Err(format!("{name}'s LBR check was {}", earlier["lbr"]["outcome"].str()));
    }
    let incumbent = champion(registry, earlier["format"].str()).cloned();
    if incumbent.as_ref().map(|i| &i["name"]) != Some(&earlier["incumbent"]) {
        return Err(format!(
            "{name} was put to the gate against {}, and the {} champion is now {}",
            py_str(&earlier["incumbent"]),
            earlier["format"].str(),
            incumbent.as_ref().map_or("None".to_string(), |i| py_str(&i["name"]))
        ));
    }
    if let Some(lbr) = o.lbr
        && (lbr.report["kind"].as_str() != Some(LBR_KIND)
            || lbr.report["policy"].get("files") != Some(&earlier["bundle"]["files"]))
    {
        return Err("the LBR report did not measure this run's served bundle".into());
    }
    // An LBR of this run recorded before the override (blueprint record-lbr) is read, not recorded again.
    let recorded =
        o.lbr.and_then(|lbr| lbr_entries(registry).iter().find(|e| e["sha256"].str() == lbr.sha256).cloned());
    if let Some(r) = &recorded
        && (r["model"].str() != name || r["candidate"].str() != "bundle")
    {
        return Err("this LBR report has already been recorded for another model".into());
    }
    let lbr_check = lbr_gate(registry, incumbent.as_ref(), o.lbr, o.docs, true)?;
    if o.waive_lbr && lbr_check.is_none() {
        return Err("there is no LBR rule to waive: the champion has no recorded LBR".into());
    }
    if let Some(found) = &lbr_check
        && found["outcome"].str() != "passed"
        && !o.waive_lbr
    {
        return Err(format!(
            "the LBR check of {name}'s served bundle against the champion's was {}; an override does not pass over that",
            found["outcome"].str()
        ));
    }
    let incumbent = incumbent.unwrap_or(Py::Null);
    let mut how = dict![("by", o.by), ("gate", "inconclusive"), ("decided", earlier["date"].clone())];
    if o.waive_lbr {
        how.set("lbr_waived", true);
    }
    let mut decision = dict![
        ("date", o.date),
        ("format", earlier["format"].clone()),
        ("name", name),
        ("outcome", "promoted"),
        ("incumbent", incumbent["name"].clone()),
        ("checkpoint", earlier["checkpoint"].clone()),
        ("bundle", earlier["bundle"].clone()),
        ("evaluations", earlier["evaluations"].clone()),
        ("note", o.note),
        ("override", how),
    ];
    if earlier["builds_on"].truthy() {
        decision.set("builds_on", earlier["builds_on"].clone());
    }
    if let (Some(found), Some(lbr)) = (lbr_check, o.lbr) {
        decision.set("lbr", with_lbr(found, lbr));
    }
    push(registry, "decisions", decision.clone());
    if let Some(lbr) = o.lbr
        && recorded.is_none()
    {
        record_lbr(registry, o.date, lbr)?;
    }
    Ok(decision)
}

// Levels

pub fn levels(registry: &Py) -> &[Py] {
    registry["levels"].list()
}

/// The newest recorded `level` of the model named `name`.
pub fn level_of<'a>(registry: &'a Py, name: &str, level: &str) -> Option<&'a Py> {
    levels(registry).iter().rev().find(|e| e["champion"].str() == name && e["level"].str() == level)
}

/// The report's name for the champion's own served bundle, the level's RiverMind Hard.
fn hard_spec(report: &Py, champion: &Py) -> Option<String> {
    report["opponents"]
        .pairs()
        .iter()
        .find(|(_, d)| {
            matches!(d["spec"].str(), "bundle" | "nine") && d.get("files") == Some(&champion["bundle"]["files"])
        })
        .map(|(spec, _)| spec.clone())
}

/// Record a Medium evaluation for the champion it was made from, appended to `registry`. Errs when it does not belong.
pub fn record_level(registry: &mut Py, date: &str, level: &Published) -> Result<Py> {
    let report = &level.report;
    let fmt = format_of(report)?;
    let c = &report["candidate"];
    if c["spec"].str() != MEDIUM {
        return Err("the report did not evaluate a difficulty level: evaluate with --level medium".into());
    }
    let current =
        champion(registry, fmt).ok_or_else(|| format!("the {fmt} format has no champion to make a level of"))?;
    let strong = &c["strong"];
    let served =
        strong["spec"].str() == "bundle" || (strong["spec"].str() == "nine" && strong["kind"].str() == "bundle");
    if !served || strong.get("files") != Some(&current["bundle"]["files"]) {
        return Err(format!(
            "the report's Medium is not made from the {fmt} champion's served bundle, {}",
            current["name"].str()
        ));
    }
    if c["share"] != Py::Float(MEDIUM_SHARE) || c["weak"]["spec"].str() != "heuristic" {
        return Err(format!(
            "the report's Medium is not the site's: half its hands ({MEDIUM_SHARE}) as the champion and the rest as RiverMind Easy"
        ));
    }
    if levels(registry).iter().any(|e| e["sha256"].str() == level.sha256) {
        return Err("this report has already been recorded".into());
    }
    let results = level_rows(report, current)?;
    let entry = dict![
        ("date", date),
        ("format", fmt),
        ("level", MEDIUM),
        ("champion", current["name"].clone()),
        ("share", Py::Float(MEDIUM_SHARE)),
        ("report", level.path.as_str()),
        ("sha256", level.sha256.as_str()),
        ("deals", report["deals_per_matchup"].clone()),
        ("seed", report["seed"].clone()),
        ("results", Py::List(results)),
    ];
    push(registry, "levels", entry.clone());
    Ok(entry)
}

/// A level's results at the gate's stacks against `LEVEL_OPPONENTS`, its
/// champion's served bundle as `hard`; errs naming any the report did not play.
fn level_rows(report: &Py, current: &Py) -> Result<Vec<Py>> {
    let hard = hard_spec(report, current);
    let wanted = |key: &str| -> Option<String> {
        match key {
            "hard" => hard.clone(),
            other => Some(other.to_string()),
        }
    };
    let row = |spec: &str| {
        report["results"]
            .list()
            .iter()
            .find(|r| r["opponent"].str() == spec && r["stack_bb"].as_i64() == Some(GATE_STACK_BB))
    };
    let missing: Vec<String> = LEVEL_OPPONENTS
        .iter()
        .filter(|k| wanted(k).is_none_or(|spec| row(&spec).is_none()))
        .map(|k| match *k {
            "hard" => format!("bundle:<{}'s bundle>", current["name"].str()),
            other => opponent_name(other).to_string(),
        })
        .collect();
    if !missing.is_empty() {
        return Err(format!("the report has no match at {GATE_STACK_BB} big blinds against {}", missing.join(", ")));
    }
    let results: Vec<Py> = LEVEL_OPPONENTS
        .iter()
        .map(|key| {
            let r = row(&wanted(key).unwrap_or_default()).cloned().unwrap_or(Py::Null);
            dict![
                ("opponent", *key),
                ("stack_bb", GATE_STACK_BB),
                ("bb_per_100", r["bb_per_100"].clone()),
                ("ci95_bb_per_100", r["ci95_bb_per_100"].clone()),
            ]
        })
        .collect();
    Ok(results)
}

// Search levels (P5.8)

/// The real-time search levels a champion's served bundle may be played with
/// as RiverMind Hard: heads-up river/turn/flop (unsafe, Resolve or Maxmargin)
/// and multiway depth-limited search (`multiway-search`, `multiway-flop-search`, P9.14).
pub const SEARCH_LEVELS: [&str; 12] = [
    "search",
    "search-resolve",
    "search-maxmargin",
    "turn-search",
    "turn-search-resolve",
    "turn-search-maxmargin",
    "flop-search",
    "flop-search-resolve",
    "flop-search-maxmargin",
    "multiway-search",
    "multiway-turn-search",
    "multiway-flop-search",
];

/// What a search level is recorded with: the level's evaluation, its LBR report and the registry's directory.
pub struct SearchLevel<'a> {
    pub date: &'a str,
    pub report: &'a Published,
    pub lbr: Option<&'a Published>,
    pub docs: &'a Path,
    /// The owner's settled decision (`D-n`) to put the level to the gate on
    /// each match's AIVAT interval instead of its plain one (`--aivat`, D-38).
    pub aivat_by: Option<&'a str>,
}

/// The newest search level of the model named `name` that passed its gate:
/// how the site plays that champion as RiverMind Hard, when there is one.
pub fn served_search<'a>(registry: &'a Py, name: &str) -> Option<&'a Py> {
    levels(registry).iter().rev().find(|e| {
        e["champion"].str() == name && SEARCH_LEVELS.contains(&e["level"].str()) && e["outcome"].str() == "passed"
    })
}

/// The interval's outcome as the gate reads it: above zero, below zero, or neither.
fn outcome_of(interval: &Py) -> &'static str {
    if interval[0].f() > 0.0 {
        "passed"
    } else if interval[1].f() < 0.0 {
        "failed"
    } else {
        "inconclusive"
    }
}

/// Record an evaluation of the heads-up champion's served bundle with
/// real-time search (`blueprint evaluate <bundle> --level search|turn-search`)
/// and the LBR report of the same bot, put to the raised gate (P5.8, P9.1),
/// appended to `registry` whatever the outcome. It **passed** when it beat
/// RiverMind Easy, the calling station and the champion's blueprint alone,
/// each with a 95% interval above zero, and its LBR passes the LBR rule
/// against the champion's recorded LBR (`check`); it **failed** when an
/// interval lies wholly below zero or the LBR rule failed, and is
/// **inconclusive** otherwise. Only a level that passed is played as Hard
/// (`served_search`). Errs when the inputs do not belong together.
pub fn record_search_level(registry: &mut Py, s: &SearchLevel) -> Result<Py> {
    let report = &s.report.report;
    let c = &report["candidate"];
    let spec = c["spec"].str();
    if !SEARCH_LEVELS.contains(&spec) {
        return Err("the report did not evaluate real-time search: evaluate with --level search or turn-search".into());
    }
    let fmt = format_of(report)?;
    let is_multiway = matches!(spec, "multiway-search" | "multiway-turn-search" | "multiway-flop-search");
    if is_multiway && fmt == "heads-up" {
        return Err("multiway real-time search plays multiway formats (6max/9max), not heads-up".into());
    }
    if !is_multiway && fmt != "heads-up" {
        return Err(format!("real-time search is heads-up only; the report played the {fmt} format"));
    }
    let current = champion(registry, fmt).ok_or_else(|| format!("the {fmt} format has no champion to search with"))?;
    let name = current["name"].str();
    let blueprint = &c["blueprint"];
    let valid_spec = if is_multiway {
        matches!(blueprint["spec"].str(), "bundle" | "nine")
    } else {
        blueprint["spec"].str() == "bundle"
    };
    if !valid_spec || blueprint.get("files") != Some(&current["bundle"]["files"]) {
        return Err(format!("the report's search does not play the {fmt} champion's served bundle, {name}"));
    }
    if levels(registry).iter().any(|e| e["sha256"].str() == s.report.sha256) {
        return Err("this report has already been recorded".into());
    }
    let mut results = level_rows(report, current)?;
    if let Some(by) = s.aivat_by {
        if !settled(by) {
            return Err(format!("the gate reads AIVAT by the owner's settled decision, D-n in BUILD.md, not '{by}'"));
        }
        let hard = hard_spec(report, current);
        for r in &mut results {
            let spec = match r["opponent"].str() {
                "hard" => hard.clone().unwrap_or_default(),
                other => other.to_string(),
            };
            let row = report["results"]
                .list()
                .iter()
                .find(|x| x["opponent"].str() == spec && x["stack_bb"].as_i64() == Some(GATE_STACK_BB))
                .filter(|x| x["aivat_ci95_bb_per_100"].truthy())
                .ok_or_else(|| format!("the report has no AIVAT result against {spec}: evaluate with --aivat"))?;
            r.set("aivat_bb_per_100", row["aivat_bb_per_100"].clone());
            r.set("aivat_ci95_bb_per_100", row["aivat_ci95_bb_per_100"].clone());
        }
    }
    let gate_key = if s.aivat_by.is_some() { "aivat_ci95_bb_per_100" } else { "ci95_bb_per_100" };
    for r in &mut results {
        let outcome = outcome_of(&r[gate_key]);
        r.set("passed", outcome == "passed");
        r.set("outcome", outcome);
    }
    let Some(lbr) = s.lbr else {
        return Err(format!(
            "a searching Hard must be measured by LBR as well: crates/target/release/blueprint lbr <bundle> --level {spec}, \
             passed as --lbr"
        ));
    };
    let policy = &lbr.report["policy"];
    if policy["spec"] != c["spec"]
        || policy["settings"] != c["settings"]
        || policy.get("value_net") != c.get("value_net")
        || policy.get("flop_value_net") != c.get("flop_value_net")
        || policy["blueprint"].get("files") != Some(&current["bundle"]["files"])
    {
        return Err(
            "the LBR report did not measure the evaluated bot: the same bundle, level, value net and settings".into()
        );
    }
    let entry = lbr_of(registry, name, "bundle").ok_or_else(|| {
        format!(
            "the champion, {name}, has no recorded LBR of its served bundle to compare with: record one first \
             (blueprint record-lbr)"
        )
    })?;
    let path = s.docs.join(entry["report"].str());
    if sha256_file(&path)? != entry["sha256"].str() {
        return Err(format!("{} changed after it was recorded", path.display()));
    }
    let mut found = check(&lbr.report, &read_lbr(&path)?)?;
    found.set("incumbent", name);
    found.set("incumbent_report", entry["report"].clone());
    let lbr_check = with_lbr(found, lbr);
    let mut outcomes: Vec<&str> = results.iter().map(|r| r["outcome"].str()).collect();
    outcomes.push(lbr_check["outcome"].str());
    let outcome = ["failed", "inconclusive", "passed"].into_iter().find(|o| outcomes.contains(o)).unwrap_or("passed");
    let entry = dict![
        ("date", s.date),
        ("format", fmt),
        ("level", spec),
        ("champion", name),
        ("settings", c["settings"].clone()),
        ("report", s.report.path.as_str()),
        ("sha256", s.report.sha256.as_str()),
        ("deals", report["deals_per_matchup"].clone()),
        ("seed", report["seed"].clone()),
        ("results", Py::List(results)),
        ("lbr", lbr_check),
        ("outcome", outcome),
    ];
    let mut entry = entry;
    if let Some(vn) = c.get("value_net") {
        entry.set("value_net", vn.clone());
    }
    if let Some(fvn) = c.get("flop_value_net") {
        entry.set("flop_value_net", fvn.clone());
    }
    if let Some(by) = s.aivat_by {
        entry.set("gate", dict![("interval", "aivat"), ("by", by)]);
    }
    push(registry, "levels", entry.clone());
    Ok(entry)
}

pub fn dumps(registry: &Py) -> String {
    registry.dumps_indented() + "\n"
}

// The page

fn bb(value: &Py) -> String {
    format!("{:+.2}", value.f())
}

fn capitalize(fmt: &str) -> String {
    let mut chars = fmt.chars();
    chars.next().map_or(String::new(), |c| c.to_uppercase().collect::<String>() + chars.as_str())
}

fn opponent(check: &Py) -> String {
    if check["opponent"].str() == "incumbent" {
        return format!("`{}`, the champion at the time", check["incumbent"].str());
    }
    opponent_name(check["opponent"].str()).to_string()
}

fn interval(r: &Py, key: &str) -> (String, String) {
    (bb(&r[key][0]), bb(&r[key][1]))
}

fn checks(evaluation: &Py) -> String {
    evaluation["checks"]
        .list()
        .iter()
        .map(|c| {
            let (lo, hi) = interval(c, "ci95_bb_per_100");
            format!("{} ({lo} to {hi}) against {}", bb(&c["bb_per_100"]), opponent(c))
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn level_results(entry: &Py) -> String {
    let parts: Vec<String> = entry["results"]
        .list()
        .iter()
        .map(|r| {
            let (lo, hi) = interval(r, "ci95_bb_per_100");
            format!("{} ({lo} to {hi}) against {}", bb(&r["bb_per_100"]), level_opponent_name(r["opponent"].str()))
        })
        .collect();
    format!("{} at {GATE_STACK_BB} big blinds", parts.join("; "))
}

fn link(entry: &Py, text: &str) -> String {
    let report = entry["report"].str();
    format!("[{text}]({}.md)", report.strip_suffix(".json").unwrap_or(report))
}

fn lbr_line(entry: &Py) -> String {
    let (lo, hi) = interval(entry, "ci95_bb_per_100");
    let what = if entry["candidate"].str() == "bundle" { "served bundle" } else { "checkpoint" };
    let seats = entry["seats"].as_i64().unwrap_or(2);
    let how = if seats == 2 { "LBR".to_string() } else { format!("LBR from heads-up at {seats} seats") };
    format!(
        "- **Exploitability ({how}, {what}):** at least {} ({lo} to {hi}) big blinds per 100 hands, over {} deals, seed {} ({}; recorded {}).",
        bb(&entry["lbr_bb_per_100"]),
        thousands(entry["deals"].as_i64().unwrap_or(0)),
        py_str(&entry["seed"]),
        link(entry, "report"),
        entry["date"].str()
    )
}

fn lbr_cell(check: &Py) -> String {
    let (lo, hi) = interval(check, "ci95_bb_per_100");
    let (ilo, ihi) = interval(check, "incumbent_ci95_bb_per_100");
    format!(
        "LBR {} ({lo} to {hi}) against `{}`'s {} ({ilo} to {ihi}): {} ({})",
        bb(&check["lbr_bb_per_100"]),
        check["incumbent"].str(),
        bb(&check["incumbent_lbr_bb_per_100"]),
        check["outcome"].str(),
        link(check, "report")
    )
}

fn what(evaluation: &Py) -> &'static str {
    if evaluation["candidate"].str() == "checkpoint" { "the checkpoint" } else { "the served bundle" }
}

fn settings(settings: &Py) -> String {
    settings
        .pairs()
        .iter()
        .map(|(key, value)| {
            let shown = match value {
                Py::Int(i) => thousands(*i),
                Py::List(_) | Py::Dict(_) => value.dumps(),
                other => py_str(other),
            };
            format!("`{key}` {shown}")
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// `f"{x:g}"` for the share a level is recorded with.
fn general(x: &Py) -> String {
    let text = py_str(x);
    text.strip_suffix(".0").map_or(text.clone(), str::to_string)
}

fn medium_line(medium: &Py, played_as: &str) -> String {
    format!(
        "- **RiverMind Medium:** each hand played as {played_as} with probability {} and as RiverMind Easy otherwise; {}, over {} duplicate deals each, seed {} ({}; recorded {}).",
        general(&medium["share"]),
        level_results(medium),
        thousands(medium["deals"].as_i64().unwrap_or(0)),
        py_str(&medium["seed"]),
        link(medium, "report"),
        medium["date"].str()
    )
}

fn search_line(entry: &Py) -> String {
    let what = match (entry["level"].str(), entry["value_net"].truthy()) {
        ("flop-search", true) => "its flop, turn and river, PBS value net",
        ("flop-search", false) => "its flop, turn and river",
        ("flop-search-resolve", true) => "its flop, turn and river, safe Resolve, PBS value net",
        ("flop-search-resolve", false) => "its flop, turn and river, safe Resolve",
        ("flop-search-maxmargin", true) => "its flop, turn and river, safe Maxmargin, PBS value net",
        ("flop-search-maxmargin", false) => "its flop, turn and river, safe Maxmargin",
        ("turn-search", true) => "its turn and river, PBS value net",
        ("turn-search", false) => "its turn and river",
        ("turn-search-resolve", true) => "its turn and river, safe Resolve, PBS value net",
        ("turn-search-resolve", false) => "its turn and river, safe Resolve",
        ("turn-search-maxmargin", true) => "its turn and river, safe Maxmargin, PBS value net",
        ("turn-search-maxmargin", false) => "its turn and river, safe Maxmargin",
        ("search-resolve", _) => "its river, safe Resolve",
        ("search-maxmargin", _) => "its river, safe Maxmargin",
        ("multiway-search", _) => "multiway river and unequal-stack preflop subgames",
        ("multiway-turn-search", _) => "multiway turn, river and unequal-stack preflop subgames",
        ("multiway-flop-search", _) => "multiway flop, turn, river and unequal-stack preflop subgames",
        _ => "its river",
    };
    let results: Vec<String> = entry["results"]
        .list()
        .iter()
        .map(|r| {
            let (lo, hi) = interval(r, "ci95_bb_per_100");
            let against = match r["opponent"].str() {
                "hard" => "the blueprint alone",
                other => opponent_name(other),
            };
            format!("{} ({lo} to {hi}) against {against}", bb(&r["bb_per_100"]))
        })
        .collect();
    let aivat = entry["gate"]["interval"].str() == "aivat";
    let results: Vec<String> = if aivat {
        let read: Vec<String> = entry["results"]
            .list()
            .iter()
            .map(|r| {
                let (lo, hi) = interval(r, "aivat_ci95_bb_per_100");
                let against = match r["opponent"].str() {
                    "hard" => "the blueprint alone",
                    other => opponent_name(other),
                };
                format!("{} ({lo} to {hi}) against {against}", bb(&r["aivat_bb_per_100"]))
            })
            .collect();
        vec![format!(
            "{} with plain intervals; the gate read AIVAT's, by the owner's decision ({}): {}",
            results.join("; "),
            entry["gate"]["by"].str(),
            read.join("; ")
        )]
    } else {
        results
    };
    let served = match entry["outcome"].str() {
        "passed" => "passed the gate; the site plays it as RiverMind Hard",
        "failed" => "failed the gate",
        _ => "inconclusive at the gate",
    };
    format!(
        "- **RiverMind Hard with real-time search ({what}):** {} at {GATE_STACK_BB} big blinds, over {} duplicate deals each, seed {}; {}; {served} ({}; recorded {}).",
        results.join("; "),
        thousands(entry["deals"].as_i64().unwrap_or(0)),
        py_str(&entry["seed"]),
        lbr_cell(&entry["lbr"]),
        link(entry, "evaluation"),
        entry["date"].str()
    )
}

/// The generated part of `docs/models.md`, without its markers.
pub fn render(registry: &Py) -> String {
    let mut lines: Vec<String> = vec!["## Champions".into(), String::new()];
    let current = champions(registry);
    if current.is_empty() {
        lines.extend(["No champion has been promoted yet.".into(), String::new()]);
    } else {
        lines.push("| Format | Champion | Abstraction | Training iterations | Promoted | Evaluations |".into());
        lines.push("| --- | --- | --- | --- | --- | --- |".into());
        for (fmt, d) in &current {
            let links: Vec<String> = d["evaluations"]
                .list()
                .iter()
                .map(|e| link(e, what(e).strip_prefix("the ").unwrap_or(what(e))))
                .collect();
            let c = &d["checkpoint"];
            lines.push(format!(
                "| {} | `{}` | `{}` | {} | {} | {} |",
                capitalize(fmt),
                d["name"].str(),
                c["abstraction"].str(),
                thousands(c["iteration"].as_i64().unwrap_or(0)),
                d["date"].str(),
                links.join(", ")
            ));
        }
        lines.push(String::new());
        for (fmt, d) in &current {
            let Some(pin) = pin_of(registry, fmt).filter(|p| p["model"].truthy() && p["model"] != d["name"]) else {
                continue;
            };
            lines.push(format!(
                "**Served on the site instead:** the {fmt} tables play `{}`, not the champion `{}`, by the owner's decision ({}) of {}. {}",
                pin["model"].str(),
                d["name"].str(),
                pin["by"].str(),
                pin["date"].str(),
                pin["note"].str()
            ));
            lines.push(String::new());
        }
        for (fmt, d) in &current {
            let (c, b) = (&d["checkpoint"], &d["bundle"]);
            let mut replaced = if d["incumbent"].truthy() {
                format!("replacing `{}`", d["incumbent"].str())
            } else {
                format!("as the first {fmt} champion")
            };
            let how = &d["override"];
            if how.truthy() {
                replaced += &format!(
                    ", by the owner's decision ({}): the gate found it {} against `{}` on {} and passed it against everything else",
                    how["by"].str(),
                    how["gate"].str(),
                    d["incumbent"].str(),
                    how["decided"].str()
                );
                if how["lbr_waived"].truthy() {
                    replaced += &format!(", and the owner waived the LBR rule, which it {}", d["lbr"]["outcome"].str());
                }
            }
            let note = if d["note"].truthy() { format!(" {}", d["note"].str()) } else { String::new() };
            lines.push(format!("### {}: `{}`", capitalize(fmt), d["name"].str()));
            lines.push(String::new());
            lines.push(format!("Promoted on {}, {replaced}.{note}", d["date"].str()));
            lines.push(String::new());
            for e in d["evaluations"].list() {
                lines.push(format!(
                    "- **Gate, {}:** {}, in big blinds per 100 hands with 95% intervals, over {} duplicate deals each at {GATE_STACK_BB} big blinds, seed {} ({}).",
                    what(e),
                    checks(e),
                    thousands(e["deals"].as_i64().unwrap_or(0)),
                    py_str(&e["seed"]),
                    link(e, "report")
                ));
            }
            let trained = match c["trained_by"].as_str() {
                Some(commit) if !commit.is_empty() => {
                    format!(", written at commit `{}`", commit.chars().take(7).collect::<String>())
                }
                _ => String::new(),
            };
            let files: Vec<String> = c["files"].pairs().iter().map(|(k, v)| format!("`{k}` `{}`", v.str())).collect();
            lines.push(format!(
                "- **Checkpoint:** {} iterations of `{}`{trained}. `manifest.json` `{}`, {}.",
                thousands(c["iteration"].as_i64().unwrap_or(0)),
                c["abstraction"].str(),
                c["manifest_sha256"].str(),
                files.join(", ")
            ));
            let kept = format!("- **Kept in:** `{STORE}/{}/` (`checkpoint/` and `bundle/`).", d["name"].str());
            let count = b["files"].pairs().len();
            if d["builds_on"].truthy() {
                lines.push(format!(
                    "- **Builds on:** the six-seat champion `{}`, whose served bundle plays every decision but the early seats' first (table set `{}`).",
                    d["builds_on"].str(),
                    c["cards"]["table_set"].str()
                ));
                lines.push(format!("- **Training settings:** {}.", settings(&c["settings"])));
                lines.push(format!(
                    "- **Serving bundle:** `early.u8` `{}`, probabilities in multiples of 1/{}. `models.json` has all {count} files.",
                    b["files"]["early.u8"].str(),
                    py_str(&b["levels"])
                ));
                lines.push(kept);
                for candidate in ["bundle", "checkpoint"] {
                    if let Some(exploit) = lbr_of(registry, d["name"].str(), candidate) {
                        lines.push(lbr_line(exploit));
                    }
                }
                if let Some(medium) = level_of(registry, d["name"].str(), MEDIUM) {
                    lines.push(medium_line(medium, "this model"));
                }
                lines.push(String::new());
                continue;
            }
            let trees: Vec<String> = c["trees"]
                .list()
                .iter()
                .map(|t| format!("{} big blinds `{}`", py_str(&t["depth"]), t["sha256"].str()))
                .collect();
            lines.push(format!("- **Trees:** {}.", trees.join(", ")));
            let sha = &c["cards"]["sha256"];
            let buckets: Vec<String> = ["preflop.npy", "flop.npy", "turn.npy", "river.npy"]
                .iter()
                .filter(|k| sha.contains(k))
                .map(|k| format!("`{k}` `{}`", sha[*k].str()))
                .collect();
            lines.push(format!(
                "- **Card tables:** seed {}, table set `{}` (one SHA-256 over its files’ hashes). Bucket files: {}. `models.json` has all {} files.",
                py_str(&c["cards"]["seed"]),
                c["cards"]["table_set"].str(),
                buckets.join(", "),
                sha.pairs().len()
            ));
            lines.push(format!("- **Training settings:** {}.", settings(&c["settings"])));
            lines.push(format!(
                "- **Serving bundle:** `strategy.u8` `{}`, probabilities in multiples of 1/{}. `models.json` has all {count} files.",
                b["files"]["strategy.u8"].str(),
                py_str(&b["levels"])
            ));
            lines.push(kept);
            for candidate in ["bundle", "checkpoint"] {
                if let Some(exploit) = lbr_of(registry, d["name"].str(), candidate) {
                    lines.push(lbr_line(exploit));
                }
            }
            if let Some(medium) = level_of(registry, d["name"].str(), MEDIUM) {
                lines.push(medium_line(medium, "this served bundle"));
            }
            for entry in levels(registry) {
                if entry["champion"] == d["name"] && SEARCH_LEVELS.contains(&entry["level"].str()) {
                    lines.push(search_line(entry));
                }
            }
            lines.push(String::new());
        }
    }
    lines.extend(["## Decisions".into(), String::new()]);
    let decisions = registry["decisions"].list();
    if decisions.is_empty() {
        lines.extend(["No run has been put to the gate yet.".into(), String::new()]);
        return lines.join("\n");
    }
    lines.extend([
        "Every run put to the gate, newest first. Results are big blinds per 100 hands with 95% intervals.".into(),
        String::new(),
        "| Date | Format | Candidate | Outcome | Checkpoint | Served bundle |".into(),
        "| --- | --- | --- | --- | --- | --- |".into(),
    ]);
    for d in decisions.iter().rev() {
        let cell = |candidate: &str| {
            d["evaluations"]
                .list()
                .iter()
                .rev()
                .find(|e| e["candidate"].str() == candidate)
                .map(|e| format!("{} ({})", checks(e), link(e, "report")))
        };
        let mut bundle = cell("bundle");
        if d["lbr"].truthy() {
            bundle = Some(format!("{}; {}", bundle.unwrap_or_default(), lbr_cell(&d["lbr"])));
        }
        let mut outcome = capitalize(d["outcome"].str());
        if d["outcome"].str() == "promoted" && d["incumbent"].truthy() {
            outcome += &format!(", replacing `{}`", d["incumbent"].str());
        }
        if d["override"].truthy() {
            let waived = if d["override"]["lbr_waived"].truthy() { ", LBR rule waived" } else { "" };
            outcome += &format!(", by the owner's decision ({}{waived})", d["override"]["by"].str());
        }
        let candidate = format!(
            "`{}`, {} iterations",
            d["name"].str(),
            thousands(d["checkpoint"]["iteration"].as_i64().unwrap_or(0))
        );
        lines.push(format!(
            "| {} | {} | {candidate} | {outcome} | {} | {} |",
            d["date"].str(),
            capitalize(d["format"].str()),
            cell("checkpoint").unwrap_or_else(|| "—".into()),
            bundle.unwrap_or_else(|| "not evaluated".into())
        ));
    }
    lines.push(String::new());
    let notes: Vec<&Py> =
        decisions.iter().rev().filter(|d| d["note"].truthy() && d["outcome"].str() != "promoted").collect();
    for d in &notes {
        lines.push(format!(
            "- `{}` ({}, {}): {}",
            d["name"].str(),
            d["date"].str(),
            d["outcome"].str(),
            d["note"].str()
        ));
    }
    if !notes.is_empty() {
        lines.push(String::new());
    }
    lines.join("\n")
}

/// `page` with the part between the markers replaced by the registry's rendering.
pub fn page_text(page: &str, registry: &Py) -> Result<String> {
    let (Some(start), Some(end)) = (page.find(START), page.find(END)) else {
        return Err("the page has no registry markers to write between".into());
    };
    if start > end {
        return Err("the page has no registry markers to write between".into());
    }
    let head = &page[..start];
    let rest = &page[start + START.len()..];
    let tail = &rest[rest.find(END).unwrap_or(0) + END.len()..];
    Ok(format!("{head}{START}\n\n{}\n{END}{tail}", render(registry)))
}

/// The registry's name for a model a report describes, found by its files.
fn model_name(registry: &Py, described: &Py) -> Py {
    let files = described.get("files").unwrap_or(&Py::Null);
    for decision in registry["decisions"].list() {
        if files == &decision["checkpoint"]["files"] || files == &decision["bundle"]["files"] {
            return decision["name"].clone();
        }
    }
    Py::Null
}

fn site_rows(registry: &Py, report: &Py, label: impl Fn(&Py, &Py, bool) -> (Py, bool)) -> Py {
    let rows = report["results"]
        .list()
        .iter()
        .map(|r| {
            let described = &report["opponents"][r["opponent"].str()];
            let model = matches!(described["spec"].str(), "blueprint" | "bundle" | "nine");
            let name = if model { model_name(registry, described) } else { Py::Null };
            let (opponent, gated) = label(r, &name, model);
            dict![
                ("opponent", opponent),
                ("name", name),
                ("stack_bb", r["stack_bb"].clone()),
                ("hands", r["hands"].clone()),
                ("bb_per_100", r["bb_per_100"].clone()),
                ("ci95", r["ci95_bb_per_100"].clone()),
                ("gate", gated),
            ]
        })
        .collect();
    Py::List(rows)
}

fn site_evaluation(candidate: Py, path: &str, report: &Py, results: Py) -> Py {
    dict![
        ("candidate", candidate),
        ("report", path.strip_suffix(".json").unwrap_or(path)),
        ("deals", report["deals_per_matchup"].clone()),
        ("seed", report["seed"].clone()),
        ("blinds", report["game"]["blinds"].clone()),
        ("evaluated_at", report["software"]["commit"].clone()),
        ("results", results),
    ]
}

/// The champions as the site reads them (`web/src/lib/champions.json`, P5.7a).
///
/// For each format's champion: what the Node server checks a bundle against
/// before it serves it (every file's SHA-256 and the card table set), and
/// every result of its evaluations, the served bundle's first, for the page
/// that a bot's label links to (D-7). `docs` is the registry's directory,
/// where its reports are.
pub fn site_data(registry: &Py, docs: &Path) -> Result<Py> {
    let mut found = Vec::new();
    for (fmt, d) in served_models(registry) {
        let mut ordered: Vec<&Py> = d["evaluations"].list().iter().collect();
        ordered.sort_by_key(|e| e["candidate"].str() != "bundle");
        let mut evaluations = Vec::new();
        for e in ordered {
            let report = read_report(&docs.join(e["report"].str()))?;
            let gate_opponents: Vec<(&str, &Py)> =
                e["checks"].list().iter().map(|c| (c["opponent"].str(), &c["stack_bb"])).collect();
            let rows = site_rows(registry, &report, |r, name, model| {
                let key = if model && *name == d["incumbent"] { "incumbent" } else { r["opponent"].str() };
                let gated = gate_opponents.iter().any(|(o, s)| *o == key && **s == r["stack_bb"]);
                (if model { "champion".into() } else { r["opponent"].clone() }, gated)
            });
            evaluations.push(site_evaluation(e["candidate"].clone(), e["report"].str(), &report, rows));
        }
        let (c, b) = (&d["checkpoint"], &d["bundle"]);
        let mut site_levels = Py::Dict(vec![]);
        if let Some(medium) = level_of(registry, d["name"].str(), MEDIUM) {
            let report = read_report(&docs.join(medium["report"].str()))?;
            let hard = hard_spec(&report, d);
            let rows = site_rows(registry, &report, |r, _, model| {
                let opponent = r["opponent"].str();
                let label = if Some(opponent) == hard.as_deref() {
                    "hard"
                } else if model {
                    "champion"
                } else {
                    opponent
                };
                (label.into(), false)
            });
            site_levels.set(
                "medium",
                dict![
                    ("share", medium["share"].clone()),
                    ("recorded", medium["date"].clone()),
                    ("evaluation", site_evaluation("medium".into(), medium["report"].str(), &report, rows)),
                ],
            );
        }
        if let Some(search) = served_search(registry, d["name"].str()) {
            let report = read_report(&docs.join(search["report"].str()))?;
            let hard = hard_spec(&report, d);
            let rows = site_rows(registry, &report, |r, _, model| {
                let opponent = r["opponent"].str();
                let label = if Some(opponent) == hard.as_deref() {
                    "blueprint"
                } else if model {
                    "champion"
                } else {
                    opponent
                };
                (label.into(), LEVEL_OPPONENTS.contains(&opponent) || Some(opponent) == hard.as_deref())
            });
            let lbr = &search["lbr"];
            let lbr_report = lbr["report"].str();
            let mut level = dict![
                ("level", search["level"].clone()),
                ("settings", search["settings"].clone()),
                ("recorded", search["date"].clone()),
                ("evaluation", site_evaluation(search["level"].clone(), search["report"].str(), &report, rows)),
                (
                    "lbr",
                    dict![
                        ("report", lbr_report.strip_suffix(".json").unwrap_or(lbr_report)),
                        ("lbr_bb_per_100", lbr["lbr_bb_per_100"].clone()),
                        ("ci95", lbr["ci95_bb_per_100"].clone()),
                        ("blueprint_lbr_bb_per_100", lbr["incumbent_lbr_bb_per_100"].clone()),
                        ("blueprint_ci95", lbr["incumbent_ci95_bb_per_100"].clone()),
                    ]
                ),
            ];
            if search["value_net"].truthy() {
                let vn = &search["value_net"];
                level.set(
                    "value_net",
                    dict![
                        ("file", "value-net.json"),
                        ("format", vn["format"].clone()),
                        ("parameters", vn["parameters"].clone()),
                        ("sha256", vn["sha256"].clone()),
                    ],
                );
            }
            if search["flop_value_net"].truthy() {
                let fvn = &search["flop_value_net"];
                level.set(
                    "flop_value_net",
                    dict![
                        ("file", "flop-value-net.json"),
                        ("format", fvn["format"].clone()),
                        ("parameters", fvn["parameters"].clone()),
                        ("sha256", fvn["sha256"].clone()),
                    ],
                );
            }
            if search["gate"].truthy() {
                // The owner's decision that the gate read AIVAT's intervals (D-38), and those intervals.
                level.set(
                    "gate",
                    dict![
                        ("interval", search["gate"]["interval"].clone()),
                        ("by", search["gate"]["by"].clone()),
                        (
                            "results",
                            Py::List(
                                search["results"]
                                    .list()
                                    .iter()
                                    .map(|r| dict![
                                        (
                                            "opponent",
                                            if r["opponent"].str() == "hard" {
                                                "blueprint"
                                            } else {
                                                r["opponent"].str()
                                            }
                                        ),
                                        ("bb_per_100", r["aivat_bb_per_100"].clone()),
                                        ("ci95", r["aivat_ci95_bb_per_100"].clone()),
                                    ])
                                    .collect()
                            )
                        ),
                    ],
                );
            }
            site_levels.set("search", level);
        }
        let mut entry = dict![
            ("format", fmt),
            ("seats", seats_of_format(fmt)),
            ("name", d["name"].clone()),
            ("abstraction", c["abstraction"].clone()),
            ("iterations", c["iteration"].clone()),
            ("promoted", d["date"].clone()),
            ("replaced", d["incumbent"].clone()),
            ("checkpoint", dict![("manifest_sha256", c["manifest_sha256"].clone()), ("files", c["files"].clone())]),
            (
                "bundle",
                dict![
                    ("levels", b["levels"].clone()),
                    ("table_set", b["table_set"].clone()),
                    ("files", b["files"].clone())
                ]
            ),
            ("evaluations", Py::List(evaluations)),
        ];
        if d["builds_on"].truthy() {
            entry.set("builds_on", d["builds_on"].clone());
        }
        if d["override"].truthy() {
            entry.set(
                "override",
                dict![
                    ("by", d["override"]["by"].clone()),
                    ("note", d["note"].clone()),
                    ("lbr_waived", d["override"]["lbr_waived"].truthy()),
                ],
            );
        }
        if site_levels.truthy() {
            entry.set("levels", site_levels);
        }
        if let Some(current) = champion(registry, fmt).filter(|c| c["name"] != d["name"]) {
            // Served by the owner's pin while a newer champion waits (D-38): the site says so.
            let pin = pin_of(registry, fmt).cloned().unwrap_or(Py::Null);
            entry.set(
                "pinned",
                dict![
                    ("by", pin["by"].clone()),
                    ("note", pin["note"].clone()),
                    ("champion", current["name"].clone()),
                    ("champion_abstraction", current["checkpoint"]["abstraction"].clone()),
                ],
            );
        }
        found.push(entry);
    }
    Ok(dict![("format", FORMAT), ("kind", SITE_KIND), ("champions", Py::List(found))])
}

/// Write `text` to `path` through a temporary file beside it.
fn replace(path: &Path, text: &str) -> Result<()> {
    if let Some(dir) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        fs::create_dir_all(dir).map_err(|e| io(dir, e))?;
    }
    let name = path.file_name().map_or("file".into(), |n| n.to_string_lossy().into_owned());
    let partial = path.with_file_name(format!("{name}.partial"));
    fs::write(&partial, text).map_err(|e| io(&partial, e))?;
    fs::rename(&partial, path).map_err(|e| io(path, e))
}

/// Write the registry, its page and, given `site`, the site's extract, each through a temporary file.
pub fn write(registry: &Py, registry_path: &Path, page_path: &Path, site: Option<&Path>) -> Result<()> {
    let page = if page_path.exists() {
        fs::read_to_string(page_path).map_err(|e| io(page_path, e))?
    } else {
        format!("# Models\n\n{START}\n{END}\n")
    };
    let mut texts =
        vec![(page_path.to_path_buf(), page_text(&page, registry)?), (registry_path.to_path_buf(), dumps(registry))];
    if let Some(site) = site {
        texts.push((site.to_path_buf(), dumps(&site_data(registry, &parent(registry_path))?)));
    }
    for (path, text) in texts {
        replace(&path, &text)?;
    }
    Ok(())
}

// Keeping a champion's files

/// Hard-link `source`'s files into `target`, or copy them where a link is not possible.
///
/// Checkpoint and bundle files are written once and never changed, so a link
/// keeps them at no cost in space when the run later prunes its checkpoint.
fn keep_dir(source: &Path, target: &Path) -> Result<()> {
    let name = target.file_name().map_or("kept".into(), |n| n.to_string_lossy().into_owned());
    let partial = target.with_file_name(format!("{name}.partial"));
    if partial.exists() {
        fs::remove_dir_all(&partial).map_err(|e| io(&partial, e))?;
    }
    fs::create_dir_all(&partial).map_err(|e| io(&partial, e))?;
    let mut paths: Vec<PathBuf> =
        fs::read_dir(source).map_err(|e| io(source, e))?.filter_map(|e| e.ok().map(|e| e.path())).collect();
    paths.sort();
    for path in paths.into_iter().filter(|p| p.is_file()) {
        let to = partial.join(path.file_name().unwrap_or_default());
        if fs::hard_link(&path, &to).is_err() {
            fs::copy(&path, &to).map_err(|e| io(&path, e))?;
        }
    }
    fs::rename(&partial, target).map_err(|e| io(target, e))
}

/// Keep a promoted run's checkpoint and bundle under `store/<name>/`; returns that directory.
pub fn keep(decision: &Py, checkpoint: &Path, bundle: &Path, store: &Path) -> Result<PathBuf> {
    let home = store.join(decision["name"].str());
    for (source, part) in [(checkpoint, "checkpoint"), (bundle, "bundle")] {
        let target = home.join(part);
        if !target.exists() {
            keep_dir(source, &target)?;
        }
    }
    let problems = verify_kept(decision, &home);
    if !problems.is_empty() {
        return Err(format!("{} does not hold what was promoted: {}", home.display(), problems.join("; ")));
    }
    Ok(home)
}

/// What is wrong with the files kept for a promoted decision in `home`; empty when every hash matches.
pub fn verify_kept(decision: &Py, home: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    let mut checkpoint = vec![("manifest.json".to_string(), decision["checkpoint"]["manifest_sha256"].clone())];
    checkpoint.extend(decision["checkpoint"]["files"].pairs().iter().cloned());
    let bundle: Vec<(String, Py)> = decision["bundle"]["files"].pairs().to_vec();
    for (part, files) in [("checkpoint", checkpoint), ("bundle", bundle)] {
        let directory = home.join(part);
        if !directory.is_dir() {
            problems.push(format!("{} is missing", directory.display()));
            continue;
        }
        for (name, expected) in files {
            let path = directory.join(&name);
            if !path.is_file() {
                problems.push(format!("{} is missing", path.display()));
            } else if sha256_file(&path).ok().as_deref() != expected.as_str() {
                problems.push(format!("{} differs from the registry", path.display()));
            }
        }
        if part == "bundle" && !directory.join("manifest.json").is_file() {
            problems.push(format!("{} is missing", directory.join("manifest.json").display()));
        }
    }
    problems
}

/// Check any PBS value network files required by a champion's active served
/// search level (`value-net.json`, `flop-value-net.json`) under `home`.
pub fn verify_kept_search(registry: &Py, decision: &Py, home: &Path) -> Vec<String> {
    let mut problems = Vec::new();
    let Some(search) = served_search(registry, decision["name"].str()) else {
        return problems;
    };
    for (field, filename) in [("value_net", "value-net.json"), ("flop_value_net", "flop-value-net.json")] {
        if search[field].truthy() {
            let expected = search[field]["sha256"].str();
            let path = home.join(filename);
            if !path.is_file() {
                problems.push(format!("{} is missing", path.display()));
            } else if sha256_file(&path).ok().as_deref() != Some(expected) {
                problems.push(format!("{} differs from the registry", path.display()));
            }
        }
    }
    problems
}

#[cfg(test)]
mod tests;
