//! The bots' differential reference (P9.3c): the hands `pnpm bots:parity`
//! holds the TypeScript bots to, and the synthetic bundles it plays them on.
//!
//! Ported from the deleted writers of Python's `rivermind.bots.differential`,
//! whose bytes it writes: the same deals, drawn from `PythonRandom` in
//! Python's order, played by the Rust bots (`simple`, `policy`, `multiway`,
//! `levels`), which play as Python's did hand for hand. Each line is a JSON
//! object of the hand's bots and the seed of the one generator they share (and
//! for a blueprint or Medium its probabilities at each decision, its choices
//! and its statistics so far, as Python's `json.dumps(sort_keys=True)` wrote
//! them), a tab, and the hand record.
//!
//! - `policies`: the simple bots on the fuzz deals at 2 to 9 seats.
//! - `blueprint`: a heads-up bundle's blueprint against each simple bot and itself.
//! - `multiway`, `nine`: a six-seat bundle's or nine-seat model's blueprint at its table.
//! - `medium`: RiverMind Medium made from any of them, against those bots, the blueprint and itself.
//!
//! `synthetic_bundle` and `synthetic_nine` write bundles with the real trees
//! and random strategies and card tables (and random early weights), with
//! untrained info sets and nodes, for checks that have no trained model.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::path::Path;

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::abstraction::abstraction_named;
use crate::cards::Card;
use crate::export::{LEVELS, STRATEGY, TREES, python_float, table_set_digest, trees_json};
use crate::fuzz::{MAX_ACTIONS, random_config, random_stacks, shuffled_deck};
use crate::game::Game;
use crate::history::{dumps, hand_record};
use crate::iso::{PERMS, comb};
use crate::multiway::{ACTIONS, SEATS, rows};
use crate::nprandom::Pcg64;
use crate::pyrandom::PythonRandom;
use crate::simple::{Bot, SIMPLE, simple_bot};
use crate::state::{HandConfig, HandState, apply, start_hand};
use crate::train::{file_hashes, software};
use crate::view::seat_view;

/// A deal: its blinds, stacks, the bot at each seat, button, deck and the bots' seed.
struct Deal {
    config: HandConfig,
    stacks: Vec<Option<i64>>,
    seats: Vec<String>,
    button: usize,
    deck: Vec<Card>,
    seed: u64,
}

/// CPython's `random.sample(range(n), k)` for a small population (`n` at
/// most 21, where it draws from a pool).
fn sample(rng: &mut PythonRandom, n: usize, k: usize) -> Vec<usize> {
    assert!(k <= n && n <= 21, "sample draws from a pool only below 22");
    let mut pool: Vec<usize> = (0..n).collect();
    (0..k)
        .map(|i| {
            let j = rng.below((n - i) as u64) as usize;
            let chosen = pool[j];
            pool[j] = pool[n - i - 1];
            chosen
        })
        .collect()
}

/// The usual blinds four times in five, else two random ones, sorted.
fn heads_up_config(deals: &mut PythonRandom) -> HandConfig {
    if deals.random() < 0.8 {
        return HandConfig::new(50, 100, 0).expect("valid stakes");
    }
    let (a, b) = (deals.randint(1, 200), deals.randint(1, 200));
    HandConfig::new(a.min(b), a.max(b), 0).expect("valid stakes")
}

/// A heads-up deal of `main` against one of `opponents`, at random stacks and blinds.
fn heads_up_deal(deals: &mut PythonRandom, opponents: &[&str], main: &str) -> Deal {
    let opponent = deals.choice(opponents).to_string();
    let seats = if deals.random() < 0.5 { vec![main.to_string(), opponent] } else { vec![opponent, main.to_string()] };
    let config = heads_up_config(deals);
    let big = config.big_blind;
    let stacks = (0..2).map(|_| Some(deals.randint(10 * big, 250 * big))).collect();
    let button = deals.randrange(2);
    let deck = shuffled_deck(deals);
    Deal { config, stacks, seats, button, deck, seed: deals.getrandbits(64) }
}

