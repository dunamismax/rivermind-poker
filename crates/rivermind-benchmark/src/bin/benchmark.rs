//! A heads-up serving bundle against Slumbot or the GTO Wizard Benchmark (P9.2).
//!
//!   cargo run --release -p rivermind-benchmark --bin benchmark -- slumbot <bundle> --run <dir> --hands 2000
//!   cargo run --release -p rivermind-benchmark --bin benchmark -- gtowizard <bundle> --run <dir> --hands 2000
//!   cargo run --release -p rivermind-benchmark --bin benchmark -- summary <dir>
//!
//! A run directory keeps `run.json` (the service, the bundle and its identity,
//! the settings) and `hands.jsonl`, one line per finished hand; running again
//! with the same directory resumes it until `--hands` hands are recorded, and
//! a GTO Wizard hand left unfinished is played out first. `summary` writes
//! `summary.json` beside them.
//!
//! Slumbot is played without logging in, which only puts a run on its public
//! leaderboard (publishing, an owner gate). It deals 200 big blinds each hand
//! and alternates the seats, so `--hands` must be even. GTO Wizard's key is
//! read from `~/.config/rivermind-poker/gtowizard.env` (`GTOWIZARD_API_KEY=…`)
//! and never printed; playing it publishes the hands on its leaderboard, which
//! the owner approved by applying (BUILD.md, P9.2). Its data is for evaluation
//! only and never trains, tunes or calibrates a model (its terms).
//!
//! `--search` plays the river search (`search.rs`, P5.8) on the blueprint;
//! `--turn` searches the turn too. Every random draw a decision makes comes
//! from a generator seeded by the run's seed and the hand's number.

use std::collections::BTreeMap;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rivermind_benchmark::{
    Game, HERO, Record, Seen, Token, parse_cards, parse_history, parse_slumbot, rebuild, slumbot_text, summary,
    token_for,
};
use rivermind_core::bundle::{ServingBundle, bundle_identity};
use rivermind_core::cards::cards_str;
use rivermind_core::duplicate::seed_int;
use rivermind_core::pbs::ValueNet;
use rivermind_core::policy::{BlueprintPolicy, PolicyError};
use rivermind_core::pyrandom::PythonRandom;
use rivermind_core::registry::sha256_file;
use rivermind_core::search::{Carry, Safety, SearchPolicy, SearchSettings};
use rivermind_core::state::{Action, legal_actions};
use rivermind_core::train::{stop_on_signals, stop_requested};
use rivermind_core::turn::{SEARCH_TURN, turn_sizes_named};
use rivermind_core::view::seat_view;
use serde_json::{Value, json};

const SLUMBOT: &str = "https://slumbot.com/slumbot/api";
const GTOWIZARD: &str = "https://researcher.gtowizard.com";
const GTOWIZARD_GAME: &str = "HUNL 200BB";

type Fallible<T> = Result<T, String>;

enum Bot<'a> {
    Blueprint(BlueprintPolicy<'a>),
    Search(Box<SearchPolicy<'a>>),
}

impl Bot<'_> {
    /// The policy's counts so far, the blueprint's and, when searching, the search's.
    fn stats(&self) -> BTreeMap<String, u64> {
        match self {
            Bot::Blueprint(p) => p.stats.clone(),
            Bot::Search(p) => p.blueprint.stats.iter().chain(&p.stats).map(|(k, &v)| (k.clone(), v)).collect(),
        }
    }

    fn new_hand(&mut self) {
        match self {
            Bot::Blueprint(p) => p.new_hand(),
            Bot::Search(p) => p.new_hand(),
        }
    }

    fn act(&mut self, view: &rivermind_core::view::SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        match self {
            Bot::Blueprint(p) => p.act(view, rng),
            Bot::Search(p) => p.act(view, rng),
        }
    }
}

/// Where a hand stands, as the service shows it.
struct Step {
    seen: Seen,
    /// The hero's result in the service's chips, once the hand is over.
    winnings: Option<f64>,
    baseline: Option<f64>,
    aivat: Option<f64>,
    raw: Value,
}

