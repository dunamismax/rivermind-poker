//! The heads-up MCCFR trainer in Rust (P9.3b): `Trainer` in
//! `rivermind/bots/blueprint/train.py`, computing the same run.
//!
//! Training runs in batches of `chunks_per_batch` chunks of `chunk_size`
//! iterations. Every chunk of a batch reads the same regrets, runs on any
//! thread (`mccfr::run_chunk`) and returns its changes; they are added in
//! chunk order, regrets clipped to `[regret_floor, i32::MAX]`, and the
//! linear-CFR discount is applied when one is due. So a run is a function of
//! its settings, trees and cards, whatever the number of threads, and the
//! same function as Python's: the regrets and average-strategy sums are the
//! same bytes (`train-parity`).
//!
//! Checkpoints are Python's: `regrets.npy` (`int32`) and `strategy.npy`
//! (`float64`) written as `np.save` writes them, and a `manifest.json` that
//! `read_manifest`, `Trainer.resume`, `blueprint export` and evaluation read,
//! naming this trainer under `trainer`. A run resumes from either trainer's
//! checkpoints.

use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::bundle::Mapped;
use crate::mccfr::{Chunk, ChunkResult, Dealer, TrainingGame, run_chunk};
use crate::parity::hex;

pub const FORMAT: i64 = 1;
pub const KIND: &str = "rivermind-blueprint-checkpoint";
const CHECKPOINTS: &str = "checkpoints";
const LATEST: &str = "latest";
const LIVE: &str = "live";

/// How a discount step scales the regrets and the average-strategy sums.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scheme {
    /// Linear CFR, the default (Pluribus's): at step *d* everything is scaled by *d* / (*d* + 1).
    #[default]
    Linear,
    /// Discounted CFR's (Brown and Sandholm, 2019; α 1.5, β 0, γ 2): positive
    /// regrets by *d*^1.5 / (*d*^1.5 + 1), negative ones by 1/2 and the sums by
    /// (*d* / (*d* + 1))². Measured on Kuhn poker (`kuhn.rs`); Rust only, so
    /// Python neither reads nor resumes such a run.
    Discounted,
    /// Predictive CFR+ (Farina, Kroer and Sandholm, 2021), batched: the walk
    /// plays regret matching on the regrets plus the last batch's summed
    /// changes (the prediction), the regrets are floored at zero after each
    /// batch and never discounted, and the sums are weighted quadratically,
    /// (*d* / (*d* + 1))² at each discount step. It keeps the prediction, one
    /// more `int32` a slot (`prediction.npy` in a checkpoint), and a copy of
    /// the regrets the walk reads. Rust only, like DCFR.
    Predictive,
}

impl Scheme {
    pub fn name(self) -> &'static str {
        match self {
            Scheme::Linear => "linear",
            Scheme::Discounted => "dcfr",
            Scheme::Predictive => "pcfr+",
        }
    }

    pub fn named(name: &str) -> Result<Scheme, String> {
        match name {
            "linear" => Ok(Scheme::Linear),
            "dcfr" => Ok(Scheme::Discounted),
            "pcfr+" => Ok(Scheme::Predictive),
            other => Err(format!("unknown scheme {other:?}; use linear, dcfr or pcfr+")),
        }
    }

    /// The factors for positive regrets, negative regrets and sums at discount step `d`.
    pub fn factors(self, d: u64) -> (f64, f64, f64) {
        let linear = d as f64 / (d + 1) as f64;
        match self {
            Scheme::Linear => (linear, linear, linear),
            Scheme::Discounted => {
                let t = (d as f64).powf(1.5);
                (t / (t + 1.0), 0.5, linear * linear)
            }
            Scheme::Predictive => (1.0, 1.0, linear * linear),
        }
    }
}

