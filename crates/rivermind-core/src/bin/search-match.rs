//! Heads-up search against the blueprint it starts from (P5.8).
//!
//! Plays a duplicate match as `rivermind.bots.match` does: each deal is one
//! deck played twice with the seats swapped, from fresh stacks, and the
//! candidate's result is its mean over the two hands, with a 95% interval over
//! deals. Deal *i* uses Python's deck (`deck_for(seed, i)`) and each seat's
//! generator is seeded as Python seeds it (`_seed_int("seat", seed, deal,
//! rotation, seat)`), so the same deals and draws are reproducible here and
//! there. Deals are shared out among threads and summed in deal order, so a
//! match gives the same numbers whatever the thread count.
//!
//!   cargo run --release --bin search-match -- <bundle> [--deals 2000] [--seed 0]
//!     [--threads 8] [--iterations 400] [--floor 0.002] [--stack-bb 100]
//!     [--turn] [--turn-iterations 100] [--rivers 3] [--carry both|own|blueprint]
//!     [--turn-threads 1] [--turn-sizes search-turn|search-turn-wide]
//!     [--candidate search|blueprint] [--control blueprint|river|turn]
//!     [--control-carry blueprint|own|both] [--time-limit MS]
//!     [--value-net net.json] [--out report.json] [--no-verify]
//!
//! `--time-limit` gives each searched decision that many milliseconds from
//! its start; a search not done by then plays the blueprint, and the report
//! counts it (`timed_out`). It makes the result depend on the machine, so it
//! is for measuring the serving budget, not strength.
//!
//! `--turn` searches turn decisions too, to a depth limit (`turn.rs`), with
//! the river's ranges carried from the turn solve (`--carry`, `search.rs`), and
//! `--control river` makes the control river search instead of the
//! blueprint, so that the paired result is what searching the turn adds;
//! `--control turn` makes it the same turn search with the river's ranges
//! carried as `--control-carry` says (blueprint by default), so that the
//! paired result is what carrying adds: both arms solve the same turns, and
//! every hand without a river search cancels exactly.
//!
//! Beside the plain result it reports a paired one: every deal is played
//! again with the blueprint in the candidate's seat, with the same decks and
//! the same generators, and the candidate's result is compared deal by deal
//! with that control's. The blueprint against itself is worth exactly zero in
//! expectation (the duplicate swaps the seats), so the paired difference
//! estimates the same thing; and since the searching bot plays its blueprint,
//! drawing the same numbers, until its first river decision, every hand
//! without one cancels exactly, which narrows the interval several times.
//!
//! `--value-net` values the candidate's turn leaves with a PBS value network
//! (P9.6, `pbs.rs`) instead of the blueprint's continuations; with `--turn
//! --control turn --control-carry both` the paired result is what the network
//! adds over the continuations, both arms solving the same turns.
//!
//! `--candidate blueprint` plays the blueprint against itself, a check of the
//! harness: its result must sit near zero and its paired result at zero.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use rivermind_core::bundle::ServingBundle;
use rivermind_core::duplicate::{deck_for, seed_int};
use rivermind_core::pbs::ValueNet;
use rivermind_core::policy::{BlueprintPolicy, PolicyError};
use rivermind_core::pyrandom::PythonRandom;
use rivermind_core::search::{Carry, Safety, SearchPolicy, SearchSettings};
use rivermind_core::state::{Action, HandConfig, apply, start_hand};
use rivermind_core::view::{SeatView, seat_view};
use serde_json::json;

enum Bot<'a> {
    Blueprint(BlueprintPolicy<'a>),
    Search(Box<SearchPolicy<'a>>),
}

impl Bot<'_> {
    fn new_hand(&mut self) {
        match self {
            Bot::Blueprint(p) => p.new_hand(),
            Bot::Search(p) => p.new_hand(),
        }
    }

    fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        match self {
            Bot::Blueprint(p) => p.act(view, rng),
            Bot::Search(p) => p.act(view, rng),
        }
    }
}

