//! CLI for Phase 10 (`P10.1`) PHH corpus ingestion, macro profile analysis,
//! behavioral prior (`pi_human`) & archetype training, and held-out validation
//! against CFR blueprints.
//!
//! Subcommands:
//! - `human-prior profile <paths...> [--out <json>] [--max-hands N] [--threads T]`
//! - `human-prior train --full-info <path> [--macro-pool <path>] --out <dir> [options]`

use std::collections::{BTreeMap, HashMap};
use std::env;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Instant;

use serde::Serialize;

use rivermind_core::bundle::ServingBundle;
use rivermind_core::human_prior::{
    Archetype, ArchetypeClusters, CorpusProfileReport, CorpusProfiler, EvalMetrics, HumanAction, HumanPriorModel,
    POSTFLOP_POT_LABELS, PREFLOP_3BET_LABELS, PREFLOP_OPEN_LABELS, PlayerStatAccum, PriorExample, TrainConfig,
    classify_action, cluster_players, evaluate_bot_baseline, evaluate_model, evaluate_uniform_baseline,
    extract_features, is_held_out_player, legal_mask,
};
use rivermind_core::multiway::MultiwayPolicy;
use rivermind_core::phh::{
    CardSource, PhhDecision, SeatFormat, SkipReason, collect_phh_files, replay_hand, stream_phh_file,
};
use rivermind_core::simple::Heuristic;

const DEFAULT_EXCLUDED: [&str; 1] = ["Pluribus"];

#[derive(Default)]
struct IngestCounts {
    raw_hands: u64,
    replayed_hands: u64,
    skipped_non_nlh: u64,
    skipped_other: u64,
}

impl IngestCounts {
    fn merge(&mut self, other: &Self) {
        self.raw_hands += other.raw_hands;
        self.replayed_hands += other.replayed_hands;
        self.skipped_non_nlh += other.skipped_non_nlh;
        self.skipped_other += other.skipped_other;
    }
}

#[derive(Serialize)]
struct TrainSummaryReport {
    full_info_path: String,
    macro_pool_path: Option<String>,
    full_info_hands: u64,
    macro_pool_hands: u64,
    train_players_clustered: usize,
    train_examples_full_info: usize,
    train_examples_public_pool: usize,
    held_out_full_info_decisions: usize,
    held_out_public_pool_decisions: usize,
    held_out_players_full_info: Vec<String>,
    archetype_clusters: ArchetypeClusters,
    full_info_evaluations: Vec<EvalMetrics>,
    public_pool_evaluations: Vec<EvalMetrics>,
    archetype_action_profiles: BTreeMap<String, Vec<f64>>,
    corpus_profile: CorpusProfileReport,
}

fn usage() -> ! {
    eprintln!(
        "Usage:\n  \
         human-prior profile <paths...> [--out <json>] [--max-hands N] [--threads T]\n  \
         human-prior train --full-info <path> [--macro-pool <path>] --out <dir>\n    \
           [--max-pool-hands N] [--max-pool-examples N] [--min-player-hands N]\n    \
           [--epochs N] [--arch-epochs N] [--threads T] [--seed N]\n    \
           [--six-bundle <bundle-dir>]"
    );
    std::process::exit(2);
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        usage();
    }
    let res = match args[0].as_str() {
        "profile" => cmd_profile(&args[1..]),
        "train" => cmd_train(&args[1..]),
        _ => usage(),
    };
    if let Err(err) = res {
        eprintln!("error: {err}");
        std::process::exit(1);
    }
}

fn collect_all_files(paths: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut files = Vec::new();
    for p in paths {
        files.extend(collect_phh_files(p)?);
    }
    files.sort();
    files.dedup();
    Ok(files)
}