/// Everything that decides what a run computes (`train.Settings`); the
/// abstraction and depth classes come from the game.
#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub seed: u64,
    pub chunk_size: usize,
    pub chunks_per_batch: usize,
    pub discount_every: u64,
    pub discount_until: u64,
    pub prune_after: u64,
    pub prune_probability: f64,
    pub prune_threshold: i64,
    pub regret_floor: i64,
    /// Linear unless chosen; a manifest names it only when it is not.
    pub scheme: Scheme,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            seed: 0,
            chunk_size: 1_000,
            chunks_per_batch: 64,
            discount_every: 1_000_000,
            discount_until: 40_000_000,
            prune_after: 20_000_000,
            prune_probability: 0.95,
            prune_threshold: -10_000_000,
            regret_floor: -11_000_000,
            scheme: Scheme::Linear,
        }
    }
}

impl Settings {
    pub fn batch(&self) -> u64 {
        (self.chunk_size * self.chunks_per_batch) as u64
    }

    pub fn check(&self) -> Result<(), String> {
        if self.chunk_size < 1 || self.chunks_per_batch < 1 || self.discount_every < 1 {
            return Err("chunk_size, chunks_per_batch and discount_every must be positive".into());
        }
        if !(0.0..=1.0).contains(&self.prune_probability) {
            return Err("prune_probability must be between 0 and 1".into());
        }
        if !(self.regret_floor <= self.prune_threshold && self.prune_threshold < 0) {
            return Err("the regret floor must be at or below the prune threshold, which must be negative".into());
        }
        if self.regret_floor < -(i32::MAX as i64) {
            return Err("the regret floor must fit in int32".into());
        }
        Ok(())
    }

    /// As `dataclasses.asdict(settings)` writes it into a manifest, with the scheme where it is not linear.
    pub fn to_json(&self, game: &TrainingGame) -> Value {
        let mut out = json!({
            "abstraction": game.abstraction,
            "depths": game.depths,
            "seed": self.seed,
            "chunk_size": self.chunk_size,
            "chunks_per_batch": self.chunks_per_batch,
            "discount_every": self.discount_every,
            "discount_until": self.discount_until,
            "prune_after": self.prune_after,
            "prune_probability": self.prune_probability,
            "prune_threshold": self.prune_threshold,
            "regret_floor": self.regret_floor,
        });
        if self.scheme != Scheme::Linear {
            out["scheme"] = json!(self.scheme.name());
        }
        out
    }

    /// From a manifest's settings, which must be for `game`.
    pub fn from_json(value: &Value, game: &TrainingGame) -> Result<Settings, String> {
        let defaults = Settings::default();
        let o = value.as_object().ok_or("settings are not an object")?;
        let known = [
            "abstraction",
            "depths",
            "seed",
            "chunk_size",
            "chunks_per_batch",
            "discount_every",
            "discount_until",
            "prune_after",
            "prune_probability",
            "prune_threshold",
            "regret_floor",
            "scheme",
        ];
        if let Some(k) = o.keys().find(|k| !known.contains(&k.as_str())) {
            return Err(format!("unknown setting {k}"));
        }
        if o.get("abstraction").and_then(Value::as_str).unwrap_or("hu-m1") != game.abstraction {
            return Err("the checkpoint was trained on another abstraction".into());
        }
        if o.get("depths").is_some_and(|depths| *depths != json!(game.depths)) {
            return Err("the checkpoint was trained on other depth classes".into());
        }
        let u = |k: &str, d: u64| o.get(k).map_or(Ok(d), |v| v.as_u64().ok_or(format!("{k} is not a whole number")));
        let i = |k: &str, d: i64| o.get(k).map_or(Ok(d), |v| v.as_i64().ok_or(format!("{k} is not a whole number")));
        Ok(Settings {
            seed: u("seed", defaults.seed)?,
            chunk_size: u("chunk_size", defaults.chunk_size as u64)? as usize,
            chunks_per_batch: u("chunks_per_batch", defaults.chunks_per_batch as u64)? as usize,
            discount_every: u("discount_every", defaults.discount_every)?,
            discount_until: u("discount_until", defaults.discount_until)?,
            prune_after: u("prune_after", defaults.prune_after)?,
            prune_probability: o
                .get("prune_probability")
                .map_or(Ok(defaults.prune_probability), |v| v.as_f64().ok_or("prune_probability is not a number"))?,
            prune_threshold: i("prune_threshold", defaults.prune_threshold)?,
            regret_floor: i("regret_floor", defaults.regret_floor)?,
            scheme: o.get("scheme").map_or(Ok(Scheme::Linear), |v| Scheme::named(v.as_str().unwrap_or("")))?,
        })
    }
}

