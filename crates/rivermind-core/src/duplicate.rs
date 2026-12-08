//! Duplicate, seat-rotated matches (P9.3c): a port of `rivermind/bots/match.py`
//! (P5.4; full tables at P5.6), which `blueprint evaluate` runs.
//!
//! Each **deal** is one shuffled deck played twice heads-up: once with the
//! candidate on the button and once with the opponent there, so both players
//! hold each pair of hole cards and the board is the same. Both hands start
//! from the same stacks. A deal's value is the candidate's mean winnings over
//! its hands, and the 95% interval is computed over deals, which are
//! independent, with every rotation of a deal kept together.
//!
//! At a table of more than two, each deal is played once for every seat: the
//! candidate sits in each seat in turn against a copy of the opponent in
//! every other seat, the button staying where it is.
//!
//! Everything random comes from the seed, as Python draws it: deal *i*
//! shuffles its deck with `Random(seed_int("deck", seed, i))` and each seat's
//! bot draws from a generator seeded by the seed, the deal, the rotation and
//! the seat. Deals are shared out among threads in fixed blocks of fifty, each
//! with fresh bots, and summed in deal order, so a match gives the same report
//! whatever the number of threads, and the report Python's `match.py` gave.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::abstraction::abstraction_named;
use crate::aivat;
use crate::bundle::ServingBundle;
use crate::cards::Card;
use crate::export::{KIND as BUNDLE_KIND, NINE_BUNDLE_KIND, NINE_CHECKPOINT_KIND, open_checkpoint};
use crate::levels::{MEDIUM_SHARE, medium};
use crate::multiway::{EarlyTable, MultiwayPolicy, SEATS as NINE_SEATS, load_table};
use crate::multiway_search::{
    MultiwaySearchPolicy, describe_settings as describe_mw_settings, evaluation_settings as mw_evaluation_settings,
};
use crate::nprandom::Pcg64;
use crate::parity::hex;
use crate::pbs::ValueNet;
use crate::policy::BlueprintPolicy;
use crate::pyrandom::PythonRandom;
use crate::search::{Safety, SearchPolicy, SearchSettings, describe_settings, evaluation_settings};
use crate::simple::{Bot, SIMPLE_ALL, simple_bot};
use crate::state::{HandConfig, apply, start_hand};
use crate::train::{KIND as CHECKPOINT_KIND, read_manifest};
use crate::turn::turn_sizes_named;
use crate::view::seat_view;

/// Deals per block: one block's bots are fresh, and blocks are summed in order.
pub const BLOCK: u64 = 50;
/// A report's format and kind, as Python's (`match.FORMAT`, `match.KIND`).
pub const FORMAT: i64 = 1;
pub const KIND: &str = "rivermind-evaluation";
/// The P5.4 plan: every opponent at 100 big blinds, and the promotion gate's two at 40 and 150.
pub const DEFAULT_PLAN: [(&str, i64); 8] = [
    ("heuristic", 100),
    ("calling_station", 100),
    ("random", 100),
    ("min_bettor", 100),
    ("heuristic", 40),
    ("heuristic", 150),
    ("calling_station", 40),
    ("calling_station", 150),
];
/// The promotion gate (P5.5): its opponents and their stacks.
pub const GATE_OPPONENTS: [&str; 2] = ["heuristic", "calling_station"];
pub const GATE_STACK_BB: i64 = 100;

const SIMPLE_SOURCE: (&str, &[u8]) = ("crates/rivermind-core/src/simple.rs", include_bytes!("simple.rs"));
const LEVELS_SOURCE: (&str, &[u8]) = ("crates/rivermind-core/src/levels.rs", include_bytes!("levels.rs"));
const SEARCH_SOURCES: [(&str, &[u8]); 2] = [
    ("crates/rivermind-core/src/search.rs", include_bytes!("search.rs")),
    ("crates/rivermind-core/src/turn.rs", include_bytes!("turn.rs")),
];
const FLOP_SOURCE: (&str, &[u8]) = ("crates/rivermind-core/src/flop.rs", include_bytes!("flop.rs"));
const PBS_SOURCE: (&str, &[u8]) = ("crates/rivermind-core/src/pbs.rs", include_bytes!("pbs.rs"));
const MULTIWAY_SEARCH_SOURCE: (&str, &[u8]) =
    ("crates/rivermind-core/src/multiway_search.rs", include_bytes!("multiway_search.rs"));

/// `int.from_bytes(sha256(repr(("name", *numbers))).digest()[:8], "big")`, Python's `_seed_int`.
pub fn seed_int(name: &str, numbers: &[u64]) -> u64 {
    let mut text = format!("('{name}'");
    for n in numbers {
        text.push_str(&format!(", {n}"));
    }
    text.push(')');
    let digest = Sha256::digest(text.as_bytes());
    u64::from_be_bytes(digest[..8].try_into().expect("eight bytes"))
}

/// Deal `deal`'s deck: `random.Random(seed_int("deck", seed, deal)).shuffle(list(range(52)))`.
pub fn deck_for(seed: u64, deal: u64) -> Vec<Card> {
    let mut rng = PythonRandom::new(seed_int("deck", &[seed, deal]));
    let mut deck: Vec<Card> = (0..52).collect();
    rng.shuffle(&mut deck);
    deck
}

/// A bot as a report names it: a simple bot, `blueprint:<checkpoint>` (its
/// average strategy, unrounded, on the card tables it was trained with),
/// `bundle:<directory>`, `nine:<directory>` (a nine-seat model, checkpoint or
/// bundle, on the six-seat bundle it builds on), `search:<directory>` or
/// `turn-search:<directory>` (a heads-up bundle that searches its river, or
/// its turn and river, `search.rs`, P5.8) or `medium:` before any of them.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Spec {
    Simple(String),
    Blueprint(PathBuf),
    Bundle(PathBuf),
    Nine(PathBuf),
    Search {
        bundle: PathBuf,
        flop: bool,
        turn: bool,
        safety: Safety,
        value_net: Option<PathBuf>,
        flop_value_net: Option<PathBuf>,
        turn_sizes: Option<&'static str>,
    },
    MultiwaySearch {
        model: PathBuf,
        turn: bool,
        flop: bool,
    },
    Medium(Box<Spec>),
}

fn search_spec_name(flop: bool, turn: bool, safety: Safety) -> &'static str {
    match (flop, turn, safety) {
        (true, _, Safety::None) => "flop-search",
        (true, _, Safety::Resolve) => "flop-search-resolve",
        (true, _, Safety::Maxmargin) => "flop-search-maxmargin",
        (false, true, Safety::None) => "turn-search",
        (false, true, Safety::Resolve) => "turn-search-resolve",
        (false, true, Safety::Maxmargin) => "turn-search-maxmargin",
        (false, false, Safety::None) => "search",
        (false, false, Safety::Resolve) => "search-resolve",
        (false, false, Safety::Maxmargin) => "search-maxmargin",
    }
}

pub(crate) fn search_settings_for(
    flop: bool,
    turn: bool,
    safety: Safety,
    turn_sizes: Option<&'static str>,
) -> SearchSettings {
    let mut settings = SearchSettings { flop, safety, ..evaluation_settings(turn) };
    if let Some(sizes) = turn_sizes {
        settings.turn_sizes = sizes;
    }
    settings
}

impl Spec {
    pub fn parse(text: &str) -> Result<Spec, String> {
        if SIMPLE_ALL.contains(&text) {
            return Ok(Spec::Simple(text.to_string()));
        }
        let (kind, rest) = text.split_once(':').unwrap_or((text, ""));
        match kind {
            "blueprint" if !rest.is_empty() => Ok(Spec::Blueprint(PathBuf::from(rest))),
            "bundle" if !rest.is_empty() => Ok(Spec::Bundle(PathBuf::from(rest))),
            "nine" if !rest.is_empty() => Ok(Spec::Nine(PathBuf::from(rest))),
            "search" if !rest.is_empty() => Ok(Spec::Search {
                bundle: PathBuf::from(rest),
                flop: false,
                turn: false,
                safety: Safety::None,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }),
            "search-resolve" if !rest.is_empty() => Ok(Spec::Search {
                bundle: PathBuf::from(rest),
                flop: false,
                turn: false,
                safety: Safety::Resolve,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }),
            "search-maxmargin" if !rest.is_empty() => Ok(Spec::Search {
                bundle: PathBuf::from(rest),
                flop: false,
                turn: false,
                safety: Safety::Maxmargin,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }),
            "turn-search" if !rest.is_empty() => Ok(Spec::Search {
                bundle: PathBuf::from(rest),
                flop: false,
                turn: true,
                safety: Safety::None,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }),
            "turn-search-resolve" if !rest.is_empty() => Ok(Spec::Search {
                bundle: PathBuf::from(rest),
                flop: false,
                turn: true,
                safety: Safety::Resolve,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }),
            "turn-search-maxmargin" if !rest.is_empty() => Ok(Spec::Search {
                bundle: PathBuf::from(rest),
                flop: false,
                turn: true,
                safety: Safety::Maxmargin,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }),
            "flop-search" if !rest.is_empty() => Ok(Spec::Search {
                bundle: PathBuf::from(rest),
                flop: true,
                turn: true,
                safety: Safety::None,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }),
            "flop-search-resolve" if !rest.is_empty() => Ok(Spec::Search {
                bundle: PathBuf::from(rest),
                flop: true,
                turn: true,
                safety: Safety::Resolve,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }),
            "flop-search-maxmargin" if !rest.is_empty() => Ok(Spec::Search {
                bundle: PathBuf::from(rest),
                flop: true,
                turn: true,
                safety: Safety::Maxmargin,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }),
            "multiway-search" if !rest.is_empty() => {
                Ok(Spec::MultiwaySearch { model: PathBuf::from(rest), turn: false, flop: false })
            }
            "multiway-turn-search" if !rest.is_empty() => {
                Ok(Spec::MultiwaySearch { model: PathBuf::from(rest), turn: true, flop: false })
            }
            "multiway-flop-search" if !rest.is_empty() => {
                Ok(Spec::MultiwaySearch { model: PathBuf::from(rest), turn: true, flop: true })
            }
            "medium" if !rest.is_empty() => Ok(Spec::Medium(Box::new(Spec::parse(rest)?))),
            _ => Err(format!(
                "unknown bot {text:?}; use one of {}, blueprint:<checkpoint>, bundle:<directory>, nine:<directory>, search:<bundle>, search-resolve:<bundle>, search-maxmargin:<bundle>, turn-search:<bundle>, turn-search-resolve:<bundle>, turn-search-maxmargin:<bundle>, flop-search:<bundle>, flop-search-resolve:<bundle>, flop-search-maxmargin:<bundle>, multiway-search:<model>, multiway-turn-search:<model>, multiway-flop-search:<model> or medium:<any of them>",
                SIMPLE_ALL.join(", ")
            )),
        }
    }