struct Options {
    bundle: PathBuf,
    deals: u64,
    seed: u64,
    threads: usize,
    settings: SearchSettings,
    stack_bb: i64,
    candidate: String,
    control: String,
    /// With `--control river|turn`: the control's safety gadget.
    control_safety: Safety,
    /// With `--control turn`: where the control's river ranges come from.
    control_carry: Carry,
    out: Option<PathBuf>,
    verify: bool,
    /// The candidate's turn-leaf value network (P9.6), and its file.
    value_net: Option<(PathBuf, Arc<ValueNet>)>,
    /// The candidate's flop-leaf value network (P9.6), and its file.
    flop_value_net: Option<(PathBuf, Arc<ValueNet>)>,
}

fn options() -> Result<Options, String> {
    let mut args = std::env::args().skip(1);
    let mut o = Options {
        bundle: PathBuf::new(),
        deals: 2_000,
        seed: 0,
        threads: std::thread::available_parallelism().map_or(1, |n| n.get()),
        settings: SearchSettings::default(),
        stack_bb: 100,
        candidate: "search".into(),
        control: "blueprint".into(),
        control_safety: Safety::None,
        control_carry: Carry::Blueprint,
        out: None,
        verify: true,
        value_net: None,
        flop_value_net: None,
    };
    let mut bundle = None;
    while let Some(arg) = args.next() {
        let mut value = || args.next().ok_or(format!("{arg} needs a value"));
        match arg.as_str() {
            "--deals" => o.deals = value()?.parse().map_err(|e| format!("--deals: {e}"))?,
            "--seed" => o.seed = value()?.parse().map_err(|e| format!("--seed: {e}"))?,
            "--threads" => o.threads = value()?.parse().map_err(|e| format!("--threads: {e}"))?,
            "--iterations" => o.settings.iterations = value()?.parse().map_err(|e| format!("--iterations: {e}"))?,
            "--floor" => o.settings.floor = value()?.parse().map_err(|e| format!("--floor: {e}"))?,
            "--safety" => {
                let name = value()?;
                o.settings.safety =
                    Safety::named(&name).ok_or(format!("--safety is none, resolve or maxmargin, not {name}"))?
            }
            "--control-safety" => {
                let name = value()?;
                o.control_safety =
                    Safety::named(&name).ok_or(format!("--control-safety is none, resolve or maxmargin, not {name}"))?
            }
            "--turn" => o.settings.turn = true,
            "--flop" => {
                o.settings.flop = true;
                o.settings.turn = true;
            }
            "--flop-only" => o.settings.flop = true,
            "--flop-iterations" => {
                o.settings.flop_iterations = value()?.parse().map_err(|e| format!("--flop-iterations: {e}"))?
            }
            "--runouts" => {
                o.settings.runouts_per_iteration = value()?.parse().map_err(|e| format!("--runouts: {e}"))?
            }
            "--flop-pool" => o.settings.flop_runout_pool = value()?.parse().map_err(|e| format!("--flop-pool: {e}"))?,
            "--flop-sizes" => {
                let name = value()?;
                o.settings.flop_sizes = rivermind_core::flop::flop_sizes_named(&name)
                    .ok_or(format!("--flop-sizes is search-flop or search-flop-wide, not {name}"))?
                    .name
            }
            "--time-limit" => {
                let ms: u64 = value()?.parse().map_err(|e| format!("--time-limit: {e}"))?;
                o.settings.time_limit = Some(std::time::Duration::from_millis(ms));
            }
            "--turn-iterations" => {
                o.settings.turn_iterations = value()?.parse().map_err(|e| format!("--turn-iterations: {e}"))?
            }
            "--carry" => {
                let name = value()?;
                o.settings.carry =
                    Carry::named(&name).ok_or(format!("--carry is blueprint, own or both, not {name}"))?
            }
            "--turn-sizes" => {
                let name = value()?;
                o.settings.turn_sizes = rivermind_core::turn::turn_sizes_named(&name)
                    .ok_or(format!("--turn-sizes is search-turn or search-turn-wide, not {name}"))?
                    .name
            }
            "--turn-threads" => {
                o.settings.turn_threads = value()?.parse().map_err(|e| format!("--turn-threads: {e}"))?
            }
            "--rivers" => o.settings.rivers_per_iteration = value()?.parse().map_err(|e| format!("--rivers: {e}"))?,
            "--stack-bb" => o.stack_bb = value()?.parse().map_err(|e| format!("--stack-bb: {e}"))?,
            "--candidate" => o.candidate = value()?,
            "--control" => o.control = value()?,
            "--control-carry" => {
                let name = value()?;
                o.control_carry =
                    Carry::named(&name).ok_or(format!("--control-carry is blueprint, own or both, not {name}"))?
            }
            "--out" => o.out = Some(PathBuf::from(value()?)),
            "--value-net" => {
                let path = PathBuf::from(value()?);
                let net = ValueNet::load(&path)?;
                o.value_net = Some((path, Arc::new(net)));
            }
            "--flop-value-net" => {
                let path = PathBuf::from(value()?);
                let net = ValueNet::load_flop(&path)?;
                o.flop_value_net = Some((path, Arc::new(net)));
            }
            "--no-verify" => o.verify = false,
            _ if !arg.starts_with('-') && bundle.is_none() => bundle = Some(PathBuf::from(&arg)),
            _ => return Err(format!("unknown argument {arg}")),
        }
    }
    o.bundle = bundle.ok_or("usage: search-match <bundle> [options]")?;
    if !matches!(o.candidate.as_str(), "search" | "blueprint") {
        return Err("--candidate is search or blueprint".into());
    }
    if !matches!(o.control.as_str(), "blueprint" | "river" | "turn" | "flop") {
        return Err("--control is blueprint, river, turn or flop".into());
    }
    Ok(o)
}

