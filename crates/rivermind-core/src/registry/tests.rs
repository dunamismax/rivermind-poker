//! The registry's tests: the published registry against its page, its
//! extract and its reports (re-rendered and replayed to the same bytes), and
//! the gate's rules on small made-up runs, as `test_registry.py` held them.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn published_registry() -> Py {
    load(&root().join(REGISTRY)).unwrap()
}

// The published registry

#[test]
fn the_published_registry_page_and_extract_are_written_as_python_wrote_them() {
    let root = root();
    let registry = published_registry();
    let text = std::fs::read_to_string(root.join(REGISTRY)).unwrap();
    assert_eq!(dumps(&registry), text, "docs/models.json does not read back to its bytes");
    let page = std::fs::read_to_string(root.join(PAGE)).unwrap();
    assert_eq!(page_text(&page, &registry).unwrap(), page, "docs/models.md is stale: blueprint promote writes it");
    let site = std::fs::read_to_string(root.join(SITE)).unwrap();
    assert_eq!(
        dumps(&site_data(&registry, &root.join("docs")).unwrap()),
        site,
        "web/src/lib/champions.json is stale: blueprint promote writes it"
    );
}

#[test]
fn every_published_report_is_what_was_recorded() {
    let root = root();
    let registry = published_registry();
    let mut recorded: Vec<&Py> = Vec::new();
    for d in registry["decisions"].list() {
        recorded.extend(d["evaluations"].list());
        if d["lbr"].truthy() {
            recorded.push(&d["lbr"]);
        }
    }
    recorded.extend(levels(&registry));
    recorded.extend(lbr_entries(&registry));
    assert!(recorded.len() > 20);
    for entry in recorded {
        let path = root.join("docs").join(entry["report"].str());
        assert_eq!(
            sha256_file(&path).unwrap(),
            entry["sha256"].str(),
            "{} changed after it was recorded",
            path.display()
        );
        assert!(path.with_extension("md").exists(), "{} has no page", path.display());
    }
    for (fmt, current) in champions(&registry) {
        assert_eq!(current["format"].str(), fmt);
        assert_eq!(current["bundle"]["table_set"], current["checkpoint"]["cards"]["table_set"]);
    }
}

fn report_at(registry: &Path, path: &str, lbr: bool) -> Published {
    let file = parent(registry).join(path);
    if lbr { Published::lbr(&file, registry).unwrap() } else { Published::evaluation(&file, registry).unwrap() }
}

/// Every decision, level and LBR entry of the published registry, recorded
/// again from its reports in order, gives the same registry, byte for byte.
#[test]
fn the_published_registry_follows_from_its_reports() {
    let path = root().join(REGISTRY);
    let docs = root().join("docs");
    let published = published_registry();
    let mut replayed = empty();
    let mut pending_levels: Vec<&Py> = levels(&published).iter().collect();
    let apply_levels = |replayed: &mut Py, pending: &mut Vec<&Py>| {
        while let Some(entry) = pending.first() {
            let current = champion(replayed, entry["format"].str()).map(|c| c["name"].clone());
            if current.as_ref() != Some(&entry["champion"]) {
                break;
            }
            let search = SEARCH_LEVELS.contains(&entry["level"].str());
            let compared = &entry["lbr"]["incumbent_report"];
            if search && !lbr_entries(replayed).iter().any(|e| e["report"] == *compared) {
                break; // it waits for the champion's LBR it was compared with
            }
            let report = report_at(&path, entry["report"].str(), false);
            let found = if search {
                let lbr = report_at(&path, entry["lbr"]["report"].str(), true);
                let level = SearchLevel {
                    date: entry["date"].str(),
                    report: &report,
                    lbr: Some(&lbr),
                    docs: &docs,
                    aivat_by: entry["gate"]["by"].as_str(),
                };
                record_search_level(replayed, &level)
            } else {
                record_level(replayed, entry["date"].str(), &report)
            };
            assert_eq!(found.as_ref(), Ok(*entry));
            pending.remove(0);
        }
    };
    for (index, decision) in published["decisions"].list().iter().enumerate() {
        for entry in lbr_entries(&published) {
            let already = lbr_entries(&replayed).iter().any(|e| e["sha256"] == entry["sha256"]);
            if entry["after_decisions"].as_i64() == Some(index as i64) && !already {
                let found =
                    record_lbr(&mut replayed, entry["date"].str(), &report_at(&path, entry["report"].str(), true));
                assert_eq!(found.as_ref(), Ok(entry));
            }
        }
        let lbr = decision["lbr"].truthy().then(|| report_at(&path, decision["lbr"]["report"].str(), true));
        let found = if decision["override"].truthy() {
            override_gate(
                &mut replayed,
                &Override {
                    name: decision["name"].str(),
                    by: decision["override"]["by"].str(),
                    date: decision["date"].str(),
                    note: decision["note"].str(),
                    lbr: lbr.as_ref(),
                    waive_lbr: decision["override"]["lbr_waived"].truthy(),
                    docs: &docs,
                },
            )
        } else {
            let evaluations = decision["evaluations"].list();
            let report = report_at(&path, evaluations[0]["report"].str(), false);
            let served = evaluations.get(1).map(|e| report_at(&path, e["report"].str(), false));
            decide(
                &mut replayed,
                &Candidate {
                    name: decision["name"].str(),
                    date: decision["date"].str(),
                    report: &report,
                    checkpoint: &decision["checkpoint"],
                    served: served.as_ref().map(|s| (s, &decision["bundle"])),
                    note: decision["note"].as_str(),
                    lbr: lbr.as_ref(),
                    docs: &docs,
                },
            )
        };
        assert_eq!(found.as_ref(), Ok(decision), "decision {index}, {}", decision["name"].str());
        apply_levels(&mut replayed, &mut pending_levels);
    }
    // LBR entries recorded after the last decision, then the levels that need them (a search level).
    for entry in lbr_entries(&published) {
        if !lbr_entries(&replayed).iter().any(|e| e["sha256"] == entry["sha256"]) {
            let found = record_lbr(&mut replayed, entry["date"].str(), &report_at(&path, entry["report"].str(), true));
            assert_eq!(found.as_ref(), Ok(entry));
        }
    }
    apply_levels(&mut replayed, &mut pending_levels);
    assert!(pending_levels.is_empty());
    // The owner's pins on what the site serves (`blueprint serve`, D-38), in order.
    for pin in published.get("served").map(|p| p.list().to_vec()).unwrap_or_default() {
        let found = pin_served(
            &mut replayed,
            pin["format"].str(),
            pin["model"].as_str(),
            pin["by"].str(),
            pin["date"].str(),
            pin["note"].str(),
        );
        assert_eq!(found.as_ref(), Ok(&pin));
    }
    assert_eq!(dumps(&replayed), dumps(&published));
}

// The rules, on made-up runs

static NEXT: AtomicUsize = AtomicUsize::new(0);

/// A registry, its page, its reports and its store in a temporary directory.
struct Site {
    root: PathBuf,
    registry: PathBuf,
    count: usize,
    reg: Py,
}

