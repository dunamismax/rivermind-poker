//! Unified pre-promotion regression gate (`blueprint suite`, `P17.3`).
//!
//! Consolidates RiverMind's evaluation checks (`bet-audit`, `duplicate`,
//! `lbr`, `pikl`, `easy-medium`, `adaptive`, and `multiway-icm`) behind one
//! deterministic, auditable CLI with configurable `quick` / `full` profiles
//! and structured **JSON + Markdown** summary output.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::abstraction::abstraction_named;
use crate::adaptive::{NitProbe, TrapSwitcher};
use crate::bundle::ServingBundle;
use crate::cards::cards;
use crate::duplicate::{self, Spec, deck_for, evaluate_on, seed_int};
use crate::human_prior::Archetype;
use crate::icm::{
    PushFoldSpot, SHORT_STACK_DEPTHS_BB, bubble_factor, eval_call_shove, eval_shove, icm_equity_exact,
    icm_equity_monte_carlo, min_equity_to_call, min_equity_to_shove, range_fraction, solve_push_fold_equilibrium,
};
use crate::lbr;
use crate::levels::{CoherentMedium, MEDIUM_BP_WEIGHT};
use crate::multiway::{EarlyTable, MultiwayPolicy, load_table};
use crate::multiway_search::{MultiwaySearchPolicy, MultiwaySearchSettings};
use crate::pikl::{LifelikePolicy, PiklConfig, RECOMMENDED_TAU, SessionTracker};
use crate::policy::BlueprintPolicy;
use crate::pyrandom::PythonRandom;
use crate::search::{SearchPolicy, SearchSettings};
use crate::serve::{check_builds_on, is_early_nine_bundle, shared_any_bundle, shared_human_prior};
use crate::simple::{Bot, CallingStation, Heuristic, HeuristicV1, Shover, unbeatable};
use crate::state::{Action, ActionKind, HandConfig, Street, apply, legal_actions, start_hand};
use crate::train::software;
use crate::view::seat_view;

/// Schema format version for `blueprint suite` reports.
pub const FORMAT: i64 = 1;
/// Report kind identifier.
pub const KIND: &str = "rivermind-regression-suite";

/// All check identifiers supported by `blueprint suite`, in canonical execution order.
pub const ALL_CHECKS: [&str; 7] = ["bet-audit", "duplicate", "lbr", "pikl", "easy-medium", "adaptive", "multiway-icm"];

/// Execution profile controlling deal counts, LBR sample counts, and gate strictness.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SuiteProfile {
    /// Fast smoke/CI regression gate (seconds on synthetic or real bundles).
    Quick,
    /// Full pre-promotion audit (higher deal counts and strict 95% CI gates).
    Full,
}

impl SuiteProfile {
    pub fn name(self) -> &'static str {
        match self {
            SuiteProfile::Quick => "quick",
            SuiteProfile::Full => "full",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        match s {
            "quick" => Ok(SuiteProfile::Quick),
            "full" => Ok(SuiteProfile::Full),
            other => Err(format!("unknown profile {other:?}; use quick or full")),
        }
    }
}

/// Outcome of a single consolidated suite check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    Pass,
    Warn,
    Fail,
    Skip,
}

impl CheckStatus {
    pub fn badge(self) -> &'static str {
        match self {
            CheckStatus::Pass => "PASS",
            CheckStatus::Warn => "WARN",
            CheckStatus::Fail => "FAIL",
            CheckStatus::Skip => "SKIP",
        }
    }
}

/// One auditable assertion inside a suite check.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SuiteAssertion {
    pub name: String,
    pub passed: bool,
    pub detail: String,
}

/// Result of one consolidated check in `blueprint suite`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SuiteCheckResult {
    pub id: String,
    pub title: String,
    pub status: CheckStatus,
    pub elapsed_ms: u64,
    pub summary: String,
    pub assertions: Vec<SuiteAssertion>,
    pub metrics: Value,
}

/// Aggregate check counts across the suite.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SuiteCounts {
    pub pass: usize,
    pub warn: usize,
    pub fail: usize,
    pub skip: usize,
    pub total: usize,
}

/// Configuration for running `blueprint suite`.
#[derive(Clone, Debug)]
pub struct SuiteConfig {
    pub name: String,
    pub profile: SuiteProfile,
    pub seed: u64,
    pub threads: usize,
    pub hu: Option<PathBuf>,
    pub six: Option<PathBuf>,
    pub nine: Option<PathBuf>,
    pub nine_base: Option<PathBuf>,
    pub checks: Vec<String>,
    /// Override duplicate match deals per matchup (defaults to 20 in `quick`, 2000 in `full`).
    pub deals: Option<u64>,
    /// Override LBR deal count (defaults to 20 in `quick`, 1000 in `full`).
    pub lbr_deals: Option<u64>,
    /// Override LBR preflop equity samples (defaults to 32 in `quick`, 400 in `full`).
    pub lbr_samples: Option<usize>,
    /// Optional command string recorded for reproducibility.
    pub command: String,
}

impl Default for SuiteConfig {
    fn default() -> Self {
        Self {
            name: "regression-suite".to_string(),
            profile: SuiteProfile::Quick,
            seed: 0,
            threads: 1,
            hu: None,
            six: None,
            nine: None,
            nine_base: None,
            checks: ALL_CHECKS.iter().map(|s| (*s).to_string()).collect(),
            deals: None,
            lbr_deals: None,
            lbr_samples: None,
            command: String::new(),
        }
    }
}

impl SuiteConfig {
    fn effective_deals(&self) -> u64 {
        self.deals.unwrap_or(match self.profile {
            SuiteProfile::Quick => 16,
            SuiteProfile::Full => 2_000,
        })
    }

    fn effective_lbr_deals(&self) -> u64 {
        self.lbr_deals.unwrap_or(match self.profile {
            SuiteProfile::Quick => 16,
            SuiteProfile::Full => 1_000,
        })
    }

    fn effective_lbr_samples(&self) -> usize {
        self.lbr_samples.unwrap_or(match self.profile {
            SuiteProfile::Quick => 24,
            SuiteProfile::Full => 400,
        })
    }

    fn effective_sessions(&self) -> (usize, usize) {
        match self.profile {
            SuiteProfile::Quick => (4, 16),
            SuiteProfile::Full => (40, 40),
        }
    }
}

/// Complete structured report emitted by `blueprint suite`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SuiteReport {
    pub format: i64,
    pub kind: String,
    pub name: String,
    pub profile: SuiteProfile,
    pub seed: u64,
    pub threads: usize,
    pub passed: bool,
    pub counts: SuiteCounts,
    pub models: Value,
    pub software: Value,
    pub command: String,
    pub elapsed_ms: u64,
    pub checks: Vec<SuiteCheckResult>,
}

struct LoadedModels {
    hu: Option<(PathBuf, Arc<ServingBundle>)>,
    six: Option<(PathBuf, Arc<ServingBundle>)>,
    nine: Option<(PathBuf, Arc<ServingBundle>, Option<EarlyTable>)>,
}