/// What one batch did, for progress reports.
pub struct Progress {
    pub iteration: u64,
    pub batch: u64,
    pub seconds: f64,
    pub nodes: u64,
    pub checkpoint: Option<PathBuf>,
}

/// A run directory: regrets and average-strategy sums in memory, checkpoints on disk.
pub struct Trainer<'a> {
    pub run: PathBuf,
    pub settings: Settings,
    pub game: &'a TrainingGame,
    pub dealer: &'a dyn Dealer,
    pub workers: usize,
    pub iteration: u64,
    pub batch: u64,
    /// Training time over the whole run, across resumes.
    pub seconds: f64,
    pub regrets: Vec<i32>,
    pub strategy: Vec<f64>,
    /// Predictive CFR+'s prediction: each slot's summed change in the last
    /// batch (empty for the other schemes).
    pub prediction: Vec<i32>,
    /// The regrets plus the prediction, which a predictive batch's walks read.
    optimistic: Vec<i32>,
    software: Value,
    _lock: File,
}

fn io(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

impl<'a> Trainer<'a> {
    pub fn new(
        run: &Path,
        settings: Settings,
        game: &'a TrainingGame,
        dealer: &'a dyn Dealer,
        workers: usize,
    ) -> Result<Trainer<'a>, String> {
        settings.check()?;
        fs::create_dir_all(run.join(LIVE)).map_err(|e| io(run, e))?;
        fs::create_dir_all(run.join(CHECKPOINTS)).map_err(|e| io(run, e))?;
        let lock_path = run.join(LIVE).join("lock");
        let lock = File::create(&lock_path).map_err(|e| io(&lock_path, e))?;
        lock.try_lock().map_err(|_| format!("another trainer is using {}", run.display()))?;
        let predictive = settings.scheme == Scheme::Predictive;
        Ok(Trainer {
            run: run.to_path_buf(),
            settings,
            game,
            dealer,
            workers: workers.max(1),
            iteration: 0,
            batch: 0,
            seconds: 0.0,
            regrets: vec![0; game.size],
            strategy: vec![0.0; game.size],
            prediction: if predictive { vec![0; game.size] } else { Vec::new() },
            optimistic: Vec::new(),
            software: software(),
            _lock: lock,
        })
    }

    /// Reopen a run at its latest checkpoint, written by either trainer, checking it matches the trees and cards.
    pub fn resume(
        run: &Path,
        game: &'a TrainingGame,
        dealer: &'a dyn Dealer,
        workers: usize,
    ) -> Result<Trainer<'a>, String> {
        let path = latest_checkpoint(run).ok_or(format!("{} has no checkpoint to resume from", run.display()))?;
        let manifest = read_manifest(&path, true)?;
        let settings = Settings::from_json(&manifest["settings"], game)?;
        let trees: Vec<&Value> =
            manifest["game"]["trees"].as_array().map(|t| t.iter().map(|t| &t["sha256"]).collect()).unwrap_or_default();
        let ours: Vec<Value> = game.trees.iter().map(|t| json!(t.sha256)).collect();
        if trees.len() != ours.len() || trees.iter().zip(&ours).any(|(a, b)| *a != b) {
            return Err("the checkpoint was trained on different betting trees".into());
        }
        if manifest["game"]["buckets"] != json!(game.buckets) || manifest["game"]["size"] != json!(game.size) {
            return Err("the checkpoint's array layout differs from this game's".into());
        }
        if manifest["cards"].get("sha256") != game.cards.get("sha256") {
            return Err("the checkpoint was trained with a different card table set".into());
        }
        let mut trainer = Trainer::new(run, settings, game, dealer, workers)?;
        trainer.regrets =
            read_npy(&path.join("regrets.npy"), "<i4", game.size, |b| i32::from_le_bytes([b[0], b[1], b[2], b[3]]))?;
        trainer.strategy = read_npy(&path.join("strategy.npy"), "<f8", game.size, |b| {
            f64::from_le_bytes(b.try_into().unwrap_or([0; 8]))
        })?;
        if trainer.settings.scheme == Scheme::Predictive {
            trainer.prediction = read_npy(&path.join("prediction.npy"), "<i4", game.size, |b| {
                i32::from_le_bytes([b[0], b[1], b[2], b[3]])
            })?;
        }
        trainer.iteration = manifest["iteration"].as_u64().ok_or("the manifest has no iteration")?;
        trainer.batch = manifest["batch"].as_u64().ok_or("the manifest has no batch")?;
        trainer.seconds = manifest["stats"]["seconds"].as_f64().unwrap_or(0.0);
        Ok(trainer)
    }

    fn run_batch(&self, regrets: &[i32], chunks: &[Chunk]) -> Result<Vec<ChunkResult>, String> {
        let next = AtomicUsize::new(0);
        let results: Mutex<Vec<Option<Result<ChunkResult, String>>>> =
            Mutex::new((0..chunks.len()).map(|_| None).collect());
        std::thread::scope(|scope| {
            for _ in 0..self.workers.min(chunks.len()) {
                scope.spawn(|| {
                    loop {
                        let k = next.fetch_add(1, Ordering::Relaxed);
                        let Some(chunk) = chunks.get(k) else { break };
                        let result = run_chunk(self.game, regrets, self.dealer, chunk);
                        results.lock().unwrap_or_else(|e| e.into_inner())[k] = Some(result);
                    }
                });
            }
        });
        results
            .into_inner()
            .unwrap_or_else(|e| e.into_inner())
            .into_iter()
            .map(|r| r.unwrap_or(Err("a chunk did not run".into())))
            .collect()
    }

    /// Add each chunk's changes in chunk order (a chunk's slots are distinct).
    fn merge(&mut self, results: &[ChunkResult]) {
        if self.settings.scheme == Scheme::Predictive {
            return self.merge_predictive(results);
        }
        let floor = self.settings.regret_floor;
        for r in results {
            for (&slot, &delta) in r.regret_slots.iter().zip(&r.regret_deltas) {
                let current = self.regrets[slot as usize] as i64 + delta;
                self.regrets[slot as usize] = current.clamp(floor, i32::MAX as i64) as i32;
            }
            for (&slot, &delta) in r.strategy_slots.iter().zip(&r.strategy_deltas) {
                self.strategy[slot as usize] += delta;
            }
        }
    }

    /// Predictive CFR+: the batch's changes, summed in chunk order, become the
    /// prediction, and each changed slot's regret takes them all at once and
    /// is floored at zero.
    fn merge_predictive(&mut self, results: &[ChunkResult]) {
        let mut sums = vec![0i64; self.prediction.len()];
        for r in results {
            for (&slot, &delta) in r.regret_slots.iter().zip(&r.regret_deltas) {
                sums[slot as usize] += delta;
            }
            for (&slot, &delta) in r.strategy_slots.iter().zip(&r.strategy_deltas) {
                self.strategy[slot as usize] += delta;
            }
        }
        for ((regret, prediction), &sum) in self.regrets.iter_mut().zip(self.prediction.iter_mut()).zip(&sums) {
            *prediction = sum.clamp(-(i32::MAX as i64), i32::MAX as i64) as i32;
            if sum != 0 {
                *regret = (*regret as i64 + sum).clamp(0, i32::MAX as i64) as i32;
            }
        }
    }

    /// The regrets a predictive batch's walks read: each regret plus its prediction.
    fn fill_optimistic(&mut self) {
        let mut optimistic = std::mem::take(&mut self.optimistic);
        optimistic.clear();
        optimistic.extend(
            self.regrets
                .iter()
                .zip(&self.prediction)
                .map(|(&r, &m)| (r as i64 + m as i64).clamp(-(i32::MAX as i64), i32::MAX as i64) as i32),
        );
        self.optimistic = optimistic;
    }

    /// Apply every discount whose iteration lies in `(before, after]`.
    fn discount(&mut self, before: u64, after: u64) {
        let s = &self.settings;
        let mut d = before / s.discount_every + 1;
        while d * s.discount_every <= after.min(s.discount_until) {
            let (positive, negative, sums) = s.scheme.factors(d);
            for r in self.regrets.iter_mut().filter(|_| s.scheme != Scheme::Predictive) {
                let factor = if *r > 0 { positive } else { negative };
                *r = (*r as f64 * factor).round_ties_even() as i32;
            }
            for g in self.strategy.iter_mut() {
                *g *= sums;
            }
            d += 1;
        }
    }

    /// Run whole batches until at least `until` iterations, checkpointing every
    /// `checkpoint_every` and at the end. A stop request (`request_stop`) ends
    /// the run at the end of the current batch, with its checkpoint.
    pub fn train(
        &mut self,
        until: u64,
        checkpoint_every: Option<u64>,
        keep: usize,
        mut on_batch: impl FnMut(&Progress),
    ) -> Result<Progress, String> {
        let s = self.settings.clone();
        let mut next_checkpoint = checkpoint_every.map(|every| (self.iteration / every + 1) * every);
        let mut progress = Progress {
            iteration: self.iteration,
            batch: self.batch,
            seconds: self.seconds,
            nodes: 0,
            checkpoint: None,
        };
        while self.iteration < until && !STOP.load(Ordering::SeqCst) {
            let started = Instant::now();
            let chunks: Vec<Chunk> = (0..s.chunks_per_batch)
                .map(|k| Chunk {
                    index: self.batch * s.chunks_per_batch as u64 + k as u64,
                    first: self.iteration + (k * s.chunk_size) as u64,
                    size: s.chunk_size,
                    seed: s.seed,
                    prune_after: s.prune_after,
                    prune_probability: s.prune_probability,
                    prune_threshold: s.prune_threshold,
                })
                .collect();
            let results = if s.scheme == Scheme::Predictive {
                self.fill_optimistic();
                self.run_batch(&self.optimistic, &chunks)?
            } else {
                self.run_batch(&self.regrets, &chunks)?
            };
            self.merge(&results);
            self.iteration += s.batch();
            self.batch += 1;
            self.discount(self.iteration - s.batch(), self.iteration);
            self.seconds += started.elapsed().as_secs_f64();
            progress = Progress {
                iteration: self.iteration,
                batch: self.batch,
                seconds: self.seconds,
                nodes: results.iter().map(|r| r.nodes).sum(),
                checkpoint: None,
            };
            if let (Some(at), Some(every)) = (next_checkpoint, checkpoint_every)
                && self.iteration >= at
            {
                progress.checkpoint = Some(self.checkpoint(keep)?);
                next_checkpoint = Some((self.iteration / every + 1) * every);
            }
            on_batch(&progress);
        }
        let latest = latest_checkpoint(&self.run);
        let current = latest.as_ref().and_then(|p| read_manifest(p, false).ok()).and_then(|m| m["iteration"].as_u64())
            == Some(self.iteration);
        if !current {
            progress.checkpoint = Some(self.checkpoint(keep)?);
        }
        Ok(progress)
    }

    /// Write a consistent checkpoint of the current batch boundary and make it the latest.
    pub fn checkpoint(&self, keep: usize) -> Result<PathBuf, String> {
        let root = self.run.join(CHECKPOINTS);
        let name = format!("{:012}", self.iteration);
        let final_path = root.join(&name);
        let partial = root.join(format!("{name}.partial"));
        if partial.exists() {
            fs::remove_dir_all(&partial).map_err(|e| io(&partial, e))?;
        }
        fs::create_dir(&partial).map_err(|e| io(&partial, e))?;
        write_npy(&partial.join("regrets.npy"), "<i4", &self.regrets, |v| v.to_le_bytes())?;
        write_npy(&partial.join("strategy.npy"), "<f8", &self.strategy, |v| v.to_le_bytes())?;
        if self.settings.scheme == Scheme::Predictive {
            write_npy(&partial.join("prediction.npy"), "<i4", &self.prediction, |v| v.to_le_bytes())?;
        }
        let files = file_hashes(&partial)?;
        let mut stats = Map::new();
        stats.insert("seconds".into(), json!((self.seconds * 1000.0).round() / 1000.0));
        stats.insert(
            "iterations_per_second".into(),
            if self.seconds > 0.0 {
                json!((self.iteration as f64 / self.seconds * 10.0).round() / 10.0)
            } else {
                Value::Null
            },
        );
        stats.insert("workers".into(), json!(self.workers));
        if let Value::Object(c) = coverage(self.game, &self.regrets, &self.strategy) {
            stats.extend(c);
        }
        let manifest = json!({
            "format": FORMAT,
            "kind": KIND,
            "abstraction": self.game.abstraction,
            "iteration": self.iteration,
            "batch": self.batch,
            "settings": self.settings.to_json(self.game),
            "game": self.game.describe,
            "cards": self.game.cards,
            "engine": self.game.engine,
            "software": self.software,
            "trainer": {"implementation": "rust", "crate": env!("CARGO_PKG_NAME"), "version": env!("CARGO_PKG_VERSION")},
            "stats": stats,
            "created": created(),
            "files": files,
        });
        let text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())? + "\n";
        fs::write(partial.join("manifest.json"), text).map_err(|e| io(&partial, e))?;
        sync_directory(&partial)?;
        if final_path.exists() {
            fs::remove_dir_all(&final_path).map_err(|e| io(&final_path, e))?;
        }
        fs::rename(&partial, &final_path).map_err(|e| io(&final_path, e))?;
        sync_directory(&root)?;
        let tmp = self.run.join(format!("{LATEST}.tmp"));
        let mut f = File::create(&tmp).map_err(|e| io(&tmp, e))?;
        f.write_all(format!("{name}\n").as_bytes()).and_then(|_| f.sync_all()).map_err(|e| io(&tmp, e))?;
        fs::rename(&tmp, self.run.join(LATEST)).map_err(|e| io(&tmp, e))?;
        let mut found: Vec<PathBuf> = fs::read_dir(&root)
            .map_err(|e| io(&root, e))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_dir() && !p.extension().is_some_and(|x| x == "partial"))
            .collect();
        found.sort();
        for old in &found[..found.len().saturating_sub(keep)] {
            fs::remove_dir_all(old).map_err(|e| io(old, e))?;
        }
        Ok(final_path)
    }
}