    pub fn text(&self) -> String {
        match self {
            Spec::Simple(name) => name.clone(),
            Spec::Blueprint(p) => format!("blueprint:{}", p.display()),
            Spec::Bundle(p) => format!("bundle:{}", p.display()),
            Spec::Nine(p) => format!("nine:{}", p.display()),
            Spec::Search { bundle, flop, turn, safety, .. } => {
                format!("{}:{}", search_spec_name(*flop, *turn, *safety), bundle.display())
            }
            Spec::MultiwaySearch { model, turn, flop } => {
                let prefix = if *flop {
                    "multiway-flop-search"
                } else if *turn {
                    "multiway-turn-search"
                } else {
                    "multiway-search"
                };
                format!("{prefix}:{}", model.display())
            }
            Spec::Medium(inner) => format!("medium:{}", inner.text()),
        }
    }

    /// The table size it plays: a checkpoint's or a bundle's abstraction says; a nine-seat model plays nine; the simple bots any, so 2.
    pub fn seats(&self) -> Result<usize, String> {
        match self {
            Spec::Simple(_) => Ok(2),
            Spec::Nine(_) => Ok(NINE_SEATS),
            Spec::Medium(inner) => inner.seats(),
            Spec::Search { bundle, .. } => match Spec::Bundle(bundle.clone()).seats()? {
                2 => Ok(2),
                _ => Err(format!("{} is not a heads-up bundle: search plays heads-up only", bundle.display())),
            },
            Spec::MultiwaySearch { model, .. } => {
                let manifest = read_json(&model.join("manifest.json"))?;
                match manifest["kind"].as_str() {
                    Some(NINE_BUNDLE_KIND | NINE_CHECKPOINT_KIND) => Ok(NINE_SEATS),
                    _ => {
                        let seats = Spec::Bundle(model.clone()).seats()?;
                        if seats < 3 {
                            return Err(format!(
                                "{} is a {seats}-seat bundle: multiway-search plays 3 to 9 seats",
                                model.display()
                            ));
                        }
                        Ok(seats)
                    }
                }
            }
            Spec::Blueprint(p) | Spec::Bundle(p) => {
                let manifest = read_json(&p.join("manifest.json"))?;
                let name = manifest["abstraction"].as_str().unwrap_or("hu-m1");
                Ok(abstraction_named(name).ok_or(format!("unknown abstraction {name:?}"))?.seats)
            }
        }
    }

    fn served(&self) -> bool {
        matches!(
            self,
            Spec::Blueprint(_) | Spec::Bundle(_) | Spec::Nine(_) | Spec::Search { .. } | Spec::MultiwaySearch { .. }
        )
    }
}

/// The bundles, checkpoints and early tables a match's bots play from, each opened once.
#[derive(Default)]
pub struct Models {
    /// Bundles, and checkpoints opened as models (`export::open_checkpoint`), by their directory.
    bundles: HashMap<PathBuf, ServingBundle>,
    /// The card table set a checkpoint plays on, if not the one it records (`--tables`).
    pub tables: Option<PathBuf>,
    /// A nine-seat model's six-seat bundle and early table.
    nine: HashMap<PathBuf, (PathBuf, EarlyTable)>,
    /// Loaded PBS value networks (`--value-net`, P9.6), keyed by path.
    value_nets: HashMap<PathBuf, Arc<ValueNet>>,
}

impl Models {
    /// Open everything `spec` plays from (`describe` checks the files' hashes; this does not repeat it).
    pub fn load(&mut self, spec: &Spec) -> Result<(), String> {
        match spec {
            Spec::Simple(_) => Ok(()),
            Spec::Medium(inner) => self.load(inner),
            Spec::Bundle(p) => self.bundle(p),
            Spec::Search { bundle: p, flop, turn, value_net, flop_value_net, .. } => {
                self.bundle(p)?;
                if let Some(vn) = value_net {
                    if !*turn && !*flop {
                        return Err("--value-net requires turn-search or flop-search".into());
                    }
                    if !self.value_nets.contains_key(vn) {
                        let net = if *flop { ValueNet::load_any(vn)? } else { ValueNet::load(vn)? };
                        self.value_nets.insert(vn.clone(), Arc::new(net));
                    }
                }
                if let Some(fvn) = flop_value_net {
                    if !*flop {
                        return Err("--flop-value-net requires flop-search".into());
                    }
                    if !self.value_nets.contains_key(fvn) {
                        let net = ValueNet::load_flop(fvn)?;
                        self.value_nets.insert(fvn.clone(), Arc::new(net));
                    }
                }
                Ok(())
            }
            Spec::Blueprint(p) => {
                if !self.bundles.contains_key(p) {
                    let model = open_checkpoint(p, self.tables.as_deref())?;
                    self.bundles.insert(p.clone(), model);
                }
                Ok(())
            }
            Spec::Nine(p) => {
                if !self.nine.contains_key(p) {
                    let six = six_seat_bundle(p)?;
                    self.bundle(&six)?;
                    self.nine.insert(p.clone(), (six, load_table(p)?));
                }
                Ok(())
            }
            Spec::MultiwaySearch { model, .. } => {
                let manifest = read_json(&model.join("manifest.json"))?;
                match manifest["kind"].as_str() {
                    Some(NINE_BUNDLE_KIND | NINE_CHECKPOINT_KIND) => self.load(&Spec::Nine(model.clone())),
                    _ => self.bundle(model),
                }
            }
        }
    }

    fn bundle(&mut self, path: &Path) -> Result<(), String> {
        if !self.bundles.contains_key(path) {
            let bundle = ServingBundle::open(path, false).map_err(|e| e.to_string())?;
            self.bundles.insert(path.to_path_buf(), bundle);
        }
        Ok(())
    }

    /// The bundle a served `spec` plays from, which `load` has opened, and a nine-seat model's early table.
    pub fn opened(&self, spec: &Spec) -> Result<(&ServingBundle, Option<EarlyTable>), String> {
        let bundle = |p: &Path| self.bundles.get(p).ok_or(format!("{} is not loaded", p.display()));
        match spec {
            Spec::Blueprint(p) | Spec::Bundle(p) | Spec::Search { bundle: p, .. } => Ok((bundle(p)?, None)),
            Spec::Nine(p) => {
                let (six, early) = self.nine.get(p).ok_or(format!("{} is not loaded", p.display()))?;
                Ok((bundle(six)?, Some(early.clone())))
            }
            Spec::MultiwaySearch { model, .. } => {
                if let Some((six, early)) = self.nine.get(model) {
                    Ok((bundle(six)?, Some(early.clone())))
                } else {
                    Ok((bundle(model)?, None))
                }
            }
            _ => Err(format!("{} is not a served model", spec.text())),
        }
    }

    /// Loaded PBS value network for `path`, which `load` has opened (`P9.6`).
    pub fn value_net(&self, path: &Path) -> Result<Arc<ValueNet>, String> {
        self.value_nets.get(path).cloned().ok_or_else(|| format!("{} is not loaded", path.display()))
    }

    /// A fresh bot for `spec`, which `load` has opened.
    pub fn bot(&self, spec: &Spec) -> Result<Box<dyn Bot + '_>, String> {
        let opened = |p: &Path| self.bundles.get(p).ok_or(format!("{} is not loaded", p.display()));
        Ok(match spec {
            Spec::Simple(name) => simple_bot(name).ok_or(format!("unknown bot {name:?}"))?,
            Spec::Medium(inner) => Box::new(medium(self.bot(inner)?)),
            Spec::Blueprint(p) | Spec::Bundle(p) => {
                let bundle = opened(p)?;
                if abstraction_named(bundle.manifest["abstraction"].as_str().unwrap_or("hu-m1")).map(|a| a.seats)
                    == Some(2)
                {
                    Box::new(BlueprintPolicy::new(bundle).map_err(|e| e.0)?)
                } else {
                    Box::new(MultiwayPolicy::new(bundle, None).map_err(|e| e.0)?)
                }
            }
            Spec::Nine(p) => {
                let (six, early) = self.nine.get(p).ok_or(format!("{} is not loaded", p.display()))?;
                Box::new(MultiwayPolicy::new(opened(six)?, Some(early.clone())).map_err(|e| e.0)?)
            }
            Spec::Search { bundle, flop, turn, safety, value_net, flop_value_net, turn_sizes } => {
                let mut policy =
                    SearchPolicy::new(opened(bundle)?, search_settings_for(*flop, *turn, *safety, *turn_sizes))
                        .map_err(|e| e.0)?;
                if let Some(vn) = value_net {
                    let net = self.value_net(vn)?;
                    if net.is_flop() {
                        policy.flop_value_net = Some(net);
                    } else {
                        policy.value_net = Some(net);
                    }
                }
                if let Some(fvn) = flop_value_net {
                    policy.flop_value_net = Some(self.value_net(fvn)?);
                }
                Box::new(policy)
            }
            Spec::MultiwaySearch { turn, flop, .. } => {
                let (bundle, early) = self.opened(spec)?;
                Box::new(
                    MultiwaySearchPolicy::new(bundle, early, mw_evaluation_settings(*turn, *flop)).map_err(|e| e.0)?,
                )
            }
        })
    }
}

/// The six-seat bundle a nine-seat model builds on, checked against the hashes it names.
fn six_seat_bundle(directory: &Path) -> Result<PathBuf, String> {
    let manifest = nine_manifest(directory, false)?;
    let path = PathBuf::from(manifest["builds_on"]["bundle"].as_str().ok_or("no six-seat bundle named")?);
    let six = read_json(&path.join("manifest.json"))?;
    if file_hashes(&six)? != manifest["builds_on"]["files"] {
        return Err(format!("{} is not the six-seat bundle {} was trained on", path.display(), directory.display()));
    }
    Ok(path)
}

fn nine_manifest(directory: &Path, verify: bool) -> Result<Value, String> {
    let manifest = read_json(&directory.join("manifest.json"))?;
    if !matches!(manifest["kind"].as_str(), Some(NINE_CHECKPOINT_KIND | NINE_BUNDLE_KIND)) {
        return Err(format!("{} is not a nine-seat checkpoint or bundle", directory.display()));
    }
    if verify {
        verify_files(directory, &manifest)?;
    }
    Ok(manifest)
}