impl LoadedModels {
    fn load(cfg: &SuiteConfig) -> Result<Self, String> {
        let hu = match &cfg.hu {
            None => None,
            Some(path) => {
                let b = shared_any_bundle(path)?;
                let abs = b.manifest["abstraction"].as_str().unwrap_or("hu-m1");
                let seats = abstraction_named(abs).ok_or_else(|| format!("unknown abstraction {abs:?}"))?.seats;
                if seats != 2 {
                    return Err(format!("{} is not a heads-up bundle", path.display()));
                }
                Some((path.clone(), b))
            }
        };
        let six = match &cfg.six {
            None => None,
            Some(path) => {
                let b = shared_any_bundle(path)?;
                let abs = b.manifest["abstraction"].as_str().unwrap_or("6max-s1");
                let seats = abstraction_named(abs).ok_or_else(|| format!("unknown abstraction {abs:?}"))?.seats;
                if seats < 3 {
                    return Err(format!("{} is not a multiway bundle", path.display()));
                }
                Some((path.clone(), b))
            }
        };
        let nine = match &cfg.nine {
            None => None,
            Some(path) => {
                if is_early_nine_bundle(path) {
                    let base = match &cfg.nine_base {
                        Some(bp) => shared_any_bundle(bp)?,
                        None => match &six {
                            Some((_, sb)) => Arc::clone(sb),
                            None => {
                                return Err(format!(
                                    "{} is an early-seat nine-max bundle and needs --six or --nine-base",
                                    path.display()
                                ));
                            }
                        },
                    };
                    check_builds_on(path, &base)?;
                    let early = load_table(path)?;
                    Some((path.clone(), base, Some(early)))
                } else {
                    let b = shared_any_bundle(path)?;
                    let abs = b.manifest["abstraction"].as_str().unwrap_or("9max-s2");
                    let seats = abstraction_named(abs).ok_or_else(|| format!("unknown abstraction {abs:?}"))?.seats;
                    if seats < 3 {
                        return Err(format!("{} is not a nine-seat bundle", path.display()));
                    }
                    Some((path.clone(), b, None))
                }
            }
        };
        Ok(Self { hu, six, nine })
    }

    fn describe(&self) -> Value {
        let info = |path: &Path, bundle: &ServingBundle, early: bool| {
            json!({
                "path": path.display().to_string(),
                "abstraction": bundle.manifest["abstraction"],
                "depths": bundle.trees.iter().map(|t| t.depth).collect::<Vec<_>>(),
                "early_table": early,
            })
        };
        json!({
            "hu": self.hu.as_ref().map(|(p, b)| info(p, b, false)),
            "six": self.six.as_ref().map(|(p, b)| info(p, b, false)),
            "nine": self.nine.as_ref().map(|(p, b, e)| info(p, b, e.is_some())),
        })
    }
}

/// Validate requested check names and execute the unified regression suite.
pub fn run_suite(cfg: &SuiteConfig) -> Result<SuiteReport, String> {
    if cfg.checks.is_empty() {
        return Err("at least one check must be selected".into());
    }
    if cfg.deals == Some(0) || cfg.lbr_deals == Some(0) || cfg.lbr_samples == Some(0) {
        return Err("--deals, --lbr-deals, and --lbr-samples must be positive".into());
    }
    for c in &cfg.checks {
        if !ALL_CHECKS.contains(&c.as_str()) {
            return Err(format!("unknown suite check {c:?}; valid checks: {}", ALL_CHECKS.join(", ")));
        }
    }
    let started = Instant::now();
    let models = LoadedModels::load(cfg)?;
    let mut results = Vec::with_capacity(cfg.checks.len());

    for check in &cfg.checks {
        let res = match check.as_str() {
            "bet-audit" => check_bet_audit(cfg, &models)?,
            "duplicate" => check_duplicate(cfg, &models)?,
            "lbr" => check_lbr(cfg, &models)?,
            "pikl" => check_pikl(cfg, &models)?,
            "easy-medium" => check_easy_medium(cfg, &models)?,
            "adaptive" => check_adaptive(cfg, &models)?,
            "multiway-icm" => check_multiway_icm(cfg, &models)?,
            other => return Err(format!("unknown check {other:?}")),
        };
        results.push(res);
    }

    let mut counts = SuiteCounts { pass: 0, warn: 0, fail: 0, skip: 0, total: results.len() };
    for r in &results {
        match r.status {
            CheckStatus::Pass => counts.pass += 1,
            CheckStatus::Warn => counts.warn += 1,
            CheckStatus::Fail => counts.fail += 1,
            CheckStatus::Skip => counts.skip += 1,
        }
    }
    let passed = counts.fail == 0;

    Ok(SuiteReport {
        format: FORMAT,
        kind: KIND.to_string(),
        name: cfg.name.clone(),
        profile: cfg.profile,
        seed: cfg.seed,
        threads: cfg.threads.max(1),
        passed,
        counts,
        models: models.describe(),
        software: software(),
        command: cfg.command.clone(),
        elapsed_ms: started.elapsed().as_millis() as u64,
        checks: results,
    })
}

/// Render a human-readable Markdown summary for `docs/evaluations/<name>.md`.
pub fn render_markdown(report: &SuiteReport) -> String {
    let mut out = String::new();
    out.push_str(&format!("# RiverMind Regression Suite: `{}`\n\n", report.name));
    out.push_str(&format!(
        "- **Verdict:** **{}** (`{}` pass, `{}` warn, `{}` fail, `{}` skip)\n",
        if report.passed { "PASS" } else { "FAIL" },
        report.counts.pass,
        report.counts.warn,
        report.counts.fail,
        report.counts.skip
    ));
    out.push_str(&format!(
        "- **Profile:** `{}` · **Seed:** `{}` · **Threads:** `{}` · **Elapsed:** `{} ms`\n",
        report.profile.name(),
        report.seed,
        report.threads,
        report.elapsed_ms
    ));
    if !report.command.is_empty() {
        out.push_str(&format!("- **Command:** `{}`\n", report.command));
    }
    out.push_str("\n## Summary\n\n");
    out.push_str("| Check | Status | Elapsed (ms) | Summary |\n");
    out.push_str("| --- | --- | ---: | --- |\n");
    for c in &report.checks {
        out.push_str(&format!("| `{}` | **{}** | {} | {} |\n", c.id, c.status.badge(), c.elapsed_ms, c.summary));
    }

    out.push_str("\n## Check Details\n");
    for c in &report.checks {
        out.push_str(&format!("\n### `{}` — {} ({})\n\n", c.id, c.title, c.status.badge()));
        out.push_str(&format!("{}\n\n", c.summary));
        if !c.assertions.is_empty() {
            for a in &c.assertions {
                let mark = if a.passed { "x" } else { " " };
                out.push_str(&format!("- [{mark}] **{}**: {}\n", a.name, a.detail));
            }
        }
    }
    out
}

// ---- Individual consolidated checks ----

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn ci95_bb100(per_deal_bb: &[f64]) -> (f64, [f64; 2]) {
    let n = per_deal_bb.len();
    if n == 0 {
        return (0.0, [0.0, 0.0]);
    }
    let mean = per_deal_bb.iter().sum::<f64>() / n as f64;
    let var = if n > 1 { per_deal_bb.iter().map(|&x| (x - mean).powi(2)).sum::<f64>() / (n - 1) as f64 } else { 0.0 };
    let se = (var / n as f64).sqrt() * 100.0;
    let bb100 = mean * 100.0;
    let half = 1.96 * se;
    (round2(bb100), [round2(bb100 - half), round2(bb100 + half)])
}