/// Share of each depth class and street's info sets that have been updated, and of their slots (`train.coverage`).
pub fn coverage(game: &TrainingGame, regrets: &[i32], strategy: &[f64]) -> Value {
    let mut info = Map::new();
    let mut slots = Map::new();
    for (d, tree) in game.trees.iter().enumerate() {
        for s in 0..4 {
            let width = tree.width[s];
            let buckets = game.buckets[s];
            if width * buckets == 0 {
                continue;
            }
            let mut starts: Vec<usize> = (0..tree.player.len())
                .filter(|&v| tree.street[v] as usize == s)
                .map(|v| tree.offset[v] as usize)
                .collect();
            starts.sort_unstable();
            let base = game.base[d][s];
            let (mut touched_slots, mut touched_nodes) = (0usize, 0usize);
            for b in 0..buckets {
                let row = base + b * width;
                let touched = |k: usize| regrets[row + k] != 0 || strategy[row + k] != 0.0;
                touched_slots += (0..width).filter(|&k| touched(k)).count();
                for (i, &lo) in starts.iter().enumerate() {
                    let hi = starts.get(i + 1).copied().unwrap_or(width);
                    if (lo..hi.max(lo + 1)).any(touched) {
                        touched_nodes += 1;
                    }
                }
            }
            let key = format!("{}_{}", tree.depth, crate::bundle::STREET_NAMES[s]);
            let round6 = |x: f64| (x * 1e6).round() / 1e6;
            info.insert(key.clone(), json!(round6(touched_nodes as f64 / (buckets * starts.len()).max(1) as f64)));
            slots.insert(key, json!(round6(touched_slots as f64 / (buckets * width) as f64)));
        }
    }
    json!({"info_sets_touched": info, "slots_touched": slots})
}