fn verify_files(directory: &Path, manifest: &Value) -> Result<(), String> {
    for (name, entry) in manifest["files"].as_object().ok_or("a manifest without files")? {
        let path = directory.join(name);
        let bytes = std::fs::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if Some(hex(&Sha256::digest(&bytes)).as_str()) != entry["sha256"].as_str() {
            return Err(format!("{} does not match its manifest", path.display()));
        }
    }
    Ok(())
}

fn file_hashes(manifest: &Value) -> Result<Value, String> {
    let files = manifest["files"].as_object().ok_or("a manifest without files")?;
    Ok(Value::Object(files.iter().map(|(k, v)| (k.clone(), v["sha256"].clone())).collect()))
}

fn read_json(path: &Path) -> Result<Value, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// What a report records about a bot: its source's hash, or a model's identity (`match.describe_policy`).
pub fn describe(spec: &Spec) -> Result<Value, String> {
    let source = |(path, bytes): (&'static str, &[u8])| (path, hex(&Sha256::digest(bytes)));
    Ok(match spec {
        Spec::Simple(name) => {
            let (path, sha) = source(SIMPLE_SOURCE);
            json!({"spec": name, "source": path, "source_sha256": sha})
        }
        Spec::Medium(inner) => {
            let (path, sha) = source(LEVELS_SOURCE);
            json!({
                "spec": "medium",
                "share": MEDIUM_SHARE,
                "strong": describe(inner)?,
                "weak": describe(&Spec::Simple("heuristic".into()))?,
                "source": path,
                "source_sha256": sha,
            })
        }
        Spec::Search { bundle, flop, turn, safety, value_net, flop_value_net, turn_sizes } => {
            let mut sources: Map<String, Value> = SEARCH_SOURCES
                .iter()
                .map(|&(path, bytes)| (path.to_string(), json!(hex(&Sha256::digest(bytes)))))
                .collect();
            if *flop {
                sources.insert(FLOP_SOURCE.0.to_string(), json!(hex(&Sha256::digest(FLOP_SOURCE.1))));
            }
            let mut doc = json!({
                "spec": search_spec_name(*flop, *turn, *safety),
                "settings": describe_settings(&search_settings_for(*flop, *turn, *safety, *turn_sizes)),
                "blueprint": describe(&Spec::Bundle(bundle.clone()))?,
                "sources_sha256": sources,
            });
            if let Some(vn) = value_net {
                let net = if *flop { ValueNet::load_any(vn)? } else { ValueNet::load(vn)? };
                let bytes = std::fs::read(vn).map_err(|e| format!("{}: {e}", vn.display()))?;
                doc["sources_sha256"][PBS_SOURCE.0] = json!(hex(&Sha256::digest(PBS_SOURCE.1)));
                doc["value_net"] = json!({
                    "path": vn.display().to_string(),
                    "format": net.format,
                    "parameters": net.parameters(),
                    "sha256": hex(&Sha256::digest(&bytes)),
                });
            }
            if let Some(fvn) = flop_value_net {
                let net = ValueNet::load_flop(fvn)?;
                let bytes = std::fs::read(fvn).map_err(|e| format!("{}: {e}", fvn.display()))?;
                doc["sources_sha256"][PBS_SOURCE.0] = json!(hex(&Sha256::digest(PBS_SOURCE.1)));
                doc["flop_value_net"] = json!({
                    "path": fvn.display().to_string(),
                    "format": net.format,
                    "parameters": net.parameters(),
                    "sha256": hex(&Sha256::digest(&bytes)),
                });
            }
            doc
        }
        Spec::MultiwaySearch { model, turn, flop } => {
            let manifest = read_json(&model.join("manifest.json"))?;
            let inner = match manifest["kind"].as_str() {
                Some(NINE_BUNDLE_KIND | NINE_CHECKPOINT_KIND) => Spec::Nine(model.clone()),
                _ => Spec::Bundle(model.clone()),
            };
            let (path, sha) = source(MULTIWAY_SEARCH_SOURCE);
            let mut sources = Map::new();
            sources.insert(path.to_string(), json!(sha));
            let s = mw_evaluation_settings(*turn, *flop);
            let spec_name = if *flop {
                "multiway-flop-search"
            } else if *turn {
                "multiway-turn-search"
            } else {
                "multiway-search"
            };
            json!({
                "spec": spec_name,
                "settings": describe_mw_settings(&s),
                "blueprint": describe(&inner)?,
                "sources_sha256": sources,
            })
        }
        Spec::Nine(p) => {
            let m = nine_manifest(p, true)?;
            let kind = if m["kind"] == NINE_CHECKPOINT_KIND { "checkpoint" } else { "bundle" };
            let iteration = if m.get("iteration").is_some() {
                m["iteration"].clone()
            } else {
                m["checkpoint"]["iteration"].clone()
            };
            let six = m["builds_on"]["bundle"].as_str().ok_or("no six-seat bundle named")?;
            json!({
                "spec": "nine",
                "model": p.display().to_string(),
                "kind": kind,
                "abstraction": m["abstraction"],
                "iteration": iteration,
                "files": file_hashes(&m)?,
                "builds_on": describe(&Spec::Bundle(PathBuf::from(six)))?,
            })
        }
        Spec::Blueprint(p) => {
            let m = read_manifest(p, false)?;
            let trees: Vec<Value> = m["game"]["trees"]
                .as_array()
                .ok_or("a checkpoint without trees")?
                .iter()
                .map(|t| t["sha256"].clone())
                .collect();
            json!({
                "spec": "blueprint",
                "checkpoint": p.display().to_string(),
                "iteration": m["iteration"],
                "files": file_hashes(&m)?,
                "trees": trees,
                "cards": m["cards"]["sha256"],
                "trained_by": m["software"]["commit"],
            })
        }
        Spec::Bundle(p) => {
            let b = ServingBundle::open(p, true).map_err(|e| e.to_string())?.manifest;
            if b["kind"] != BUNDLE_KIND {
                return Err(format!("{} is not a serving bundle", p.display()));
            }
            let trees: Vec<Value> = b["game"]["trees"]
                .as_array()
                .ok_or("a bundle without trees")?
                .iter()
                .map(|t| t["sha256"].clone())
                .collect();
            json!({
                "spec": "bundle",
                "bundle": p.display().to_string(),
                "iteration": b["checkpoint"]["iteration"],
                "levels": b["strategy"]["levels"],
                "files": file_hashes(&b)?,
                "trees": trees,
                "cards": b["cards"]["sha256"],
                "table_set": b["cards"]["table_set"],
                "exported_from": {
                    "manifest_sha256": b["checkpoint"]["manifest_sha256"],
                    "strategy_sha256": b["checkpoint"]["strategy_sha256"],
                },
                "exported_by": b["software"]["git_commit"],
            })
        }
    })
}

/// One matchup of a plan.
#[derive(Clone, Debug)]
pub struct Matchup {
    pub candidate: Spec,
    pub opponent: Spec,
    pub stack_bb: i64,
    pub deals: u64,
    pub seed: u64,
    pub seats: usize,
    /// Also estimate the result with AIVAT (`aivat.rs`, P9.1); heads-up only.
    pub aivat: bool,
}

impl Matchup {
    pub const SMALL_BLIND: i64 = 50;
    pub const BIG_BLIND: i64 = 100;

    fn stack(&self) -> i64 {
        self.stack_bb * Self::BIG_BLIND
    }
}

/// What a block of deals added up to; blocks are added in deal order (`match.Result`).
#[derive(Clone, Debug, Default)]
pub struct Tally {
    pub deals: u64,
    /// Sum over deals of the candidate's mean winnings a hand, in chips.
    pub total: f64,
    pub total_squares: f64,
    /// The candidate's winnings on the button, summed over deals.
    pub button: f64,
    pub big_blind: f64,
    pub showdowns: u64,
    pub stats: BTreeMap<String, u64>,
    /// At a table of more than two: the candidate's winnings in each seat (the button is seat 0), summed over deals.
    pub positions: Vec<f64>,
    /// With AIVAT: the sum over deals of the candidate's corrected mean winnings a hand, and of its squares.
    pub aivat_total: f64,
    pub aivat_squares: f64,
}

impl Tally {
    pub fn add(&mut self, other: &Tally) {
        self.deals += other.deals;
        self.total += other.total;
        self.total_squares += other.total_squares;
        self.aivat_total += other.aivat_total;
        self.aivat_squares += other.aivat_squares;
        self.button += other.button;
        self.big_blind += other.big_blind;
        self.showdowns += other.showdowns;
        for (k, v) in &other.stats {
            *self.stats.entry(k.clone()).or_insert(0) += v;
        }
        if !other.positions.is_empty() {
            if self.positions.is_empty() {
                self.positions = vec![0.0; other.positions.len()];
            }
            for (mine, x) in self.positions.iter_mut().zip(&other.positions) {
                *mine += x;
            }
        }
    }

    /// The matchup's result, as Python's `Result.summary` writes it.
    pub fn summary(&self, seats: usize, aivat: bool) -> Map<String, Value> {
        let n = self.deals;
        let nf = n as f64;
        let bb = Matchup::BIG_BLIND as f64;
        let mean = if n > 0 { self.total / nf } else { 0.0 };
        let variance = if n > 1 { (self.total_squares - nf * mean * mean) / (n - 1) as f64 } else { 0.0 };
        let half = if n > 0 { 1.96 * (variance.max(0.0) / nf).sqrt() } else { 0.0 };
        let per = |x: f64| if n > 0 { py_round(100.0 * x / nf / bb, 2) } else { 0.0 };
        let mut out = Map::new();
        out.insert("deals".into(), json!(n));
        out.insert("hands".into(), json!(seats as u64 * n));
        out.insert("bb_per_100".into(), json!(py_round(100.0 * mean / bb, 2)));
        out.insert(
            "ci95_bb_per_100".into(),
            json!([py_round(100.0 * (mean - half) / bb, 2), py_round(100.0 * (mean + half) / bb, 2)]),
        );
        out.insert("button_bb_per_100".into(), json!(per(self.button)));
        out.insert("big_blind_bb_per_100".into(), json!(per(self.big_blind)));
        let share = if n > 0 { py_round(self.showdowns as f64 / (seats as u64 * n) as f64, 4) } else { 0.0 };
        out.insert("showdown_share".into(), json!(share));
        if aivat && n > 0 {
            let a_mean = self.aivat_total / nf;
            let a_var = if n > 1 { (self.aivat_squares - nf * a_mean * a_mean) / (n - 1) as f64 } else { 0.0 };
            let a_half = 1.96 * (a_var.max(0.0) / nf).sqrt();
            out.insert("aivat_bb_per_100".into(), json!(py_round(100.0 * a_mean / bb, 2)));
            out.insert(
                "aivat_ci95_bb_per_100".into(),
                json!([py_round(100.0 * (a_mean - a_half) / bb, 2), py_round(100.0 * (a_mean + a_half) / bb, 2)]),
            );
            let ratio = if variance > 0.0 { json!(py_round(a_var / variance, 4)) } else { Value::Null };
            out.insert("aivat_variance_ratio".into(), ratio);
        }
        if seats != 2 {
            let zeros = vec![0.0; seats];
            let positions = if self.positions.is_empty() { &zeros } else { &self.positions };
            let by_seat: Map<String, Value> =
                position_names(seats).into_iter().zip(positions).map(|(name, &x)| (name, json!(per(x)))).collect();
            out.insert("position_bb_per_100".into(), Value::Object(by_seat));
        }
        if let Some(&decisions) = self.stats.get("decisions").filter(|&&d| d > 0) {
            out.insert("candidate_decisions".into(), json!(self.stats));
            let trained = self.stats.get("trained").copied().unwrap_or(0);
            out.insert("trained_share".into(), json!(py_round(trained as f64 / decisions as f64, 4)));
        }
        out
    }
}

/// Python's `round(x, digits)`: the nearest decimal of that many places to x's exact value, ties to even.
pub fn py_round(x: f64, digits: usize) -> f64 {
    format!("{x:.digits$}").parse().expect("a formatted float parses")
}

/// Each seat's position by its number, the button being seat 0 (`docs/bots.md`).
pub fn position_names(seats: usize) -> Vec<String> {
    if seats == 2 {
        return vec!["button".into(), "big_blind".into()];
    }
    let middle = seats - 3; // the seats between the big blind and the button
    let all = ["lojack", "hijack", "cutoff"];
    let late: &[&str] = if middle == 0 { &[] } else { &all[3 - if middle >= 4 { 3 } else { middle.min(2) }..] };
    let mut names: Vec<String> = ["button", "small_blind", "big_blind"].map(String::from).to_vec();
    names.extend((0..middle - late.len()).map(|i| if i == 0 { "utg".to_string() } else { format!("utg+{i}") }));
    names.extend(late.iter().map(|s| s.to_string()));
    names
}

/// Play one hand with seat 0 on the button; return each seat's winnings and whether it reached showdown.
fn play_table(
    bots: &mut [&mut (dyn Bot + '_)],
    rngs: &mut [PythonRandom],
    deck: &[Card],
    stack: i64,
    config: HandConfig,
) -> Result<(Vec<i64>, bool), String> {
    for bot in bots.iter_mut() {
        bot.new_hand();
    }
    let stacks = vec![Some(stack); bots.len()];
    let mut state = start_hand(config, &stacks, 0, deck).map_err(|e| e.0)?;
    while let Some(seat) = state.to_act {
        let action = bots[seat].act(&seat_view(&state, seat), &mut rngs[seat]).map_err(|e| e.0)?;
        state = apply(&state, action).map_err(|e| e.0)?;
    }
    let showdown = state.result.as_ref().ok_or("a finished hand without a result")?.showdown;
    Ok((state.final_stacks().iter().map(|f| f.unwrap_or(0) - stack).collect(), showdown))
}

/// Deals `first` to `last - 1` of a matchup, with fresh bots (`match.play_block`).
pub fn play_block(matchup: &Matchup, models: &Models, first: u64, last: u64) -> Result<Tally, String> {
    let seats = matchup.seats;
    let mut candidate = models.bot(&matchup.candidate)?;
    let mut opponents = (0..seats - 1).map(|_| models.bot(&matchup.opponent)).collect::<Result<Vec<_>, _>>()?;
    let config = HandConfig::new(Matchup::SMALL_BLIND, Matchup::BIG_BLIND, 0).map_err(|e| e.0)?;
    let mut tally = Tally { positions: if seats == 2 { Vec::new() } else { vec![0.0; seats] }, ..Tally::default() };
    for deal in first..last {
        let deck = deck_for(matchup.seed, deal);
        let mut won = Vec::with_capacity(seats);
        let mut corrected = Vec::new();
        for rotation in 0..seats {
            let mut table: Vec<&mut (dyn Bot + '_)> = opponents.iter_mut().map(|b| b.as_mut()).collect();
            table.insert(rotation, candidate.as_mut());
            let mut rngs: Vec<PythonRandom> = (0..seats as u64)
                .map(|s| PythonRandom::new(seed_int("seat", &[matchup.seed, deal, rotation as u64, s])))
                .collect();
            let (winnings, showdown) = if matchup.aivat {
                let cards = Pcg64::default_rng(&[seed_int("aivat", &[matchup.seed, deal, rotation as u64])]);
                let (w0, w1, showdown, c0) =
                    aivat::play_hand(&mut table, &mut rngs, &deck, matchup.stack(), config, cards)
                        .map_err(|e| format!("deal {deal}: {e}"))?;
                corrected.push(if rotation == 0 { c0 } else { -c0 });
                (vec![w0, w1], showdown)
            } else {
                play_table(&mut table, &mut rngs, &deck, matchup.stack(), config)
                    .map_err(|e| format!("deal {deal}: {e}"))?
            };
            won.push(winnings[rotation]);
            tally.showdowns += showdown as u64;
        }
        let value = won.iter().sum::<i64>() as f64 / seats as f64;
        tally.deals += 1;
        tally.total += value;
        tally.total_squares += value * value;
        if let [first, second] = corrected[..] {
            let fixed = (first + second) / 2.0;
            tally.aivat_total += fixed;
            tally.aivat_squares += fixed * fixed;
        }
        tally.button += won[0] as f64;
        // Heads-up the candidate's second hand is in the big blind; at a table, seat 2 is.
        tally.big_blind += won[if seats == 2 { 1 } else { 2 }] as f64;
        for (p, &w) in tally.positions.iter_mut().zip(&won) {
            *p += w as f64;
        }
    }
    if let Some(stats) = candidate.stats() {
        for (k, v) in stats {
            *tally.stats.entry(k).or_insert(0) += v;
        }
    }
    Ok(tally)
}

/// A whole matchup on `threads` threads, its blocks summed in deal order.
pub fn run_matchup(matchup: &Matchup, models: &Models, threads: usize) -> Result<Tally, String> {
    let blocks: Vec<(u64, u64)> =
        (0..matchup.deals).step_by(BLOCK as usize).map(|lo| (lo, matchup.deals.min(lo + BLOCK))).collect();
    let parts: Vec<Mutex<Option<Result<Tally, String>>>> = blocks.iter().map(|_| Mutex::new(None)).collect();
    let next = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..threads.clamp(1, blocks.len().max(1)) {
            scope.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(&(lo, hi)) = blocks.get(i) else { break };
                    let part = play_block(matchup, models, lo, hi);
                    let failed = part.is_err();
                    *parts[i].lock().unwrap() = Some(part);
                    if failed {
                        next.store(blocks.len(), Ordering::Relaxed);
                    }
                }
            });
        }
    });
    let mut total = Tally::default();
    for part in parts {
        match part.into_inner().unwrap() {
            Some(Ok(t)) => total.add(&t),
            Some(Err(e)) => return Err(e),
            None => return Err("a block was not played".into()),
        }
    }
    Ok(total)
}