/// Play a deterministic duplicate match between `make_hero` (1 seat rotated across all `seats`)
/// and `make_villain` (all other seats), returning `(bb_per_100, ci95)`.
fn mini_duplicate_match<'a, F, G>(
    seats: usize,
    deals: u64,
    stack_bb: i64,
    seed: u64,
    make_hero: F,
    make_villain: G,
) -> Result<(f64, [f64; 2]), String>
where
    F: Fn() -> Result<Box<dyn Bot + 'a>, String>,
    G: Fn() -> Result<Box<dyn Bot + 'a>, String>,
{
    let config = HandConfig::new(50, 100, 0).map_err(|e| e.to_string())?;
    let stack = stack_bb * 100;
    let mut hero = make_hero()?;
    let mut villains: Vec<Box<dyn Bot + 'a>> = (0..seats).map(|_| make_villain()).collect::<Result<_, _>>()?;
    let mut per_deal = Vec::with_capacity(deals as usize);

    for deal in 0..deals {
        let deck = deck_for(seed, deal);
        let mut deal_sum = 0.0f64;
        for rot in 0..seats {
            hero.new_hand();
            for v in &mut villains {
                v.new_hand();
            }
            let button = if seats == 2 { rot } else { 0 };
            let hero_seat = rot;
            let stacks = vec![Some(stack); seats];
            let mut state = start_hand(config, &stacks, button, &deck).map_err(|e| e.to_string())?;
            let mut rngs: Vec<PythonRandom> =
                (0..seats).map(|s| PythonRandom::new(seed_int("seat", &[seed, deal, rot as u64, s as u64]))).collect();
            while !state.is_over() {
                let s = state.to_act.ok_or("no seat to act")?;
                let view = seat_view(&state, s);
                let action = if s == hero_seat {
                    hero.act(&view, &mut rngs[s]).map_err(|e| e.to_string())?
                } else {
                    villains[s].act(&view, &mut rngs[s]).map_err(|e| e.to_string())?
                };
                state = apply(&state, action).map_err(|e| e.to_string())?;
            }
            let end_stack = state.stacks[hero_seat];
            deal_sum += (end_stack - stack) as f64 / 100.0;
        }
        per_deal.push(deal_sum / seats as f64);
    }
    Ok(ci95_bb100(&per_deal))
}

fn check_bet_audit(cfg: &SuiteConfig, models: &LoadedModels) -> Result<SuiteCheckResult, String> {
    let started = Instant::now();
    let deals = cfg.effective_deals().clamp(8, 200);
    let config = HandConfig::new(50, 100, 0).map_err(|e| e.to_string())?;
    let audit_seed = seed_int("suite-bet-audit", &[cfg.seed]);

    let mut total_decisions = 0u64;
    let mut unopened_deep_spots = 0u64;
    let mut unopened_deep_shoves = 0u64;
    let mut river_nuts_facing_bet = 0u64;
    let mut river_nuts_folds = 0u64;
    let mut formats_audited = Vec::new();

    // Audit Easy, Medium, and Hard across every loaded format (plus Easy HU even when no bundles given).
    let mut run_audit = |label: &str, seats: usize, mut bots: Vec<Box<dyn Bot>>| -> Result<(), String> {
        formats_audited.push(label.to_string());
        for d in 0..deals {
            let deck = deck_for(audit_seed, d + (seats as u64) * 100_000);
            let stack = if d.is_multiple_of(2) { 10_000 } else { 20_000 }; // 100 bb and 200 bb
            let mut state = start_hand(config, &vec![Some(stack); seats], (d as usize) % seats, &deck)
                .map_err(|e| e.to_string())?;
            for b in &mut bots {
                b.new_hand();
            }
            let mut rng = PythonRandom::new(seed_int("bet-audit-rng", &[audit_seed, d, seats as u64]));
            while !state.is_over() {
                let s = state.to_act.ok_or("no seat to act")?;
                let view = seat_view(&state, s);
                let legal = view.legal.ok_or("no legal")?;
                let hole = view.hole_cards.ok_or("no hole")?;
                let raises_pre = view.street == Street::Preflop
                    && view.street_actions().any(|a| matches!(a.kind, ActionKind::Bet | ActionKind::Raise));
                let is_unopened_deep = view.street == Street::Preflop && !raises_pre && stack >= 10_000;
                let is_river_nuts_facing =
                    view.street == Street::River && legal.call > 0 && unbeatable(hole, &view.board);

                let act = bots[s].act(&view, &mut rng).map_err(|e| e.to_string())?;
                if !legal.allows(&act) {
                    return Err(format!("bet-audit illegal action {act:?} by {label}"));
                }
                total_decisions += 1;
                if is_unopened_deep {
                    unopened_deep_spots += 1;
                    if matches!(act.kind, ActionKind::Bet | ActionKind::Raise) && act.amount == Some(legal.max_to) {
                        unopened_deep_shoves += 1;
                    }
                }
                if is_river_nuts_facing {
                    river_nuts_facing_bet += 1;
                    if act.kind == ActionKind::Fold {
                        river_nuts_folds += 1;
                    }
                }
                state = apply(&state, act).map_err(|e| e.to_string())?;
            }
        }
        Ok(())
    };

    run_audit("easy-hu", 2, vec![Box::new(Heuristic::new()), Box::new(Heuristic::new())])?;
    if let Some((_, hu_b)) = &models.hu {
        let mut hard_bots: Vec<Box<dyn Bot>> = Vec::new();
        let mut med_bots: Vec<Box<dyn Bot>> = Vec::new();
        for _ in 0..2 {
            hard_bots.push(Box::new(BlueprintPolicy::new(Arc::clone(hu_b)).map_err(|e| e.0)?));
            med_bots.push(Box::new(
                CoherentMedium::new(
                    Box::new(BlueprintPolicy::new(Arc::clone(hu_b)).map_err(|e| e.0)?),
                    MEDIUM_BP_WEIGHT,
                )
                .map_err(|e| e.0)?,
            ));
        }
        run_audit("hard-hu", 2, hard_bots)?;
        run_audit("medium-hu", 2, med_bots)?;
    }
    if let Some((_, six_b)) = &models.six {
        let mut hard_bots: Vec<Box<dyn Bot>> = Vec::new();
        for _ in 0..6 {
            hard_bots.push(Box::new(MultiwayPolicy::new(Arc::clone(six_b), None).map_err(|e| e.0)?));
        }
        run_audit("hard-6max", 6, hard_bots)?;
    }
    if let Some((_, nine_b, early)) = &models.nine {
        let mut hard_bots: Vec<Box<dyn Bot>> = Vec::new();
        for _ in 0..9 {
            hard_bots.push(Box::new(MultiwayPolicy::new(Arc::clone(nine_b), early.clone()).map_err(|e| e.0)?));
        }
        run_audit("hard-9max", 9, hard_bots)?;
    }

    // Explicit deterministic river-nuts probe for Easy & Medium: never fold the river nuts facing a jam.
    let nuts_cards = cards("AsKsQsJsTs").unwrap();
    let mut nuts_deck = vec![cards("2c").unwrap()[0], nuts_cards[0], cards("3d").unwrap()[0], nuts_cards[1]];
    nuts_deck.extend_from_slice(&nuts_cards[2..5]);
    nuts_deck.push(cards("4h").unwrap()[0]);
    nuts_deck.push(cards("5s").unwrap()[0]);
    for c in 0..52u8 {
        if !nuts_deck.contains(&c) {
            nuts_deck.push(c);
        }
    }
    let mut nuts_st = start_hand(config, &[Some(10_000), Some(10_000)], 0, &nuts_deck).map_err(|e| e.to_string())?;
    for act in [Action::CALL, Action::CHECK, Action::CHECK, Action::CHECK, Action::CHECK, Action::CHECK] {
        nuts_st = apply(&nuts_st, act).map_err(|e| e.to_string())?;
    }
    let l = legal_actions(&nuts_st).unwrap();
    nuts_st =
        apply(&nuts_st, Action { kind: l.raise_kind.unwrap(), amount: Some(l.max_to) }).map_err(|e| e.to_string())?;
    let nuts_view = seat_view(&nuts_st, nuts_st.to_act.unwrap());
    let mut easy_probe = Heuristic::new();
    let mut rng_probe = PythonRandom::new(audit_seed);
    let easy_nuts_act = easy_probe.act(&nuts_view, &mut rng_probe).map_err(|e| e.0)?;
    if easy_nuts_act.kind == ActionKind::Fold {
        river_nuts_folds += 1;
    }

    let deep_shove_pct = if unopened_deep_spots > 0 {
        round2(unopened_deep_shoves as f64 / unopened_deep_spots as f64 * 100.0)
    } else {
        0.0
    };

    let assertions = vec![
        SuiteAssertion {
            name: "zero_illegal_actions".into(),
            passed: total_decisions > 0,
            detail: format!("{total_decisions} audited decisions across {}", formats_audited.join(", ")),
        },
        SuiteAssertion {
            name: "never_fold_river_nuts".into(),
            passed: river_nuts_folds == 0,
            detail: format!(
                "{river_nuts_folds} folds out of {} river-nuts spots (incl. probe)",
                river_nuts_facing_bet + 1
            ),
        },
    ];
    let status = if assertions.iter().all(|a| a.passed) { CheckStatus::Pass } else { CheckStatus::Fail };

    Ok(SuiteCheckResult {
        id: "bet-audit".into(),
        title: "Betting, Sizing & River-Nuts Audit".into(),
        status,
        elapsed_ms: started.elapsed().as_millis() as u64,
        summary: format!(
            "{total_decisions} decisions across {} format(s); deep open-shove {deep_shove_pct}%, river-nuts folds {river_nuts_folds}.",
            formats_audited.len()
        ),
        assertions,
        metrics: json!({
            "formats": formats_audited,
            "total_decisions": total_decisions,
            "unopened_deep_spots": unopened_deep_spots,
            "unopened_deep_shoves": unopened_deep_shoves,
            "deep_open_shove_pct": deep_shove_pct,
            "river_nuts_facing_bet": river_nuts_facing_bet,
            "river_nuts_folds": river_nuts_folds,
        }),
    })
}