/// A service the hero plays hands on.
trait Service {
    fn game(&self) -> Game;
    /// Hands left unfinished by an earlier run, if the service keeps them.
    fn unfinished(&mut self) -> Fallible<Vec<Value>>;
    /// Take over one of them.
    fn adopt(&mut self, raw: Value) -> Fallible<Step>;
    fn new_hand(&mut self) -> Fallible<Step>;
    fn act(&mut self, token: Token, step: &Step) -> Fallible<Step>;
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(180)))
        .http_status_as_error(false)
        .build()
        .into()
}

/// A POST or GET that retries what the services say is passing: too many
/// requests, a busy engine, a dropped connection.
fn request(agent: &ureq::Agent, method: &str, url: &str, key: Option<&str>, body: Option<&Value>) -> Fallible<Value> {
    let mut wait = Duration::from_secs(2);
    for attempt in 1..=12 {
        let response = match method {
            "GET" => {
                let mut r = agent.get(url);
                if let Some(key) = key {
                    r = r.header("X-API-Key", key);
                }
                r.call()
            }
            _ => {
                let mut r = agent.post(url).header("Content-Type", "application/json");
                if let Some(key) = key {
                    r = r.header("X-API-Key", key);
                }
                r.send(body.map(Value::to_string).unwrap_or_default())
            }
        };
        let retry = match response {
            Ok(mut response) => {
                let status = response.status().as_u16();
                let text = response.body_mut().read_to_string().map_err(|e| format!("{method} {url}: {e}"))?;
                if (200..300).contains(&status) {
                    return serde_json::from_str(&text).map_err(|e| format!("{method} {url}: {e}: {text:.300}"));
                }
                if ![429, 500, 502, 503, 504].contains(&status) {
                    return Err(format!("{method} {url}: {status} {text:.2000}"));
                }
                format!("{status} {text:.200}")
            }
            Err(e) => e.to_string(),
        };
        eprintln!("{method} {url}: {retry}; retrying in {} s (attempt {attempt})", wait.as_secs());
        std::thread::sleep(wait);
        wait = (wait * 2).min(Duration::from_secs(60));
    }
    Err(format!("{method} {url}: gave up after 12 attempts"))
}

struct Slumbot {
    agent: ureq::Agent,
    token: Option<String>,
}

impl Slumbot {
    fn step(&mut self, r: Value) -> Fallible<Step> {
        if let Some(message) = r.get("error_msg") {
            return Err(format!("Slumbot: {message}"));
        }
        if let Some(token) = r["token"].as_str() {
            self.token = Some(token.to_string());
        }
        let hole = parse_cards(&r["hole_cards"])?;
        let seen = Seen {
            hero_button: r["client_pos"].as_u64() == Some(1),
            hole: hole.try_into().map_err(|_| "Slumbot dealt the hero no two cards")?,
            board: parse_cards(&r["board"])?,
            tokens: parse_slumbot(r["action"].as_str().unwrap_or(""))?,
        };
        let mut raw = r.clone();
        raw.as_object_mut().map(|o| o.remove("token"));
        Ok(Step { seen, winnings: r["winnings"].as_f64(), baseline: r["baseline_winnings"].as_f64(), aivat: None, raw })
    }
}

impl Service for Slumbot {
    fn game(&self) -> Game {
        Game::SLUMBOT
    }

    fn unfinished(&mut self) -> Fallible<Vec<Value>> {
        Ok(Vec::new())
    }

    fn adopt(&mut self, raw: Value) -> Fallible<Step> {
        self.step(raw)
    }

    fn new_hand(&mut self) -> Fallible<Step> {
        let body = match &self.token {
            Some(token) => json!({"token": token}),
            None => json!({}),
        };
        let r = request(&self.agent, "POST", &format!("{SLUMBOT}/new_hand"), None, Some(&body))?;
        self.step(r)
    }