impl Site {
    fn new() -> Site {
        let n = NEXT.fetch_add(1, Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("rivermind-registry-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("docs/evaluations")).unwrap();
        let registry = root.join("docs/models.json");
        Site { root, registry, count: 0, reg: empty() }
    }

    fn docs(&self) -> PathBuf {
        self.root.join("docs")
    }

    fn write(&mut self, stem: &str, report: Py) -> Published {
        let path = self.root.join(format!("docs/evaluations/{stem}-{}.json", self.count));
        std::fs::write(&path, report.dumps_indented() + "\n").unwrap();
        std::fs::write(path.with_extension("md"), "").unwrap();
        if stem == "lbr" { Published::lbr(&path, &self.registry) } else { Published::evaluation(&path, &self.registry) }
            .unwrap()
    }

    /// A report on `candidate` with a 95% interval against each opponent at 100 big blinds.
    fn report(&mut self, candidate: Py, results: &[(Py, (f64, f64))], seats: i64) -> Published {
        self.count += 1;
        let mut opponents = Py::Dict(vec![]);
        let rows: Vec<Py> = results
            .iter()
            .map(|(described, (lo, hi))| {
                let spec = spec_of(described);
                opponents.set(&spec, described.clone());
                dict![
                    ("opponent", spec),
                    ("stack_bb", 100),
                    ("hands", 2000),
                    ("bb_per_100", Py::Float(((lo + hi) / 2.0 * 100.0).round() / 100.0)),
                    ("ci95_bb_per_100", Py::List(vec![Py::Float(*lo), Py::Float(*hi)])),
                ]
            })
            .collect();
        let report = dict![
            ("format", 1),
            ("kind", "rivermind-evaluation"),
            ("game", dict![("seats", seats), ("blinds", Py::List(vec![Py::Int(50), Py::Int(100)]))]),
            ("software", dict![("commit", "0".repeat(40)), ("dirty", false)]),
            ("seed", self.count as i64),
            ("deals_per_matchup", 1000),
            ("candidate", candidate),
            ("opponents", opponents),
            ("results", Py::List(rows)),
        ];
        self.write("report", report)
    }

    fn lbr(&mut self, policy: Py, value: f64, half: f64, settings: &[(&str, Py)]) -> Published {
        self.count += 1;
        let mut s = dict![
            ("deals", 1000),
            ("seed", self.count as i64),
            ("sizes", Py::List(vec!["1/2".into(), "1".into()])),
            ("samples", 1000)
        ];
        for (k, v) in settings {
            s.set(k, v.clone());
        }
        let report = dict![
            ("format", 1),
            ("kind", LBR_KIND),
            ("method", dict![("name", "local best response (Lisý and Bowling, 2017)")]),
            ("game", dict![("blinds", Py::List(vec![Py::Int(50), Py::Int(100)])), ("stack_bb", 100)]),
            ("seed", self.count as i64),
            ("settings", s),
            ("policy", policy),
            (
                "result",
                dict![
                    ("deals", 1000),
                    ("lbr_bb_per_100", Py::Float(value)),
                    ("ci95_bb_per_100", Py::List(vec![Py::Float(value - half), Py::Float(value + half)]))
                ]
            ),
        ];
        self.write("lbr", report)
    }

    /// Put `run` to the gate: its checkpoint's report, and its bundle's when `served` is given.
    fn promote(
        &mut self,
        run: &Run,
        results: &[(Py, (f64, f64))],
        served: Option<&[(Py, (f64, f64))]>,
        lbr: Option<&Published>,
    ) -> Result<Py> {
        let report = self.report(run.checkpoint_spec(), results, 2);
        let served = served.map(|s| self.report(run.bundle_spec(), s, 2));
        let docs = self.docs();
        let mut reg = std::mem::replace(&mut self.reg, Py::Null);
        let found = decide(
            &mut reg,
            &Candidate {
                name: &run.name,
                date: "2026-11-21",
                report: &report,
                checkpoint: &run.checkpoint,
                served: served.as_ref().map(|s| (s, &run.bundle)),
                note: None,
                lbr,
                docs: &docs,
            },
        );
        self.reg = reg;
        found
    }

    fn champion(&self) -> Option<String> {
        champion(&self.reg, "heads-up").map(|c| c["name"].str().to_string())
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn spec_of(described: &Py) -> String {
    match described["spec"].str() {
        "blueprint" => format!("blueprint:{}", described["checkpoint"].str()),
        "bundle" => format!("bundle:{}", described["bundle"].str()),
        "medium" => format!("medium:{}", spec_of(&described["strong"])),
        other => other.to_string(),
    }
}

fn bot(name: &str) -> Py {
    dict![("spec", name)]
}

/// A made-up run: what `describe_checkpoint` and `describe_bundle` would record of it.
struct Run {
    name: String,
    checkpoint: Py,
    bundle: Py,
}

impl Run {
    fn new(name: &str) -> Run {
        let h = |what: &str| format!("{name}-{what}");
        let checkpoint = dict![
            ("abstraction", "hu-m1"),
            ("iteration", 1000),
            ("manifest_sha256", h("manifest")),
            ("files", dict![("regrets.npy", h("regrets")), ("strategy.npy", h("strategy"))]),
            ("trees", Py::List(vec![dict![("depth", 100), ("sha256", h("tree"))]])),
            ("settings", dict![("iterations", 1000), ("linear", true)]),
            ("engine", Py::Null),
            ("trained_by", "0123456789abcdef"),
            (
                "cards",
                dict![("seed", 0), ("table_set", "tables"), ("sha256", dict![("flop.npy", "f"), ("preflop.npy", "p")])]
            ),
        ];
        let bundle = dict![
            ("levels", 255),
            ("table_set", "tables"),
            ("files", dict![("strategy.u8", h("u8")), ("trees.json", h("trees"))])
        ];
        Run { name: name.into(), checkpoint, bundle }
    }

    fn checkpoint_spec(&self) -> Py {
        dict![
            ("spec", "blueprint"),
            ("checkpoint", format!("{}/checkpoint", self.name)),
            ("files", self.checkpoint["files"].clone())
        ]
    }

    fn bundle_spec(&self) -> Py {
        dict![("spec", "bundle"), ("bundle", format!("{}/bundle", self.name)), ("files", self.bundle["files"].clone())]
    }
}

fn good() -> Vec<(Py, (f64, f64))> {
    vec![(bot("heuristic"), (10.0, 30.0)), (bot("calling_station"), (50.0, 90.0))]
}

fn with(mut base: Vec<(Py, (f64, f64))>, extra: (Py, (f64, f64))) -> Vec<(Py, (f64, f64))> {
    let spec = spec_of(&extra.0);
    base.retain(|(d, _)| spec_of(d) != spec);
    base.push(extra);
    base
}

#[test]
fn the_gate_tells_a_failed_run_from_an_inconclusive_one() {
    let report = |bounds: &[(&str, f64, f64)]| {
        let rows = bounds
            .iter()
            .map(|(o, lo, hi)| {
                dict![
                    ("opponent", *o),
                    ("stack_bb", 100),
                    ("bb_per_100", Py::Float((lo + hi) / 2.0)),
                    ("ci95_bb_per_100", Py::List(vec![Py::Float(*lo), Py::Float(*hi)]))
                ]
            })
            .collect();
        dict![("results", Py::List(rows))]
    };
    let outcome = |b: &[(&str, f64, f64)]| gate(&report(b), None)["outcome"].str().to_string();
    assert_eq!(outcome(&[("heuristic", 1.0, 9.0), ("calling_station", 2.0, 8.0)]), "passed");
    assert_eq!(outcome(&[("heuristic", -1.0, 9.0), ("calling_station", 2.0, 8.0)]), "inconclusive");
    assert_eq!(outcome(&[("heuristic", 0.0, 9.0), ("calling_station", 2.0, 8.0)]), "inconclusive");
    assert_eq!(outcome(&[("heuristic", -1.0, 9.0), ("calling_station", -8.0, -2.0)]), "failed");
    let missing = gate(&report(&[("heuristic", 1.0, 9.0)]), None);
    assert_eq!((missing["outcome"].str(), missing["passed"].truthy()), ("missing", false));
}

#[test]
fn a_first_champion_needs_the_gate_on_its_checkpoint_and_its_bundle() {
    let mut site = Site::new();
    let first = Run::new("first");
    let alone = site.promote(&first, &good(), None, None).unwrap_err();
    assert!(alone.contains("--served"), "{alone}");
    assert!(site.reg["decisions"].list().is_empty());
    let decision = site.promote(&first, &good(), Some(&good()), None).unwrap();
    assert_eq!((decision["outcome"].str(), decision["incumbent"].is_null()), ("promoted", true));
    assert_eq!(decision["format"].str(), "heads-up");
    let reports: Vec<&str> = decision["evaluations"].list().iter().map(|e| e["report"].str()).collect();
    assert_eq!(reports, ["evaluations/report-2.json", "evaluations/report-3.json"]);
    let page = render(&site.reg);
    assert!(page.contains("### Heads-up: `first`") && page.contains("as the first heads-up champion"));
    assert!(page.contains("1,000 iterations of `hu-m1`, written at commit `0123456`"));
    assert!(page.contains("(evaluations/report-2.md)") && page.contains("`iterations` 1,000, `linear` True"));
}

#[test]
fn runs_that_miss_the_gate_are_recorded_and_leave_the_format_open() {
    let mut site = Site::new();
    let (first, second) = (Run::new("first"), Run::new("second"));
    let unsure = with(good(), (bot("heuristic"), (-4.0, 16.0)));
    assert_eq!(site.promote(&first, &unsure, None, None).unwrap()["outcome"].str(), "inconclusive");
    let lost = with(good(), (bot("calling_station"), (-30.0, -2.0)));
    assert_eq!(site.promote(&second, &lost, None, None).unwrap()["outcome"].str(), "failed");
    let rounded = with(good(), (bot("heuristic"), (-1.0, 19.0)));
    assert_eq!(site.promote(&second, &good(), Some(&rounded), None).unwrap()["outcome"].str(), "inconclusive");
    assert_eq!(site.champion(), None);
    let page = render(&site.reg);
    assert!(page.contains("No champion has been promoted yet."));
    assert!(page.contains("| `first`, 1,000 iterations | Inconclusive |"));
    assert!(page.contains("| `second`, 1,000 iterations | Failed |"));
    assert!(page.contains("| not evaluated |"));
    assert_eq!(site.promote(&first, &good(), Some(&good()), None).unwrap()["outcome"].str(), "promoted");
    assert_eq!(site.champion().as_deref(), Some("first"));
}

#[test]
fn a_replacement_must_also_beat_the_champion() {
    let mut site = Site::new();
    let (first, second) = (Run::new("first"), Run::new("second"));
    site.promote(&first, &good(), Some(&good()), None).unwrap();
    let unplayed = site.promote(&second, &good(), Some(&good()), None).unwrap_err();
    assert!(unplayed.contains("against the champion, first"), "{unplayed}");
    let (old_checkpoint, old_bundle) = (first.checkpoint_spec(), first.bundle_spec());
    let close = with(good(), (old_checkpoint.clone(), (-2.0, 12.0)));
    assert_eq!(site.promote(&second, &close, Some(&close), None).unwrap()["outcome"].str(), "inconclusive");
    let worse = with(good(), (old_checkpoint.clone(), (-12.0, -2.0)));
    assert_eq!(site.promote(&second, &worse, Some(&worse), None).unwrap()["outcome"].str(), "failed");
    assert_eq!(site.champion().as_deref(), Some("first"));
    // The champion may be met as its checkpoint or as its bundle.
    let better = with(good(), (old_checkpoint, (2.0, 12.0)));
    let served = with(good(), (old_bundle, (1.0, 11.0)));
    let decision = site.promote(&second, &better, Some(&served), None).unwrap();
    assert_eq!((decision["outcome"].str(), decision["incumbent"].str()), ("promoted", "first"));
    let opponents: Vec<&str> =
        decision["evaluations"][0]["checks"].list().iter().map(|c| c["opponent"].str()).collect();
    assert_eq!(opponents, ["heuristic", "calling_station", "incumbent"]);
    assert_eq!(decision["evaluations"][1]["checks"][2]["incumbent"].str(), "first");
    let page = render(&site.reg);
    assert!(page.contains("### Heads-up: `second`") && page.contains("replacing `first`"));
    assert!(!page.contains("### Heads-up: `first`") && page.contains("against `first`, the champion at the time"));
    // The site's extract: the champion alone, its bundle's hashes, and the served results first.
    let extract = site_data(&site.reg, &site.docs()).unwrap();
    let model = &extract["champions"][0];
    assert_eq!((model["name"].str(), model["replaced"].str(), model["seats"].as_i64()), ("second", "first", Some(2)));
    assert_eq!(model["bundle"]["files"], second.bundle["files"]);
    let served = &model["evaluations"][0];
    assert_eq!(served["candidate"].str(), "bundle");
    let rows: Vec<(&str, Py, bool)> =
        served["results"].list().iter().map(|r| (r["opponent"].str(), r["name"].clone(), r["gate"].truthy())).collect();
    assert_eq!(
        rows,
        [("heuristic", Py::Null, true), ("calling_station", Py::Null, true), ("champion", "first".into(), true)]
    );
}

#[test]
fn the_owner_may_put_a_search_level_to_the_gate_on_aivat() {
    let mut site = Site::new();
    let first = Run::new("first");
    site.promote(&first, &good(), Some(&good()), None).unwrap();
    let champion_lbr = site.lbr(first.bundle_spec(), 120.0, 5.0, &[]);
    record_lbr(&mut site.reg, "2026-12-01", &champion_lbr).unwrap();
    let candidate = dict![
        ("spec", "search"),
        ("settings", dict![("iterations", 400), ("floor", Py::Float(0.002))]),
        ("blueprint", first.bundle_spec())
    ];
    let lbr = site.lbr(candidate.clone(), 100.0, 5.0, &[]);
    let docs = site.docs();
    // Even with the blueprint on its plain interval, ahead of it on AIVAT's.
    let even = with(good(), (first.bundle_spec(), (-0.13, 12.3)));
    let plain_only = site.report(candidate.clone(), &even, 2);
    let mut report = plain_only.report.clone();
    let aivat = [(80.9, 72.1, 89.7), (247.3, 236.4, 258.2), (7.05, 1.78, 12.32)];
    let mut rows = report["results"].list().to_vec();
    for (row, (v, lo, hi)) in rows.iter_mut().zip(aivat) {
        row.set("aivat_bb_per_100", Py::Float(v));
        row.set("aivat_ci95_bb_per_100", Py::List(vec![Py::Float(lo), Py::Float(hi)]));
    }
    report.set("results", Py::List(rows));
    site.count += 1;
    let with_aivat = site.write("search", report);
    let level = |report, by| SearchLevel { date: "2026-12-05", report, lbr: Some(&lbr), docs: &docs, aivat_by: by };
    // Only by a settled decision, and only on a report that has AIVAT's intervals.
    let e = record_search_level(&mut site.reg, &level(&with_aivat, Some("the owner"))).unwrap_err();
    assert!(e.contains("settled decision"), "{e}");
    let e = record_search_level(&mut site.reg, &level(&plain_only, Some("D-38"))).unwrap_err();
    assert!(e.contains("no AIVAT result"), "{e}");
    let entry = record_search_level(&mut site.reg, &level(&with_aivat, Some("D-38"))).unwrap();
    assert_eq!(entry["outcome"].str(), "passed");
    assert_eq!((entry["gate"]["interval"].str(), entry["gate"]["by"].str()), ("aivat", "D-38"));
    let blueprint = &entry["results"][2];
    assert_eq!(blueprint["ci95_bb_per_100"], Py::List(vec![Py::Float(-0.13), Py::Float(12.3)]));
    assert_eq!(blueprint["aivat_ci95_bb_per_100"], Py::List(vec![Py::Float(1.78), Py::Float(12.32)]));
    assert_eq!(served_search(&site.reg, "first").map(|e| &e["sha256"]), Some(&entry["sha256"]));
    // The page and the site's extract say which interval the gate read, and by whose decision.
    let page = render(&site.reg);
    assert!(page.contains("(-0.13 to +12.30) against the blueprint alone with plain intervals; the gate read AIVAT's, by the owner's decision (D-38): "), "{page}");
    assert!(page.contains("+7.05 (+1.78 to +12.32) against the blueprint alone"));
    let extract = site_data(&site.reg, &site.docs()).unwrap();
    let gate = &extract["champions"][0]["levels"]["search"]["gate"];
    assert_eq!((gate["interval"].str(), gate["by"].str()), ("aivat", "D-38"));
    assert_eq!(gate["results"][2]["opponent"].str(), "blueprint");
    assert_eq!(gate["results"][2]["ci95"], Py::List(vec![Py::Float(1.78), Py::Float(12.32)]));
}

#[test]
fn the_owner_may_pin_an_earlier_champion_as_served() {
    let mut site = Site::new();
    let (first, second) = (Run::new("first"), Run::new("second"));
    site.promote(&first, &good(), Some(&good()), None).unwrap();
    let better = with(good(), (first.checkpoint_spec(), (2.0, 12.0)));
    let served_better = with(good(), (first.bundle_spec(), (1.0, 11.0)));
    site.promote(&second, &better, Some(&served_better), None).unwrap();
    // Only a promoted model, by a settled decision, with a reason.
    assert!(pin_served(&mut site.reg, "heads-up", Some("third"), "D-38", "2026-12-05", "why").is_err());
    assert!(pin_served(&mut site.reg, "heads-up", Some("first"), "the owner", "2026-12-05", "why").is_err());
    assert!(pin_served(&mut site.reg, "heads-up", Some("first"), "D-38", "2026-12-05", " ").is_err());
    let pin = pin_served(&mut site.reg, "heads-up", Some("first"), "D-38", "2026-12-05", "Search waits.").unwrap();
    assert_eq!((pin["model"].str(), pin["champion"].str()), ("first", "second"));
    // The champion stays the champion; the site serves the pinned model and says why.
    assert_eq!(site.champion().as_deref(), Some("second"));
    assert_eq!(served(&site.reg, "heads-up").unwrap()["name"].str(), "first");
    let extract = site_data(&site.reg, &site.docs()).unwrap();
    let model = &extract["champions"][0];
    assert_eq!(model["name"].str(), "first");
    assert_eq!((model["pinned"]["by"].str(), model["pinned"]["champion"].str()), ("D-38", "second"));
    let page = render(&site.reg);
    assert!(page.contains("### Heads-up: `second`"));
    assert!(
        page.contains("**Served on the site instead:** the heads-up tables play `first`, not the champion `second`")
    );
    // Back to the champion.
    pin_served(&mut site.reg, "heads-up", None, "D-38", "2026-12-06", "Search passed.").unwrap();
    assert_eq!(served(&site.reg, "heads-up").unwrap()["name"].str(), "second");
    let extract = site_data(&site.reg, &site.docs()).unwrap();
    assert!(!extract["champions"][0].contains("pinned"));
    assert!(!render(&site.reg).contains("Served on the site instead"));
}

#[test]
fn it_refuses_inputs_that_do_not_belong_together() {
    let mut site = Site::new();
    let (first, second) = (Run::new("first"), Run::new("second"));
    let report = site.report(first.checkpoint_spec(), &good(), 2);
    let docs = site.docs();
    let attempt = |reg: &mut Py, report: &Published, checkpoint: &Py, served: Option<(&Published, &Py)>| {
        decide(
            reg,
            &Candidate {
                name: "first",
                date: "2026-11-21",
                report,
                checkpoint,
                served,
                note: None,
                lbr: None,
                docs: &docs,
            },
        )
    };
    let mut reg = empty();
    let e = attempt(&mut reg, &report, &second.checkpoint, None).unwrap_err();
    assert!(e.contains("did not evaluate this checkpoint"), "{e}");
    let other = site.report(second.bundle_spec(), &good(), 2);
    let e = attempt(&mut reg, &report, &first.checkpoint, Some((&other, &first.bundle))).unwrap_err();
    assert!(e.contains("did not evaluate this bundle"), "{e}");
    let short = site.report(first.checkpoint_spec(), &[(bot("heuristic"), (1.0, 2.0))], 2);
    let e = attempt(&mut reg, &short, &first.checkpoint, None).unwrap_err();
    assert!(e.contains("has no match against calling_station"), "{e}");
    let four = site.report(first.checkpoint_spec(), &good(), 4);
    let e = attempt(&mut reg, &four, &first.checkpoint, None).unwrap_err();
    assert!(e.contains("no format is defined for 4 seats"), "{e}");
    let outside = site.root.join("elsewhere.json");
    std::fs::write(&outside, "{\"kind\": \"rivermind-evaluation\"}").unwrap();
    let e = Published::evaluation(&outside, &site.registry).unwrap_err();
    assert!(e.contains("must be published beside the registry"), "{e}");
    assert!(reg["decisions"].list().is_empty());

    let close = site.report(first.checkpoint_spec(), &with(good(), (bot("heuristic"), (-1.0, 5.0))), 2);
    attempt(&mut reg, &close, &first.checkpoint, None).unwrap();
    let e = attempt(&mut reg, &close, &first.checkpoint, None).unwrap_err();
    assert!(e.contains("already been recorded"), "{e}");
    let served = site.report(first.bundle_spec(), &good(), 2);
    attempt(&mut reg, &report, &first.checkpoint, Some((&served, &first.bundle))).unwrap();
    let again = site.report(first.checkpoint_spec(), &good(), 2);
    let e = attempt(&mut reg, &again, &first.checkpoint, None).unwrap_err();
    assert!(e.contains("already the heads-up champion, first"), "{e}");
    assert_eq!(reg["decisions"].list().len(), 2);
}

#[test]
fn medium_is_recorded_for_the_champion_it_was_made_from() {
    let mut site = Site::new();
    let (first, second) = (Run::new("first"), Run::new("second"));
    let medium_of = |run: &Run| {
        dict![("spec", "medium"), ("share", Py::Float(0.5)), ("strong", run.bundle_spec()), ("weak", bot("heuristic"))]
    };
    let results = vec![
        (bot("heuristic"), (5.0, 25.0)),
        (bot("calling_station"), (40.0, 80.0)),
        (first.bundle_spec(), (-40.0, -10.0)),
    ];
    let report = site.report(medium_of(&first), &results, 2);
    let e = record_level(&mut site.reg, "2026-11-23", &report).unwrap_err();
    assert!(e.contains("no champion"), "{e}");
    site.promote(&first, &good(), Some(&good()), None).unwrap();
    let entry = record_level(&mut site.reg, "2026-11-23", &report).unwrap();
    assert_eq!((entry["champion"].str(), entry["share"].f()), ("first", 0.5));
    let opponents: Vec<&str> = entry["results"].list().iter().map(|r| r["opponent"].str()).collect();
    assert_eq!(opponents, ["heuristic", "calling_station", "hard"]);
    assert_eq!(entry["results"][2]["ci95_bb_per_100"], Py::List(vec![Py::Float(-40.0), Py::Float(-10.0)]));
    assert!(
        render(&site.reg)
            .contains("- **RiverMind Medium:** each hand played as this served bundle with probability 0.5")
    );
    let extract = site_data(&site.reg, &site.docs()).unwrap();
    let rows: Vec<(&str, Py, bool)> = extract["champions"][0]["levels"]["medium"]["evaluation"]["results"]
        .list()
        .iter()
        .map(|r| (r["opponent"].str(), r["name"].clone(), r["gate"].truthy()))
        .collect();
    assert_eq!(
        rows,
        [("heuristic", Py::Null, false), ("calling_station", Py::Null, false), ("hard", "first".into(), false)]
    );
    let e = record_level(&mut site.reg, "2026-11-23", &report).unwrap_err();
    assert!(e.contains("already been recorded"), "{e}");
    let wrong = site.report(medium_of(&second), &with(results.clone(), (second.bundle_spec(), (1.0, 2.0))), 2);
    assert!(record_level(&mut site.reg, "d", &wrong).unwrap_err().contains("not made from"));
    let plain = site.report(first.bundle_spec(), &good(), 2);
    assert!(record_level(&mut site.reg, "d", &plain).unwrap_err().contains("difficulty level"));
    let unplayed = site.report(medium_of(&first), &good(), 2);
    assert!(record_level(&mut site.reg, "d", &unplayed).unwrap_err().contains("bundle:<first's bundle>"));
    // A new champion has no Medium until its own is recorded.
    let beats = with(good(), (first.checkpoint_spec(), (1.0, 9.0)));
    let served = with(good(), (first.bundle_spec(), (1.0, 9.0)));
    site.promote(&second, &beats, Some(&served), None).unwrap();
    assert!(!site_data(&site.reg, &site.docs()).unwrap()["champions"][0].contains("levels"));
    assert!(!render(&site.reg).contains("**RiverMind Medium:**"));
}

#[test]
fn lbr_is_recorded_against_the_model_it_measured() {
    let mut site = Site::new();
    let first = Run::new("first");
    let unknown = site.lbr(first.bundle_spec(), 120.0, 5.0, &[]);
    assert!(record_lbr(&mut site.reg, "2026-12-01", &unknown).unwrap_err().contains("a model the registry names"));
    site.promote(&first, &good(), Some(&good()), None).unwrap();
    let report = site.lbr(first.bundle_spec(), 120.0, 5.0, &[]);
    let entry = record_lbr(&mut site.reg, "2026-12-01", &report).unwrap();
    assert_eq!((entry["model"].str(), entry["candidate"].str(), entry["seats"].as_i64()), ("first", "bundle", Some(2)));
    assert_eq!(entry["after_decisions"].as_i64(), Some(1));
    assert!(record_lbr(&mut site.reg, "2026-12-01", &report).unwrap_err().contains("already been recorded"));
    let six = site.lbr(first.bundle_spec(), 50.0, 5.0, &[("seats", Py::Int(6))]);
    assert!(record_lbr(&mut site.reg, "2026-12-01", &six).unwrap_err().contains("plays 2"));
    let checkpoint = site.lbr(first.checkpoint_spec(), 110.0, 5.0, &[]);
    record_lbr(&mut site.reg, "2026-12-01", &checkpoint).unwrap();
    let page = render(&site.reg);
    assert!(page.contains("**Exploitability (LBR, served bundle):** at least +120.00 (+115.00 to +125.00)"));
    assert!(page.contains("**Exploitability (LBR, checkpoint):** at least +110.00"));
    assert!(!site_data(&site.reg, &site.docs()).unwrap().dumps().contains("lbr"));
}

#[test]
fn a_replacement_may_not_be_more_exploitable_than_the_champion() {
    let mut site = Site::new();
    let (first, second) = (Run::new("first"), Run::new("second"));
    site.promote(&first, &good(), Some(&good()), None).unwrap();
    let champion_lbr = site.lbr(first.bundle_spec(), 120.0, 5.0, &[]);
    record_lbr(&mut site.reg, "2026-12-01", &champion_lbr).unwrap();
    let beats = with(good(), (first.checkpoint_spec(), (2.0, 12.0)));
    let served = with(good(), (first.bundle_spec(), (1.0, 11.0)));
    let e = site.promote(&second, &beats, Some(&served), None).unwrap_err();
    assert!(e.contains("must be measured the same way"), "{e}");
    let unlike = site.lbr(second.bundle_spec(), 100.0, 5.0, &[("samples", Py::Int(10))]);
    assert!(site.promote(&second, &beats, Some(&served), Some(&unlike)).unwrap_err().contains("samples"));
    let wrong = site.lbr(first.bundle_spec(), 100.0, 5.0, &[]);
    let e = site.promote(&second, &beats, Some(&served), Some(&wrong)).unwrap_err();
    assert!(e.contains("did not measure this run's served bundle"), "{e}");
    assert_eq!(site.reg["decisions"].list().len(), 1);

    let outcome = |value: f64, half: f64, site: &mut Site| {
        let lbr = site.lbr(second.bundle_spec(), value, half, &[]);
        site.promote(&second, &beats, Some(&served), Some(&lbr)).unwrap()
    };
    assert_eq!(outcome(140.0, 5.0, &mut site)["outcome"].str(), "failed");
    assert_eq!(outcome(126.0, 10.0, &mut site)["outcome"].str(), "inconclusive");
    let decision = outcome(124.0, 10.0, &mut site);
    assert_eq!((decision["outcome"].str(), decision["lbr"]["outcome"].str()), ("promoted", "passed"));
    assert_eq!(decision["lbr"]["incumbent"].str(), "first");
    assert_eq!(decision["lbr"]["incumbent_ci95_bb_per_100"], Py::List(vec![Py::Float(115.0), Py::Float(125.0)]));
    let recorded: Vec<(&str, f64)> =
        lbr_entries(&site.reg).iter().map(|e| (e["model"].str(), e["lbr_bb_per_100"].f())).collect();
    assert_eq!(recorded, [("first", 120.0), ("second", 140.0), ("second", 126.0), ("second", 124.0)]);
    let page = render(&site.reg);
    assert!(page.contains("LBR +124.00 (+114.00 to +134.00) against `first`'s +120.00 (+115.00 to +125.00): passed"));
    // A run that misses the rest of the gate is recorded without an LBR report.
    let old = with(good(), (second.checkpoint_spec(), (-9.0, -1.0)));
    let lost = site.promote(&Run::new("third"), &old, None, None).unwrap();
    assert_eq!(lost["outcome"].str(), "failed");
    assert!(!lost.contains("lbr"));
}

#[test]
fn the_owner_may_promote_a_run_that_was_even_with_the_champion() {
    let mut site = Site::new();
    let (first, second) = (Run::new("first"), Run::new("second"));
    site.promote(&first, &good(), Some(&good()), None).unwrap();
    let champion_lbr = site.lbr(first.bundle_spec(), 120.0, 5.0, &[]);
    record_lbr(&mut site.reg, "2026-12-01", &champion_lbr).unwrap();
    let docs = site.docs();
    let over = |reg: &mut Py, by: &str, lbr: Option<&Published>| {
        override_gate(
            reg,
            &Override {
                name: "second",
                by,
                date: "2026-12-01",
                note: "It beats RiverMind Easy and the champion no longer does.",
                lbr,
                waive_lbr: false,
                docs: &docs,
            },
        )
    };
    assert!(over(&mut site.reg, "D-30", None).unwrap_err().contains("no run named second"));
    let worse = with(good(), (first.checkpoint_spec(), (-12.0, -2.0)));
    site.promote(&second, &worse, Some(&worse), None).unwrap();
    assert!(over(&mut site.reg, "D-30", None).unwrap_err().contains("was failed"));
    let loose = with(with(good(), (bot("heuristic"), (-1.0, 9.0))), (first.checkpoint_spec(), (-2.0, 12.0)));
    site.promote(&second, &loose, Some(&loose), None).unwrap();
    assert!(over(&mut site.reg, "D-30", None).unwrap_err().contains("against heuristic"));
    let even = with(good(), (first.checkpoint_spec(), (-2.0, 12.0)));
    let even_served = with(good(), (first.bundle_spec(), (-3.0, 11.0)));
    let earlier = site.promote(&second, &even, Some(&even_served), None).unwrap();
    assert_eq!(earlier["outcome"].str(), "inconclusive");
    for by in ["the owner", "D-", "D-07", "D-3x"] {
        assert!(over(&mut site.reg, by, None).unwrap_err().contains("D-n"), "{by}");
    }
    assert!(over(&mut site.reg, "D-30", None).unwrap_err().contains("must be measured the same way"));
    let exploitable = site.lbr(second.bundle_spec(), 140.0, 5.0, &[]);
    let e = over(&mut site.reg, "D-30", Some(&exploitable)).unwrap_err();
    assert!(e.contains("against the champion's was failed"), "{e}");
    assert_eq!(site.champion().as_deref(), Some("first"));
    // An LBR recorded beforehand is read, not recorded twice.
    let measured = site.lbr(second.bundle_spec(), 118.0, 5.0, &[]);
    record_lbr(&mut site.reg, "2026-12-01", &measured).unwrap();
    let decision = over(&mut site.reg, "D-30", Some(&measured)).unwrap();
    let models: Vec<&str> = lbr_entries(&site.reg).iter().map(|e| e["model"].str()).collect();
    assert_eq!(models, ["first", "second"]);
    assert_eq!(site.champion().as_deref(), Some("second"));
    assert_eq!(decision["override"].dumps(), r#"{"by": "D-30", "gate": "inconclusive", "decided": "2026-11-21"}"#);
    assert_eq!(decision["evaluations"], earlier["evaluations"]);
    assert_eq!(decision["lbr"]["outcome"].str(), "passed");
    let page = render(&site.reg);
    assert!(page.contains(
        "Promoted on 2026-12-01, replacing `first`, by the owner's decision (D-30): the gate found it inconclusive against `first`"
    ));
    assert!(page.contains("| Promoted, replacing `first`, by the owner's decision (D-30) |"));
    let extract = site_data(&site.reg, &site.docs()).unwrap();
    assert_eq!(
        extract["champions"][0]["override"].dumps(),
        r#"{"by": "D-30", "note": "It beats RiverMind Easy and the champion no longer does.", "lbr_waived": false}"#
    );
    assert!(over(&mut site.reg, "D-30", None).unwrap_err().contains("was promoted"));
}

#[test]
fn the_owner_may_waive_the_lbr_rule_too() {
    let mut site = Site::new();
    let (first, second) = (Run::new("first"), Run::new("second"));
    site.promote(&first, &good(), Some(&good()), None).unwrap();
    let even = with(good(), (first.checkpoint_spec(), (-2.0, 12.0)));
    let even_served = with(good(), (first.bundle_spec(), (-3.0, 11.0)));
    site.promote(&second, &even, Some(&even_served), None).unwrap();
    let docs = site.docs();
    let over = |reg: &mut Py, lbr: Option<&Published>, waive_lbr: bool| {
        override_gate(
            reg,
            &Override {
                name: "second",
                by: "D-30",
                date: "2026-12-01",
                note: "The owner chose it.",
                lbr,
                waive_lbr,
                docs: &docs,
            },
        )
    };
    assert!(over(&mut site.reg, None, true).unwrap_err().contains("no LBR rule to waive"));
    let champion_lbr = site.lbr(first.bundle_spec(), 120.0, 5.0, &[]);
    record_lbr(&mut site.reg, "2026-12-01", &champion_lbr).unwrap();
    let worse = site.lbr(second.bundle_spec(), 140.0, 5.0, &[]);
    assert!(over(&mut site.reg, Some(&worse), false).is_err());
    let decision = over(&mut site.reg, Some(&worse), true).unwrap();
    assert!(decision["override"]["lbr_waived"].truthy());
    assert_eq!(decision["lbr"]["outcome"].str(), "failed");
    assert_eq!(site.champion().as_deref(), Some("second"));
    let page = render(&site.reg);
    assert!(page.contains("and the owner waived the LBR rule, which it failed"));
    assert!(page.contains("by the owner's decision (D-30, LBR rule waived)"));
    assert!(site_data(&site.reg, &site.docs()).unwrap()["champions"][0]["override"]["lbr_waived"].truthy());
}

#[test]
fn the_lbr_check() {
    let report = |value: f64, lo: f64, hi: f64, extra: &[(&str, Py)]| {
        let mut settings = dict![("sizes", Py::List(vec!["1/2".into(), "1".into()])), ("samples", 1000)];
        for (k, v) in extra {
            settings.set(k, v.clone());
        }
        dict![
            ("kind", LBR_KIND),
            ("method", dict![("name", "x")]),
            ("game", dict![("blinds", Py::List(vec![Py::Int(50), Py::Int(100)])), ("stack_bb", 100)]),
            ("settings", settings),
            (
                "result",
                dict![
                    ("lbr_bb_per_100", Py::Float(value)),
                    ("ci95_bb_per_100", Py::List(vec![Py::Float(lo), Py::Float(hi)]))
                ]
            ),
        ]
    };
    let incumbent = report(120.0, 110.0, 130.0, &[]);
    let outcome = |r: Py| check(&r, &incumbent).unwrap()["outcome"].str().to_string();
    assert_eq!(outcome(report(129.0, 100.0, 158.0, &[])), "passed");
    assert_eq!(outcome(report(80.0, 70.0, 90.0, &[])), "passed");
    assert_eq!(outcome(report(135.0, 125.0, 145.0, &[])), "inconclusive");
    assert_eq!(outcome(report(150.0, 140.0, 160.0, &[])), "failed");
    assert_eq!(comparable(&report(1.0, 0.0, 2.0, &[("samples", Py::Int(10))]), &incumbent), ["samples"]);
    assert_eq!(comparable(&report(1.0, 0.0, 2.0, &[("seats", Py::Int(6))]), &incumbent), ["seats"]);
    let e = check(&report(1.0, 0.0, 2.0, &[("sizes", Py::List(vec!["1".into()]))]), &incumbent).unwrap_err();
    assert!(e.contains("sizes"), "{e}");
}

#[test]
fn kept_files_are_checked_against_the_registry() {
    let site = Site::new();
    let source = site.root.join("run");
    for part in ["checkpoint", "bundle"] {
        std::fs::create_dir_all(source.join(part)).unwrap();
    }
    std::fs::write(source.join("checkpoint/manifest.json"), "m").unwrap();
    std::fs::write(source.join("checkpoint/strategy.npy"), "s").unwrap();
    std::fs::write(source.join("bundle/manifest.json"), "b").unwrap();
    std::fs::write(source.join("bundle/strategy.u8"), "u").unwrap();
    let sha = |p: &str| sha256_file(&source.join(p)).unwrap();
    let decision = dict![
        ("name", "kept"),
        (
            "checkpoint",
            dict![
                ("manifest_sha256", sha("checkpoint/manifest.json")),
                ("files", dict![("strategy.npy", sha("checkpoint/strategy.npy"))])
            ]
        ),
        ("bundle", dict![("files", dict![("strategy.u8", sha("bundle/strategy.u8"))])]),
    ];
    let store = site.root.join("models");
    let home = keep(&decision, &source.join("checkpoint"), &source.join("bundle"), &store).unwrap();
    assert_eq!(home, store.join("kept"));
    assert!(verify_kept(&decision, &home).is_empty());
    let kept = home.join("bundle/strategy.u8");
    std::fs::remove_file(&kept).unwrap(); // a hard link: replace the file, do not write through to the source
    std::fs::write(&kept, "v").unwrap();
    assert_eq!(verify_kept(&decision, &home), [format!("{} differs from the registry", kept.display())]);
    std::fs::remove_file(home.join("checkpoint/strategy.npy")).unwrap();
    assert_eq!(verify_kept(&decision, &home).len(), 2);
}

/// `describe_checkpoint` and `describe_bundle` of every kept champion give what
/// the registry recorded (Python's description), key for key; a changed file
/// is refused. Needs the kept champions: `RIVERMIND_TEST_MODELS=artifacts/models`.
#[test]
fn describes_each_kept_champion_as_the_registry_recorded_it() {
    let Ok(store) = std::env::var("RIVERMIND_TEST_MODELS") else { return };
    let store = PathBuf::from(store);
    let registry = published_registry();
    let mut seen = 0;
    for decision in registry["decisions"].list().iter().filter(|d| d["outcome"].str() == "promoted") {
        let home = store.join(decision["name"].str());
        if !home.is_dir() {
            continue;
        }
        let (checkpoint, bundle) = (home.join("checkpoint"), home.join("bundle"));
        assert_eq!(
            describe_checkpoint(&checkpoint).unwrap().dumps(),
            decision["checkpoint"].dumps(),
            "{}",
            home.display()
        );
        assert_eq!(
            describe_bundle(&bundle, &checkpoint).unwrap().dumps(),
            decision["bundle"].dumps(),
            "{}",
            home.display()
        );
        seen += 1;
    }
    assert!(seen > 0, "no kept champion in {}", store.display());
    // A changed file is refused: a nine-seat model's, which is small.
    let nine = store.join("9max-o1-e50-s0");
    if nine.is_dir() {
        let site = Site::new();
        for part in ["checkpoint", "bundle"] {
            let to = site.root.join(part);
            std::fs::create_dir_all(&to).unwrap();
            for entry in std::fs::read_dir(nine.join(part)).unwrap() {
                let path = entry.unwrap().path();
                std::fs::copy(&path, to.join(path.file_name().unwrap())).unwrap();
            }
        }
        let (checkpoint, bundle) = (site.root.join("checkpoint"), site.root.join("bundle"));
        describe_bundle(&bundle, &checkpoint).unwrap();
        let other = store.join("9max-o1-s0/checkpoint");
        assert!(describe_bundle(&bundle, &other).unwrap_err().contains("was not exported from"));
        let mut early = std::fs::read(bundle.join("early.u8")).unwrap();
        early[0] ^= 1;
        std::fs::write(bundle.join("early.u8"), &early).unwrap();
        assert!(describe_bundle(&bundle, &checkpoint).unwrap_err().contains("does not match its manifest"));
        let mut sums = std::fs::read(checkpoint.join("strategy.npy")).unwrap();
        let last = sums.len() - 1;
        sums[last] ^= 1;
        std::fs::write(checkpoint.join("strategy.npy"), &sums).unwrap();
        assert!(describe_checkpoint(&checkpoint).unwrap_err().contains("does not match its manifest"));
    }
    // And a heads-up bundle against another checkpoint.
    let (a, b) = (store.join("hu-m1-s0-1024m"), store.join("hu-m1-s0-128m"));
    if a.is_dir() && b.is_dir() {
        let e = describe_bundle(&a.join("bundle"), &b.join("checkpoint")).unwrap_err();
        assert!(e.contains("was not exported from"), "{e}");
    }
}

#[test]
fn a_search_level_is_put_to_the_raised_gate() {
    let mut site = Site::new();
    let (first, second) = (Run::new("first"), Run::new("second"));
    let settings = |iterations: i64| dict![("iterations", iterations), ("floor", Py::Float(0.002))];
    let search_of = |run: &Run, level: &str, iterations: i64| {
        dict![("spec", level), ("settings", settings(iterations)), ("blueprint", run.bundle_spec())]
    };
    let docs = site.docs();
    let against = |blueprint: (f64, f64)| with(good(), (first.bundle_spec(), blueprint));
    let report = site.report(search_of(&first, "search", 400), &against((2.0, 12.0)), 2);
    let lbr = site.lbr(search_of(&first, "search", 400), 100.0, 5.0, &[]);
    let level = |report, lbr| SearchLevel { date: "2026-12-02", report, lbr, docs: &docs, aivat_by: None };
    let e = record_search_level(&mut site.reg, &level(&report, Some(&lbr))).unwrap_err();
    assert!(e.contains("no champion"), "{e}");
    site.promote(&first, &good(), Some(&good()), None).unwrap();
    let e = record_search_level(&mut site.reg, &level(&report, Some(&lbr))).unwrap_err();
    assert!(e.contains("no recorded LBR"), "{e}");
    let champion_lbr = site.lbr(first.bundle_spec(), 120.0, 5.0, &[]);
    record_lbr(&mut site.reg, "2026-12-01", &champion_lbr).unwrap();
    let e = record_search_level(&mut site.reg, &level(&report, None)).unwrap_err();
    assert!(e.contains("measured by LBR"), "{e}");
    let other = site.lbr(search_of(&first, "search", 200), 100.0, 5.0, &[]);
    let e = record_search_level(&mut site.reg, &level(&report, Some(&other))).unwrap_err();
    assert!(e.contains("did not measure the evaluated bot"), "{e}");

    // Even with the blueprint: recorded, inconclusive, and not played.
    let even = site.report(search_of(&first, "search", 400), &against((-2.0, 8.0)), 2);
    let entry = record_search_level(&mut site.reg, &level(&even, Some(&lbr))).unwrap();
    assert_eq!(entry["outcome"].str(), "inconclusive");
    assert_eq!(entry["results"][2]["outcome"].str(), "inconclusive");
    assert_eq!(entry["lbr"]["outcome"].str(), "passed");
    assert!(served_search(&site.reg, "first").is_none());
    assert!(!site_data(&site.reg, &site.docs()).unwrap()["champions"][0].contains("levels"));
    assert!(render(&site.reg).contains("inconclusive at the gate"));

    // More exploitable than the champion: failed, whatever it won.
    let leaky = site.lbr(search_of(&first, "search", 400), 140.0, 4.0, &[]);
    let entry = record_search_level(&mut site.reg, &level(&report, Some(&leaky))).unwrap();
    assert_eq!((entry["outcome"].str(), entry["lbr"]["outcome"].str()), ("failed", "failed"));
    assert!(served_search(&site.reg, "first").is_none());

    // It beats all three and is less exploitable: passed, and the site plays it.
    let good_report = site.report(search_of(&first, "search", 400), &against((2.0, 12.0)), 2);
    let entry = record_search_level(&mut site.reg, &level(&good_report, Some(&lbr))).unwrap();
    assert_eq!(entry["outcome"].str(), "passed");
    let opponents: Vec<&str> = entry["results"].list().iter().map(|r| r["opponent"].str()).collect();
    assert_eq!(opponents, ["heuristic", "calling_station", "hard"]);
    assert_eq!(entry["settings"], settings(400));
    assert_eq!(served_search(&site.reg, "first").map(|e| &e["sha256"]), Some(&entry["sha256"]));
    let page = render(&site.reg);
    assert!(page.contains(
        "+7.00 (+2.00 to +12.00) against the blueprint alone at 100 big blinds, over 1,000 duplicate deals each"
    ));
    assert!(page.contains("LBR +100.00 (+95.00 to +105.00) against `first`'s +120.00 (+115.00 to +125.00): passed"));
    assert!(page.contains("passed the gate; the site plays it as RiverMind Hard"));
    let extract = site_data(&site.reg, &site.docs()).unwrap();
    let search = &extract["champions"][0]["levels"]["search"];
    assert_eq!((search["level"].str(), search["recorded"].str()), ("search", "2026-12-02"));
    assert_eq!(search["settings"], settings(400));
    let rows: Vec<(&str, Py, bool)> = search["evaluation"]["results"]
        .list()
        .iter()
        .map(|r| (r["opponent"].str(), r["name"].clone(), r["gate"].truthy()))
        .collect();
    assert_eq!(
        rows,
        [("heuristic", Py::Null, true), ("calling_station", Py::Null, true), ("blueprint", "first".into(), true)]
    );
    assert_eq!(search["lbr"]["lbr_bb_per_100"].f(), 100.0);
    assert_eq!(search["lbr"]["blueprint_lbr_bb_per_100"].f(), 120.0);
    assert!(!search["lbr"]["report"].str().ends_with(".json"));

    // What does not belong.
    let e = record_search_level(&mut site.reg, &level(&good_report, Some(&lbr))).unwrap_err();
    assert!(e.contains("already been recorded"), "{e}");
    let elsewhere = site.report(search_of(&second, "search", 400), &against((2.0, 12.0)), 2);
    let e = record_search_level(&mut site.reg, &level(&elsewhere, Some(&lbr))).unwrap_err();
    assert!(e.contains("does not play the heads-up champion's served bundle"), "{e}");
    let plain = site.report(first.bundle_spec(), &good(), 2);
    let e = record_search_level(&mut site.reg, &level(&plain, Some(&lbr))).unwrap_err();
    assert!(e.contains("did not evaluate real-time search"), "{e}");
    let six = site.report(search_of(&first, "turn-search", 400), &against((2.0, 12.0)), 6);
    let e = record_search_level(&mut site.reg, &level(&six, Some(&lbr))).unwrap_err();
    assert!(e.contains("heads-up only"), "{e}");
    let unplayed = site.report(search_of(&first, "search", 400), &good(), 2);
    let e = record_search_level(&mut site.reg, &level(&unplayed, Some(&lbr))).unwrap_err();
    assert!(e.contains("bundle:<first's bundle>"), "{e}");

    // A new champion plays no search until its own is recorded.
    let beats = with(good(), (first.checkpoint_spec(), (1.0, 9.0)));
    let served = with(good(), (first.bundle_spec(), (1.0, 9.0)));
    let second_lbr = site.lbr(second.bundle_spec(), 110.0, 5.0, &[]);
    site.promote(&second, &beats, Some(&served), Some(&second_lbr)).unwrap();
    assert!(served_search(&site.reg, "second").is_none());
    assert!(!site_data(&site.reg, &site.docs()).unwrap()["champions"][0].contains("levels"));
}

#[test]
fn search_level_with_value_net_exports_to_site_and_verifies_kept_file() {
    let mut site = Site::new();
    let first = Run::new("first");
    site.promote(&first, &good(), Some(&good()), None).unwrap();
    let bp_lbr = site.lbr(first.bundle_spec(), 120.0, 5.0, &[]);
    record_lbr(&mut site.reg, "2026-12-01", &bp_lbr).unwrap();

    let home = site.root.join("models/first");
    std::fs::create_dir_all(&home).unwrap();
    let vn_file = home.join("value-net.json");
    std::fs::write(&vn_file, "{\"format\":\"rivermind-pbs-river-value-1\"}\n").unwrap();
    let vn_sha = sha256_file(&vn_file).unwrap();

    let value_net = dict![
        ("format", "rivermind-pbs-river-value-1"),
        ("parameters", 231488),
        ("path", "artifacts/pbs/first-net.json"),
        ("sha256", vn_sha.as_str()),
    ];
    let turn_settings = dict![
        ("iterations", 400),
        ("floor", Py::Float(0.002)),
        ("river_sizes", "search-river"),
        (
            "turn",
            dict![
                ("iterations", 100),
                ("rivers_per_iteration", 3),
                ("turn_sizes", "search-turn"),
                ("continuations", 4),
                ("bias", Py::Float(5.0)),
                ("carry", "both"),
            ]
        ),
    ];
    let cand = dict![
        ("spec", "turn-search"),
        ("blueprint", first.bundle_spec()),
        ("settings", turn_settings.clone()),
        ("value_net", value_net),
    ];
    let against = [
        (bot("heuristic"), (50.0, 70.0)),
        (bot("calling_station"), (180.0, 220.0)),
        (first.bundle_spec(), (3.0, 15.0)),
    ];
    let report = site.report(cand.clone(), &against, 2);
    let lbr = site.lbr(cand.clone(), 40.0, 10.0, &[]);
    let docs = site.docs();

    // Value net mismatch between report and LBR must be refused.
    let mut bad_cand = cand.clone();
    bad_cand.set(
        "value_net",
        dict![("format", "rivermind-pbs-river-value-1"), ("parameters", 231488), ("sha256", "other")],
    );
    let bad_lbr = site.lbr(bad_cand, 40.0, 10.0, &[]);
    let err = record_search_level(
        &mut site.reg,
        &SearchLevel { date: "2026-12-08", report: &report, lbr: Some(&bad_lbr), docs: &docs, aivat_by: None },
    )
    .unwrap_err();
    assert!(err.contains("did not measure the evaluated bot"), "{err}");

    let entry = record_search_level(
        &mut site.reg,
        &SearchLevel { date: "2026-12-08", report: &report, lbr: Some(&lbr), docs: &docs, aivat_by: None },
    )
    .unwrap();
    assert_eq!(entry["outcome"].str(), "passed");
    assert_eq!(entry["value_net"]["sha256"].str(), vn_sha);

    let extract = site_data(&site.reg, &docs).unwrap();
    let search = &extract["champions"][0]["levels"]["search"];
    assert_eq!(search["level"].str(), "turn-search");
    assert_eq!(search["value_net"]["file"].str(), "value-net.json");
    assert_eq!(search["value_net"]["format"].str(), "rivermind-pbs-river-value-1");
    assert_eq!(search["value_net"]["parameters"].as_i64(), Some(231488));
    assert_eq!(search["value_net"]["sha256"].str(), vn_sha);
    assert!(render(&site.reg).contains("its turn and river, PBS value net"));

    // verify_kept_search passes when value-net.json matches and fails when tampered or missing.
    let current = champion(&site.reg, "heads-up").unwrap().clone();
    assert!(verify_kept_search(&site.reg, &current, &home).is_empty());
    std::fs::write(&vn_file, "tampered").unwrap();
    let problems = verify_kept_search(&site.reg, &current, &home);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("differs from the registry"));
    std::fs::remove_file(&vn_file).unwrap();
    let problems = verify_kept_search(&site.reg, &current, &home);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("is missing"));
}