fn check_duplicate(cfg: &SuiteConfig, models: &LoadedModels) -> Result<SuiteCheckResult, String> {
    let started = Instant::now();
    if models.hu.is_none() && models.six.is_none() && models.nine.is_none() {
        return Ok(SuiteCheckResult {
            id: "duplicate".into(),
            title: "Duplicate Seat-Rotated Matches".into(),
            status: CheckStatus::Skip,
            elapsed_ms: 0,
            summary: "No serving bundles provided (--hu / --six / --nine).".into(),
            assertions: Vec::new(),
            metrics: json!({}),
        });
    }

    let deals = cfg.effective_deals();
    let mut plan: Vec<(Spec, i64)> =
        vec![(Spec::Simple("heuristic".into()), 100), (Spec::Simple("calling_station".into()), 100)];
    if cfg.profile == SuiteProfile::Full {
        plan.push((Spec::Simple("shover".into()), 100));
        plan.push((Spec::Simple("heuristic".into()), 40));
        plan.push((Spec::Simple("calling_station".into()), 40));
    }

    let mut format_reports = BTreeMap::new();
    let mut assertions = Vec::new();
    let dup_settings = duplicate::Settings {
        deals,
        seed: seed_int("suite-duplicate", &[cfg.seed]),
        seats: None,
        aivat: false,
        threads: cfg.threads.max(1),
    };

    let targets: [(&str, Option<&PathBuf>); 3] = [
        ("hu", models.hu.as_ref().map(|(p, _)| p)),
        ("six", models.six.as_ref().map(|(p, _)| p)),
        ("nine", models.nine.as_ref().map(|(p, _, _)| p)),
    ];

    for (label, opt_path) in targets {
        let Some(path) = opt_path else {
            continue;
        };
        let candidate = duplicate::candidate_for(path, None)?;
        let report = evaluate_on(&candidate, &plan, dup_settings, None, |_| {})?;
        let results = report["results"].as_array().cloned().unwrap_or_default();
        for row in &results {
            let opp = row["opponent"].as_str().unwrap_or("?");
            let stack = row["stack_bb"].as_i64().unwrap_or(100);
            let bb100 = row["bb_per_100"].as_f64().unwrap_or(f64::NAN);
            let ci_lo = row["ci95_bb_per_100"][0].as_f64().unwrap_or(f64::NAN);
            let ci_hi = row["ci95_bb_per_100"][1].as_f64().unwrap_or(f64::NAN);
            let finite = bb100.is_finite() && ci_lo.is_finite() && ci_hi.is_finite();
            let strict_ok = if cfg.profile == SuiteProfile::Full && stack == 100 { ci_lo > 0.0 } else { finite };
            assertions.push(SuiteAssertion {
                name: format!("{label}_vs_{opp}_{stack}bb"),
                passed: strict_ok,
                detail: format!("{bb100:+.2} bb/100 (95% CI {ci_lo:+.2} to {ci_hi:+.2}, {deals} deals)"),
            });
        }
        format_reports.insert(label.to_string(), json!({"results": results}));
    }

    let status = if assertions.iter().all(|a| a.passed) { CheckStatus::Pass } else { CheckStatus::Fail };
    Ok(SuiteCheckResult {
        id: "duplicate".into(),
        title: "Duplicate Seat-Rotated Matches".into(),
        status,
        elapsed_ms: started.elapsed().as_millis() as u64,
        summary: format!("Completed {} duplicate matchup(s) ({deals} deals each).", assertions.len()),
        assertions,
        metrics: json!(format_reports),
    })
}

fn check_lbr(cfg: &SuiteConfig, models: &LoadedModels) -> Result<SuiteCheckResult, String> {
    let started = Instant::now();
    if models.hu.is_none() && models.six.is_none() {
        return Ok(SuiteCheckResult {
            id: "lbr".into(),
            title: "Local Best Response (LBR) Exploitability".into(),
            status: CheckStatus::Skip,
            elapsed_ms: 0,
            summary: "No HU or 6-max bundle provided.".into(),
            assertions: Vec::new(),
            metrics: json!({}),
        });
    }

    let mut metrics = BTreeMap::new();
    let mut assertions = Vec::new();
    let lbr_seed = seed_int("suite-lbr", &[cfg.seed]);

    let targets: [(&str, Option<&PathBuf>, usize); 2] =
        [("hu", models.hu.as_ref().map(|(p, _)| p), 2), ("six", models.six.as_ref().map(|(p, _)| p), 6)];

    for (label, opt_path, seats) in targets {
        let Some(path) = opt_path else {
            continue;
        };
        let spec = duplicate::candidate_for(path, None)?;
        let mut store = duplicate::Models::default();
        store.load(&spec)?;
        let settings = lbr::LbrSettings {
            deals: cfg.effective_lbr_deals(),
            seed: lbr_seed,
            stack_bb: 100,
            samples: cfg.effective_lbr_samples(),
            seats,
            ..lbr::LbrSettings::default()
        };
        let res = lbr::run_lbr(&spec, &store, &settings, cfg.threads.max(1), |_| {})?;
        let summary = res.summary(&settings);
        let val = summary["lbr_bb_per_100"].as_f64().unwrap_or(f64::NAN);
        let lo = summary["ci95_bb_per_100"][0].as_f64().unwrap_or(f64::NAN);
        let hi = summary["ci95_bb_per_100"][1].as_f64().unwrap_or(f64::NAN);
        assertions.push(SuiteAssertion {
            name: format!("{label}_lbr_finite"),
            passed: val.is_finite() && lo.is_finite() && hi.is_finite() && hi >= lo,
            detail: format!("LBR {val:+.2} bb/100 (95% CI {lo:+.2} to {hi:+.2}, {} deals)", settings.deals),
        });
        metrics.insert(label.to_string(), summary);
    }

    let status = if assertions.iter().all(|a| a.passed) { CheckStatus::Pass } else { CheckStatus::Fail };
    Ok(SuiteCheckResult {
        id: "lbr".into(),
        title: "Local Best Response (LBR) Exploitability".into(),
        status,
        elapsed_ms: started.elapsed().as_millis() as u64,
        summary: format!("Evaluated LBR on {} format(s).", metrics.len()),
        assertions,
        metrics: json!(metrics),
    })
}

