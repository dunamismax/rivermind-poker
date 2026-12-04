//! Train the nine-seat model's early table (P9.3c): a port of `train` in
//! `rivermind/bots/blueprint/nine.py` (P5.6, option 1; `docs/bots.md`),
//! computing Python's run byte for byte, many times faster.
//!
//! Monte Carlo CFR over the early seats' first decisions alone: at each
//! sampled deal one early seat is the traverser, the earlier early seats play
//! the current strategy, and each of the traverser's choices is valued by
//! playing the rest of the hand out with the nine-seat policy, the same deal
//! and the same random draws for every choice. The rest of the table never
//! adapts to the early seats, so the result is the early seats' response to a
//! fixed field. With `easy` above zero, that share of deals seats RiverMind
//! Easy everywhere but the traverser.
//!
//! A run is a function of its settings and the six-seat bundle alone: each
//! batch plays its chunks from the same current strategy and adds their
//! regrets in chunk order, whatever the thread count. Regrets are summed as
//! sampled, never floored, the current strategy folds where no regret is
//! positive, and batch `b` adds its strategy to the average with weight `b²`
//! where it visited (`docs/bots.md` says why each).

use std::fs;
use std::path::Path;
use std::time::Instant;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::bundle::ServingBundle;
use crate::cards::Card;
use crate::multiway::{ACTIONS, CLASSES, DEPTHS, EarlyTable, MultiwayPolicy, SEATS, SIX, early_options, rows, sum4};
use crate::pyrandom::PythonRandom;
use crate::simple::{Bot, HeuristicV1};
use crate::state::{HandConfig, HandState, apply, start_hand};
use crate::train::{file_hashes, software, write_npy_shaped};
use crate::view::seat_view;

/// The nine-seat model's abstraction name: option 1 over the six-seat graph.
pub const NAME: &str = "9max-o1";
pub const CHECKPOINT_KIND: &str = "rivermind-nine-checkpoint";
pub const FORMAT: i64 = 1;
const A: usize = ACTIONS.len();

/// `_seed(*parts)`: the first eight bytes, big-endian, of the SHA-256 of the
/// parts' Python `repr` as a tuple, such as `('nine', 0, 1, 0, 0)`.
pub fn seed_of(name: &str, seed: u64, batch: u64, chunk: u64, j: u64) -> u64 {
    let text = format!("('{name}', {seed}, {batch}, {chunk}, {j})");
    let digest = Sha256::digest(text.as_bytes());
    u64::from_be_bytes(digest[..8].try_into().unwrap())
}

/// The current strategy of every row and class; fold where no regret is
/// positive (`regret_matching`). Folding first starts the walk at the
/// six-seat game exactly.
pub fn regret_matching(regrets: &[f64]) -> Vec<f64> {
    let mut out = Vec::with_capacity(regrets.len());
    for r in regrets.as_chunks::<A>().0 {
        let positive: Vec<f64> = r.iter().map(|&x| if x > 0.0 { x } else { 0.0 }).collect();
        let total = sum4(&positive);
        if total > 0.0 {
            out.extend(positive.iter().map(|p| p / total));
        } else {
            out.extend([1.0, 0.0, 0.0, 0.0]);
        }
    }
    out
}

/// `s @ values` as NumPy computes it on this Mac, through Accelerate's
/// `ddot`, which adds the products in two lanes: (0 + 2) + (1 + 3).
fn dot4(s: &[f64; 4], v: &[f64; 4]) -> f64 {
    (s[0] * v[0] + s[2] * v[2]) + (s[1] * v[1] + s[3] * v[3])
}

/// The settings of a run.
#[derive(Clone, Debug)]
pub struct Settings {
    pub batches: u64,
    pub chunks: u64,
    pub per_chunk: u64,
    pub seed: u64,
    pub easy: f64,
}

/// What one chunk adds: regrets, visits by row and class, and play-outs.
struct Part {
    regrets: Vec<f64>,
    visits: Vec<f64>,
    rollouts: u64,
}