fn cmd_profile(args: &[String]) -> Result<(), String> {
    let mut paths: Vec<PathBuf> = Vec::new();
    let mut out_path: Option<PathBuf> = None;
    let mut max_hands: Option<u64> = None;
    let mut threads: usize = 3;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--out" => {
                i += 1;
                out_path = Some(PathBuf::from(args.get(i).ok_or("missing --out value")?));
            }
            "--max-hands" => {
                i += 1;
                max_hands = Some(args.get(i).ok_or("missing --max-hands")?.parse().map_err(|_| "bad --max-hands")?);
            }
            "--threads" => {
                i += 1;
                threads = args.get(i).ok_or("missing --threads")?.parse().map_err(|_| "bad --threads")?;
            }
            flag if flag.starts_with("--") => return Err(format!("unknown flag: {flag}")),
            p => paths.push(PathBuf::from(p)),
        }
        i += 1;
    }
    if paths.is_empty() {
        usage();
    }

    let started = Instant::now();
    let files = collect_all_files(&paths)?;
    eprintln!("Profiling {} PHH files with {} threads...", files.len(), threads.max(1));

    let (profiler, counts, _) = scan_corpus_parallel(&files, max_hands, threads.max(1), false)?;
    let report = profiler.finalize();

    eprintln!(
        "Done in {:.1}s: raw={} replayed={} non_nlh={} other_skipped={}",
        started.elapsed().as_secs_f64(),
        counts.raw_hands,
        counts.replayed_hands,
        counts.skipped_non_nlh,
        counts.skipped_other
    );
    print_profile_table(&report);

    if let Some(out) = out_path {
        if let Some(parent) = out.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("create_dir_all: {e}"))?;
        }
        let json = serde_json::to_string_pretty(&report).map_err(|e| format!("serialize: {e}"))?;
        fs::write(&out, json).map_err(|e| format!("write {}: {e}", out.display()))?;
        eprintln!("Wrote profile report to {}", out.display());
    }
    Ok(())
}

fn scan_corpus_parallel(
    files: &[PathBuf],
    max_hands: Option<u64>,
    threads: usize,
    track_players: bool,
) -> Result<(CorpusProfiler, IngestCounts, HashMap<String, PlayerStatAccum>), String> {
    let next_idx = AtomicUsize::new(0);
    let global_replayed = AtomicUsize::new(0);
    let limit = max_hands.unwrap_or(u64::MAX) as usize;
    let n_threads = threads.clamp(1, files.len().max(1));

    let results = thread::scope(|scope| {
        let mut handles = Vec::with_capacity(n_threads);
        for _ in 0..n_threads {
            handles.push(scope.spawn(|| {
                let mut profiler = CorpusProfiler::default();
                let mut counts = IngestCounts::default();
                let mut players: HashMap<String, PlayerStatAccum> = HashMap::new();
                loop {
                    if global_replayed.load(Ordering::Relaxed) >= limit {
                        break;
                    }
                    let idx = next_idx.fetch_add(1, Ordering::Relaxed);
                    if idx >= files.len() {
                        break;
                    }
                    let path = &files[idx];
                    let _ = stream_phh_file(path, |raw| {
                        if global_replayed.load(Ordering::Relaxed) >= limit {
                            return;
                        }
                        counts.raw_hands += 1;
                        match replay_hand(&raw, &DEFAULT_EXCLUDED) {
                            Ok(hand) => {
                                let prev = global_replayed.fetch_add(1, Ordering::Relaxed);
                                if prev >= limit {
                                    return;
                                }
                                counts.replayed_hands += 1;
                                profiler.record_hand(&hand);
                                if track_players {
                                    for s in &hand.seat_summaries {
                                        players.entry(s.player.clone()).or_default().record(s);
                                    }
                                }
                            }
                            Err(SkipReason::NonNlhVariant) => counts.skipped_non_nlh += 1,
                            Err(_) => counts.skipped_other += 1,
                        }
                    });
                }
                (profiler, counts, players)
            }));
        }
        let mut merged_prof = CorpusProfiler::default();
        let mut merged_counts = IngestCounts::default();
        let mut merged_players: HashMap<String, PlayerStatAccum> = HashMap::new();
        for h in handles {
            let (p, c, pl) = h.join().expect("worker thread panicked");
            merged_prof.merge(&p);
            merged_counts.merge(&c);
            for (name, acc) in pl {
                let entry = merged_players.entry(name).or_default();
                entry.hands += acc.hands;
                entry.vpip += acc.vpip;
                entry.pfr += acc.pfr;
                entry.limp += acc.limp;
                entry.three_bet_opp += acc.three_bet_opp;
                entry.three_bet += acc.three_bet;
                entry.saw_flop += acc.saw_flop;
                entry.cbet_opp += acc.cbet_opp;
                entry.cbet += acc.cbet;
                entry.wtsd += acc.wtsd;
                entry.post_agg += acc.post_agg;
                entry.post_call += acc.post_call;
            }
        }
        (merged_prof, merged_counts, merged_players)
    });
    Ok(results)
}