/// A multiway deal (`_multiway_deal`): three or more dealt in at random
/// stacks and blinds, `main` in at least one seat and `kinds` or `main` in the others.
fn multiway_deal(deals: &mut PythonRandom, table: usize, kinds: &[&str], main: &str) -> Deal {
    let dealt = deals.randint(3, table as i64) as usize;
    let mut chosen = sample(deals, table, dealt);
    chosen.sort_unstable();
    let config = heads_up_config(deals);
    let big = config.big_blind;
    let level = deals.random();
    let mut stacks = vec![None; table];
    for &seat in &chosen {
        // Mostly the depth classes' own stacks, where every action is on the graph; otherwise anything.
        stacks[seat] = Some(if level < 0.25 {
            50 * big
        } else if level < 0.5 {
            100 * big
        } else {
            deals.randint(5 * big, 250 * big)
        });
    }
    let mut seats = vec![main.to_string(); table];
    if deals.random() < 0.75 {
        let mut options: Vec<&str> = kinds.to_vec();
        options.extend([main, main]);
        for &seat in &chosen {
            seats[seat] = deals.choice(&options).to_string();
        }
        let seat = *deals.choice(&chosen);
        seats[seat] = main.to_string();
    }
    let button = *deals.choice(&chosen);
    let deck = shuffled_deck(deals);
    Deal { config, stacks, seats, button, deck, seed: deals.getrandbits(64) }
}

/// The bots that keep state across hands, played from one object each for the
/// whole run as Python's were, and which one's decisions a line records.
pub struct Players<'a> {
    pub kept: BTreeMap<&'static str, Box<dyn Bot + 'a>>,
    pub main: Option<&'static str>,
}

/// What a line records of the main bot's decisions in a hand.
#[derive(Default)]
struct Decisions {
    probabilities: Vec<Option<Vec<f64>>>,
    strong: Vec<Option<bool>>,
}

/// Play a deal to the end, every seat drawing from one generator seeded with the deal's seed.
fn play(deal: &Deal, players: &mut Players) -> Result<(HandState, Decisions), String> {
    let mut rng = PythonRandom::new(deal.seed);
    let mut simple: Vec<Option<Box<dyn Bot>>> = deal.seats.iter().map(|n| simple_bot(n)).collect();
    for bot in players.kept.values_mut() {
        bot.new_hand();
    }
    let mut state = start_hand(deal.config, &deal.stacks, deal.button, &deal.deck).map_err(|e| e.to_string())?;
    let mut decisions = Decisions::default();
    let mut steps = 0;
    while !state.is_over() {
        let seat = state.to_act.ok_or("no seat to act")?;
        let view = seat_view(&state, seat);
        let name = deal.seats[seat].as_str();
        let action = if let Some(bot) = players.kept.get_mut(name) {
            let action = bot.act(&view, &mut rng).map_err(|e| e.to_string())?;
            if Some(name) == players.main {
                decisions.probabilities.push(bot.last_probabilities());
                if name == "medium" {
                    decisions.strong.push(bot.last_strong());
                }
            }
            action
        } else {
            let bot = simple[seat].as_mut().ok_or_else(|| format!("unknown bot {name:?}"))?;
            bot.act(&view, &mut rng).map_err(|e| e.to_string())?
        };
        state = apply(&state, action).map_err(|e| format!("{action:?}: {e}"))?;
        steps += 1;
        if steps > MAX_ACTIONS {
            return Err("the hand did not end".into());
        }
    }
    Ok((state, decisions))
}

fn quoted(text: &str) -> String {
    serde_json::to_string(text).expect("a string serializes")
}

/// A line's meta as Python's `json.dumps(meta, separators=(",", ":"), sort_keys=True)` wrote it.
fn meta_line(deal: &Deal, recorded: Option<(&Decisions, BTreeMap<String, u64>)>, medium: bool) -> String {
    let mut out = String::from("{\"bots\":[");
    out.push_str(&deal.seats.iter().map(|s| quoted(s)).collect::<Vec<_>>().join(","));
    out.push(']');
    if let Some((decisions, _)) = &recorded {
        out.push_str(",\"probabilities\":[");
        let rows: Vec<String> = decisions
            .probabilities
            .iter()
            .map(|p| match p {
                Some(p) => format!("[{}]", p.iter().map(|&x| python_float(x)).collect::<Vec<_>>().join(",")),
                None => "null".into(),
            })
            .collect();
        out.push_str(&rows.join(","));
        out.push(']');
    }
    let _ = write!(out, ",\"seed\":\"{}\"", deal.seed);
    if let Some((decisions, stats)) = &recorded {
        out.push_str(",\"stats\":{");
        let entries: Vec<String> = stats.iter().map(|(k, v)| format!("{}:{v}", quoted(k))).collect();
        out.push_str(&entries.join(","));
        out.push('}');
        if medium {
            out.push_str(",\"strong\":[");
            let strong: Vec<&str> = decisions
                .strong
                .iter()
                .map(|s| match s {
                    Some(true) => "true",
                    Some(false) => "false",
                    None => "null",
                })
                .collect();
            out.push_str(&strong.join(","));
            out.push(']');
        }
    }
    out.push('}');
    out
}