/// One thread's training state: the nine-seat policy on the six-seat bundle,
/// RiverMind Easy for the field, and the hands of each pre-flop class.
struct Walker<'a> {
    policy: MultiwayPolicy<'a>,
    field: HeuristicV1,
    hands: &'a [Vec<[Card; 2]>],
    classes: &'a [usize],
    config: HandConfig,
}

impl<'a> Walker<'a> {
    fn deal(&self, rng: &mut PythonRandom) -> (i64, usize, usize, usize, Vec<Card>) {
        let depth = *rng.choice(&DEPTHS);
        let k = *rng.choice(&[7usize, 8, 9]);
        let i = rng.randrange(k - SIX);
        let cls = *rng.choice(self.classes);
        let hole = *rng.choice(&self.hands[cls]);
        let mut rest: Vec<Card> = (0..52).filter(|c| !hole.contains(c)).collect();
        rng.shuffle(&mut rest);
        // Button on seat 0: seat s gets deck[s - 1] and deck[k + s - 1]; early seat i sits at 3 + i.
        let at = 2 + i;
        let mut deck = rest[..at].to_vec();
        deck.push(hole[0]);
        deck.extend_from_slice(&rest[at..at + k - 1]);
        deck.push(hole[1]);
        deck.extend_from_slice(&rest[at + k - 1..]);
        (depth, k, i, cls, deck)
    }

    /// Play the hand out; with a `traverser`, every other seat is RiverMind Easy.
    fn play_out(
        &mut self,
        mut state: HandState,
        rng: &mut PythonRandom,
        traverser: Option<usize>,
    ) -> Result<HandState, String> {
        while let Some(seat) = state.to_act {
            let view = seat_view(&state, seat);
            let action = if traverser.is_some_and(|t| t != seat) {
                self.field.act(&view, rng)
            } else {
                self.policy.act(&view, rng)
            }
            .map_err(|e| e.to_string())?;
            state = apply(&state, action).map_err(|e| e.to_string())?;
        }
        Ok(state)
    }

    fn chunk(&mut self, settings: &Settings, batch: u64, chunk: u64) -> Result<Part, String> {
        let rows = self.policy.nine.as_ref().expect("a nine-seat model").early.row_count();
        let mut part = Part { regrets: vec![0.0; rows * CLASSES * A], visits: vec![0.0; rows * CLASSES], rollouts: 0 };
        let seed = settings.seed;
        for j in 0..settings.per_chunk {
            let mut rng = PythonRandom::new(seed_of("nine", seed, batch, chunk, j));
            let (depth, k, i, cls, deck) = self.deal(&mut rng);
            self.policy.new_hand();
            let stack = depth * self.config.big_blind;
            let mut state = start_hand(self.config, &vec![Some(stack); k], 0, &deck).map_err(|e| e.to_string())?;
            let traverser = 3 + i;
            // A separate draw, so a run with no Easy deals is the run it always was.
            let against_easy = settings.easy > 0.0
                && PythonRandom::new(seed_of("field", seed, batch, chunk, j)).random() < settings.easy;
            while state.to_act != Some(traverser) {
                let seat = state.to_act.ok_or("the hand ended before the traverser acted")?;
                let view = seat_view(&state, seat);
                let action =
                    if against_easy { self.field.act(&view, &mut rng) } else { self.policy.act(&view, &mut rng) }
                        .map_err(|e| e.to_string())?;
                state = apply(&state, action).map_err(|e| e.to_string())?;
            }
            let view = seat_view(&state, traverser);
            let nine = self.policy.nine.as_ref().expect("a nine-seat model");
            let row = nine.early.early_row(&view, depth).ok_or("the traverser's decision has no row")?;
            let options = early_options(&view, self.policy.abstraction);
            let has = |a: &str| options.iter().any(|(t, _)| *t == a);
            let mut values = [0.0f64; A];
            let draw = seed_of("rollout", seed, batch, chunk, j);
            for (n, a) in ACTIONS.iter().enumerate() {
                if *a == "f" || !has(a) {
                    continue;
                }
                let action = options.iter().find(|(t, _)| t == a).unwrap().1;
                self.policy.new_hand();
                let next = apply(&state, action).map_err(|e| e.to_string())?;
                let end = self.play_out(next, &mut PythonRandom::new(draw), against_easy.then_some(traverser))?;
                values[n] = (end.final_stacks()[traverser].unwrap_or(0) - stack) as f64;
                part.rollouts += 1;
            }
            let at = row * CLASSES + cls;
            let sigma = &self.policy.nine.as_ref().unwrap().early.weights[at * A..at * A + A];
            let mask: [bool; A] = std::array::from_fn(|n| has(ACTIONS[n]));
            let mut s: [f64; A] = std::array::from_fn(|n| if mask[n] { sigma[n] } else { 0.0 });
            let total = sum4(&s);
            if total > 0.0 {
                s.iter_mut().for_each(|x| *x /= total);
            } else {
                let count = mask.iter().filter(|&&m| m).count() as f64;
                s = std::array::from_fn(|n| if mask[n] { 1.0 } else { 0.0 } / count);
            }
            let expected = dot4(&s, &values);
            for n in 0..A {
                part.regrets[at * A + n] += if mask[n] { values[n] - expected } else { 0.0 };
            }
            part.visits[at] += 1.0;
        }
        Ok(part)
    }
}