/// One deal: the candidate's winnings with the button, then in the big blind,
/// and the search times.
struct Deal {
    won: [i64; 2],
    /// The control's winnings: the blueprint (or river/turn search) in the candidate's seat.
    control: [i64; 2],
    times: Vec<f64>,
    turn_times: Vec<f64>,
    flop_times: Vec<f64>,
    searched: u64,
    turn_searched: u64,
    flop_searched: u64,
    carried: u64,
    flop_carried: u64,
    fallback: u64,
    timed_out: u64,
}

fn play_deal(o: &Options, bundle: &ServingBundle, deal: u64) -> Result<Deal, String> {
    let config = HandConfig::new(50, 100, 0).map_err(|e| e.0)?;
    let stack = o.stack_bb * config.big_blind;
    let deck = deck_for(o.seed, deal);
    // The candidate's seat holds the candidate, or in the control's hands the
    // control; the other seat always holds the blueprint.
    let make = |mine: bool, control: bool| -> Result<Bot<'_>, String> {
        let search = |settings| -> Result<Bot<'_>, String> {
            Ok(Bot::Search(Box::new(SearchPolicy::new(bundle, settings).map_err(|e| e.0)?)))
        };
        match (mine, control) {
            (true, false) if o.candidate == "search" => {
                let mut bot = SearchPolicy::new(bundle, o.settings).map_err(|e| e.0)?;
                bot.value_net = o.value_net.as_ref().map(|(_, net)| net.clone());
                bot.flop_value_net = o.flop_value_net.as_ref().map(|(_, net)| net.clone());
                Ok(Bot::Search(Box::new(bot)))
            }
            (true, true) if o.control == "river" => {
                search(SearchSettings { flop: false, turn: false, safety: o.control_safety, ..o.settings })
            }
            (true, true) if o.control == "turn" => search(SearchSettings {
                flop: false,
                turn: true,
                safety: o.control_safety,
                carry: o.control_carry,
                ..o.settings
            }),
            (true, true) if o.control == "flop" => search(SearchSettings {
                flop: true,
                turn: true,
                safety: o.control_safety,
                carry: o.control_carry,
                ..o.settings
            }),
            _ => Ok(Bot::Blueprint(BlueprintPolicy::new(bundle).map_err(|e| e.0)?)),
        }
    };
    let mut out = Deal {
        won: [0; 2],
        control: [0; 2],
        times: Vec::new(),
        turn_times: Vec::new(),
        flop_times: Vec::new(),
        searched: 0,
        turn_searched: 0,
        flop_searched: 0,
        carried: 0,
        flop_carried: 0,
        fallback: 0,
        timed_out: 0,
    };
    for control in [false, true] {
        for rotation in 0..2u64 {
            // Seat 0 holds the button; the candidate sits there in rotation 0.
            let mine = rotation as usize;
            let mut bots = [make(mine == 0, control)?, make(mine == 1, control)?];
            let mut rngs = [0u64, 1].map(|s| PythonRandom::new(seed_int("seat", &[o.seed, deal, rotation, s])));
            bots.iter_mut().for_each(Bot::new_hand);
            let mut state = start_hand(config, &[Some(stack), Some(stack)], 0, &deck).map_err(|e| e.0)?;
            while let Some(seat) = state.to_act {
                let action = bots[seat].act(&seat_view(&state, seat), &mut rngs[seat]).map_err(|e| e.0)?;
                state = apply(&state, action).map_err(|e| format!("deal {deal}: {}", e.0))?;
            }
            let won = state.final_stacks()[mine].unwrap_or(0) - stack;
            if control {
                out.control[mine] = won;
            } else {
                out.won[mine] = won;
            }
            if let (false, Bot::Search(p)) = (control, &bots[mine]) {
                out.times.extend(&p.times);
                out.turn_times.extend(&p.turn_times);
                out.flop_times.extend(&p.flop_times);
                out.searched += p.stats.get("searched").copied().unwrap_or(0);
                out.turn_searched += p.stats.get("turn_searched").copied().unwrap_or(0);
                out.flop_searched += p.stats.get("flop_searched").copied().unwrap_or(0);
                out.carried += p.stats.get("carried").copied().unwrap_or(0);
                out.flop_carried += p.stats.get("flop_carried").copied().unwrap_or(0);
                out.fallback += p.stats.get("fallback").copied().unwrap_or(0);
                out.timed_out += p.stats.get("timed_out").copied().unwrap_or(0);
            }
        }
    }
    Ok(out)
}