/// `policies`: `hands` hands at each seat count on the fuzz deals, every seat a simple bot.
pub fn write_policies(out: &mut dyn Write, hands: usize, seat_counts: &[usize], seed: u64) -> Result<usize, String> {
    let mut players = Players { kept: BTreeMap::new(), main: None };
    let mut written = 0;
    for &num_seats in seat_counts {
        let mut deals = PythonRandom::new(seed * 1_000 + num_seats as u64);
        for _ in 0..hands {
            let config = random_config(&mut deals);
            let stacks = random_stacks(num_seats, &config, &mut deals);
            let dealt: Vec<usize> = (0..num_seats).filter(|&s| stacks[s].is_some_and(|x| x > 0)).collect();
            let button = *deals.choice(&dealt);
            let deck = shuffled_deck(&mut deals);
            let seats = (0..num_seats).map(|_| deals.choice(&SIMPLE).to_string()).collect();
            let seed = deals.getrandbits(64);
            let deal = Deal { config, stacks, seats, button, deck, seed };
            let (state, _) = play(&deal, &mut players)?;
            writeln!(out, "{}\t{}", meta_line(&deal, None, false), dumps(&hand_record(&state)))
                .map_err(|e| e.to_string())?;
            written += 1;
        }
    }
    Ok(written)
}

/// How the deals of a blueprint or Medium are made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Table {
    /// Heads-up, against one opponent a hand.
    HeadsUp,
    /// At a table of this many seats, three or more dealt in.
    Multiway(usize),
}

/// Hands of `players.main` (`blueprint` or `medium`) at `table`, until it has
/// made `decisions` decisions: `blueprint`, `multiway`, `nine` and `medium`.
/// `players` holds the blueprint, and Medium when it is the main bot.
pub fn write_main(
    out: &mut dyn Write,
    players: &mut Players,
    table: Table,
    decisions: usize,
    seed: u64,
) -> Result<usize, String> {
    let main = players.main.ok_or("name the bot whose decisions are recorded")?;
    let medium = main == "medium";
    let mut opponents: Vec<&str> = SIMPLE.to_vec();
    opponents.push("blueprint");
    if medium && table == Table::HeadsUp {
        opponents.push("medium");
    }
    let mut deals = PythonRandom::new(seed);
    let (mut made, mut hands) = (0, 0);
    while made < decisions {
        let deal = match table {
            Table::HeadsUp => heads_up_deal(&mut deals, &opponents, main),
            // The multiway kinds are the simple bots, with the blueprint for Medium.
            Table::Multiway(n) => multiway_deal(&mut deals, n, &opponents[..if medium { 6 } else { 5 }], main),
        };
        let (state, recorded) = play(&deal, players)?;
        made += recorded.probabilities.len();
        hands += 1;
        let stats = players.kept[main].stats().unwrap_or_default();
        let meta = meta_line(&deal, Some((&recorded, stats)), medium);
        writeln!(out, "{meta}\t{}", dumps(&hand_record(&state))).map_err(|e| e.to_string())?;
    }
    Ok(hands)
}

fn io(path: &Path, e: std::io::Error) -> String {
    format!("{}: {e}", path.display())
}