/// How a plan is played.
#[derive(Clone, Copy, Debug)]
pub struct Settings {
    /// Deals per matchup, each played once in every rotation.
    pub deals: u64,
    pub seed: u64,
    /// A multiway candidate at a smaller table than its own, of three seats
    /// or more (P5.7); such a report is never put to the gate.
    pub seats: Option<usize>,
    /// Also estimate each heads-up result with AIVAT; it changes no hand.
    pub aivat: bool,
    pub threads: usize,
}

/// Run every matchup of a plan and return the report, without timings, so a rerun matches it exactly.
pub fn evaluate(
    candidate: &Spec,
    plan: &[(Spec, i64)],
    settings: Settings,
    progress: impl FnMut(&Map<String, Value>),
) -> Result<Value, String> {
    evaluate_on(candidate, plan, settings, None, progress)
}

/// `evaluate`, with every checkpoint (`blueprint:`) on the card table set
/// `tables` instead of the one it records (`--tables`); the set must have the
/// checkpoint's hashes, and the report does not record where it was.
pub fn evaluate_on(
    candidate: &Spec,
    plan: &[(Spec, i64)],
    settings: Settings,
    tables: Option<&Path>,
    mut progress: impl FnMut(&Map<String, Value>),
) -> Result<Value, String> {
    let Settings { deals, seed, seats, aivat, threads } = settings;
    let own = candidate.seats()?;
    let seats = seats.unwrap_or(own);
    if seats != own && !(own > 2 && (3..=own).contains(&seats)) {
        let more = if own > 2 { format!(", or of 3 to {own}") } else { String::new() };
        return Err(format!("{} plays tables of {own}{more}, not {seats}", candidate.text()));
    }
    if aivat && seats != 2 {
        return Err("AIVAT is for heads-up matches".into());
    }
    for (opponent, _) in plan {
        if opponent.served() && opponent.seats()? != own {
            return Err(format!("{} does not play at a table of {own}", opponent.text()));
        }
    }
    let mut models = Models { tables: tables.map(Path::to_path_buf), ..Models::default() };
    models.load(candidate)?;
    for (opponent, _) in plan {
        models.load(opponent)?;
    }
    let described = describe(candidate)?;
    let mut opponents = Map::new();
    for name in plan.iter().map(|(o, _)| o.text()).collect::<BTreeSet<_>>() {
        opponents.insert(name.clone(), describe(&Spec::parse(&name)?)?);
    }
    let mut results = Vec::new();
    for (opponent, stack_bb) in plan {
        let matchup = Matchup {
            candidate: candidate.clone(),
            opponent: opponent.clone(),
            stack_bb: *stack_bb,
            deals,
            seed,
            seats,
            aivat,
        };
        let mut row = Map::new();
        row.insert("opponent".into(), json!(opponent.text()));
        row.insert("stack_bb".into(), json!(stack_bb));
        row.extend(run_matchup(&matchup, &models, threads)?.summary(seats, aivat));
        progress(&row);
        results.push(Value::Object(row));
    }
    let mut game = if seats == 2 {
        json!({
            "rules": "no-limit Texas hold'em, 52-card deck, heads-up, no ante (docs/rules.md)",
            "seats": 2,
            "blinds": [50, 100],
            "format": "duplicate: each deal played twice with the seats swapped, fresh stacks each hand",
            "interval": "95%, normal approximation over deals, both rotations of a deal together",
        })
    } else {
        json!({
            "rules": format!("no-limit Texas hold'em, 52-card deck, {seats} seats, no ante (docs/rules.md)"),
            "seats": seats,
            "blinds": [50, 100],
            "format": format!(
                "duplicate: each deal played {seats} times, the candidate once in every seat against {} copies of the opponent, fresh stacks each hand",
                seats - 1
            ),
            "interval": format!("95%, normal approximation over deals, all {seats} rotations of a deal together"),
        })
    };
    if aivat {
        game["aivat"] = json!(
            "AIVAT (Burch et al., 2018) beside the plain result: chance corrections for the board cards, valued by both hands' check-down equity (crates/rivermind-core/src/aivat.rs)"
        );
    }
    let (commit, dirty) = commit();
    Ok(json!({
        "format": FORMAT,
        "kind": KIND,
        "game": game,
        "seed": seed,
        "deals_per_matchup": deals,
        "candidate": described,
        "opponents": opponents,
        "engine": crate::game::engine_identity(),
        "software": {"program": format!("rivermind-core {}", env!("CARGO_PKG_VERSION")), "commit": commit, "dirty": dirty},
        "results": results,
    }))
}