    fn act(&mut self, token: Token, _: &Step) -> Fallible<Step> {
        let body = json!({"token": self.token, "incr": slumbot_text(token)});
        let r = request(&self.agent, "POST", &format!("{SLUMBOT}/act"), None, Some(&body))?;
        self.step(r)
    }
}

struct GtoWizard {
    agent: ureq::Agent,
    key: String,
    game: Option<Game>,
    hand_id: Option<u64>,
}

impl GtoWizard {
    fn step(&mut self, r: Value) -> Fallible<Step> {
        let g = &r["game"];
        let blinds = g["blinds"].as_array().ok_or("GTO Wizard sent no blinds")?;
        let number = |v: &Value| v.as_f64().ok_or_else(|| format!("{v} is not a number"));
        // GTO Wizard lists the big blind first ([100.0, 50.0]); take them in either order.
        let (a, b) = (number(blinds.first().unwrap_or(&Value::Null))?, number(blinds.get(1).unwrap_or(&Value::Null))?);
        let game = Game::from_service(a.min(b), a.max(b), number(&g["starting_stack"])?)?;
        if self.game.is_some_and(|known| known != game) {
            return Err(format!("GTO Wizard's game changed to {g}"));
        }
        self.game = Some(game);
        self.hand_id = r["hand_id"].as_u64();
        let s = &r["game_state"];
        let players = s["players"].as_array().ok_or("GTO Wizard sent no players")?;
        let hero = players
            .iter()
            .find(|p| p["name"].as_str().is_some_and(|n| !n.to_ascii_lowercase().contains("gto")))
            .ok_or_else(|| format!("no hero among {players:?}"))?;
        let position = hero["position"].as_str().unwrap_or("").to_ascii_uppercase();
        let hero_button = match position.as_str() {
            "SB" | "BTN" | "BU" | "BUTTON" | "D" | "BTN/SB" | "SB/BTN" => true,
            "BB" => false,
            other => return Err(format!("a hero in position {other:?}")),
        };
        let hole = parse_cards(&hero["hole_cards"])?;
        let history: Vec<String> = s["action_history"]
            .as_array()
            .ok_or("GTO Wizard sent no history")?
            .iter()
            .map(|v| v.as_str().unwrap_or("").to_string())
            .collect();
        let seen = Seen {
            hero_button,
            hole: hole.try_into().map_err(|_| "GTO Wizard dealt the hero no two cards")?,
            board: parse_cards(&s["board_cards"])?,
            tokens: parse_history(&history, &game)?,
        };
        let over = s["is_hand_over"].as_bool() == Some(true);
        if !over && s["player_to_act"].as_str() != Some("user") {
            return Err(format!("GTO Wizard's hand {:?} waits on {}", self.hand_id, s["player_to_act"]));
        }
        Ok(Step {
            seen,
            winnings: if over { s["winnings"].as_f64() } else { None },
            baseline: None,
            aivat: if over { s["aivat_score"].as_f64() } else { None },
            raw: r.clone(),
        })
    }
}

impl Service for GtoWizard {
    fn game(&self) -> Game {
        self.game.expect("the game is known once a hand is dealt")
    }

    fn unfinished(&mut self) -> Fallible<Vec<Value>> {
        let url = format!("{GTOWIZARD}/hands/in-progress?game_name=HUNL%20200BB");
        let hands = request(&self.agent, "GET", &url, Some(&self.key), None)?;
        Ok(hands.as_array().cloned().unwrap_or_default())
    }

    fn adopt(&mut self, raw: Value) -> Fallible<Step> {
        self.step(raw)
    }

    fn new_hand(&mut self) -> Fallible<Step> {
        let body = json!({"game_name": GTOWIZARD_GAME});
        let r = request(&self.agent, "POST", &format!("{GTOWIZARD}/hands"), Some(&self.key), Some(&body))?;
        self.step(r)
    }