fn cmd_train(args: &[String]) -> Result<(), String> {
    let mut full_info_path: Option<PathBuf> = None;
    let mut macro_pool_path: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut max_pool_hands: u64 = 600_000;
    let mut max_pool_examples: usize = 120_000;
    let mut max_pool_test_decisions: usize = 30_000;
    let mut min_player_hands: u32 = 50;
    let mut epochs: usize = 24;
    let mut arch_epochs: usize = 12;
    let mut threads: usize = 3;
    let mut seed: u64 = 20261203;
    let mut six_bundle_path: Option<PathBuf> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--full-info" => {
                i += 1;
                full_info_path = Some(PathBuf::from(args.get(i).ok_or("missing --full-info")?));
            }
            "--macro-pool" => {
                i += 1;
                macro_pool_path = Some(PathBuf::from(args.get(i).ok_or("missing --macro-pool")?));
            }
            "--out" => {
                i += 1;
                out_dir = Some(PathBuf::from(args.get(i).ok_or("missing --out")?));
            }
            "--max-pool-hands" => {
                i += 1;
                max_pool_hands =
                    args.get(i).ok_or("missing --max-pool-hands")?.parse().map_err(|_| "bad --max-pool-hands")?;
            }
            "--max-pool-examples" => {
                i += 1;
                max_pool_examples =
                    args.get(i).ok_or("missing --max-pool-examples")?.parse().map_err(|_| "bad --max-pool-examples")?;
            }
            "--max-pool-test" => {
                i += 1;
                max_pool_test_decisions =
                    args.get(i).ok_or("missing --max-pool-test")?.parse().map_err(|_| "bad --max-pool-test")?;
            }
            "--min-player-hands" => {
                i += 1;
                min_player_hands =
                    args.get(i).ok_or("missing --min-player-hands")?.parse().map_err(|_| "bad --min-player-hands")?;
            }
            "--epochs" => {
                i += 1;
                epochs = args.get(i).ok_or("missing --epochs")?.parse().map_err(|_| "bad --epochs")?;
            }
            "--arch-epochs" => {
                i += 1;
                arch_epochs = args.get(i).ok_or("missing --arch-epochs")?.parse().map_err(|_| "bad --arch-epochs")?;
            }
            "--threads" => {
                i += 1;
                threads = args.get(i).ok_or("missing --threads")?.parse().map_err(|_| "bad --threads")?;
            }
            "--seed" => {
                i += 1;
                seed = args.get(i).ok_or("missing --seed")?.parse().map_err(|_| "bad --seed")?;
            }
            "--six-bundle" => {
                i += 1;
                six_bundle_path = Some(PathBuf::from(args.get(i).ok_or("missing --six-bundle")?));
            }
            flag => return Err(format!("unknown flag: {flag}")),
        }
        i += 1;
    }

    let full_info_path = full_info_path.ok_or("missing --full-info <path>")?;
    let out_dir = out_dir.ok_or("missing --out <dir>")?;
    fs::create_dir_all(&out_dir).map_err(|e| format!("create_dir_all {}: {e}", out_dir.display()))?;

    let started = Instant::now();

    // 1. Ingest full-info corpus (Pluribus 10k human pros + WSOP NLH).
    let fi_files = collect_phh_files(&full_info_path)?;
    eprintln!("[1/5] Loading full-info corpus from {} ({} files)...", full_info_path.display(), fi_files.len());
    let mut fi_profiler = CorpusProfiler::default();
    let mut fi_players: HashMap<String, PlayerStatAccum> = HashMap::new();
    let mut fi_decisions_all: Vec<PhhDecision> = Vec::new();
    let mut fi_hands_count = 0u64;

    for f in &fi_files {
        let _ = stream_phh_file(f, |raw| {
            if let Ok(hand) = replay_hand(&raw, &DEFAULT_EXCLUDED) {
                fi_hands_count += 1;
                fi_profiler.record_hand(&hand);
                for s in &hand.seat_summaries {
                    fi_players.entry(s.player.clone()).or_default().record(s);
                }
                for d in hand.decisions {
                    if d.card_source == CardSource::Dealt {
                        fi_decisions_all.push(d);
                    }
                }
            }
        });
    }
    eprintln!(
        "  full-info: {} hands, {} dealt-card human decisions across {} players ({:.1}s)",
        fi_hands_count,
        fi_decisions_all.len(),
        fi_players.len(),
        started.elapsed().as_secs_f64()
    );

    // 2. Optionally ingest macro pool (HandHQ online cash games across HU / 6-max / 9-max).
    let mut pool_profiler = CorpusProfiler::default();
    let mut pool_players: HashMap<String, PlayerStatAccum> = HashMap::new();
    let mut pool_hands_count = 0u64;
    let mut pool_files: Vec<PathBuf> = Vec::new();

    if let Some(ref pool_path) = macro_pool_path {
        pool_files = collect_phh_files(pool_path)?;
        eprintln!(
            "[2/5] Scanning macro pool {} ({} files, cap {} hands, {} threads)...",
            pool_path.display(),
            pool_files.len(),
            max_pool_hands,
            threads.max(1)
        );
        let (prof, counts, pl) = scan_corpus_parallel(&pool_files, Some(max_pool_hands), threads.max(1), true)?;
        pool_profiler = prof;
        pool_players = pl;
        pool_hands_count = counts.replayed_hands;
        eprintln!(
            "  macro pool: {} replayed hands across {} unique players ({:.1}s)",
            pool_hands_count,
            pool_players.len(),
            started.elapsed().as_secs_f64()
        );
    }

    // Merge corpus profile (prefer macro pool if present, otherwise full-info).
    let mut combined_profiler = pool_profiler.clone();
    combined_profiler.merge(&fi_profiler);
    let corpus_profile = combined_profiler.finalize();

    // 3. Cluster ONLY training-split players into 6 canonical human style archetypes.
    let cluster_source: &HashMap<String, PlayerStatAccum> =
        if !pool_players.is_empty() { &pool_players } else { &fi_players };
    let train_cluster_players: HashMap<String, PlayerStatAccum> = cluster_source
        .iter()
        .filter(|(name, stats)| !is_held_out_player(name, 20) && stats.hands >= min_player_hands)
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let clusters = cluster_players(&train_cluster_players, min_player_hands, seed);
    eprintln!(
        "[3/5] Clustered {} training players (min_hands={}) into 6 human archetypes:",
        train_cluster_players.len(),
        min_player_hands
    );
    for c in &clusters.centroids {
        eprintln!(
            "  - {:20} n={:5} ({:4.1}%) VPIP={:4.1}% PFR={:4.1}% Limp={:4.1}% 3B={:4.1}% CB={:4.1}% WTSD={:4.1}% AF={:.2}",
            c.label,
            c.player_count,
            c.share_pct,
            c.vpip_pct,
            c.pfr_pct,
            c.limp_pct,
            c.three_bet_pct,
            c.cbet_pct,
            c.wtsd_pct,
            c.aggression_factor
        );
    }

    // Build player -> archetype map for both train and held-out players (each computed strictly from their own stats).
    let mut player_arch: HashMap<String, Archetype> = HashMap::new();
    for (name, stats) in &fi_players {
        if stats.hands >= 20 {
            player_arch.insert(name.clone(), clusters.classify(stats.stat_vec()));
        }
    }
    for (name, stats) in &pool_players {
        if stats.hands >= min_player_hands {
            player_arch.insert(name.clone(), clusters.classify(stats.stat_vec()));
        }
    }

    // 4. Split full-info decisions strictly by player (disjoint players & hands).
    // Note: if SHA-256 hash happens to hold out 0 players on a tiny set, ensure >= 20% of players are held out.
    let mut fi_train_examples: Vec<PriorExample> = Vec::new();
    let mut fi_test_decisions: Vec<PhhDecision> = Vec::new();
    let mut held_out_fi_players: Vec<String> = Vec::new();
    for d in fi_decisions_all {
        if is_held_out_player(&d.player, 20) {
            if !held_out_fi_players.contains(&d.player) {
                held_out_fi_players.push(d.player.clone());
            }
            fi_test_decisions.push(d);
        } else {
            let arch = player_arch.get(&d.player).map(|a| *a as usize);
            fi_train_examples.push(PriorExample {
                features: extract_features(&d.view),
                legal: legal_mask(&d.view),
                label: classify_action(&d.view, d.action) as usize,
                archetype: arch,
                weight: 1.0,
            });
        }
    }
    held_out_fi_players.sort();

    // Collect balanced public-state & archetype-labeled examples from HandHQ macro pool
    // (explicitly clearing hole_cards to None so zero showdown selection bias ever leaks in!).
    // Order files deterministically by path hash so sampled hands span all sites & stakes evenly.
    let mut pool_train_examples: Vec<PriorExample> = Vec::new();
    let mut pool_test_decisions: Vec<PhhDecision> = Vec::new();
    if !pool_files.is_empty() && max_pool_examples > 0 {
        let mut stratified_files = pool_files.clone();
        stratified_files.sort_by_key(|p| {
            let s = p.to_string_lossy();
            let mut h = 0xcbf2_9ce4_8422_2325u64;
            for b in s.bytes() {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01b3);
            }
            h
        });
        eprintln!(
            "  sampling up to {} train + {} held-out public/archetype decisions across {} stratified files...",
            max_pool_examples,
            max_pool_test_decisions,
            stratified_files.len()
        );
        let mut train_per_arch = [0usize; 6];
        let cap_per_arch = (max_pool_examples / 6).max(5_000);
        let mut train_unassigned = 0usize;
        let cap_unassigned = max_pool_examples / 6;

        'file_loop: for f in &stratified_files {
            if pool_train_examples.len() >= max_pool_examples && pool_test_decisions.len() >= max_pool_test_decisions {
                break;
            }
            let _ = stream_phh_file(f, |raw| {
                if pool_train_examples.len() >= max_pool_examples
                    && pool_test_decisions.len() >= max_pool_test_decisions
                {
                    return;
                }
                let Ok(hand) = replay_hand(&raw, &DEFAULT_EXCLUDED) else {
                    return;
                };
                for mut d in hand.decisions {
                    // Scrub hole cards for macro pool examples to guarantee zero showdown selection bias!
                    d.view.hole_cards = None;
                    d.card_source = CardSource::Unknown;
                    let held_out = is_held_out_player(&d.player, 20);
                    if held_out {
                        if pool_test_decisions.len() < max_pool_test_decisions && player_arch.contains_key(&d.player) {
                            pool_test_decisions.push(d);
                        }
                    } else if pool_train_examples.len() < max_pool_examples {
                        let arch = player_arch.get(&d.player).map(|a| *a as usize);
                        let take = match arch {
                            Some(k) if train_per_arch[k] < cap_per_arch => {
                                train_per_arch[k] += 1;
                                true
                            }
                            None if train_unassigned < cap_unassigned => {
                                train_unassigned += 1;
                                true
                            }
                            _ => false,
                        };
                        if take {
                            pool_train_examples.push(PriorExample {
                                features: extract_features(&d.view),
                                legal: legal_mask(&d.view),
                                label: classify_action(&d.view, d.action) as usize,
                                archetype: arch,
                                // Weight public examples gently relative to full-info card-conditioned examples.
                                weight: 0.45,
                            });
                        }
                    }
                }
            });
            if pool_train_examples.len() >= max_pool_examples && pool_test_decisions.len() >= max_pool_test_decisions {
                break 'file_loop;
            }
        }
    }

    let n_fi_train = fi_train_examples.len();
    let n_pool_train = pool_train_examples.len();
    let mut all_train = fi_train_examples;
    all_train.extend(pool_train_examples);

    eprintln!(
        "[4/5] Training HumanPriorModel on {} examples (full_info={}, public_pool={}) for {} epochs + {} arch epochs...",
        all_train.len(),
        n_fi_train,
        n_pool_train,
        epochs,
        arch_epochs
    );
    let cfg = TrainConfig { epochs, batch_size: 256, lr: 3e-3, weight_decay: 2e-4, arch_epochs, seed };
    let source_desc = match &macro_pool_path {
        Some(p) => format!("PHH full-info ({}) + macro pool ({})", full_info_path.display(), p.display()),
        None => format!("PHH full-info ({})", full_info_path.display()),
    };
    let mut model = HumanPriorModel::train(&all_train, clusters.clone(), &cfg, &source_desc);
    model.metadata.test_examples = (fi_test_decisions.len() + pool_test_decisions.len()) as u64;

    let model_path = out_dir.join("pi-human-v1.json");
    model.save_json(&model_path)?;
    eprintln!("  saved model to {} ({:.1}s)", model_path.display(), started.elapsed().as_secs_f64());

    // 5. Held-out validation: pi_human vs pi_human+archetype vs Uniform vs Heuristic vs CFR Blueprint!
    eprintln!(
        "[5/5] Evaluating on held-out disjoint players (full_info={}, public_pool={})...",
        fi_test_decisions.len(),
        pool_test_decisions.len()
    );
    let mut fi_evals = Vec::new();
    fi_evals.push(evaluate_model(&model, &fi_test_decisions, None, "pi_human (base)"));
    fi_evals.push(evaluate_model(&model, &fi_test_decisions, Some(&player_arch), "pi_human (archetype)"));
    fi_evals.push(evaluate_uniform_baseline(&fi_test_decisions, "uniform_legal"));

    // Evaluate RiverMind Easy heuristic on held-out full-info human decisions.
    let mut easy = Heuristic::default();
    fi_evals.push(evaluate_bot_baseline(&mut easy, &fi_test_decisions, 1, 0.02, seed, "rivermind_easy (heuristic)"));

    // Evaluate 6-max CFR blueprint (`6max-s1-s0-3600m`) on the EXACT same held-out 6-max full-info human decisions!
    if let Some(ref bundle_dir) = six_bundle_path {
        let six_decisions: Vec<PhhDecision> =
            fi_test_decisions.iter().filter(|d| d.format == SeatFormat::SixMax).cloned().collect();
        if !six_decisions.is_empty() {
            eprintln!(
                "  opening 6-max CFR bundle {} for {} held-out decisions...",
                bundle_dir.display(),
                six_decisions.len()
            );
            let bundle = ServingBundle::open(bundle_dir, true).map_err(|e| format!("open bundle: {e}"))?;
            let mut cfr = MultiwayPolicy::new(&bundle, None).map_err(|e| format!("policy: {e}"))?;
            // Sample 8 draws per decision with 0.02 smoothing so off-tree human sizings stay finite.
            let cfr_metrics = evaluate_bot_baseline(
                &mut cfr,
                &six_decisions,
                8,
                0.02,
                seed ^ 0x55aa,
                "cfr_blueprint (6max-s1-s0-3600m)",
            );
            fi_evals.push(cfr_metrics);
        }
    }

    let mut pool_evals = Vec::new();
    if !pool_test_decisions.is_empty() {
        pool_evals.push(evaluate_model(&model, &pool_test_decisions, None, "pi_human (base, public)"));
        pool_evals.push(evaluate_model(
            &model,
            &pool_test_decisions,
            Some(&player_arch),
            "pi_human (archetype, public)",
        ));
        pool_evals.push(evaluate_uniform_baseline(&pool_test_decisions, "uniform_legal (public)"));
    }

    // Measure how each of the 6 archetypes shifts predicted action distributions on the same held-out spots!
    let mut arch_profiles: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let probe_slice = &fi_test_decisions[..fi_test_decisions.len().min(5_000)];
    for arch in Archetype::ALL {
        let mut avg = vec![0.0; HumanAction::ALL.len()];
        for d in probe_slice {
            let p = model.predict(&d.view, Some(arch));
            for (k, &v) in p.iter().enumerate() {
                avg[k] += v;
            }
        }
        if !probe_slice.is_empty() {
            for v in &mut avg {
                *v /= probe_slice.len() as f64;
            }
        }
        arch_profiles.insert(arch.label().to_string(), avg);
    }

    print_eval_table("Held-Out Full-Info Human Decisions (Disjoint Players)", &fi_evals);
    if !pool_evals.is_empty() {
        print_eval_table("Held-Out HandHQ Online Human Decisions (Disjoint Players, HU/6max/9max)", &pool_evals);
    }
    print_profile_table(&corpus_profile);

    let summary = TrainSummaryReport {
        full_info_path: full_info_path.display().to_string(),
        macro_pool_path: macro_pool_path.map(|p| p.display().to_string()),
        full_info_hands: fi_hands_count,
        macro_pool_hands: pool_hands_count,
        train_players_clustered: train_cluster_players.len(),
        train_examples_full_info: n_fi_train,
        train_examples_public_pool: n_pool_train,
        held_out_full_info_decisions: fi_test_decisions.len(),
        held_out_public_pool_decisions: pool_test_decisions.len(),
        held_out_players_full_info: held_out_fi_players,
        archetype_clusters: clusters,
        full_info_evaluations: fi_evals,
        public_pool_evaluations: pool_evals,
        archetype_action_profiles: arch_profiles,
        corpus_profile,
    };
    let summary_path = out_dir.join("eval-summary.json");
    let json = serde_json::to_string_pretty(&summary).map_err(|e| format!("serialize summary: {e}"))?;
    fs::write(&summary_path, json).map_err(|e| format!("write {}: {e}", summary_path.display()))?;
    eprintln!("Wrote evaluation summary to {} (total {:.1}s)", summary_path.display(), started.elapsed().as_secs_f64());
    Ok(())
}