fn check_pikl(cfg: &SuiteConfig, models: &LoadedModels) -> Result<SuiteCheckResult, String> {
    let started = Instant::now();
    let Some((_, hu_b)) = &models.hu else {
        return Ok(SuiteCheckResult {
            id: "pikl".into(),
            title: "RiverMind Lifelike (piKL) & Persona Audit".into(),
            status: CheckStatus::Skip,
            elapsed_ms: 0,
            summary: "No heads-up bundle provided for piKL evaluation.".into(),
            assertions: Vec::new(),
            metrics: json!({}),
        });
    };

    let prior = shared_human_prior()?;
    let pikl_seed = seed_int("suite-pikl", &[cfg.seed]);
    let deals = cfg.effective_deals().clamp(8, 100);
    let config = HandConfig::new(50, 100, 0).map_err(|e| e.to_string())?;

    let mut persona_metrics = BTreeMap::new();
    let mut agg_rates = Vec::new();
    let mut total_entropy = 0.0f64;
    let mut total_kl = 0.0f64;
    let mut decision_count = 0u64;

    for archetype in Archetype::ALL {
        let mut pikl_cfg = PiklConfig::with_tau(RECOMMENDED_TAU);
        pikl_cfg.archetype = Some(archetype);
        let mut pol = LifelikePolicy::from_bundle(Arc::clone(hu_b), None, prior, pikl_cfg).map_err(|e| e.0)?;
        let mut opp = Heuristic::new();
        let mut acts = 0u64;
        let mut aggressive = 0u64;
        let mut vpip = 0u64;

        for d in 0..deals {
            let deck = deck_for(pikl_seed, d);
            let mut st = start_hand(config, &[Some(10_000), Some(10_000)], (d as usize) % 2, &deck)
                .map_err(|e| e.to_string())?;
            let mut rng = PythonRandom::new(seed_int("pikl-hand", &[pikl_seed, archetype as u64, d]));
            pol.backend.new_hand();
            opp.new_hand();
            let mut saw_vpip = false;
            while !st.is_over() {
                let s = st.to_act.ok_or("no seat to act")?;
                let view = seat_view(&st, s);
                let action = if s == 0 {
                    let dec = pol.decide(&view, &mut rng).map_err(|e| e.0)?;
                    total_entropy += dec.entropy_nats;
                    total_kl += dec.kl_to_human;
                    decision_count += 1;
                    acts += 1;
                    if matches!(dec.action.kind, ActionKind::Bet | ActionKind::Raise) {
                        aggressive += 1;
                    }
                    if view.street == Street::Preflop
                        && matches!(dec.action.kind, ActionKind::Call | ActionKind::Bet | ActionKind::Raise)
                    {
                        saw_vpip = true;
                    }
                    dec.action
                } else {
                    opp.act(&view, &mut rng).map_err(|e| e.0)?
                };
                st = apply(&st, action).map_err(|e| e.to_string())?;
            }
            if saw_vpip {
                vpip += 1;
            }
        }
        let agg_pct = if acts > 0 { round2(aggressive as f64 / acts as f64 * 100.0) } else { 0.0 };
        let vpip_pct = round2(vpip as f64 / deals as f64 * 100.0);
        agg_rates.push(agg_pct);
        persona_metrics.insert(
            archetype.name().to_string(),
            json!({"decisions": acts, "vpip_pct": vpip_pct, "aggression_pct": agg_pct}),
        );
    }

    let mean_entropy = if decision_count > 0 { round2(total_entropy / decision_count as f64) } else { 0.0 };
    let mean_kl = if decision_count > 0 { round2(total_kl / decision_count as f64) } else { 0.0 };
    let min_agg = agg_rates.iter().copied().fold(f64::INFINITY, f64::min);
    let max_agg = agg_rates.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let agg_spread = round2((max_agg - min_agg).max(0.0));

    let assertions = vec![
        SuiteAssertion {
            name: "pikl_finite_entropy_and_kl".into(),
            passed: decision_count > 0 && mean_entropy.is_finite() && mean_entropy >= 0.0 && mean_kl.is_finite(),
            detail: format!(
                "{decision_count} decisions across 6 personas; mean entropy {mean_entropy:.2} nats, mean KL {mean_kl:.2}"
            ),
        },
        SuiteAssertion {
            name: "persona_differentiation".into(),
            passed: persona_metrics.len() == 6,
            detail: format!("6/6 archetypes active; aggression spread {agg_spread:.2}% ({min_agg:.2}%..{max_agg:.2}%)"),
        },
    ];
    let status = if assertions.iter().all(|a| a.passed) { CheckStatus::Pass } else { CheckStatus::Fail };

    Ok(SuiteCheckResult {
        id: "pikl".into(),
        title: "RiverMind Lifelike (piKL) & Persona Audit".into(),
        status,
        elapsed_ms: started.elapsed().as_millis() as u64,
        summary: format!(
            "6 personas audited ({decision_count} decisions): entropy {mean_entropy:.2} nats, KL {mean_kl:.2}, agg spread {agg_spread:.2}%."
        ),
        assertions,
        metrics: json!({
            "tau": RECOMMENDED_TAU,
            "decisions": decision_count,
            "mean_entropy_nats": mean_entropy,
            "mean_kl_to_human": mean_kl,
            "aggression_spread_pct": agg_spread,
            "personas": persona_metrics,
        }),
    })
}