/// The commit the binary runs from, marked `-dirty` when the tree has changes.
fn commit() -> String {
    let git = |args: &[&str]| {
        std::process::Command::new("git")
            .args(args)
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .unwrap_or_default()
    };
    let head = git(&["rev-parse", "HEAD"]);
    if git(&["status", "--porcelain"]).is_empty() { head } else { format!("{head}-dirty") }
}

fn percentile(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[((sorted.len() - 1) as f64 * q).round() as usize]
}

fn run() -> Result<(), String> {
    let o = options()?;
    let bundle = ServingBundle::open(&o.bundle, o.verify).map_err(|e| e.0)?;
    let started = Instant::now();
    let next = AtomicUsize::new(0);
    let block = 10u64;
    let results: Vec<Result<Vec<(u64, Deal)>, String>> = std::thread::scope(|scope| {
        let workers: Vec<_> = (0..o.threads.max(1))
            .map(|_| {
                scope.spawn(|| {
                    let mut mine = Vec::new();
                    loop {
                        let first = next.fetch_add(1, Ordering::Relaxed) as u64 * block;
                        if first >= o.deals {
                            return Ok(mine);
                        }
                        for deal in first..(first + block).min(o.deals) {
                            mine.push((deal, play_deal(&o, &bundle, deal)?));
                        }
                    }
                })
            })
            .collect();
        workers.into_iter().map(|w| w.join().unwrap_or_else(|_| Err("a worker panicked".into()))).collect()
    });
    let mut deals: Vec<(u64, Deal)> = Vec::new();
    for r in results {
        deals.extend(r?);
    }
    deals.sort_by_key(|(d, _)| *d);
    let big = 100.0;
    let n = deals.len() as f64;
    let (mut total, mut squares, mut button, mut blind) = (0.0, 0.0, 0.0, 0.0);
    let (mut paired, mut paired_squares) = (0.0, 0.0);
    let (mut times, mut turn_times, mut flop_times): (Vec<f64>, Vec<f64>, Vec<f64>) =
        (Vec::new(), Vec::new(), Vec::new());
    let (
        mut searched,
        mut turn_searched,
        mut flop_searched,
        mut carried,
        mut flop_carried,
        mut fallback,
        mut timed_out,
    ) = (0, 0, 0, 0, 0, 0, 0);
    for (_, d) in &deals {
        let value = (d.won[0] + d.won[1]) as f64 / 2.0;
        total += value;
        squares += value * value;
        let gain = value - (d.control[0] + d.control[1]) as f64 / 2.0;
        paired += gain;
        paired_squares += gain * gain;
        button += d.won[0] as f64;
        blind += d.won[1] as f64;
        times.extend(&d.times);
        turn_times.extend(&d.turn_times);
        flop_times.extend(&d.flop_times);
        searched += d.searched;
        turn_searched += d.turn_searched;
        flop_searched += d.flop_searched;
        carried += d.carried;
        flop_carried += d.flop_carried;
        fallback += d.fallback;
        timed_out += d.timed_out;
    }
    let interval = |sum: f64, sum_squares: f64| -> (f64, f64) {
        let mean = sum / n;
        let sd = ((sum_squares / n - mean * mean) * n / (n - 1.0)).max(0.0).sqrt();
        (mean, 1.96 * sd / n.sqrt())
    };
    let (mean, half) = interval(total, squares);
    let (gain, gain_half) = interval(paired, paired_squares);
    let per100 = |x: f64| (x * 100.0 / big * 100.0).round() / 100.0;
    let ms = |x: f64| (x * 10_000.0).round() / 10.0;
    let timing = |times: &mut Vec<f64>| {
        times.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        json!({
            "mean": ms(if times.is_empty() { 0.0 } else { times.iter().sum::<f64>() / times.len() as f64 }),
            "p50": ms(percentile(times, 0.5)),
            "p95": ms(percentile(times, 0.95)),
            "max": ms(times.last().copied().unwrap_or(0.0)),
        })
    };
    let mut settings =
        json!({"iterations": o.settings.iterations, "floor": o.settings.floor, "river_sizes": "search-river"});
    if o.settings.safety != Safety::None {
        settings["safety"] = json!(o.settings.safety.name());
    }
    if let Some(limit) = o.settings.time_limit {
        settings["time_limit_ms"] = json!(limit.as_millis() as u64);
    }
    if o.settings.turn {
        settings["turn"] = json!({
            "iterations": o.settings.turn_iterations,
            "rivers_per_iteration": o.settings.rivers_per_iteration,
            "turn_sizes": o.settings.turn_sizes,
            "continuations": rivermind_core::turn::CONTINUATIONS,
            "bias": rivermind_core::turn::BIAS,
            "carry": o.settings.carry.name(),
        });
        if let Some((path, net)) = &o.value_net {
            settings["turn"]["leaves"] = json!({
                "value_net": path.display().to_string(),
                "parameters": net.parameters(),
                "trained": net.trained,
            });
        }
    }
    if o.settings.flop {
        settings["flop"] = json!({
            "iterations": o.settings.flop_iterations,
            "runouts_per_iteration": o.settings.runouts_per_iteration,
            "runout_pool": o.settings.flop_runout_pool,
            "flop_sizes": o.settings.flop_sizes,
            "continuations": rivermind_core::turn::CONTINUATIONS,
            "bias": rivermind_core::turn::BIAS,
            "carry": o.settings.carry.name(),
        });
        if let Some((path, net)) = &o.flop_value_net {
            settings["flop"]["leaves"] = json!({
                "value_net": path.display().to_string(),
                "format": net.format,
                "parameters": net.parameters(),
                "trained": net.trained,
            });
        }
    }
    let mut report = json!({
        "candidate": o.candidate,
        "commit": commit(),
        "opponent": "blueprint",
        "control": if o.control == "turn" {
            json!({"turn": true, "carry": o.control_carry.name()})
        } else {
            json!(o.control)
        },
        "bundle": o.bundle.display().to_string(),
        "deals": o.deals,
        "seed": o.seed,
        "stack_bb": o.stack_bb,
        "settings": settings,
        "bb_per_100": per100(mean),
        "interval_bb_per_100": [per100(mean - half), per100(mean + half)],
        "paired_bb_per_100": per100(gain),
        "paired_interval_bb_per_100": [per100(gain - gain_half), per100(gain + gain_half)],
        "button_bb_per_100": per100(button / n),
        "big_blind_bb_per_100": per100(blind / n),
        "searches": searched,
        "turn_searches": turn_searched,
        "carried": carried,
        "fallbacks": fallback,
        "timed_out": timed_out,
        "search_ms": timing(&mut times),
        "turn_search_ms": timing(&mut turn_times),
        "threads": o.threads,
        "seconds": (started.elapsed().as_secs_f64() * 10.0).round() / 10.0,
    });
    if o.settings.flop {
        report["flop_searches"] = json!(flop_searched);
        report["flop_carried"] = json!(flop_carried);
        report["flop_search_ms"] = timing(&mut flop_times);
    }
    let text = serde_json::to_string_pretty(&report).map_err(|e| e.to_string())?;
    println!("{text}");
    if let Some(path) = &o.out {
        std::fs::write(path, text + "\n").map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("search-match: {e}");
            ExitCode::FAILURE
        }
    }
}