    fn act(&mut self, token: Token, step: &Step) -> Fallible<Step> {
        let id = self.hand_id.ok_or("no hand to act in")?;
        let game = self.game();
        let body = match token {
            Token::Fold => json!({"action": "f"}),
            Token::Check => json!({"action": "k"}),
            Token::Call => json!({"action": "c"}),
            Token::BetTo(to) => {
                let amount = game.service(to);
                if amount.fract() != 0.0 {
                    return Err(format!("a bet of {amount} is not whole in GTO Wizard's chips"));
                }
                let range = &step.raw["game_state"]["raise_range"];
                if let (Some(min), Some(max)) = (range["min"].as_f64(), range["max"].as_f64())
                    && !(min <= amount && amount <= max)
                {
                    return Err(format!("a bet to {amount} outside GTO Wizard's range {min} to {max}"));
                }
                json!({"action": "b", "amount": amount as i64})
            }
            Token::EndRound => unreachable!(),
        };
        let r = request(&self.agent, "POST", &format!("{GTOWIZARD}/hands/{id}/act"), Some(&self.key), Some(&body))?;
        self.step(r)
    }
}

/// Plays one hand to its end from `step`, the hero deciding through `bot`.
fn play(
    service: &mut dyn Service,
    bot: &mut Bot,
    mut step: Step,
    rng: &mut PythonRandom,
) -> Fallible<(Step, u64, BTreeMap<String, u64>)> {
    bot.new_hand();
    let before = bot.stats();
    let mut decisions = 0;
    while step.winnings.is_none() {
        let game = service.game();
        let state = rebuild(&game, &step.seen)?;
        if state.to_act != Some(HERO) {
            return Err(format!("the service waits on the hero, the engine on {:?}", state.to_act));
        }
        let action = bot.act(&seat_view(&state, HERO), rng).map_err(|e| e.0)?;
        if !legal_actions(&state).map_err(|e| e.0)?.allows(&action) {
            return Err(format!("the bot chose {action:?}, which the engine refuses"));
        }
        decisions += 1;
        step = service.act(token_for(action), &step)?;
    }
    let stats = bot
        .stats()
        .into_iter()
        .map(|(k, v)| (k.clone(), v - before.get(&k).copied().unwrap_or(0)))
        .filter(|(_, v)| *v > 0)
        .collect();
    Ok((step, decisions, stats))
}

fn read_records(path: &Path) -> Fallible<Vec<Record>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    fs::read_to_string(path)
        .map_err(|e| format!("{}: {e}", path.display()))?
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| Record::from_json(&serde_json::from_str(l).map_err(|e| e.to_string())?))
        .collect()
}

fn gtowizard_key() -> Fallible<String> {
    let home = std::env::var("HOME").map_err(|_| "no HOME")?;
    let path = PathBuf::from(home).join(".config/rivermind-poker/gtowizard.env");
    let text = fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    text.lines()
        .find_map(|l| l.trim().strip_prefix("GTOWIZARD_API_KEY=").map(|k| k.trim().trim_matches('"').to_string()))
        .filter(|k| !k.is_empty())
        .ok_or_else(|| format!("no GTOWIZARD_API_KEY in {}", path.display()))
}

struct Options {
    service: String,
    bundle: PathBuf,
    run: PathBuf,
    hands: u64,
    seed: u64,
    threads: usize,
    search: Option<SearchSettings>,
    value_net: Option<PathBuf>,
    flop_value_net: Option<PathBuf>,
}