pub fn latest_checkpoint(run: &Path) -> Option<PathBuf> {
    let name = fs::read_to_string(run.join(LATEST)).ok()?;
    let path = run.join(CHECKPOINTS).join(name.trim());
    path.is_dir().then_some(path)
}

/// A checkpoint's manifest; with `verify`, every file's SHA-256 is checked against it.
pub fn read_manifest(path: &Path, verify: bool) -> Result<Value, String> {
    let text = fs::read_to_string(path.join("manifest.json"))
        .map_err(|_| format!("{} has no readable manifest.json", path.display()))?;
    let manifest: Value =
        serde_json::from_str(&text).map_err(|_| format!("{} has no readable manifest.json", path.display()))?;
    if manifest["kind"] != KIND || manifest["format"] != FORMAT {
        return Err(format!("{} is not a format {FORMAT} blueprint checkpoint", path.display()));
    }
    if verify {
        let found = file_hashes(path)?;
        let expected = manifest["files"].as_object().cloned().unwrap_or_default();
        let mut names: Vec<&String> = found.keys().chain(expected.keys()).collect();
        names.sort();
        names.dedup();
        let bad: Vec<&str> = names
            .into_iter()
            .filter(|n| expected.get(*n).map(|e| &e["sha256"]) != found.get(*n).map(|e| &e["sha256"]))
            .map(String::as_str)
            .collect();
        if !bad.is_empty() {
            return Err(format!("files differ from the manifest: {}", bad.join(", ")));
        }
    }
    Ok(manifest)
}