/// Card-table arrays with the real files' shapes and random buckets: `classes`
/// board classes, each board a random class and suit permutation.
fn synthetic_tables(
    rng: &mut Pcg64,
    buckets: [usize; 3],
    classes: usize,
) -> Vec<(String, &'static str, Vec<usize>, Vec<u8>)> {
    let mut below = |n: usize| rng.next_u64() % n as u64;
    let mut arrays = vec![(
        "preflop.u16".to_string(),
        "<u2",
        vec![1326],
        (0..1326).flat_map(|_| (below(169) as u16).to_le_bytes()).collect::<Vec<u8>>(),
    )];
    for (i, street) in crate::bundle::STREETS.iter().enumerate() {
        let boards = comb(52, 3 + i as u64) as usize;
        let class: Vec<u8> = (0..boards).flat_map(|_| (below(classes) as i32).to_le_bytes()).collect();
        let perm: Vec<u8> = (0..boards).map(|_| below(PERMS.len()) as u8).collect();
        let table: Vec<u8> = (0..classes * 1326).flat_map(|_| (below(buckets[i]) as u16).to_le_bytes()).collect();
        arrays.push((format!("{street}_board_class.i32"), "<i4", vec![boards], class));
        arrays.push((format!("{street}_board_perm.u8"), "u1", vec![boards], perm));
        arrays.push((format!("{street}.u16"), "<u2", vec![classes, 1326], table));
    }
    arrays
}

/// A random strategy over `game`: every slot a random byte, except a share
/// `untrained` of info sets and `untrained_nodes` of whole nodes, left zero so
/// borrowing and the untrained fallback are exercised.
fn synthetic_strategy(rng: &mut Pcg64, game: &Game, untrained: f64, untrained_nodes: f64) -> Vec<u8> {
    let mut strategy: Vec<u8> = (0..game.size()).map(|_| (rng.next_u64() % (u64::from(LEVELS) + 1)) as u8).collect();
    for (d, base) in game.base().iter().enumerate() {
        let tree = &game.trees[d];
        for v in 0..tree.len() {
            let n = tree.children_of(v).len();
            if n == 0 {
                continue;
            }
            let s = tree.street[v] as usize;
            let node = rng.random() < untrained_nodes;
            for bucket in 0..game.buckets[s] {
                if node || rng.random() < untrained {
                    let first = base[s] + bucket * tree.width[s] + tree.offset[v] as usize;
                    strategy[first..first + n].fill(0);
                }
            }
        }
    }
    strategy
}

/// Write a synthetic serving bundle of `abstraction`'s trees at `depths` (its
/// own when empty) to `out`, through `out.partial`, and return its manifest.
pub fn synthetic_bundle(out: &Path, seed: u64, abstraction: &str, depths: &[i64]) -> Result<Value, String> {
    const BUCKETS: [usize; 3] = [12, 12, 12];
    const CLASSES: usize = 7;
    if out.exists() {
        return Err(format!("{} already exists", out.display()));
    }
    let chosen = abstraction_named(abstraction).ok_or_else(|| format!("no abstraction named {abstraction}"))?;
    let game = Game::compile(chosen, depths, [169, BUCKETS[0], BUCKETS[1], BUCKETS[2]]);
    let mut rng = Pcg64::default_rng(&[seed]);
    let strategy = synthetic_strategy(&mut rng, &game, 0.1, 0.02);
    let arrays = synthetic_tables(&mut rng, BUCKETS, CLASSES);
    let partial =
        out.with_file_name(format!("{}.partial", out.file_name().and_then(|n| n.to_str()).unwrap_or("bundle")));
    if partial.exists() {
        fs::remove_dir_all(&partial).map_err(|e| io(&partial, e))?;
    }
    fs::create_dir_all(&partial).map_err(|e| io(&partial, e))?;
    let written = (|| -> Result<Value, String> {
        fs::write(partial.join(STRATEGY), &strategy).map_err(|e| io(&partial, e))?;
        fs::write(partial.join(TREES), trees_json(&game)).map_err(|e| io(&partial, e))?;
        let mut shapes = Map::new();
        for (file, dtype, shape, bytes) in &arrays {
            fs::write(partial.join(file), bytes).map_err(|e| io(&partial, e))?;
            shapes.insert(file.clone(), json!({"dtype": dtype, "shape": shape}));
        }
        let fake: Map<String, Value> =
            [("synthetic".to_string(), json!(format!("{:x}", Sha256::digest(format!("synthetic:{seed}").as_bytes()))))]
                .into_iter()
                .collect();
        let mut software = software();
        software["implementation"] = json!("rust");
        let manifest = json!({
            "format": if game.trees[0].multiway { crate::export::GRAPH_FORMAT } else { crate::export::FORMAT },
            "kind": crate::export::KIND,
            "abstraction": game.abstraction,
            "checkpoint": {"synthetic": true, "seed": seed},
            "cards": {"synthetic": true, "seed": seed, "table_set": table_set_digest(&fake), "sha256": fake},
            "game": game.describe(),
            "strategy": {"file": STRATEGY, "levels": LEVELS},
            "arrays": shapes,
            "software": software,
            "files": file_hashes(&partial)?,
        });
        let text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())? + "\n";
        fs::write(partial.join("manifest.json"), text).map_err(|e| io(&partial, e))?;
        Ok(manifest)
    })();
    match written {
        Ok(manifest) => {
            fs::rename(&partial, out).map_err(|e| io(out, e))?;
            Ok(manifest)
        }
        Err(e) => {
            let _ = fs::remove_dir_all(&partial);
            Err(e)
        }
    }
}