fn run(o: Options) -> Fallible<()> {
    if o.service == "slumbot" && !o.hands.is_multiple_of(2) {
        return Err("Slumbot alternates the seats: play an even number of hands".into());
    }
    fs::create_dir_all(&o.run).map_err(|e| e.to_string())?;
    let bundle = ServingBundle::open(&o.bundle, true).map_err(|e| e.to_string())?;
    let identity = bundle_identity(&o.bundle).map_err(|e| e.to_string())?;
    let value_net: Option<(PathBuf, Arc<ValueNet>, String)> = match &o.value_net {
        Some(path) => {
            let net = ValueNet::load(path)?;
            let digest = sha256_file(path)?;
            Some((path.clone(), Arc::new(net), digest))
        }
        None => None,
    };
    let flop_value_net: Option<(PathBuf, Arc<ValueNet>, String)> = match &o.flop_value_net {
        Some(path) => {
            let net = ValueNet::load_flop(path)?;
            let digest = sha256_file(path)?;
            Some((path.clone(), Arc::new(net), digest))
        }
        None => None,
    };
    let settings = json!({
        "service": o.service,
        "bundle": o.bundle.display().to_string(),
        "bundle_identity": identity,
        "player": match &o.search {
            None => "blueprint",
            Some(s) => match (s.flop, s.turn, s.safety) {
                (true, _, Safety::None) => "flop, turn and river search",
                (true, _, Safety::Resolve) => "flop, turn and river search (resolve)",
                (true, _, Safety::Maxmargin) => "flop, turn and river search (maxmargin)",
                (false, true, Safety::None) => "turn and river search",
                (false, true, Safety::Resolve) => "turn and river search (resolve)",
                (false, true, Safety::Maxmargin) => "turn and river search (maxmargin)",
                (false, false, Safety::None) => "river search",
                (false, false, Safety::Resolve) => "river search (resolve)",
                (false, false, Safety::Maxmargin) => "river search (maxmargin)",
            },
        },
        "search": o.search.as_ref().map(|s| {
            let mut search = json!({"iterations": s.iterations, "floor": s.floor, "turn": s.turn,
                "turn_iterations": s.turn_iterations, "rivers_per_iteration": s.rivers_per_iteration});
            if s.safety != Safety::None {
                search["safety"] = json!(s.safety.name());
            }
            if s.turn {
                search["carry"] = json!(s.carry.name());
                if s.turn_sizes != SEARCH_TURN.name {
                    search["turn_sizes"] = json!(s.turn_sizes);
                }
            }
            if s.flop {
                search["flop"] = json!(true);
                search["flop_iterations"] = json!(s.flop_iterations);
                search["runouts_per_iteration"] = json!(s.runouts_per_iteration);
                search["flop_runout_pool"] = json!(s.flop_runout_pool);
            }
            if let Some((path, net, digest)) = &value_net {
                search["value_net"] = json!({
                    "path": path.display().to_string(),
                    "format": net.format,
                    "parameters": net.parameters(),
                    "sha256": digest,
                });
            }
            if let Some((path, net, digest)) = &flop_value_net {
                search["flop_value_net"] = json!({
                    "path": path.display().to_string(),
                    "format": net.format,
                    "parameters": net.parameters(),
                    "sha256": digest,
                });
            }
            search
        }),
        "seed": o.seed,
    });
    let run_file = o.run.join("run.json");
    if run_file.exists() {
        let before: Value = serde_json::from_str(&fs::read_to_string(&run_file).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        if before != settings {
            return Err(format!("{} holds another run: {before}", o.run.display()));
        }
    } else {
        fs::write(&run_file, serde_json::to_string_pretty(&settings).unwrap() + "\n").map_err(|e| e.to_string())?;
    }
    let hands_file = o.run.join("hands.jsonl");
    let done = read_records(&hands_file)?;
    let next = Arc::new(AtomicU64::new(done.iter().map(|r| r.hand + 1).max().unwrap_or(0)));
    let recorded = Arc::new(AtomicU64::new(done.len() as u64));
    let claimed = AtomicU64::new(done.len() as u64);
    let already = done.len() as u64;
    if recorded.load(Ordering::SeqCst) >= o.hands {
        println!("{} hands already recorded", done.len());
        return Ok(());
    }
    let key = if o.service == "gtowizard" { Some(gtowizard_key()?) } else { None };
    let unfinished = Mutex::new(match &key {
        Some(key) => GtoWizard { agent: agent(), key: key.clone(), game: None, hand_id: None }.unfinished()?,
        None => Vec::new(),
    });
    if !unfinished.lock().unwrap().is_empty() {
        println!("finishing {} hands an earlier run left open", unfinished.lock().unwrap().len());
    }
    // Ctrl-C or SIGTERM: each worker finishes its hand, records it and stops.
    stop_on_signals();
    let out = Mutex::new(OpenOptions::new().create(true).append(true).open(&hands_file).map_err(|e| e.to_string())?);
    let failed = AtomicBool::new(false);
    let started = Instant::now();
    let first_error: Mutex<Option<String>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..o.threads {
            let (bundle, next, recorded, claimed, out, failed, first_error, unfinished) =
                (&bundle, &next, &recorded, &claimed, &out, &failed, &first_error, &unfinished);
            let (key, search, o) = (key.clone(), o.search, &o);
            let value_net_arc = value_net.as_ref().map(|(_, n, _)| n.clone());
            let flop_value_net_arc = flop_value_net.as_ref().map(|(_, n, _)| n.clone());
            scope.spawn(move || {
                let result = (|| -> Fallible<()> {
                    let mut bot = match search {
                        None => Bot::Blueprint(BlueprintPolicy::new(bundle).map_err(|e| e.0)?),
                        Some(s) => {
                            let mut policy = SearchPolicy::new(bundle, s).map_err(|e| e.0)?;
                            policy.value_net = value_net_arc;
                            policy.flop_value_net = flop_value_net_arc;
                            Bot::Search(Box::new(policy))
                        }
                    };
                    let mut service: Box<dyn Service> = match o.service.as_str() {
                        "slumbot" => Box::new(Slumbot { agent: agent(), token: None }),
                        _ => Box::new(GtoWizard { agent: agent(), key: key.unwrap(), game: None, hand_id: None }),
                    };
                    // Each hand still wanted is claimed by one worker, the unfinished ones first.
                    while !failed.load(Ordering::SeqCst)
                        && !stop_requested()
                        && claimed.fetch_add(1, Ordering::SeqCst) < o.hands
                    {
                        let hand = next.fetch_add(1, Ordering::SeqCst);
                        let open = unfinished.lock().unwrap().pop();
                        let step = match open {
                            Some(raw) => service.adopt(raw)?,
                            None => service.new_hand()?,
                        };
                        let mut rng = PythonRandom::new(seed_int("benchmark", &[o.seed, hand]));
                        let (end, decisions, stats) = play(service.as_mut(), &mut bot, step, &mut rng)?;
                        let game = service.game();
                        let record = Record {
                            hand,
                            hero_button: end.seen.hero_button,
                            winnings: game.big_blinds(end.winnings.unwrap()),
                            baseline: end.baseline.map(|b| game.big_blinds(b)),
                            aivat: end.aivat.map(|a| game.big_blinds(a)),
                            decisions,
                            stats: Some(stats),
                            service: end.raw,
                        };
                        let line = record.to_json().to_string() + "\n";
                        out.lock().unwrap().write_all(line.as_bytes()).map_err(|e| e.to_string())?;
                        let n = recorded.fetch_add(1, Ordering::SeqCst) + 1;
                        if n % 100 == 0 || n == o.hands {
                            let rate = (n - already) as f64 / started.elapsed().as_secs_f64();
                            println!(
                                "{n} hands ({rate:.2} a second); last: {} {:+.2} bb",
                                cards_str(&end.seen.hole),
                                record.winnings
                            );
                        }
                    }
                    Ok(())
                })();
                if let Err(e) = result {
                    failed.store(true, Ordering::SeqCst);
                    first_error.lock().unwrap().get_or_insert(e);
                }
            });
        }
    });
    if let Some(e) = first_error.into_inner().unwrap() {
        return Err(e);
    }
    write_summary(&o.run)
}