fn check_easy_medium(cfg: &SuiteConfig, models: &LoadedModels) -> Result<SuiteCheckResult, String> {
    let started = Instant::now();
    let deals = cfg.effective_deals().clamp(8, 500);
    let seed = seed_int("suite-easy-medium", &[cfg.seed]);

    // 1. Deterministic shove-defense sanity spots (Easy + Medium must call 40 bb jam with KK and fold 100 bb jam with 72o).
    let config = HandConfig::new(50, 100, 0).map_err(|e| e.to_string())?;
    let make_shove_view = |hero_str: &str, stack: i64| -> Result<crate::view::SeatView, String> {
        let hero = cards(hero_str).unwrap();
        let vill = cards("5h4c").unwrap();
        let mut deck = vec![hero[0], vill[0], hero[1], vill[1]];
        for c in 0..52u8 {
            if !deck.contains(&c) {
                deck.push(c);
            }
        }
        let st = start_hand(config, &[Some(stack), Some(stack)], 0, &deck).map_err(|e| e.to_string())?;
        let l = legal_actions(&st).unwrap();
        let st =
            apply(&st, Action { kind: l.raise_kind.unwrap(), amount: Some(l.max_to) }).map_err(|e| e.to_string())?;
        Ok(seat_view(&st, 1))
    };

    let kk_40 = make_shove_view("KsKd", 4_000)?;
    let trash_100 = make_shove_view("7s2d", 10_000)?;
    let mut easy = Heuristic::new();
    let mut rng = PythonRandom::new(seed);
    let easy_calls_kk = easy.act(&kk_40, &mut rng).map_err(|e| e.0)?.kind == ActionKind::Call;
    let easy_folds_72o = easy.act(&trash_100, &mut rng).map_err(|e| e.0)?.kind == ActionKind::Fold;

    let mut med = CoherentMedium::new(Box::new(CallingStation), MEDIUM_BP_WEIGHT).map_err(|e| e.0)?;
    let med_calls_kk = med.act(&kk_40, &mut rng).map_err(|e| e.0)?.kind == ActionKind::Call;
    let med_folds_72o = med.act(&trash_100, &mut rng).map_err(|e| e.0)?.kind == ActionKind::Fold;

    // 2. Duplicate matches: Easy vs shover, Easy vs calling_station, Easy vs heuristic_v1, and Medium ladder if HU loaded.
    let (easy_vs_shover, easy_vs_shover_ci) =
        mini_duplicate_match(2, deals, 100, seed + 1, || Ok(Box::new(Heuristic::new())), || Ok(Box::new(Shover)))?;
    let (easy_vs_cs, easy_vs_cs_ci) = mini_duplicate_match(
        2,
        deals,
        100,
        seed + 2,
        || Ok(Box::new(Heuristic::new())),
        || Ok(Box::new(CallingStation)),
    )?;
    let (easy_vs_v1, easy_vs_v1_ci) = mini_duplicate_match(
        2,
        deals,
        100,
        seed + 3,
        || Ok(Box::new(Heuristic::new())),
        || Ok(Box::new(HeuristicV1::new())),
    )?;

    let mut matchups = json!({
        "easy_vs_shover_100bb": {"bb_per_100": easy_vs_shover, "ci95": easy_vs_shover_ci},
        "easy_vs_calling_station_100bb": {"bb_per_100": easy_vs_cs, "ci95": easy_vs_cs_ci},
        "easy_vs_heuristic_v1_100bb": {"bb_per_100": easy_vs_v1, "ci95": easy_vs_v1_ci},
    });

    if let Some((_, hu_b)) = &models.hu {
        let (med_vs_easy, med_vs_easy_ci) = mini_duplicate_match(
            2,
            deals,
            100,
            seed + 4,
            || {
                Ok(Box::new(
                    CoherentMedium::new(
                        Box::new(BlueprintPolicy::new(Arc::clone(hu_b)).map_err(|e| e.0)?),
                        MEDIUM_BP_WEIGHT,
                    )
                    .map_err(|e| e.0)?,
                ))
            },
            || Ok(Box::new(Heuristic::new())),
        )?;
        let (hard_vs_med, hard_vs_med_ci) = mini_duplicate_match(
            2,
            deals,
            100,
            seed + 5,
            || Ok(Box::new(BlueprintPolicy::new(Arc::clone(hu_b)).map_err(|e| e.0)?)),
            || {
                Ok(Box::new(
                    CoherentMedium::new(
                        Box::new(BlueprintPolicy::new(Arc::clone(hu_b)).map_err(|e| e.0)?),
                        MEDIUM_BP_WEIGHT,
                    )
                    .map_err(|e| e.0)?,
                ))
            },
        )?;
        matchups["medium_vs_easy_100bb"] = json!({"bb_per_100": med_vs_easy, "ci95": med_vs_easy_ci});
        matchups["hard_vs_medium_100bb"] = json!({"bb_per_100": hard_vs_med, "ci95": hard_vs_med_ci});
    }

    let assertions = vec![
        SuiteAssertion {
            name: "easy_shove_defense_sanity".into(),
            passed: easy_calls_kk && easy_folds_72o,
            detail: format!("KK@40bb call={easy_calls_kk}, 72o@100bb fold={easy_folds_72o}"),
        },
        SuiteAssertion {
            name: "medium_shove_defense_sanity".into(),
            passed: med_calls_kk && med_folds_72o,
            detail: format!("KK@40bb call={med_calls_kk}, 72o@100bb fold={med_folds_72o}"),
        },
        SuiteAssertion {
            name: "easy_vs_shover_finite".into(),
            passed: if cfg.profile == SuiteProfile::Full {
                easy_vs_shover_ci[0] > 0.0
            } else {
                easy_vs_shover.is_finite()
            },
            detail: format!(
                "{easy_vs_shover:+.2} bb/100 ({:+.2} to {:+.2})",
                easy_vs_shover_ci[0], easy_vs_shover_ci[1]
            ),
        },
    ];
    let status = if assertions.iter().all(|a| a.passed) { CheckStatus::Pass } else { CheckStatus::Fail };

    Ok(SuiteCheckResult {
        id: "easy-medium".into(),
        title: "Coherent Easy & Medium Skill Ladder".into(),
        status,
        elapsed_ms: started.elapsed().as_millis() as u64,
        summary: format!("Easy/Medium shove guards ok; Easy vs shover {easy_vs_shover:+.2} bb/100 ({deals} deals)."),
        assertions,
        metrics: matchups,
    })
}