/// The hands of each pre-flop class, by the bundle's card tables.
fn class_hands(bundle: &ServingBundle) -> Result<Vec<Vec<[Card; 2]>>, String> {
    let mut hands = vec![Vec::new(); CLASSES];
    for a in 0..52u8 {
        for b in a + 1..52 {
            let cls = bundle.tables.bucket([a, b], &[]).map_err(|e| e.to_string())? as usize;
            hands.get_mut(cls).ok_or("a pre-flop class out of range")?.push([a, b]);
        }
    }
    Ok(hands)
}

/// What a run leaves: its regrets, average-strategy sums and visits, laid out as `nine.SHAPE`.
pub struct Run {
    pub regrets: Vec<f64>,
    pub sums: Vec<f64>,
    pub visits: Vec<f64>,
    pub rollouts: u64,
    pub seconds: f64,
}

/// Learn the early table on a six-seat bundle, on `threads` threads.
pub fn train(
    bundle: &ServingBundle,
    settings: &Settings,
    threads: usize,
    mut log: impl FnMut(u64, u64, f64),
) -> Result<Run, String> {
    if !(0.0..=1.0).contains(&settings.easy) {
        return Err("easy is a share of deals, from 0 to 1".into());
    }
    let started = Instant::now();
    let hands = class_hands(bundle)?;
    let classes: Vec<usize> = (0..CLASSES).filter(|&c| !hands[c].is_empty()).collect();
    let rows = rows().len();
    let size = rows * CLASSES * A;
    let mut regrets = vec![0.0; size];
    let mut sums = vec![0.0; size];
    let mut visits = vec![0.0; rows * CLASSES];
    let mut rollouts = 0u64;
    let threads = threads.clamp(1, settings.chunks.max(1) as usize);
    let config = HandConfig::new(50, 100, 0).map_err(|e| e.to_string())?;
    let mut walkers = (0..threads)
        .map(|_| {
            Ok(Walker {
                policy: MultiwayPolicy::new(bundle, Some(EarlyTable::new(regret_matching(&regrets))?))
                    .map_err(|e| e.to_string())?,
                field: HeuristicV1::new(),
                hands: &hands,
                classes: &classes,
                config,
            })
        })
        .collect::<Result<Vec<Walker>, String>>()?;
    for b in 1..=settings.batches {
        let sigma = regret_matching(&regrets);
        for walker in &mut walkers {
            walker.policy.nine.as_mut().unwrap().early.weights.clone_from(&sigma);
        }
        let chunks = settings.chunks as usize;
        let mut parts: Vec<Option<Result<Part, String>>> = (0..chunks).map(|_| None).collect();
        std::thread::scope(|scope| {
            let handles: Vec<_> = walkers
                .iter_mut()
                .enumerate()
                .map(|(t, walker)| {
                    scope.spawn(move || {
                        (t..chunks).step_by(threads).map(|c| (c, walker.chunk(settings, b, c as u64))).collect::<Vec<(
                            usize,
                            Result<Part, String>,
                        )>>(
                        )
                    })
                })
                .collect();
            for handle in handles {
                for (c, part) in handle.join().expect("a training thread panicked") {
                    parts[c] = Some(part);
                }
            }
        });
        let mut seen = vec![0.0; rows * CLASSES];
        for part in parts {
            let part = part.expect("every chunk ran")?; // in chunk order
            regrets.iter_mut().zip(&part.regrets).for_each(|(r, x)| *r += x);
            seen.iter_mut().zip(&part.visits).for_each(|(v, x)| *v += x);
            rollouts += part.rollouts;
        }
        let weight = (b * b) as f64;
        for (at, &v) in seen.iter().enumerate() {
            let visited = if v > 0.0 { 1.0 } else { 0.0 };
            for n in 0..A {
                sums[at * A + n] += weight * sigma[at * A + n] * visited;
            }
        }
        visits.iter_mut().zip(&seen).for_each(|(v, x)| *v += x);
        log(b, rollouts, started.elapsed().as_secs_f64());
    }
    Ok(Run { regrets, sums, visits, rollouts, seconds: started.elapsed().as_secs_f64() })
}