fn write_summary(run: &Path) -> Fallible<()> {
    let records = read_records(&run.join("hands.jsonl"))?;
    let settings: Value = serde_json::from_str(&fs::read_to_string(run.join("run.json")).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    let mut s = summary(&records);
    s["run"] = settings;
    fs::write(run.join("summary.json"), serde_json::to_string_pretty(&s).unwrap() + "\n").map_err(|e| e.to_string())?;
    println!("{}", serde_json::to_string_pretty(&s).unwrap());
    Ok(())
}

fn parse(args: Vec<String>) -> Fallible<Options> {
    let usage = "usage: benchmark slumbot|gtowizard <bundle> --run <dir> --hands N [--seed 0] [--threads 1] \
                 [--search [--safety none|resolve|maxmargin] [--iterations 400] [--turn [--carry both] [--turn-sizes NAME] [--value-net NET.json]] [--flop [--flop-value-net NET.json]]] | \
                 benchmark summary <dir>";
    let (service, bundle) = match args.as_slice() {
        [s, b, ..] if s == "slumbot" || s == "gtowizard" => (s.clone(), PathBuf::from(b)),
        _ => return Err(usage.into()),
    };
    let mut o = Options {
        service,
        bundle,
        run: PathBuf::new(),
        hands: 0,
        seed: 0,
        threads: 1,
        search: None,
        value_net: None,
        flop_value_net: None,
    };
    let mut search = SearchSettings::default();
    let mut searching = false;
    let mut rest = args[2..].iter();
    while let Some(flag) = rest.next() {
        let mut value = || rest.next().cloned().ok_or_else(|| format!("{flag} needs a value"));
        match flag.as_str() {
            "--run" => o.run = PathBuf::from(value()?),
            "--hands" => o.hands = value()?.parse().map_err(|e| format!("--hands: {e}"))?,
            "--seed" => o.seed = value()?.parse().map_err(|e| format!("--seed: {e}"))?,
            "--threads" => o.threads = value()?.parse().map_err(|e| format!("--threads: {e}"))?,
            "--search" => searching = true,
            "--safety" => {
                let name = value()?;
                searching = true;
                search.safety =
                    Safety::named(&name).ok_or(format!("--safety is none, resolve or maxmargin, not {name}"))?;
            }
            "--turn" => {
                searching = true;
                search.turn = true;
            }
            "--flop" => {
                searching = true;
                search.turn = true;
                search.flop = true;
            }
            "--turn-sizes" => {
                let name = value()?;
                search.turn_sizes = turn_sizes_named(&name)
                    .ok_or(format!("--turn-sizes is search-turn or search-turn-wide, not {name}"))?
                    .name;
            }
            "--value-net" => {
                searching = true;
                search.turn = true;
                o.value_net = Some(PathBuf::from(value()?));
            }
            "--flop-value-net" => {
                searching = true;
                search.turn = true;
                search.flop = true;
                o.flop_value_net = Some(PathBuf::from(value()?));
            }
            "--turn-threads" => search.turn_threads = value()?.parse().map_err(|e| format!("--turn-threads: {e}"))?,
            "--iterations" => search.iterations = value()?.parse().map_err(|e| format!("--iterations: {e}"))?,
            "--carry" => {
                let name = value()?;
                search.carry = Carry::named(&name).ok_or(format!("--carry is blueprint, own or both, not {name}"))?
            }
            _ => return Err(format!("unknown option {flag}\n{usage}")),
        }
    }
    if o.run.as_os_str().is_empty() || o.hands == 0 || o.threads == 0 {
        return Err(usage.into());
    }
    if o.service == "slumbot" && o.threads > 1 {
        return Err("play Slumbot on one thread: it is a free service".into());
    }
    o.search = searching.then_some(search);
    Ok(o)
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let result = match args.first().map(String::as_str) {
        Some("summary") if args.len() == 2 => write_summary(Path::new(&args[1])),
        _ => parse(args).and_then(run),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("benchmark: {e}");
            ExitCode::FAILURE
        }
    }
}