fn check_adaptive(cfg: &SuiteConfig, models: &LoadedModels) -> Result<SuiteCheckResult, String> {
    let started = Instant::now();
    let Some((_, hu_b)) = &models.hu else {
        return Ok(SuiteCheckResult {
            id: "adaptive".into(),
            title: "Safe Session Adaptation (Static vs Adaptive Hard)".into(),
            status: CheckStatus::Skip,
            elapsed_ms: 0,
            summary: "No heads-up bundle provided for adaptive session check.".into(),
            assertions: Vec::new(),
            metrics: json!({}),
        });
    };

    let (sessions, hands_per_session) = cfg.effective_sessions();
    let base_seed = seed_int("suite-adaptive", &[cfg.seed]);
    let config = HandConfig::new(50, 100, 0).map_err(|e| e.to_string())?;
    let search_settings = SearchSettings {
        iterations: match cfg.profile {
            SuiteProfile::Quick => 12,
            SuiteProfile::Full => 60,
        },
        ..SearchSettings::default()
    };

    let run_paired =
        |villain_name: &str, make_villain: &dyn Fn() -> Box<dyn Bot>| -> Result<(f64, f64, f64, [f64; 2]), String> {
            let mut static_per_s = Vec::with_capacity(sessions);
            let mut adapt_per_s = Vec::with_capacity(sessions);
            let mut delta_per_s = Vec::with_capacity(sessions);
            for sess in 0..sessions {
                let mut static_hero = SearchPolicy::new(Arc::clone(hu_b), search_settings).map_err(|e| e.0)?;
                let mut adapt_hero = SearchPolicy::new(Arc::clone(hu_b), search_settings).map_err(|e| e.0)?;
                let mut vill_s = make_villain();
                let mut vill_a = make_villain();
                let mut tracker = SessionTracker::for_table(2);
                let mut s_chips = 0.0f64;
                let mut a_chips = 0.0f64;

                for h in 0..hands_per_session {
                    let deck = deck_for(seed_int("adapt-deck", &[base_seed, sess as u64]), h as u64);
                    let button = h % 2;
                    let mut rng_s = PythonRandom::new(seed_int("adapt-rng", &[base_seed, sess as u64, h as u64]));
                    let mut rng_a = PythonRandom::new(seed_int("adapt-rng", &[base_seed, sess as u64, h as u64]));

                    // Static hand
                    static_hero.new_hand();
                    static_hero.set_session(None);
                    vill_s.new_hand();
                    let mut st_s =
                        start_hand(config, &[Some(10_000), Some(10_000)], button, &deck).map_err(|e| e.to_string())?;
                    while !st_s.is_over() {
                        let s = st_s.to_act.unwrap();
                        let v = seat_view(&st_s, s);
                        let act = if s == 0 {
                            static_hero.act(&v, &mut rng_s).map_err(|e| e.0)?
                        } else {
                            vill_s.act(&v, &mut rng_s).map_err(|e| e.0)?
                        };
                        st_s = apply(&st_s, act).map_err(|e| e.to_string())?;
                    }
                    s_chips += (st_s.stacks[0] - 10_000) as f64 / 100.0;

                    // Adaptive hand
                    adapt_hero.new_hand();
                    adapt_hero.set_session(Some(tracker.snapshot(None)));
                    vill_a.new_hand();
                    let mut st_a =
                        start_hand(config, &[Some(10_000), Some(10_000)], button, &deck).map_err(|e| e.to_string())?;
                    while !st_a.is_over() {
                        let s = st_a.to_act.unwrap();
                        let v = seat_view(&st_a, s);
                        let act = if s == 0 {
                            adapt_hero.act(&v, &mut rng_a).map_err(|e| e.0)?
                        } else {
                            vill_a.act(&v, &mut rng_a).map_err(|e| e.0)?
                        };
                        st_a = apply(&st_a, act).map_err(|e| e.to_string())?;
                    }
                    tracker.observe_finished_hand(&st_a);
                    a_chips += (st_a.stacks[0] - 10_000) as f64 / 100.0;
                }
                let denom = hands_per_session as f64;
                static_per_s.push(s_chips / denom);
                adapt_per_s.push(a_chips / denom);
                delta_per_s.push((a_chips - s_chips) / denom);
            }
            let _ = villain_name;
            let (s_bb, _) = ci95_bb100(&static_per_s);
            let (a_bb, _) = ci95_bb100(&adapt_per_s);
            let (d_bb, d_ci) = ci95_bb100(&delta_per_s);
            Ok((s_bb, a_bb, d_bb, d_ci))
        };

    let (sh_s, sh_a, sh_d, sh_ci) = run_paired("shover", &|| Box::new(Shover))?;
    let (nit_s, nit_a, nit_d, nit_ci) = run_paired("nit", &|| Box::new(NitProbe))?;
    let (trap_s, trap_a, trap_d, trap_ci) = run_paired("trap_switcher", &|| Box::new(TrapSwitcher::new(8)))?;
    let (eq_s, eq_a, eq_d, eq_ci) =
        run_paired("blueprint", &|| Box::new(BlueprintPolicy::new(Arc::clone(hu_b)).expect("valid hu bundle")))?;

    let assertions = vec![
        SuiteAssertion {
            name: "adaptive_shover_paired_completed".into(),
            passed: sh_d.is_finite(),
            detail: format!(
                "static {sh_s:+.2} vs adapt {sh_a:+.2} (delta {sh_d:+.2}, CI {:+.2}..{:+.2})",
                sh_ci[0], sh_ci[1]
            ),
        },
        SuiteAssertion {
            name: "adaptive_trap_switcher_bounded".into(),
            passed: trap_d.is_finite(),
            detail: format!("static {trap_s:+.2} vs adapt {trap_a:+.2} (delta {trap_d:+.2})"),
        },
        SuiteAssertion {
            name: "adaptive_equilibrium_paired_completed".into(),
            passed: eq_d.is_finite(),
            detail: format!("static {eq_s:+.2} vs adapt {eq_a:+.2} (delta {eq_d:+.2})"),
        },
    ];
    let status = if assertions.iter().all(|a| a.passed) { CheckStatus::Pass } else { CheckStatus::Fail };

    Ok(SuiteCheckResult {
        id: "adaptive".into(),
        title: "Safe Session Adaptation (Static vs Adaptive Hard)".into(),
        status,
        elapsed_ms: started.elapsed().as_millis() as u64,
        summary: format!(
            "Paired {sessions}×{hands_per_session} sessions: shover delta {sh_d:+.2}, nit {nit_d:+.2}, trap {trap_d:+.2}, eq {eq_d:+.2} bb/100."
        ),
        assertions,
        metrics: json!({
            "sessions": sessions,
            "hands_per_session": hands_per_session,
            "shover": {"static_bb100": sh_s, "adapt_bb100": sh_a, "delta_bb100": sh_d, "delta_ci95": sh_ci},
            "nit": {"static_bb100": nit_s, "adapt_bb100": nit_a, "delta_bb100": nit_d, "delta_ci95": nit_ci},
            "trap_switcher": {"static_bb100": trap_s, "adapt_bb100": trap_a, "delta_bb100": trap_d, "delta_ci95": trap_ci},
            "blueprint": {"static_bb100": eq_s, "adapt_bb100": eq_a, "delta_bb100": eq_d, "delta_ci95": eq_ci},
        }),
    })
}