/// Each file but `manifest.json`: its SHA-256 and size (`train.file_hashes`).
pub fn file_hashes(dir: &Path) -> Result<Map<String, Value>, String> {
    let mut paths: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|e| io(dir, e))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .collect();
    paths.sort();
    let mut out = Map::new();
    for path in paths {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_string();
        if name == "manifest.json" {
            continue;
        }
        let mut h = Sha256::new();
        let mut f = File::open(&path).map_err(|e| io(&path, e))?;
        let bytes = std::io::copy(&mut f, &mut h).map_err(|e| io(&path, e))?;
        out.insert(name, json!({"sha256": hex(&h.finalize()), "bytes": bytes}));
    }
    Ok(out)
}

/// `np.save` of a flat array: format 1.0, its header padded so the data starts on a multiple of 64 bytes.
pub fn write_npy<T, const N: usize>(
    path: &Path,
    descr: &str,
    values: &[T],
    bytes: impl Fn(&T) -> [u8; N],
) -> Result<(), String> {
    write_npy_shaped(path, descr, &[values.len()], values, bytes)
}

/// `np.save` of a C-ordered array of `shape`.
pub fn write_npy_shaped<T, const N: usize>(
    path: &Path,
    descr: &str,
    shape: &[usize],
    values: &[T],
    bytes: impl Fn(&T) -> [u8; N],
) -> Result<(), String> {
    assert_eq!(shape.iter().product::<usize>(), values.len(), "the values fill the shape");
    let first = shape[0].to_string();
    let dims: Vec<String> = shape.iter().map(usize::to_string).collect();
    // A Python tuple's repr: `(n,)` for one axis, `(a, b, c)` for more.
    let tuple = if dims.len() == 1 { format!("({},)", dims[0]) } else { format!("({})", dims.join(", ")) };
    let mut header = format!("{{'descr': '{descr}', 'fortran_order': False, 'shape': {tuple}, }}");
    // NumPy leaves room for the first axis to grow to 21 digits, then pads the
    // magic, length and header (with its newline) to a multiple of 64.
    header.push_str(&" ".repeat(21usize.saturating_sub(first.len())));
    let pad = 64 - (10 + header.len() + 1) % 64;
    header.push_str(&" ".repeat(pad));
    header.push('\n');
    let mut out = std::io::BufWriter::with_capacity(1 << 22, File::create(path).map_err(|e| io(path, e))?);
    let mut head = b"\x93NUMPY\x01\x00".to_vec();
    head.extend((header.len() as u16).to_le_bytes());
    head.extend(header.as_bytes());
    out.write_all(&head).map_err(|e| io(path, e))?;
    let mut block = Vec::with_capacity(N << 16);
    for chunk in values.chunks(1 << 16) {
        block.clear();
        for v in chunk {
            block.extend_from_slice(&bytes(v));
        }
        out.write_all(&block).map_err(|e| io(path, e))?;
    }
    out.flush().map_err(|e| io(path, e))
}