/// Train and write a checkpoint to `out`, as `nine.train` writes one.
pub fn train_checkpoint(
    out: &Path,
    bundle_path: &Path,
    settings: &Settings,
    threads: usize,
    name: Option<&str>,
    log: impl FnMut(u64, u64, f64),
) -> Result<Value, String> {
    let code = software(); // what the run starts from, before anything can change under it
    let io = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
    let six_text = fs::read_to_string(bundle_path.join("manifest.json")).map_err(|e| io(bundle_path, e))?;
    let six: Value = serde_json::from_str(&six_text).map_err(|e| e.to_string())?;
    let bundle = ServingBundle::open(bundle_path, true).map_err(|e| e.to_string())?;
    if bundle.manifest["abstraction"] != "6max-s1" {
        return Err("the nine-seat model plays on a six-seat bundle".into());
    }
    let run = train(&bundle, settings, threads, log)?;
    fs::create_dir_all(out).map_err(|e| io(out, e))?;
    let shape = [rows().len(), CLASSES, A];
    let f8 = |x: &f64| x.to_le_bytes();
    write_npy_shaped(&out.join("regrets.npy"), "<f8", &shape, &run.regrets, f8)?;
    write_npy_shaped(&out.join("strategy.npy"), "<f8", &shape, &run.sums, f8)?;
    write_npy_shaped(&out.join("visits.npy"), "<f8", &shape[..2], &run.visits, f8)?;
    let files: serde_json::Map<String, Value> = six["files"]
        .as_object()
        .ok_or("the six-seat bundle lists no files")?
        .iter()
        .map(|(k, v)| (k.clone(), v["sha256"].clone()))
        .collect();
    let mut recorded = json!({
        "batches": settings.batches,
        "chunks": settings.chunks,
        "per_chunk": settings.per_chunk,
        "seed": settings.seed,
    });
    if settings.easy > 0.0 {
        recorded["easy"] = json!(settings.easy);
    }
    let manifest = json!({
        "format": FORMAT,
        "kind": CHECKPOINT_KIND,
        "abstraction": NAME,
        "seats": SEATS,
        "name": name.map(String::from).unwrap_or_else(|| out.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()),
        "iteration": settings.batches * settings.chunks * settings.per_chunk,
        "settings": recorded,
        "builds_on": {"bundle": bundle_path.display().to_string(), "files": files, "table_set": six["cards"]["table_set"]},
        "rows": rows().into_iter().map(|(d, k, i, c)| json!([d, k, i, c])).collect::<Vec<Value>>(),
        "actions": ACTIONS,
        "files": file_hashes(out)?,
        "training": {
            "seconds": (run.seconds * 10.0).round() / 10.0,
            "rollouts": run.rollouts,
            "threads": threads,
            "implementation": "rust",
        },
        "software": code,
    });
    let text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())? + "\n";
    fs::write(out.join("manifest.json"), text).map_err(|e| io(out, e))?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seeds_as_python_hashes_them() {
        // `int.from_bytes(hashlib.sha256(repr(("nine", 0, 1, 0, 0)).encode()).digest()[:8], "big")`
        let text = "('nine', 0, 1, 0, 0)";
        let digest = Sha256::digest(text.as_bytes());
        assert_eq!(seed_of("nine", 0, 1, 0, 0), u64::from_be_bytes(digest[..8].try_into().unwrap()));
        assert_ne!(seed_of("nine", 0, 1, 0, 0), seed_of("field", 0, 1, 0, 0));
    }

    /// A six-seat bundle to train on, from `RIVERMIND_TEST_SIX_BUNDLE`; the
    /// tests that need one pass without checking anything when it is unset.
    fn six() -> Option<ServingBundle> {
        let path = std::env::var_os("RIVERMIND_TEST_SIX_BUNDLE")?;
        Some(ServingBundle::open(Path::new(&path), false).expect("RIVERMIND_TEST_SIX_BUNDLE is a six-seat bundle"))
    }

    fn settings(easy: f64) -> Settings {
        Settings { batches: 2, chunks: 3, per_chunk: 8, seed: 5, easy }
    }

    #[test]
    fn a_run_does_not_depend_on_the_thread_count() {
        let Some(bundle) = six() else { return };
        let runs: Vec<Run> =
            [1, 2, 3].iter().map(|&t| train(&bundle, &settings(0.0), t, |_, _, _| {}).unwrap()).collect();
        for run in &runs[1..] {
            assert_eq!(run.regrets, runs[0].regrets);
            assert_eq!(run.sums, runs[0].sums);
            assert_eq!(run.visits, runs[0].visits);
            assert_eq!(run.rollouts, runs[0].rollouts);
        }
        let run = &runs[0];
        assert_eq!(run.visits.iter().sum::<f64>(), 48.0, "two batches of three chunks of eight deals");
        assert!(run.sums.iter().all(|&x| x >= 0.0) && run.sums.iter().sum::<f64>() > 0.0);
        // The average counts a row and class only where its batch visited it.
        for (at, &v) in run.visits.iter().enumerate() {
            let total: f64 = run.sums[at * A..at * A + A].iter().sum();
            assert_eq!(v > 0.0, total > 0.0, "row and class {at}");
        }
    }

    #[test]
    fn deals_against_easy_are_a_setting_of_the_run() {
        let Some(bundle) = six() else { return };
        let plain = train(&bundle, &settings(0.0), 2, |_, _, _| {}).unwrap();
        let easy: Vec<Run> = [1, 3].iter().map(|&t| train(&bundle, &settings(0.5), t, |_, _, _| {}).unwrap()).collect();
        assert_eq!(easy[0].regrets, easy[1].regrets);
        // The same deals, though the earlier early seats' actions, and so the rows, differ.
        assert_eq!(easy[0].visits.iter().sum::<f64>(), plain.visits.iter().sum::<f64>());
        assert_ne!(easy[0].regrets, plain.regrets);
        assert!(train(&bundle, &settings(1.5), 1, |_, _, _| {}).is_err());
    }

    #[test]
    fn regret_matching_folds_without_positive_regret() {
        let sigma = regret_matching(&[-1.0, -2.0, 0.0, 0.0, 1.0, 3.0, -5.0, 0.0]);
        assert_eq!(sigma, vec![1.0, 0.0, 0.0, 0.0, 0.25, 0.75, 0.0, 0.0]);
    }
}