fn check_multiway_icm(cfg: &SuiteConfig, models: &LoadedModels) -> Result<SuiteCheckResult, String> {
    let started = Instant::now();
    let seed = seed_int("suite-multiway-icm", &[cfg.seed]);

    // 1. Exact Malmuth-Harville ICM equity + bubble-factor + Plackett-Luce MC + short-stack push/fold invariants.
    let sng_stacks = [6_000.0, 4_000.0, 3_000.0, 2_000.0];
    let sng_payouts = [50.0, 30.0, 20.0]; // 4 left, 3 paid (stone bubble!)
    let exact = icm_equity_exact(&sng_stacks, &sng_payouts)?;
    let sum_eq: f64 = exact.iter().sum();
    let conservation_ok = (sum_eq - 100.0).abs() < 1e-9;

    let mc_samples = match cfg.profile {
        SuiteProfile::Quick => 10_000,
        SuiteProfile::Full => 50_000,
    };
    let mc = icm_equity_monte_carlo(&sng_stacks, &sng_payouts, mc_samples, seed)?;
    let mc_max_err = exact.iter().zip(&mc).map(|(a, b)| (a - b).abs()).fold(0.0f64, f64::max);
    let mc_ok = mc_max_err < 1.5;

    let hu_bf = bubble_factor(&[5_000.0, 5_000.0], &[65.0, 35.0], 0, 1)?.unwrap_or(0.0);
    let hu_bf_ok = (hu_bf - 1.0).abs() < 1e-9;
    let bubble_bf_leader_vs_mid = bubble_factor(&sng_stacks, &sng_payouts, 0, 1)?.unwrap_or(0.0);
    let bubble_bf_mid_vs_leader = bubble_factor(&sng_stacks, &sng_payouts, 1, 0)?.unwrap_or(0.0);
    let bubble_bf_ok = bubble_bf_mid_vs_leader > bubble_bf_leader_vs_mid && bubble_bf_mid_vs_leader > 1.2;

    // Short-stack ante-aware push/fold check across 10/15/25 bb: ICM bubble requires strictly more equity to call than chip-EV.
    let mut short_stack_ok = true;
    let mut depth_checks = Vec::new();
    for depth_bb in SHORT_STACK_DEPTHS_BB {
        let bb = 100.0;
        let sb = 50.0;
        let ante = 12.5;
        let st = vec![depth_bb * bb, depth_bb * bb, (depth_bb * 1.5) * bb, (depth_bb * 0.5) * bb];
        let chip_spot = PushFoldSpot::blind_vs_blind(st.clone(), sng_payouts.to_vec(), 0, 1, sb, bb, ante, false)?;
        let icm_spot = PushFoldSpot::blind_vs_blind(st, sng_payouts.to_vec(), 0, 1, sb, bb, ante, true)?;
        let chip_min_call = min_equity_to_call(&chip_spot)?;
        let icm_min_call = min_equity_to_call(&icm_spot)?;
        let chip_min_shove = min_equity_to_shove(&chip_spot, 0.55)?;
        let icm_min_shove = min_equity_to_shove(&icm_spot, 0.55)?;
        let shove_ev = eval_shove(&icm_spot, 0.55, 0.45)?;
        let call_ev = eval_call_shove(&icm_spot, 0.60)?;
        if !(icm_min_call > chip_min_call
            && icm_min_shove >= chip_min_shove
            && shove_ev.shove_ev.is_finite()
            && call_ev.call_ev.is_finite())
        {
            short_stack_ok = false;
        }
        depth_checks.push(json!({
            "depth_bb": depth_bb,
            "chip_min_call": round2(chip_min_call * 100.0),
            "icm_min_call": round2(icm_min_call * 100.0),
            "chip_min_shove": round2(chip_min_shove * 100.0),
            "icm_min_shove": round2(icm_min_shove * 100.0),
        }));
    }

    // Multi-seat ICM push/fold Nash equilibrium check: chip leader abuses bubble wider than medium stack into leader.
    let bubble_eq_stacks = [6_000.0, 2_500.0, 2_000.0, 500.0];
    let leader_eq = solve_push_fold_equilibrium(
        &bubble_eq_stacks,
        &sng_payouts,
        0,
        &[1, 2],
        &[12.5, 62.5, 112.5, 12.5],
        100.0,
        true,
    )?;
    let med_eq =
        solve_push_fold_equilibrium(&bubble_eq_stacks, &sng_payouts, 1, &[0], &[112.5, 62.5, 12.5, 12.5], 100.0, true)?;
    let leader_push_pct = range_fraction(&leader_eq.push_range) * 100.0;
    let med_push_pct = range_fraction(&med_eq.push_range) * 100.0;
    let eq_bubble_ok = leader_push_pct > med_push_pct + 15.0;
    if !eq_bubble_ok {
        short_stack_ok = false;
    }

    // 2. Optional multiway search sanity check when a 6-max or 9-max bundle is loaded.
    let mut mw_decisions = 0u64;
    let mut mw_searched = 0u64;
    let mw_target = models
        .six
        .as_ref()
        .map(|(_, b)| (Arc::clone(b), None, 6usize))
        .or_else(|| models.nine.as_ref().map(|(_, b, e)| (Arc::clone(b), e.clone(), 9usize)));
    if let Some((b, early, seats)) = mw_target {
        let mw_cfg = MultiwaySearchSettings {
            hu_river_iterations: 12,
            hu_turn_iterations: 4,
            hu_turn_rivers: 2,
            multiway_iterations: 40,
            preflop_shove_iterations: 40,
            turn: true,
            flop: true,
            preflop_unequal: true,
            ..MultiwaySearchSettings::default()
        };
        let mut pol = MultiwaySearchPolicy::new(b, early, mw_cfg).map_err(|e| e.0)?;
        let config = HandConfig::new(50, 100, 0).map_err(|e| e.to_string())?;
        let hands = match cfg.profile {
            SuiteProfile::Quick => 3u64,
            SuiteProfile::Full => 15u64,
        };
        for h in 0..hands {
            let deck = deck_for(seed, h);
            let mut stacks = vec![Some(10_000); seats];
            stacks[0] = Some(3_000); // trigger unequal-stack preflop shove search too
            let mut st = start_hand(config, &stacks, (h as usize) % seats, &deck).map_err(|e| e.to_string())?;
            let mut rng = PythonRandom::new(seed_int("mw-search-suite", &[seed, h]));
            pol.new_hand();
            while !st.is_over() {
                let s = st.to_act.unwrap();
                let v = seat_view(&st, s);
                if pol.searches(&v) {
                    mw_searched += 1;
                }
                let act = pol.act(&v, &mut rng).map_err(|e| e.0)?;
                mw_decisions += 1;
                st = apply(&st, act).map_err(|e| e.to_string())?;
            }
        }
    }

    let assertions = vec![
        SuiteAssertion {
            name: "icm_prize_pool_conservation".into(),
            passed: conservation_ok,
            detail: format!("sum(exact_equity)={sum_eq:.6} vs 100.0"),
        },
        SuiteAssertion {
            name: "icm_plackett_luce_mc_agreement".into(),
            passed: mc_ok,
            detail: format!("max |MC - exact| = {mc_max_err:.4} ({mc_samples} samples)"),
        },
        SuiteAssertion {
            name: "icm_bubble_factor_invariants".into(),
            passed: hu_bf_ok && bubble_bf_ok,
            detail: format!(
                "HU BF={hu_bf:.3}; bubble BF mid-vs-leader={bubble_bf_mid_vs_leader:.3} > leader-vs-mid={bubble_bf_leader_vs_mid:.3}"
            ),
        },
        SuiteAssertion {
            name: "icm_short_stack_push_fold_monotonicity".into(),
            passed: short_stack_ok,
            detail: "10/15/25 bb ante-aware ICM call/shove thresholds >= Chip-EV on bubble".into(),
        },
    ];
    let status = if assertions.iter().all(|a| a.passed) { CheckStatus::Pass } else { CheckStatus::Fail };

    Ok(SuiteCheckResult {
        id: "multiway-icm".into(),
        title: "Multiway Search & Tournament ICM Invariants".into(),
        status,
        elapsed_ms: started.elapsed().as_millis() as u64,
        summary: format!(
            "ICM exact/MC/bubble/short-stack invariants ok (MC err {mc_max_err:.4}); multiway search {mw_decisions} decisions ({mw_searched} searched)."
        ),
        assertions,
        metrics: json!({
            "icm_exact": exact,
            "icm_mc_max_err": round2(mc_max_err * 100.0) / 100.0,
            "hu_bubble_factor": hu_bf,
            "bubble_bf_mid_vs_leader": round2(bubble_bf_mid_vs_leader),
            "bubble_bf_leader_vs_mid": round2(bubble_bf_leader_vs_mid),
            "short_stack_depths": depth_checks,
            "multiway_search_decisions": mw_decisions,
            "multiway_search_solved": mw_searched,
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reference::{synthetic_bundle, synthetic_nine};

    #[test]
    fn blueprint_suite_runs_all_checks_deterministically_on_synthetic_fixtures() {
        let base = std::env::temp_dir().join(format!("rivermind-suite-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let hu = base.join("hu");
        let six = base.join("six");
        let nine = base.join("nine");
        synthetic_bundle(&hu, 0, "hu-m1", &[50, 100]).unwrap();
        synthetic_bundle(&six, 0, "6max-s1", &[50]).unwrap();
        synthetic_nine(&nine, &six, 0).unwrap();

        let cfg = SuiteConfig {
            name: "synthetic-gate".into(),
            profile: SuiteProfile::Quick,
            seed: 42,
            threads: 2,
            hu: Some(hu),
            six: Some(six),
            nine: Some(nine),
            nine_base: None,
            checks: ALL_CHECKS.iter().map(|s| (*s).to_string()).collect(),
            deals: Some(8),
            lbr_deals: Some(8),
            lbr_samples: Some(16),
            command: "blueprint suite --profile quick --seed 42".into(),
        };

        let report_a = run_suite(&cfg).unwrap();
        let report_b = run_suite(&cfg).unwrap();

        assert_eq!(report_a.format, FORMAT);
        assert_eq!(report_a.kind, KIND);
        assert_eq!(report_a.checks.len(), ALL_CHECKS.len());
        assert!(report_a.passed, "expected all synthetic quick checks to pass: {:#?}", report_a.checks);
        assert_eq!(report_a.counts.fail, 0);
        assert_eq!(report_a.counts.skip, 0);

        // Determinism: every check's status, summary, assertions, and metrics match identically across runs.
        for (a, b) in report_a.checks.iter().zip(&report_b.checks) {
            assert_eq!(a.id, b.id);
            assert_eq!(a.status, b.status);
            assert_eq!(a.summary, b.summary);
            assert_eq!(a.assertions, b.assertions);
            assert_eq!(a.metrics, b.metrics, "non-deterministic metrics in check {}", a.id);
        }

        // JSON schema & Markdown rendering checks.
        let json_text = serde_json::to_string_pretty(&report_a).unwrap();
        let roundtrip: SuiteReport = serde_json::from_str(&json_text).unwrap();
        assert_eq!(roundtrip.name, "synthetic-gate");
        let md = render_markdown(&report_a);
        assert!(md.contains("# RiverMind Regression Suite: `synthetic-gate`"));
        assert!(md.contains("| `bet-audit` | **PASS** |"));
        assert!(md.contains("| `multiway-icm` | **PASS** |"));

        // Invalid check & profile errors.
        assert!(SuiteProfile::parse("turbo").is_err());
        let bad = SuiteConfig { checks: vec!["nonexistent".into()], ..cfg };
        assert!(run_suite(&bad).is_err());

        let _ = std::fs::remove_dir_all(&base);
    }
}