/// Write a synthetic nine-seat bundle to `out`: random early weights on the
/// six-seat bundle `six`, a share of 0.1 of rows and classes left zero so the
/// untrained fallback is exercised.
pub fn synthetic_nine(out: &Path, six: &Path, seed: u64) -> Result<Value, String> {
    const SHAPE: [usize; 3] = crate::export::NINE_SHAPE;
    let mut rng = Pcg64::default_rng(&[seed]);
    let mut weights: Vec<u8> =
        (0..SHAPE.iter().product::<usize>()).map(|_| (rng.next_u64() % (u64::from(LEVELS) + 1)) as u8).collect();
    for row in weights.chunks_mut(SHAPE[2]) {
        if rng.random() < 0.1 {
            row.fill(0);
        }
    }
    let theirs: Value = serde_json::from_str(&fs::read_to_string(six.join("manifest.json")).map_err(|e| io(six, e))?)
        .map_err(|e| e.to_string())?;
    let files: Map<String, Value> = theirs["files"]
        .as_object()
        .ok_or("the six-seat bundle lists no files")?
        .iter()
        .map(|(k, v)| (k.clone(), v["sha256"].clone()))
        .collect();
    fs::create_dir_all(out).map_err(|e| io(out, e))?;
    fs::write(out.join("early.u8"), &weights).map_err(|e| io(out, e))?;
    let manifest = json!({
        "format": 1,
        "kind": crate::export::NINE_BUNDLE_KIND,
        "abstraction": crate::nine::NAME,
        "seats": SEATS,
        "builds_on": {"bundle": six.display().to_string(), "files": files, "table_set": theirs["cards"]["table_set"]},
        "rows": rows().into_iter().map(|(d, k, i, c)| json!([d, k, i, c])).collect::<Vec<Value>>(),
        "actions": ACTIONS,
        "strategy": {"levels": LEVELS, "shape": SHAPE},
        "checkpoint": {"iteration": null, "manifest_sha256": null, "strategy_sha256": null},
        "files": file_hashes(out)?,
        "software": {"git_commit": software()["commit"], "implementation": "rust"},
    });
    let text = serde_json::to_string_pretty(&manifest).map_err(|e| e.to_string())? + "\n";
    fs::write(out.join("manifest.json"), text).map_err(|e| io(out, e))?;
    Ok(manifest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::replay_record;

    #[test]
    fn sample_draws_from_a_pool_as_cpython_does() {
        // random.Random(5).sample(range(9), 4) in CPython 3.12.
        let mut rng = PythonRandom::new(5);
        assert_eq!(sample(&mut rng, 9, 4), [4, 5, 6, 7]);
        assert_eq!(sample(&mut rng, 7, 7), [6, 5, 4, 0, 1, 3, 2]);
    }

    #[test]
    fn the_policy_hands_repeat_and_replay() {
        let (mut a, mut b) = (Vec::new(), Vec::new());
        assert_eq!(write_policies(&mut a, 5, &[2, 6, 9], 3).unwrap(), 15);
        write_policies(&mut b, 5, &[2, 6, 9], 3).unwrap();
        assert_eq!(a, b);
        for line in String::from_utf8(a).unwrap().lines() {
            let (meta, record) = line.split_once('\t').unwrap();
            let meta: Value = serde_json::from_str(meta).unwrap();
            assert!([2, 6, 9].contains(&meta["bots"].as_array().unwrap().len()));
            let state = replay_record(&serde_json::from_str(record).unwrap()).unwrap();
            assert_eq!(dumps(&hand_record(&state)), record);
        }
    }

    #[test]
    fn the_policy_hands_are_the_ones_python_wrote() {
        // `differential policies --hands 20 --seed 0`'s SHA-256, as Python's
        // deleted writer wrote it (P9.3c), using the frozen `heuristic_v1` probe
        // (P10.2) to keep historical reproducibility verified byte for byte.
        use crate::simple::HeuristicV1;
        let mut kept: BTreeMap<&'static str, Box<dyn Bot>> = BTreeMap::new();
        kept.insert("heuristic", Box::new(HeuristicV1::new()));
        let mut players = Players { kept, main: None };
        let mut out = Vec::new();
        for &num_seats in &(2..=9).collect::<Vec<_>>() {
            let mut deals = PythonRandom::new(num_seats as u64);
            for _ in 0..20 {
                let config = random_config(&mut deals);
                let stacks = random_stacks(num_seats, &config, &mut deals);
                let dealt: Vec<usize> = (0..num_seats).filter(|&s| stacks[s].is_some_and(|x| x > 0)).collect();
                let button = *deals.choice(&dealt);
                let deck = shuffled_deck(&mut deals);
                let seats = (0..num_seats).map(|_| deals.choice(&SIMPLE).to_string()).collect();
                let seed = deals.getrandbits(64);
                let deal = Deal { config, stacks, seats, button, deck, seed };
                let (state, _) = play(&deal, &mut players).unwrap();
                writeln!(out, "{}\t{}", meta_line(&deal, None, false), dumps(&hand_record(&state))).unwrap();
            }
        }
        assert_eq!(
            format!("{:x}", Sha256::digest(&out)),
            "c0b3b5bd1079879eecba8caf3ee19138dc9c69b9b610f3bed197847bf35ccb2f"
        );
    }

    #[test]
    fn the_blueprints_play_as_pythons_did() {
        // `differential blueprint` on the synthetic heads-up bundle and
        // `multiway` on the synthetic six-seat one (`--decisions 600 --seed 0`),
        // as Python's deleted writers and policies wrote them on 2026-12-01
        // (P9.3c), using frozen `heuristic_v1` as the `"heuristic"` opponent
        // (P10.2) so blueprint parity with Python remains verified byte for byte.
        use crate::bundle::ServingBundle;
        use crate::multiway::MultiwayPolicy;
        use crate::policy::BlueprintPolicy;
        use crate::simple::HeuristicV1;
        let root = std::env::temp_dir().join(format!("rivermind-reference-blueprints-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        synthetic_bundle(&root.join("hu"), 0, "hu-m1", &[]).unwrap();
        synthetic_bundle(&root.join("six"), 0, "6max-s1", &[50]).unwrap();
        let hu = ServingBundle::open(root.join("hu"), true).unwrap();
        let six = ServingBundle::open(root.join("six"), true).unwrap();
        let cases: [(Box<dyn Bot>, Table, &str); 2] = [
            (
                Box::new(BlueprintPolicy::new(&hu).unwrap()),
                Table::HeadsUp,
                "847f92c527fcf9e33450e0036af9ae90e3d746f4115a0adafa826005e024d41b",
            ),
            (
                Box::new(MultiwayPolicy::new(&six, None).unwrap()),
                Table::Multiway(6),
                "558b6b4f493d10dc2ee48aea2b98e901eaa9271183649d51a833a3f8bbd50f91",
            ),
        ];
        for (blueprint, table, expected) in cases {
            let mut kept: BTreeMap<&'static str, Box<dyn Bot>> = BTreeMap::new();
            kept.insert("blueprint", blueprint);
            kept.insert("heuristic", Box::new(HeuristicV1::new()));
            let mut out = Vec::new();
            write_main(&mut out, &mut Players { kept, main: Some("blueprint") }, table, 600, 0).unwrap();
            assert_eq!(format!("{:x}", Sha256::digest(&out)), expected);
        }
        fs::remove_dir_all(&root).unwrap();
    }
}