fn print_eval_table(title: &str, evals: &[EvalMetrics]) {
    println!("\n=== {title} ===");
    println!(
        "{:<34} {:>8} {:>7} {:>7} {:>8} {:>8} {:>8} {:>9} {:>9}",
        "Model", "N", "NLL", "PPL", "Top1%", "3Cls%", "PF_NLL", "Act_JSD", "Size_JSD"
    );
    for e in evals {
        println!(
            "{:<34} {:>8} {:>7.4} {:>7.3} {:>7.2}% {:>7.2}% {:>8.4} {:>9.5} {:>9.5}",
            e.label,
            e.decisions,
            e.mean_nll,
            e.perplexity,
            e.top1_accuracy_pct,
            e.coarse_3class_top1_pct,
            e.preflop_nll,
            e.action_js_divergence,
            e.sizing_js_divergence
        );
    }
}

fn print_profile_table(report: &CorpusProfileReport) {
    println!("\n=== Human Macro Reference Profiles ({} replayed NLH hands) ===", report.total_hands);
    println!(
        "{:<12} {:>9} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>5} {:>6}",
        "Slice",
        "SeatHnds",
        "VPIP%",
        "PFR%",
        "Limp%",
        "3Bet%",
        "4Bet%",
        "CBet%",
        "XR%",
        "WTSD%",
        "W$SD%",
        "AF",
        "Shov%"
    );
    let print_row = |name: &str, p: &rivermind_core::human_prior::MacroProfile| {
        if p.seat_hands == 0 {
            return;
        }
        println!(
            "{:<12} {:>9} {:>5.1}% {:>5.1}% {:>5.1}% {:>5.1}% {:>5.1}% {:>5.1}% {:>5.1}% {:>5.1}% {:>5.1}% {:>5.2} {:>5.2}%",
            name,
            p.seat_hands,
            p.vpip_pct,
            p.pfr_pct,
            p.limp_pct,
            p.three_bet_pct,
            p.four_bet_pct,
            p.cbet_pct,
            p.check_raise_pct,
            p.wtsd_pct,
            p.wsd_pct,
            p.aggression_factor,
            p.open_shove_pct
        );
    };
    print_row("overall", &report.overall);
    for (name, p) in &report.slices {
        print_row(name, p);
    }

    println!("\nPreflop Open Size (BB) by Limper Count & 3-Bet Multiplier (IP vs OOP):");
    println!(
        "{:<12} {:>9} {:>9} {:>10} {:>9} {:>9}",
        "Slice", "Open(0L)", "Open(1L)", "Open(2+L)", "3Bet_IP", "3Bet_OOP"
    );
    for key in ["overall", "hu", "6max", "9max"] {
        let p = if key == "overall" { Some(&report.overall) } else { report.slices.get(key) };
        if let Some(p) = p
            && p.seat_hands > 0
        {
            println!(
                "{:<12} {:>8.2}x {:>8.2}x {:>9.2}x {:>8.2}x {:>8.2}x",
                key,
                p.mean_open_bb_0_limpers,
                p.mean_open_bb_1_limper,
                p.mean_open_bb_2plus_limpers,
                p.mean_3bet_mult_ip,
                p.mean_3bet_mult_oop
            );
        }
    }

    let _ = (PREFLOP_OPEN_LABELS, PREFLOP_3BET_LABELS, POSTFLOP_POT_LABELS);
}