fn read_npy<T>(path: &Path, descr: &str, len: usize, from: impl Fn(&[u8]) -> T) -> Result<Vec<T>, String> {
    let (mapped, found, shape) = Mapped::open_npy(path).map_err(|e| e.0)?;
    if found != descr || shape != [len] {
        return Err(format!("{} is not {len} values of {descr}", path.display()));
    }
    let width = mapped.bytes().len() / len.max(1);
    Ok(mapped.bytes().chunks_exact(width).take(len).map(from).collect())
}

fn sync_directory(dir: &Path) -> Result<(), String> {
    for entry in fs::read_dir(dir).map_err(|e| io(dir, e))?.flatten() {
        if entry.path().is_file() {
            File::open(entry.path()).and_then(|f| f.sync_all()).map_err(|e| io(&entry.path(), e))?;
        }
    }
    File::open(dir).and_then(|f| f.sync_all()).map_err(|e| io(dir, e))
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The code this process runs: the commit and whether the trainer's sources had local changes.
pub fn software() -> Value {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(root())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
    };
    let commit = git(&["rev-parse", "HEAD"]);
    let dirty =
        git(&["status", "--porcelain", "--untracked-files=no", "--", ":/crates", ":/rivermind"]).map(|s| !s.is_empty());
    json!({
        "rust": env!("CARGO_PKG_RUST_VERSION"),
        "machine": std::env::consts::ARCH,
        "cpu_count": std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1),
        "commit": commit,
        "dirty": dirty,
    })
}