/// The commit this crate was run from, and whether the tree had changes.
pub fn commit() -> (Option<String>, bool) {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let head = git(&["rev-parse", "HEAD"]);
    let dirty = git(&["status", "--porcelain"]).is_some_and(|s| !s.is_empty());
    (head, dirty)
}

/// `1234567` as `1,234,567`.
fn commas(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Python's `str.capitalize`: the first character upper case, the rest lower.
fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase()).unwrap_or_default()
}

fn s(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

/// The report as Markdown (`match.render_markdown`).
pub fn render_markdown(report: &Value, name: &str, command: &str) -> String {
    let c = &report["candidate"];
    let spec = s(&c["spec"]);
    let iterations = |v: &Value| commas(v.as_u64().unwrap_or(0));
    let strategy = |v: &Value| s(&v["files"]["strategy.u8"]).chars().take(8).collect::<String>();
    let candidate = if spec == "nine" || (spec == "medium" && c["strong"]["spec"] == "nine") {
        let nine = if spec == "nine" { c } else { &c["strong"] };
        let six = &nine["builds_on"];
        let what = if nine["kind"] == "checkpoint" {
            "its average strategy"
        } else {
            "its strategy rounded to multiples of 1/255, as the site serves it"
        };
        let text = format!(
            "Candidate: the nine-seat model `{}` ({}, {}, {} deals of training): its early-seat table, {what}, on the six-seat serving bundle `{}` ({} iterations, `strategy.u8` `{}…`).",
            s(&nine["model"]),
            s(&nine["abstraction"]),
            s(&nine["kind"]),
            iterations(&nine["iteration"]),
            s(&six["bundle"]),
            iterations(&six["iteration"]),
            strategy(six),
        );
        if spec == "medium" {
            format!(
                "Candidate: RiverMind Medium, which plays each hand as the model below with probability {} and as RiverMind Easy (the heuristic) otherwise, drawn once a hand (`crates/rivermind-core/src/levels.rs`). {}",
                c["share"],
                capitalize(text.strip_prefix("Candidate: ").unwrap_or(&text))
            )
        } else {
            text
        }
    } else if spec == "medium" {
        let strong = &c["strong"];
        let bundle = strong["spec"] == "bundle";
        let model = if bundle {
            format!("the serving bundle `{}`", s(&strong["bundle"]))
        } else if strong["spec"] == "blueprint" {
            format!("`{}`", s(&strong["checkpoint"]))
        } else {
            format!("`{}`", s(&strong["spec"]))
        };
        let detail = if bundle {
            format!(" ({} iterations, `strategy.u8` `{}…`)", iterations(&strong["iteration"]), strategy(strong))
        } else {
            String::new()
        };
        format!(
            "Candidate: RiverMind Medium, which plays each hand as {model}{detail} with probability {} and as RiverMind Easy (the heuristic) otherwise, drawn once a hand (`crates/rivermind-core/src/levels.rs`). “Trained data” counts the model’s decisions only.",
            c["share"]
        )
    } else if matches!(
        spec,
        "search"
            | "search-resolve"
            | "search-maxmargin"
            | "turn-search"
            | "turn-search-resolve"
            | "turn-search-maxmargin"
            | "flop-search"
            | "flop-search-resolve"
            | "flop-search-maxmargin"
    ) {
        let b = &c["blueprint"];
        let what = match spec {
            "flop-search" => {
                "solves every flop and turn decision to a depth limit (`crates/rivermind-core/src/flop.rs`, `turn.rs`) and re-solves every river decision"
            }
            "flop-search-resolve" => {
                "solves every flop and turn decision to a depth limit and re-solves every river decision with the Resolve safety gadget (`crates/rivermind-core/src/flop.rs`, `turn.rs`)"
            }
            "flop-search-maxmargin" => {
                "solves every flop and turn decision to a depth limit and re-solves every river decision with the Maxmargin safety gadget (`crates/rivermind-core/src/flop.rs`, `turn.rs`)"
            }
            "turn-search" => {
                "solves every turn decision to a depth limit (`crates/rivermind-core/src/turn.rs`) and re-solves every river decision"
            }
            "turn-search-resolve" => {
                "solves every turn decision to a depth limit and re-solves every river decision with the Resolve safety gadget (`crates/rivermind-core/src/turn.rs`)"
            }
            "turn-search-maxmargin" => {
                "solves every turn decision to a depth limit and re-solves every river decision with the Maxmargin safety gadget (`crates/rivermind-core/src/turn.rs`)"
            }
            "search-resolve" => "re-solves every river decision with the Resolve safety gadget",
            "search-maxmargin" => "re-solves every river decision with the Maxmargin safety gadget",
            _ => "re-solves every river decision",
        };
        let until = if spec.starts_with("flop-search") { "the flop" } else { "the turn or river" };
        let net_note = c.get("value_net").map_or(String::new(), |vn| {
            format!(
                ", using PBS value network `{}` (`{}…`)",
                s(&vn["path"]),
                s(&vn["sha256"]).chars().take(8).collect::<String>()
            )
        });
        format!(
            "Candidate: the serving bundle `{}` ({} iterations, `strategy.u8` `{}…`) with real-time search: it plays the blueprint until {until} and {what} (`crates/rivermind-core/src/search.rs`), with the report's recorded settings{net_note} and no time limit.",
            s(&b["bundle"]),
            iterations(&b["iteration"]),
            strategy(b),
        )
    } else if matches!(spec, "multiway-search" | "multiway-turn-search" | "multiway-flop-search") {
        let b = &c["blueprint"];
        let what = match spec {
            "multiway-flop-search" => {
                "solves flop, turn, river and preflop unequal-stack shoves with Pluribus multiway depth-limited search"
            }
            "multiway-turn-search" => {
                "solves turn, river and preflop unequal-stack shoves with Pluribus multiway depth-limited search"
            }
            _ => "solves river and preflop unequal-stack shoves with Pluribus multiway real-time search",
        };
        let label = b["bundle"].as_str().or_else(|| b["model"].as_str()).unwrap_or("");
        format!(
            "Candidate: the multiway model `{label}` ({} iterations) with real-time search: {what} (`crates/rivermind-core/src/multiway_search.rs`), with the report's recorded settings and no time limit.",
            iterations(&b["iteration"]),
        )
    } else if spec == "bundle" {
        let it = if c["iteration"].as_u64().is_some_and(|i| i > 0) {
            format!(", {} iterations", iterations(&c["iteration"]))
        } else {
            String::new()
        };
        format!(
            "Candidate: the serving bundle `{}`{it}: the strategy the site serves, rounded to multiples of 1/{} (`strategy.u8` `{}…`), on the bundle’s own card tables (table set `{}…`).",
            s(&c["bundle"]),
            c["levels"],
            strategy(c),
            s(&c["table_set"]).chars().take(8).collect::<String>(),
        )
    } else if spec == "blueprint" {
        let trained = s(&c["trained_by"]);
        let trained = if trained.is_empty() { "unknown" } else { trained };
        format!(
            "Candidate: `{}`, {} iterations, trained at `{}`.",
            s(&c["checkpoint"]),
            iterations(&c["iteration"]),
            &trained[..trained.len().min(7)]
        )
    } else {
        format!("Candidate: `{spec}`.")
    };
    let seats = report["game"]["seats"].as_u64().unwrap_or(2) as usize;
    let deals = report["deals_per_matchup"].as_u64().unwrap_or(0);
    let commit = report["software"]["commit"].as_str().unwrap_or("unknown");
    let mut lines = vec![
        format!("# Evaluation: {name}"),
        String::new(),
        candidate,
        format!("Game: {}; blinds 50/100; {}.", s(&report["game"]["rules"]), s(&report["game"]["format"])),
        format!(
            "Seed {}, {} deals ({} hands) per matchup; evaluated at `{}`{}.",
            report["seed"],
            commas(deals),
            commas(seats as u64 * deals),
            &commit[..commit.len().min(7)],
            if report["software"]["dirty"] == true { " with local changes" } else { "" }
        ),
        String::new(),
        "| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |".into(),
        "| --- | --- | --- | --- | --- | --- | --- |".into(),
    ];
    let f = |v: &Value| v.as_f64().unwrap_or(0.0);
    let results = report["results"].as_array().cloned().unwrap_or_default();
    for r in &results {
        let share = r.get("trained_share").map(|t| format!("{:.1}%", 100.0 * f(t))).unwrap_or("—".into());
        lines.push(format!(
            "| {} | {} | {:+.2} | {:+.2} to {:+.2} | {:+.2} | {:+.2} | {share} |",
            s(&r["opponent"]),
            r["stack_bb"],
            f(&r["bb_per_100"]),
            f(&r["ci95_bb_per_100"][0]),
            f(&r["ci95_bb_per_100"][1]),
            f(&r["button_bb_per_100"]),
            f(&r["big_blind_bb_per_100"]),
        ));
    }
    lines.push(String::new());
    lines.push("“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.".into());
    lines.push(String::new());
    if seats != 2 {
        let names = position_names(seats);
        lines.push("The candidate’s result in each seat, in big blinds per 100 hands:".into());
        lines.push(String::new());
        lines.push(format!(
            "| Opponent | Stacks (bb) | {} |",
            names.iter().map(|n| n.replace('_', " ")).collect::<Vec<_>>().join(" | ")
        ));
        lines.push(format!("| --- | --- | {} |", vec!["---"; names.len()].join(" | ")));
        for r in &results {
            let by_seat: Vec<String> =
                names.iter().map(|n| format!("{:+.2}", f(&r["position_bb_per_100"][n.as_str()]))).collect();
            lines.push(format!("| {} | {} | {} |", s(&r["opponent"]), r["stack_bb"], by_seat.join(" | ")));
        }
        lines.push(String::new());
    }
    if results.iter().any(|r| r.get("aivat_bb_per_100").is_some()) {
        lines.push("With AIVAT (Burch et al., 2018) beside the plain result, from the same hands: its chance corrections take out the luck of the board, so the interval is narrower (`crates/rivermind-core/src/aivat.rs`). “Variance kept” is AIVAT's variance over deals as a share of the plain one.".into());
        lines.push(String::new());
        lines.push(
            "| Opponent | Stacks (bb) | Plain bb/100 | Plain 95% | AIVAT bb/100 | AIVAT 95% | Variance kept |".into(),
        );
        lines.push("| --- | --- | --- | --- | --- | --- | --- |".into());
        for r in &results {
            let kept = r["aivat_variance_ratio"].as_f64().map(|k| format!("{:.1}%", 100.0 * k)).unwrap_or("—".into());
            lines.push(format!(
                "| {} | {} | {:+.2} | {:+.2} to {:+.2} | {:+.2} | {:+.2} to {:+.2} | {kept} |",
                s(&r["opponent"]),
                r["stack_bb"],
                f(&r["bb_per_100"]),
                f(&r["ci95_bb_per_100"][0]),
                f(&r["ci95_bb_per_100"][1]),
                f(&r["aivat_bb_per_100"]),
                f(&r["aivat_ci95_bb_per_100"][0]),
                f(&r["aivat_ci95_bb_per_100"][1]),
            ));
        }
        lines.push(String::new());
    }
    lines.extend([
        "Reproduce with:".into(),
        String::new(),
        "```sh".into(),
        command.into(),
        "```".into(),
        String::new(),
    ]);
    lines.join("\n")
}

/// The P5.5 promotion gate on a report: the 95% interval's lower bound above
/// zero against each gate opponent, and against the incumbent for a
/// replacement (which the report must have played). Each check's `outcome` is
/// `passed`, `failed` when the whole interval is below zero, `inconclusive`
/// when it spans zero, or `missing`; the report's is the worst of them.
pub fn gate(report: &Value, incumbent: Option<&str>, stack_bb: i64) -> Value {
    let mut wanted: Vec<&str> = GATE_OPPONENTS.to_vec();
    wanted.extend(incumbent);
    let results = report["results"].as_array().cloned().unwrap_or_default();
    let mut checks = Vec::new();
    for opponent in wanted {
        let found = results.iter().find(|r| r["opponent"] == opponent && r["stack_bb"] == stack_bb);
        let Some(r) = found else {
            checks.push(json!({"opponent": opponent, "stack_bb": stack_bb, "passed": false, "outcome": "missing", "reason": "not in the report"}));
            continue;
        };
        let (lower, upper) =
            (r["ci95_bb_per_100"][0].as_f64().unwrap_or(0.0), r["ci95_bb_per_100"][1].as_f64().unwrap_or(0.0));
        let outcome = if lower > 0.0 {
            "passed"
        } else if upper < 0.0 {
            "failed"
        } else {
            "inconclusive"
        };
        checks.push(json!({
            "opponent": opponent,
            "stack_bb": stack_bb,
            "bb_per_100": r["bb_per_100"],
            "ci95_bb_per_100": r["ci95_bb_per_100"],
            "passed": lower > 0.0,
            "outcome": outcome,
        }));
    }
    let outcome = ["missing", "failed", "inconclusive", "passed"]
        .into_iter()
        .find(|o| checks.iter().any(|c| c["outcome"] == *o))
        .unwrap_or("passed");
    json!({"passed": checks.iter().all(|c| c["passed"] == true), "outcome": outcome, "checks": checks})
}

/// A model directory as the candidate it is: a checkpoint, a serving bundle or a nine-seat model; `level` names a difficulty level of it.
pub fn candidate_for(directory: &Path, level: Option<&str>) -> Result<Spec, String> {
    candidate_for_with_value_net(directory, level, None)
}

/// As [`candidate_for`], optionally attaching a PBS value network (`--value-net`, P9.6)
/// to a heads-up `turn-search*` or `flop-search*` level.
pub fn candidate_for_with_value_net(
    directory: &Path,
    level: Option<&str>,
    value_net: Option<&Path>,
) -> Result<Spec, String> {
    candidate_for_with_options(directory, level, value_net, None, None)
}

/// As [`candidate_for_with_value_net`], also accepting an optional flop PBS value
/// network (`--flop-value-net`) and turn bet-size abstraction (`--turn-sizes`).
pub fn candidate_for_with_options(
    directory: &Path,
    level: Option<&str>,
    value_net: Option<&Path>,
    flop_value_net: Option<&Path>,
    turn_sizes: Option<&str>,
) -> Result<Spec, String> {
    let turn_sizes = match turn_sizes {
        Some(name) => Some(
            turn_sizes_named(name)
                .ok_or_else(|| format!("--turn-sizes is search-turn or search-turn-wide, not {name}"))?
                .name,
        ),
        None => None,
    };
    let manifest = read_json(&directory.join("manifest.json"))
        .map_err(|_| format!("{} has no readable manifest.json", directory.display()))?;
    let spec = match manifest["kind"].as_str() {
        Some(NINE_BUNDLE_KIND | NINE_CHECKPOINT_KIND) => Spec::Nine(directory.to_path_buf()),
        Some(BUNDLE_KIND) => Spec::Bundle(directory.to_path_buf()),
        Some(CHECKPOINT_KIND) => Spec::Blueprint(directory.to_path_buf()),
        _ => {
            return Err(format!("{} is not a checkpoint, a serving bundle or a nine-seat model", directory.display()));
        }
    };
    let spec = match (level, &spec) {
        (None, _) => Ok(spec),
        (Some("medium"), _) => Ok(Spec::Medium(Box::new(spec))),
        (
            Some(
                name @ ("search"
                | "search-resolve"
                | "search-maxmargin"
                | "turn-search"
                | "turn-search-resolve"
                | "turn-search-maxmargin"
                | "flop-search"
                | "flop-search-resolve"
                | "flop-search-maxmargin"),
            ),
            Spec::Bundle(p),
        ) => {
            let safety = match name {
                "search-resolve" | "turn-search-resolve" | "flop-search-resolve" => Safety::Resolve,
                "search-maxmargin" | "turn-search-maxmargin" | "flop-search-maxmargin" => Safety::Maxmargin,
                _ => Safety::None,
            };
            let flop = name.starts_with("flop-search");
            let turn = flop || name.starts_with("turn-search");
            let searching = Spec::Search {
                bundle: p.clone(),
                flop,
                turn,
                safety,
                value_net: value_net.map(Path::to_path_buf),
                flop_value_net: flop_value_net.map(Path::to_path_buf),
                turn_sizes,
            };
            searching.seats()?;
            Ok(searching)
        }
        (
            Some(
                "search"
                | "search-resolve"
                | "search-maxmargin"
                | "turn-search"
                | "turn-search-resolve"
                | "turn-search-maxmargin"
                | "flop-search"
                | "flop-search-resolve"
                | "flop-search-maxmargin",
            ),
            _,
        ) => Err(format!("search plays a heads-up serving bundle, and {} is not one", directory.display())),
        (
            Some(name @ ("multiway-search" | "multiway-turn-search" | "multiway-flop-search")),
            Spec::Bundle(p) | Spec::Nine(p),
        ) => {
            let flop = name == "multiway-flop-search";
            let turn = flop || name == "multiway-turn-search";
            let searching = Spec::MultiwaySearch { model: p.clone(), turn, flop };
            searching.seats()?;
            Ok(searching)
        }
        (Some("multiway-search" | "multiway-turn-search" | "multiway-flop-search"), _) => Err(format!(
            "multiway-search plays a multiway serving bundle or nine-seat model, and {} is not one",
            directory.display()
        )),
        (Some(other), _) => Err(format!(
            "unknown level {other:?}; use medium, search, search-resolve, search-maxmargin, turn-search, turn-search-resolve, turn-search-maxmargin, flop-search, flop-search-resolve, flop-search-maxmargin, multiway-search, multiway-turn-search or multiway-flop-search"
        )),
    }?;
    if let Some(vn) = value_net {
        match &spec {
            Spec::Search { flop, turn, .. } if *turn || *flop => {
                if *flop {
                    let _ = ValueNet::load_any(vn)?;
                } else {
                    let _ = ValueNet::load(vn)?;
                }
            }
            _ => {
                return Err(
                    "--value-net requires --level turn-search, turn-search-resolve, turn-search-maxmargin, flop-search, flop-search-resolve or flop-search-maxmargin"
                        .into(),
                );
            }
        }
    }
    if let Some(fvn) = flop_value_net {
        match &spec {
            Spec::Search { flop: true, .. } => {
                let _ = ValueNet::load_flop(fvn)?;
            }
            _ => {
                return Err(
                    "--flop-value-net requires --level flop-search, flop-search-resolve or flop-search-maxmargin"
                        .into(),
                );
            }
        }
    }
    if turn_sizes.is_some() {
        match &spec {
            Spec::Search { turn: true, .. } => {}
            _ => {
                return Err(
                    "--turn-sizes requires --level turn-search, turn-search-resolve, turn-search-maxmargin, flop-search, flop-search-resolve or flop-search-maxmargin"
                        .into(),
                );
            }
        }
    }
    Ok(spec)
}

/// A command line as a shell reads it back (Python's `shlex.join`).
pub fn shell_join(argv: &[String]) -> String {
    let safe = |a: &str| !a.is_empty() && a.chars().all(|c| c.is_ascii_alphanumeric() || "@%+=:,./-_".contains(c));
    argv.iter()
        .map(|a| if safe(a) { a.clone() } else { format!("'{}'", a.replace('\'', "'\"'\"'")) })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    // From Python: `deck_for(0, 0)`, `deck_for(7, 123)` and `_seed_int("seat", 0, 5, 1, 0)`.
    #[test]
    fn deals_as_python_does() {
        assert_eq!(seed_int("seat", &[0, 5, 1, 0]), 12_990_377_943_531_474_785);
        assert_eq!(&deck_for(0, 0)[..8], &[35, 26, 27, 32, 25, 45, 31, 41]);
        assert_eq!(&deck_for(7, 123)[..8], &[26, 35, 43, 42, 46, 36, 10, 4]);
        assert_eq!(deck_for(7, 123)[51], 15);
    }

    #[test]
    fn rounds_as_python_does() {
        // round(0.125, 2), round(0.375, 2), round(2.675, 2), round(-0.125, 2), round(1.005, 2)
        assert_eq!(py_round(0.125, 2), 0.12);
        assert_eq!(py_round(0.375, 2), 0.38);
        assert_eq!(py_round(2.675, 2), 2.67);
        assert_eq!(py_round(-0.125, 2), -0.12);
        assert_eq!(py_round(1.005, 2), 1.0);
        assert!(py_round(-0.001, 2).is_sign_negative());
    }

    #[test]
    fn names_positions_as_python_does() {
        assert_eq!(position_names(2), ["button", "big_blind"]);
        assert_eq!(position_names(3), ["button", "small_blind", "big_blind"]);
        assert_eq!(position_names(4), ["button", "small_blind", "big_blind", "cutoff"]);
        assert_eq!(position_names(6), ["button", "small_blind", "big_blind", "utg", "hijack", "cutoff"]);
        assert_eq!(
            position_names(9),
            ["button", "small_blind", "big_blind", "utg", "utg+1", "utg+2", "lojack", "hijack", "cutoff"]
        );
    }

    #[test]
    fn writes_python_strings() {
        assert_eq!(commas(1_024_000_000), "1,024,000,000");
        assert_eq!(commas(999), "999");
        assert_eq!(capitalize("the Nine-seat `A`"), "The nine-seat `a`");
        assert_eq!(shell_join(&["a".into(), "b c".into(), "x@100".into()]), "a 'b c' x@100");
    }

    /// The same matchup played on one thread and on three, blocks summed in deal order, gives the same tally.
    #[test]
    fn threads_change_nothing() {
        let matchup = Matchup {
            candidate: Spec::parse("heuristic").unwrap(),
            opponent: Spec::parse("random").unwrap(),
            stack_bb: 100,
            deals: 130,
            seed: 3,
            seats: 3,
            aivat: false,
        };
        let models = Models::default();
        let one = run_matchup(&matchup, &models, 1).unwrap();
        let three = run_matchup(&matchup, &models, 3).unwrap();
        assert_eq!(one.deals, 130);
        assert_eq!(one.summary(3, false), three.summary(3, false));
        assert_eq!(one.total.to_bits(), three.total.to_bits());
    }

    fn heads_up(candidate: &str, opponent: &str, deals: u64, seed: u64, aivat: bool) -> Matchup {
        Matchup {
            candidate: Spec::parse(candidate).unwrap(),
            opponent: Spec::parse(opponent).unwrap(),
            stack_bb: 100,
            deals,
            seed,
            seats: 2,
            aivat,
        }
    }

    #[test]
    fn aivat_changes_no_hand() {
        let models = Models::default();
        let plain = run_matchup(&heads_up("heuristic", "random", 60, 4, false), &models, 2).unwrap().summary(2, false);
        let with = run_matchup(&heads_up("heuristic", "random", 60, 4, true), &models, 2).unwrap().summary(2, true);
        let without: Map<String, Value> =
            with.iter().filter(|(k, _)| !k.starts_with("aivat")).map(|(k, v)| (k.clone(), v.clone())).collect();
        assert_eq!(without, plain);
        assert!(with.contains_key("aivat_bb_per_100") && !plain.contains_key("aivat_bb_per_100"));
    }

    /// A bot against itself in duplicate is worth exactly zero in expectation, and AIVAT's interval
    /// holds zero: the random bot, whose interval it narrows a little (its luck is mostly its own
    /// decisions, which chance corrections leave alone), and a blueprint (`RIVERMIND_TEST_BUNDLE`, a
    /// heads-up bundle, as `turn.rs`'s tests read it). On the champion's mirror the chance corrections
    /// narrow nothing, so only the random bot's is held to a width.
    #[test]
    fn aivat_is_unbiased_where_the_value_is_known() {
        let mut models = Models::default();
        let bundle = std::env::var("RIVERMIND_TEST_BUNDLE").ok().filter(|b| !b.is_empty());
        let mut mirrors = vec![("random".to_string(), 600, Some(1.0))];
        if let Some(b) = bundle {
            let spec = format!("bundle:{b}");
            models.load(&Spec::parse(&spec).unwrap()).unwrap();
            mirrors.push((spec, 400, None));
        }
        for (spec, deals, narrower) in mirrors {
            let r = run_matchup(&heads_up(&spec, &spec, deals, 1, true), &models, 4).unwrap().summary(2, true);
            let interval = |key: &str| (r[key][0].as_f64().unwrap(), r[key][1].as_f64().unwrap());
            let (lo, hi) = interval("aivat_ci95_bb_per_100");
            let (plain_lo, plain_hi) = interval("ci95_bb_per_100");
            assert!(lo < 0.0 && 0.0 < hi, "{spec}: {lo} to {hi}");
            if let Some(narrower) = narrower {
                let width = narrower * (plain_hi - plain_lo);
                assert!(hi - lo < width, "{spec}: {lo} to {hi} against {plain_lo} to {plain_hi}");
            }
        }
    }

    /// Search (P5.8) plays in a duplicate match as any other bot does: the same report
    /// whatever the threads, its searches counted, its settings and sources recorded
    /// (`RIVERMIND_TEST_BUNDLE`, a heads-up bundle).
    #[test]
    fn search_plays_in_a_match() {
        assert_eq!(
            Spec::parse("turn-search:/b").unwrap(),
            Spec::Search {
                bundle: PathBuf::from("/b"),
                flop: false,
                turn: true,
                safety: Safety::None,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }
        );
        assert_eq!(
            Spec::parse("turn-search-resolve:/b").unwrap(),
            Spec::Search {
                bundle: PathBuf::from("/b"),
                flop: false,
                turn: true,
                safety: Safety::Resolve,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }
        );
        assert_eq!(
            Spec::parse("turn-search-maxmargin:/b").unwrap(),
            Spec::Search {
                bundle: PathBuf::from("/b"),
                flop: false,
                turn: true,
                safety: Safety::Maxmargin,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }
        );
        assert_eq!(
            Spec::parse("search-resolve:/b").unwrap(),
            Spec::Search {
                bundle: PathBuf::from("/b"),
                flop: false,
                turn: false,
                safety: Safety::Resolve,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }
        );
        assert_eq!(
            Spec::parse("search-maxmargin:/b").unwrap(),
            Spec::Search {
                bundle: PathBuf::from("/b"),
                flop: false,
                turn: false,
                safety: Safety::Maxmargin,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }
        );
        assert_eq!(
            Spec::parse("flop-search:/b").unwrap(),
            Spec::Search {
                bundle: PathBuf::from("/b"),
                flop: true,
                turn: true,
                safety: Safety::None,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }
        );
        assert_eq!(
            Spec::parse("flop-search-resolve:/b").unwrap(),
            Spec::Search {
                bundle: PathBuf::from("/b"),
                flop: true,
                turn: true,
                safety: Safety::Resolve,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }
        );
        assert_eq!(
            Spec::parse("flop-search-maxmargin:/b").unwrap(),
            Spec::Search {
                bundle: PathBuf::from("/b"),
                flop: true,
                turn: true,
                safety: Safety::Maxmargin,
                value_net: None,
                flop_value_net: None,
                turn_sizes: None,
            }
        );
        assert_eq!(Spec::parse("search:/b").unwrap().text(), "search:/b");
        assert_eq!(Spec::parse("search-resolve:/b").unwrap().text(), "search-resolve:/b");
        assert_eq!(Spec::parse("search-maxmargin:/b").unwrap().text(), "search-maxmargin:/b");
        assert_eq!(Spec::parse("turn-search-resolve:/b").unwrap().text(), "turn-search-resolve:/b");
        assert_eq!(Spec::parse("turn-search-maxmargin:/b").unwrap().text(), "turn-search-maxmargin:/b");
        assert_eq!(Spec::parse("flop-search:/b").unwrap().text(), "flop-search:/b");
        assert_eq!(Spec::parse("flop-search-resolve:/b").unwrap().text(), "flop-search-resolve:/b");
        assert_eq!(Spec::parse("flop-search-maxmargin:/b").unwrap().text(), "flop-search-maxmargin:/b");
        let Some(b) = std::env::var("RIVERMIND_TEST_BUNDLE").ok().filter(|b| !b.is_empty()) else { return };
        let plan = [(Spec::parse("calling_station").unwrap(), 100)];
        for spec in [format!("search:{b}"), format!("turn-search:{b}")] {
            let candidate = Spec::parse(&spec).unwrap();
            assert_eq!(candidate.seats().unwrap(), 2);
            let settings = |threads| Settings { deals: 12, seed: 3, seats: None, aivat: false, threads };
            let one = evaluate(&candidate, &plan, settings(1), |_| {}).unwrap();
            let two = evaluate(&candidate, &plan, settings(2), |_| {}).unwrap();
            assert_eq!(one, two, "{spec}");
            let stats = &one["results"][0]["candidate_decisions"];
            assert!(stats["searched"].as_u64().unwrap_or(0) > 0, "{spec}: {stats}");
            assert_eq!(stats["fallback"].as_u64().unwrap_or(0), 0, "{spec}");
            assert_eq!(stats["turn_searched"].as_u64().is_some(), spec.starts_with("turn"), "{spec}: {stats}");
            assert_eq!(one["candidate"]["settings"]["turn"].is_object(), spec.starts_with("turn"));
            assert_eq!(one["candidate"]["sources_sha256"].as_object().unwrap().len(), 2);
            assert!(render_markdown(&one, "test", "command").contains("with real-time search"));
        }
        assert_eq!(
            candidate_for(Path::new(&b), Some("turn-search")).unwrap(),
            Spec::parse(&format!("turn-search:{b}")).unwrap()
        );
    }

    #[test]
    fn evaluate_reports_both() {
        let settings = Settings { deals: 4, seed: 0, seats: None, aivat: true, threads: 1 };
        let plan = [(Spec::parse("calling_station").unwrap(), 100)];
        let report = evaluate(&Spec::parse("heuristic").unwrap(), &plan, settings, |_| {}).unwrap();
        assert!(report["game"].get("aivat").is_some());
        for key in ["bb_per_100", "aivat_bb_per_100", "aivat_ci95_bb_per_100", "aivat_variance_ratio"] {
            assert!(report["results"][0].get(key).is_some(), "{key}");
        }
        let bigger = Settings { seats: Some(3), ..settings };
        assert!(evaluate(&Spec::parse("heuristic").unwrap(), &plan, bigger, |_| {}).is_err());
    }

    /// Every rotation of a table of one bot is the same hand, so a deal is worth exactly zero.
    #[test]
    fn a_full_table_of_one_bot_scores_zero() {
        let matchup = Matchup { seats: 6, deals: 30, ..heads_up("calling_station", "calling_station", 30, 0, false) };
        let tally = run_matchup(&matchup, &Models::default(), 2).unwrap();
        assert_eq!((tally.deals, tally.total, tally.total_squares), (30, 0.0, 0.0));
        let summary = tally.summary(6, false);
        assert_eq!(summary["hands"], 180);
        let by_seat = summary["position_bb_per_100"].as_object().unwrap();
        assert_eq!(by_seat.keys().cloned().collect::<BTreeSet<_>>(), position_names(6).into_iter().collect());
    }

    /// A checkpoint (`blueprint:`) plays its average strategy: the same trees,
    /// layout and card tables as the bundle exported from it, each info set's
    /// sums normalized where the bundle has them rounded (so trained, borrowed
    /// and untrained alike, and within the rounding), and it plays a match
    /// whatever the threads. The checkpoints come from `RIVERMIND_TEST_CHECKPOINT`
    /// (heads-up) and `RIVERMIND_TEST_SIX_CHECKPOINT` (six seats), each on the
    /// card tables it records, as CI's short runs are; unset, nothing is checked.
    #[test]
    fn a_checkpoint_plays_its_average_strategy() {
        for var in ["RIVERMIND_TEST_CHECKPOINT", "RIVERMIND_TEST_SIX_CHECKPOINT"] {
            let Some(checkpoint) = std::env::var(var).ok().filter(|c| !c.is_empty()).map(PathBuf::from) else {
                continue;
            };
            let out = std::env::temp_dir().join(format!("rivermind-checkpoint-test-{}-{var}", std::process::id()));
            let _ = std::fs::remove_dir_all(&out);
            crate::export::export_bundle(&checkpoint, &out, None).unwrap();
            let bundle = ServingBundle::open(&out, true).unwrap();
            let model = open_checkpoint(&checkpoint, None).unwrap();
            assert_eq!(
                (model.format, model.buckets, &model.base, model.size),
                (bundle.format, bundle.buckets, &bundle.base, bundle.size)
            );
            assert_eq!(model.manifest["abstraction"], bundle.manifest["abstraction"]);
            let mut counts = [0usize; 3];
            for (d, (mine, theirs)) in model.trees.iter().zip(&bundle.trees).enumerate() {
                assert_eq!((mine.sha256.as_str(), mine.width), (theirs.sha256.as_str(), theirs.width));
                assert_eq!(
                    (&mine.offset, &mine.street, &mine.children),
                    (&theirs.offset, &theirs.street, &theirs.children)
                );
                for v in (0..mine.len()).step_by(7) {
                    let s = mine.street[v] as usize;
                    for b in (0..model.buckets[s]).step_by(5) {
                        use crate::policy::{Served, served};
                        match (served(&model, d, v, b), served(&bundle, d, v, b)) {
                            (Served::Trained(p), Served::Trained(q)) | (Served::Borrowed(p), Served::Borrowed(q)) => {
                                counts[0] += 1;
                                assert!(p.iter().zip(&q).all(|(x, y)| (x - y).abs() <= 3.0 / 255.0), "{p:?} {q:?}");
                                assert!((p.iter().sum::<f64>() - 1.0).abs() < 1e-12);
                            }
                            (Served::Untrained, Served::Untrained) => counts[2] += 1,
                            (p, q) => panic!("node {v} bucket {b}: {p:?} against {q:?}"),
                        }
                    }
                }
            }
            assert!(counts[0] > 0, "{var}: no trained info set");
            let spec = Spec::Blueprint(checkpoint.clone());
            assert_eq!(spec.seats().unwrap(), bundle_seats(&bundle));
            let mut models = Models::default();
            models.load(&spec).unwrap();
            let matchup = Matchup { seats: spec.seats().unwrap(), ..heads_up("heuristic", "random", 24, 5, false) };
            let matchup = Matchup { candidate: spec.clone(), ..matchup };
            let one = run_matchup(&matchup, &models, 1).unwrap();
            let three = run_matchup(&matchup, &models, 3).unwrap();
            assert_eq!(one.summary(matchup.seats, false), three.summary(matchup.seats, false));
            assert!(one.stats.get("decisions").is_some_and(|&d| d > 0));
            let described = describe(&spec).unwrap();
            assert_eq!(described["spec"], "blueprint");
            assert_eq!(described["files"]["strategy.npy"], bundle.manifest["checkpoint"]["strategy_sha256"]);
            std::fs::remove_dir_all(&out).unwrap();
        }
    }

    fn bundle_seats(bundle: &ServingBundle) -> usize {
        abstraction_named(bundle.manifest["abstraction"].as_str().unwrap()).unwrap().seats
    }

    #[test]
    fn gates_as_python_does() {
        let report = json!({"results": [
            {"opponent": "heuristic", "stack_bb": 100, "bb_per_100": 5.0, "ci95_bb_per_100": [1.0, 9.0]},
            {"opponent": "calling_station", "stack_bb": 100, "bb_per_100": 0.5, "ci95_bb_per_100": [-1.0, 2.0]},
        ]});
        let g = gate(&report, None, GATE_STACK_BB);
        assert_eq!(g["outcome"], "inconclusive");
        assert_eq!(g["passed"], false);
        assert_eq!(gate(&report, Some("bundle:x"), GATE_STACK_BB)["outcome"], "missing");
    }

    #[test]
    fn value_net_wires_into_turn_search_and_flop_search_eval_and_lbr() {
        let dir = std::env::temp_dir().join(format!("rivermind-dup-vn-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let bundle = dir.join("hu");
        crate::reference::synthetic_bundle(&bundle, 0, "hu-m1", &[50, 100]).unwrap();
        let river_net_path = dir.join("river-net.json");
        let flop_net_path = dir.join("flop-net.json");
        ValueNet::new(&[8], 1).save(&river_net_path).unwrap();
        ValueNet::new_flop(&[8], 2).save(&flop_net_path).unwrap();

        // Rejects --value-net on river-only search or mismatched flop net on turn-search.
        assert!(candidate_for_with_value_net(&bundle, Some("search"), Some(&river_net_path)).is_err());
        assert!(candidate_for_with_value_net(&bundle, None, Some(&river_net_path)).is_err());
        assert!(candidate_for_with_value_net(&bundle, Some("turn-search"), Some(&flop_net_path)).is_err());

        // Accepts river net on turn-search and flop net on flop-search.
        let turn_spec = candidate_for_with_value_net(&bundle, Some("turn-search"), Some(&river_net_path)).unwrap();
        let flop_spec = candidate_for_with_value_net(&bundle, Some("flop-search"), Some(&flop_net_path)).unwrap();

        let turn_desc = describe(&turn_spec).unwrap();
        assert_eq!(turn_desc["spec"], "turn-search");
        assert_eq!(turn_desc["value_net"]["format"], crate::pbs::NET_FORMAT);
        assert!(turn_desc["value_net"]["sha256"].as_str().is_some_and(|s| s.len() == 64));

        let flop_desc = describe(&flop_spec).unwrap();
        assert_eq!(flop_desc["spec"], "flop-search");
        assert_eq!(flop_desc["value_net"]["format"], crate::pbs::FLOP_NET_FORMAT_V2);

        // Omitting value_net preserves exact legacy describe shape (no value_net key).
        let plain_spec = candidate_for(&bundle, Some("turn-search")).unwrap();
        assert!(describe(&plain_spec).unwrap().get("value_net").is_none());

        // Runs a fast duplicate matchup and LBR with the turn-search value net.
        let mut models = Models::default();
        models.load(&turn_spec).unwrap();
        models.load(&flop_spec).unwrap();
        let matchup = Matchup {
            candidate: turn_spec.clone(),
            opponent: Spec::Simple("calling_station".into()),
            stack_bb: 100,
            deals: 2,
            seed: 0,
            seats: 2,
            aivat: false,
        };
        let res = run_matchup(&matchup, &models, 1).unwrap();
        assert_eq!(res.deals, 2);

        let lbr_settings = crate::lbr::LbrSettings { deals: 2, samples: 8, ..crate::lbr::LbrSettings::default() };
        let lbr_res = crate::lbr::run_lbr(&turn_spec, &models, &lbr_settings, 1, |_| {}).unwrap();
        assert_eq!(lbr_res.deals, 2);

        // Accepts turn_sizes and dual river + flop value nets on flop-search.
        assert!(candidate_for_with_options(&bundle, Some("search"), None, None, Some("search-turn-wide")).is_err());
        assert!(candidate_for_with_options(&bundle, Some("turn-search"), None, Some(&flop_net_path), None).is_err());
        let wide_turn = candidate_for_with_options(
            &bundle,
            Some("turn-search"),
            Some(&river_net_path),
            None,
            Some("search-turn-wide"),
        )
        .unwrap();
        assert_eq!(describe(&wide_turn).unwrap()["settings"]["turn"]["turn_sizes"], "search-turn-wide");
        let dual_flop = candidate_for_with_options(
            &bundle,
            Some("flop-search"),
            Some(&river_net_path),
            Some(&flop_net_path),
            Some("search-turn-wide"),
        )
        .unwrap();
        let dual_desc = describe(&dual_flop).unwrap();
        assert_eq!(dual_desc["value_net"]["format"], crate::pbs::NET_FORMAT);
        assert_eq!(dual_desc["flop_value_net"]["format"], crate::pbs::FLOP_NET_FORMAT_V2);
        assert_eq!(dual_desc["settings"]["turn"]["turn_sizes"], "search-turn-wide");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