pub(crate) fn created() -> String {
    std::process::Command::new("date")
        .arg("+%Y-%m-%dT%H:%M:%S%z")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Set by `request_stop`: a running `Trainer::train` stops at the end of its batch.
static STOP: AtomicBool = AtomicBool::new(false);

/// Ask a running `Trainer::train` to stop at the end of its batch and checkpoint.
pub fn request_stop() {
    STOP.store(true, Ordering::SeqCst);
}

/// Whether a stop was requested.
pub fn stop_requested() -> bool {
    STOP.load(Ordering::SeqCst)
}

extern "C" fn on_signal(_: libc::c_int) {
    // Only an atomic store: safe in a signal handler.
    STOP.store(true, Ordering::SeqCst);
}

/// Make Ctrl-C (SIGINT) and SIGTERM stop training at the end of the current
/// batch, with a checkpoint, as Python's `blueprint train` did, so a run is
/// never cut mid-batch and resumes with `--resume`.
pub fn stop_on_signals() {
    // Safety: the handler only stores to an atomic, which is async-signal-safe.
    unsafe {
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
    }
}

/// What Python's trainer wrote before it was deleted (P9.3c):
/// `trainer-digests.json`, the digests of its MCCFR chunks and the hashes of
/// its runs' checkpoints, on the synthetic table set (`tables synthetic`,
/// seed 0) and `hu-m1`. `chunk-parity` and `train-parity` hold the Rust
/// trainer to them.
pub const RECORDED: &str = include_str!("trainer-digests.json");

/// The recorded Python output, parsed.
pub fn recorded() -> Value {
    serde_json::from_str(RECORDED).expect("trainer-digests.json is JSON")
}

/// The digest naming a card table set (`export::table_set_digest` of its manifest's files).
pub fn table_set_id(tables: &Path) -> Result<String, String> {
    let (_, cards) = crate::game::table_set(tables)?;
    let sha = cards["sha256"].as_object().ok_or("the table set lists no files")?;
    Ok(crate::export::table_set_digest(sha))
}

/// The SHA-256 of a file's bytes.
pub fn file_sha256(path: &Path) -> Result<String, String> {
    let mut h = Sha256::new();
    let mut f = File::open(path).map_err(|e| io(path, e))?;
    std::io::copy(&mut f, &mut h).map_err(|e| io(path, e))?;
    Ok(hex(&h.finalize()))
}
