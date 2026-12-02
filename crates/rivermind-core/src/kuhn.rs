//! Kuhn poker in the trainer's terms (P9.3b), the small game whose answer is
//! known, for checking the MCCFR walks and the trainer by exploitability.
//!
//! A deck of `players + 1` cards, an ante of one chip each and one betting
//! round: in turn each player checks or bets one chip, and once someone has
//! bet, everyone else in turn after them calls or folds. The highest card
//! still in wins the pot. Payoffs are scaled by `SCALE`, so whole-chip regret
//! changes lose nothing that matters.
//!
//! Two players make the game of the deleted `test/engine/blueprint_helpers.py` (worth
//! −1/18 to seat 0): `heads_up` builds the same tree, node for node, walked
//! the heads-up way, and `game` builds it for the multiway walk. Three
//! players make three-player Kuhn poker (Szafron, Gibson and Sturtevant,
//! 2013), where the last seat has the edge. `nash_conv` measures a
//! profile exactly, by a best response for each seat over every deal.

use serde_json::json;

use crate::bundle::BundleError;
use crate::mccfr::{Deal, Dealer, TrainingGame, TrainingTree};
use crate::nprandom::Pcg64;

/// What a chip is worth in the trainer's arrays.
pub const SCALE: f64 = 100.0;

/// The betting tree of `players`-player Kuhn poker, nodes in depth-first order.
pub struct Kuhn {
    pub players: usize,
    /// Each node's seat to act, its first slot within the info set rows, and its two children (check or bet,
    /// or fold or call); a negative child `~t` is terminal `t`.
    pub player: Vec<usize>,
    pub offset: Vec<usize>,
    pub children: Vec<[i32; 2]>,
    /// Whether the node faces a bet (its first action folds), and what its seat has in.
    pub facing: Vec<bool>,
    pub contribution: Vec<i64>,
    pub history: Vec<String>,
    /// Each terminal's chips in by seat and the seats still in (a mask).
    pub terminal_in: Vec<Vec<i64>>,
    pub terminal_live: Vec<u16>,
}

struct Builder {
    kuhn: Kuhn,
}

impl Builder {
    /// Add the node or terminal reached with `chips` in, `live` seats left,
    /// `bettor` the seat that bet (if any) and `next` the seat to act.
    fn add(&mut self, history: String, chips: Vec<i64>, live: u16, bettor: Option<usize>, next: usize) -> i32 {
        let n = self.kuhn.players;
        let done = match bettor {
            None => history.len() == n,
            Some(b) => next == b,
        };
        if done || live.count_ones() == 1 {
            self.kuhn.terminal_in.push(chips);
            self.kuhn.terminal_live.push(live);
            return !(self.kuhn.terminal_in.len() as i32 - 1);
        }
        let v = self.kuhn.player.len();
        let offset = 2 * v;
        self.kuhn.player.push(next);
        self.kuhn.offset.push(offset);
        self.kuhn.children.push([0, 0]);
        self.kuhn.facing.push(bettor.is_some());
        self.kuhn.contribution.push(chips[next]);
        self.kuhn.history.push(history.clone());
        let after = (next + 1) % n;
        let kids = match bettor {
            None => {
                let check = self.add(format!("{history}k"), chips.clone(), live, None, after);
                let mut bet = chips;
                bet[next] += 1;
                [check, self.add(format!("{history}b"), bet, live, Some(next), after)]
            }
            Some(b) => {
                let fold = self.add(format!("{history}f"), chips.clone(), live & !(1 << next), Some(b), after);
                let mut call = chips;
                call[next] += 1;
                [fold, self.add(format!("{history}c"), call, live, Some(b), after)]
            }
        };
        self.kuhn.children[v] = kids;
        v as i32
    }
}

impl Kuhn {
    pub fn new(players: usize) -> Kuhn {
        assert!((2..=9).contains(&players), "Kuhn poker for 2 to 9 players");
        let mut b = Builder {
            kuhn: Kuhn {
                players,
                player: Vec::new(),
                offset: Vec::new(),
                children: Vec::new(),
                facing: Vec::new(),
                contribution: Vec::new(),
                history: Vec::new(),
                terminal_in: Vec::new(),
                terminal_live: Vec::new(),
            },
        };
        b.add(String::new(), vec![1; players], (1u16 << players) - 1, None, 0);
        b.kuhn
    }

    pub fn cards(&self) -> usize {
        self.players + 1
    }

    /// Slots in one card's row: two for each node.
    pub fn width(&self) -> usize {
        2 * self.player.len()
    }

    /// What `seat` wins at terminal `t` when seat *i* holds `cards[i]`, in chips.
    pub fn payoff(&self, t: usize, cards: &[usize], seat: usize) -> i64 {
        let chips = &self.terminal_in[t];
        let live = self.terminal_live[t];
        if live >> seat & 1 == 0 {
            return -chips[seat];
        }
        let best = (0..self.players).filter(|&s| live >> s & 1 == 1).max_by_key(|&s| cards[s]).unwrap_or(seat);
        if best == seat { chips.iter().sum::<i64>() - chips[seat] } else { -chips[seat] }
    }

    fn layout(&self, trees: Vec<TrainingTree>) -> TrainingGame {
        let width = self.width();
        let size = width * self.cards();
        TrainingGame {
            abstraction: format!("kuhn-{}", self.players),
            seats: self.players,
            buckets: [self.cards(), 1, 1, 1],
            size,
            base: vec![[0, size, size, size]],
            depth_weights: vec![1.0],
            trees,
            depths: vec![1],
            describe: json!({
                "abstraction": format!("kuhn-{}", self.players),
                "buckets": [self.cards(), 1, 1, 1],
                "size": size,
                "trees": [{"depth": 1, "sha256": format!("kuhn-{}", self.players)}],
            }),
            cards: KuhnDealer { cards: self.cards() }.describe(),
            engine: serde_json::Value::Null,
        }
    }

    fn columns(&self, multiway: bool) -> TrainingTree {
        let n = self.player.len();
        TrainingTree {
            depth: 1,
            sha256: format!("kuhn-{}", self.players),
            width: [self.width(), 0, 0, 0],
            player: self.player.iter().map(|&p| p as u8).collect(),
            street: vec![0; n],
            offset: self.offset.iter().map(|&o| o as u32).collect(),
            child_start: (0..=n).map(|v| 2 * v as u32).collect(),
            children: self.children.iter().flatten().copied().collect(),
            terminal_fold: self.terminal_live.iter().map(|m| m.count_ones() == 1).collect(),
            terminal_value: Vec::new(),
            multiway,
            contribution: Vec::new(),
            folds: Vec::new(),
            terminal_pot: Vec::new(),
            terminal_live: Vec::new(),
        }
    }

    /// The game for the multiway walk: each terminal's pot and what each seat still in has in.
    pub fn game(&self) -> TrainingGame {
        let mut tree = self.columns(true);
        for (t, chips) in self.terminal_in.iter().enumerate() {
            let live = self.terminal_live[t];
            let each: Vec<i64> = (0..self.players).filter(|&s| live >> s & 1 == 1).map(|s| chips[s]).collect();
            assert!(each.iter().all(|&c| c == each[0]), "the seats still in have the same in");
            tree.terminal_value.push(each[0] as f64 * SCALE);
            tree.terminal_pot.push(chips.iter().sum::<i64>() as f64 * SCALE);
        }
        tree.terminal_live = self.terminal_live.clone();
        tree.contribution = self.contribution.iter().map(|&c| c as f64 * SCALE).collect();
        tree.folds = self.facing.clone();
        self.layout(vec![tree])
    }

    /// The heads-up game, walked the heads-up way: a fold's value is what seat
    /// 0 wins, and a showdown's is what the winner wins (`kuhn_tree` in Python).
    pub fn heads_up(&self) -> TrainingGame {
        assert_eq!(self.players, 2, "the heads-up walk has two seats");
        let mut tree = self.columns(false);
        for (t, chips) in self.terminal_in.iter().enumerate() {
            let value = if tree.terminal_fold[t] { self.payoff(t, &[1, 0], 0) } else { chips[0] };
            tree.terminal_value.push(value as f64 * SCALE);
        }
        self.layout(vec![tree])
    }

    /// Each node and card's strategy from average-strategy sums laid out as
    /// `game` and `heads_up` lay them out, uniform where nothing was summed.
    pub fn profile(&self, sums: &[f64]) -> Vec<[f64; 2]> {
        let width = self.width();
        let mut out = Vec::with_capacity(self.player.len() * self.cards());
        for v in 0..self.player.len() {
            for card in 0..self.cards() {
                let slot = card * width + self.offset[v];
                let (a, b) = (sums[slot], sums[slot + 1]);
                out.push(if a + b > 0.0 { [a / (a + b), b / (a + b)] } else { [0.5, 0.5] });
            }
        }
        out
    }

    /// Every deal: the players' cards, distinct, from the deck.
    pub fn deals(&self) -> Vec<Vec<usize>> {
        let mut out = Vec::new();
        let mut cards = Vec::new();
        fn fill(k: usize, deck: usize, cards: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
            if cards.len() == k {
                out.push(cards.clone());
                return;
            }
            for c in 0..deck {
                if !cards.contains(&c) {
                    cards.push(c);
                    fill(k, deck, cards, out);
                    cards.pop();
                }
            }
        }
        fill(self.players, self.cards(), &mut cards, &mut out);
        out
    }

    /// Each seat's expected winnings in chips when everyone plays `profile`.
    pub fn values(&self, profile: &[[f64; 2]]) -> Vec<f64> {
        let deals = self.deals();
        let mut out = vec![0.0; self.players];
        for cards in &deals {
            for (seat, o) in out.iter_mut().enumerate() {
                *o += self.expect(0, cards, seat, profile, None) / deals.len() as f64;
            }
        }
        out
    }

    /// `seat`'s expected winnings from `node` on, everyone playing `profile`,
    /// or `seat` itself choosing `choice[node]` where one is given.
    fn expect(&self, node: i32, cards: &[usize], seat: usize, profile: &[[f64; 2]], choice: Option<&[usize]>) -> f64 {
        if node < 0 {
            return self.payoff((!node) as usize, cards, seat) as f64;
        }
        let v = node as usize;
        let p = self.player[v];
        if let Some(choice) = choice
            && p == seat
        {
            return self.expect(self.children[v][choice[v]], cards, seat, profile, Some(choice));
        }
        let sigma = profile[v * self.cards() + cards[p]];
        (0..2)
            .filter(|&a| sigma[a] > 0.0)
            .map(|a| sigma[a] * self.expect(self.children[v][a], cards, seat, profile, choice))
            .sum()
    }

    /// What `seat` wins in chips by its best response to everyone else playing
    /// `profile`: for each of its cards, the best action at each of its nodes,
    /// chosen from the deepest node up, weighing every deal of the other cards.
    pub fn best_response(&self, seat: usize, profile: &[[f64; 2]]) -> f64 {
        let deals = self.deals();
        let mut total = 0.0;
        for card in 0..self.cards() {
            let mine: Vec<&Vec<usize>> = deals.iter().filter(|d| d[seat] == card).collect();
            let mut choice = vec![0usize; self.player.len()];
            // Children follow their parents in depth-first order, so going backwards settles each node's subtree first.
            for v in (0..self.player.len()).rev().filter(|&v| self.player[v] == seat) {
                let worth = |a: usize, choice: &[usize]| -> f64 {
                    mine.iter()
                        .map(|cards| {
                            self.reach(v, cards, seat, profile)
                                * self.expect(self.children[v][a], cards, seat, profile, Some(choice))
                        })
                        .sum()
                };
                choice[v] = if worth(1, &choice) > worth(0, &choice) { 1 } else { 0 };
            }
            total += mine.iter().map(|cards| self.expect(0, cards, seat, profile, Some(&choice))).sum::<f64>();
        }
        total / deals.len() as f64
    }

    /// The chance that everyone but `seat` plays to `node` with `cards`.
    fn reach(&self, node: usize, cards: &[usize], seat: usize, profile: &[[f64; 2]]) -> f64 {
        let mut chance = 1.0;
        let mut v = node;
        // A node's parent comes before it in depth-first order.
        while let Some((u, a)) =
            (0..v).find_map(|u| self.children[u].iter().position(|&c| c == v as i32).map(|a| (u, a)))
        {
            if self.player[u] != seat {
                chance *= profile[u * self.cards() + cards[self.player[u]]][a];
            }
            v = u;
        }
        chance
    }

    /// How much every seat together gains by its best response (NashConv), in chips: 0 at an equilibrium.
    /// With two players it is Python's `exploitability`.
    pub fn nash_conv(&self, profile: &[[f64; 2]]) -> f64 {
        let values = self.values(profile);
        (0..self.players).map(|seat| self.best_response(seat, profile) - values[seat]).sum()
    }
}

/// Deals Kuhn poker's cards as Python's `KuhnDealer` does: a row of
/// `cards` doubles per deal, whose order (`argsort`) is the deck.
pub struct KuhnDealer {
    pub cards: usize,
}

impl KuhnDealer {
    pub fn describe(&self) -> serde_json::Value {
        // Python's two-player dealer; more cards name themselves.
        if self.cards == 3 {
            json!({"kind": "kuhn", "sha256": {"kuhn": "0"}})
        } else {
            json!({"kind": "kuhn", "cards": self.cards, "sha256": {"kuhn": "0"}})
        }
    }

    fn order(&self, rng: &mut Pcg64) -> Vec<usize> {
        let keys: Vec<f64> = (0..self.cards).map(|_| rng.random()).collect();
        let mut order: Vec<usize> = (0..self.cards).collect();
        order.sort_by(|&a, &b| keys[a].total_cmp(&keys[b]).then(a.cmp(&b)));
        order
    }
}

impl Dealer for KuhnDealer {
    fn deal(&self, rng: &mut Pcg64, n: usize) -> Result<Vec<Deal>, BundleError> {
        Ok((0..n)
            .map(|_| {
                let order = self.order(rng);
                let mut buckets = [0usize; 8];
                buckets[0] = order[0];
                buckets[4] = order[1];
                Deal { buckets, outcome: (order[0] > order[1]) as i64 - (order[0] < order[1]) as i64 }
            })
            .collect())
    }

    fn deal_seats(&self, rng: &mut Pcg64, n: usize, seats: usize) -> Result<(Vec<usize>, Vec<u16>), BundleError> {
        if seats >= self.cards {
            return Err(BundleError(format!("{seats} seats need more than {} cards", self.cards)));
        }
        let (mut buckets, mut ranks) = (Vec::with_capacity(4 * n * seats), Vec::with_capacity(n * seats));
        for _ in 0..n {
            let order = self.order(rng);
            for &card in &order[..seats] {
                buckets.extend([card, 0, 0, 0]);
                ranks.push((self.cards - 1 - card) as u16); // lower ranks are better
            }
        }
        Ok((buckets, ranks))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mccfr::{Chunk, ChunkResult, run_chunk};
    use crate::train::{Scheme, Settings, Trainer};

    /// The settings of Python's Kuhn tests (`kuhn_settings`).
    fn settings() -> Settings {
        Settings {
            chunk_size: 100,
            chunks_per_batch: 4,
            discount_every: 2_000,
            discount_until: 40_000,
            prune_after: 1_000_000_000,
            prune_threshold: -500,
            regret_floor: -600,
            ..Settings::default()
        }
    }

    fn run_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("rivermind-kuhn-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn train(game: &TrainingGame, dealer: &KuhnDealer, settings: Settings, until: u64, name: &str) -> Vec<f64> {
        let dir = run_dir(name);
        let mut trainer = Trainer::new(&dir, settings, game, dealer, 4).unwrap();
        trainer.train(until, None, 1, |_| {}).unwrap();
        let sums = trainer.strategy.clone();
        drop(trainer);
        std::fs::remove_dir_all(&dir).unwrap();
        sums
    }

    #[test]
    fn the_heads_up_tree_is_pythons() {
        let kuhn = Kuhn::new(2);
        assert_eq!(kuhn.history, ["", "k", "kb", "b"]);
        assert_eq!(kuhn.offset, [0, 2, 4, 6]);
        let tree = &kuhn.heads_up().trees[0];
        assert_eq!(tree.children, [1, 3, !0, 2, !1, !2, !3, !4]);
        assert_eq!(tree.terminal_fold, [false, true, false, true, false]);
        assert_eq!(tree.terminal_value, [100.0, -100.0, 200.0, 100.0, 200.0]);
    }

    #[test]
    fn three_player_kuhn_has_its_twelve_info_set_nodes() {
        // Szafron et al.: 4 nodes for each player, 48 info sets with four cards.
        let kuhn = Kuhn::new(3);
        assert_eq!(kuhn.player.len(), 12);
        assert!((0..3).all(|p| kuhn.player.iter().filter(|&&q| q == p).count() == 4));
        assert_eq!(kuhn.terminal_in.len(), 13);
        // Zero-sum at every terminal and deal.
        for cards in kuhn.deals() {
            for t in 0..kuhn.terminal_in.len() {
                assert_eq!((0..3).map(|s| kuhn.payoff(t, &cards, s)).sum::<i64>(), 0);
            }
        }
    }

    #[test]
    fn best_responses_are_checked_against_every_pure_strategy() {
        // With two and three players, on the uniform profile and a lopsided one,
        // the backward best response wins what the best of a seat's pure
        // strategies (2^8 and 2^16 of them) wins.
        for players in [2, 3] {
            let kuhn = Kuhn::new(players);
            let (nodes, cards) = (kuhn.player.len(), kuhn.cards());
            let lopsided: Vec<[f64; 2]> =
                (0..nodes * cards).map(|k| [(k * 7 % 10) as f64 / 10.0, 1.0 - (k * 7 % 10) as f64 / 10.0]).collect();
            for profile in [vec![[0.5, 0.5]; nodes * cards], lopsided] {
                for seat in 0..players {
                    let mine: Vec<usize> = (0..nodes).filter(|&v| kuhn.player[v] == seat).collect();
                    let mut best = f64::MIN;
                    for bits in 0..1u32 << (mine.len() * cards) {
                        let mut pure = profile.clone();
                        for (i, &v) in mine.iter().enumerate() {
                            for card in 0..cards {
                                let a = (bits >> (cards * i + card) & 1) as usize;
                                pure[v * cards + card] = if a == 0 { [1.0, 0.0] } else { [0.0, 1.0] };
                            }
                        }
                        best = best.max(kuhn.values(&pure)[seat]);
                    }
                    assert!(
                        (kuhn.best_response(seat, &profile) - best).abs() < 1e-12,
                        "{players} players, seat {seat}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_known_equilibrium_has_no_exploitability() {
        // Kuhn's family with alpha = 1/3: seat 0 bets the king 3α, bluffs the jack α,
        // calls with the king; seat 1 bets the king after a check, bluffs the jack a third, calls a bet
        // with the queen a third.
        let a = 1.0 / 3.0;
        let kuhn = Kuhn::new(2);
        let mut profile = vec![[0.5, 0.5]; 12];
        let mut set = |v: usize, card: usize, bet: f64| profile[v * 3 + card] = [1.0 - bet, bet];
        set(0, 0, a);
        set(0, 1, 0.0);
        set(0, 2, 3.0 * a);
        set(2, 0, 0.0);
        set(2, 1, a + 1.0 / 3.0);
        set(2, 2, 1.0);
        set(1, 0, 1.0 / 3.0);
        set(1, 1, 0.0);
        set(1, 2, 1.0);
        set(3, 0, 0.0);
        set(3, 1, 1.0 / 3.0);
        set(3, 2, 1.0);
        assert!(kuhn.nash_conv(&profile).abs() < 1e-12);
        assert!((kuhn.values(&profile)[0] + 1.0 / 18.0).abs() < 1e-12);
    }

    fn digests(r: &ChunkResult) -> ([String; 4], u64) {
        (r.digests(), r.nodes)
    }

    #[test]
    fn the_multiway_walk_plays_two_player_kuhn_as_the_heads_up_walk() {
        let kuhn = Kuhn::new(2);
        let (hu, multi) = (kuhn.heads_up(), kuhn.game());
        let dealer = KuhnDealer { cards: 3 };
        let (mut a, mut b) = (vec![0i32; hu.size], vec![0i32; multi.size]);
        for k in 0..6u64 {
            let prune_after = if k < 3 { u64::MAX } else { 0 };
            let c = Chunk {
                index: k,
                first: 100 * k,
                size: 100,
                seed: 3,
                prune_after,
                prune_probability: 0.9,
                prune_threshold: -50,
            };
            let (x, y) = (run_chunk(&hu, &a, &dealer, &c).unwrap(), run_chunk(&multi, &b, &dealer, &c).unwrap());
            assert_eq!(digests(&x), digests(&y), "chunk {k}");
            for (r, res) in [(&mut a, &x), (&mut b, &y)] {
                for (&slot, &d) in res.regret_slots.iter().zip(&res.regret_deltas) {
                    r[slot as usize] += d as i32;
                }
            }
        }
    }

    #[test]
    fn mccfr_finds_kuhn_pokers_equilibrium() {
        // Python's `test_mccfr_finds_kuhn_pokers_equilibrium`: 300,000 iterations
        // in batches of 400 left an exploitability of 0.011 there (rivermind/AGENTS.md).
        let kuhn = Kuhn::new(2);
        let sums = train(&kuhn.heads_up(), &KuhnDealer { cards: 3 }, settings(), 300_000, "hu");
        let profile = kuhn.profile(&sums);
        let exploitability = kuhn.nash_conv(&profile);
        eprintln!("two-player Kuhn: exploitability {exploitability:.5}, value {:.5}", kuhn.values(&profile)[0]);
        assert!(exploitability < 0.02, "{exploitability}");
        assert!((kuhn.values(&profile)[0] + 1.0 / 18.0).abs() < 0.005);
        // At equilibrium seat 1 always calls a bet with the king and never with the jack.
        assert!(profile[3 * 3 + 2][1] > 0.97 && profile[3 * 3][1] < 0.03);
    }

    #[test]
    fn pruning_still_converges() {
        let kuhn = Kuhn::new(2);
        let dir = run_dir("prune");
        let settings = Settings { prune_after: 50_000, ..settings() };
        let (game, dealer) = (kuhn.heads_up(), KuhnDealer { cards: 3 });
        let mut trainer = Trainer::new(&dir, settings, &game, &dealer, 2).unwrap();
        trainer.train(300_000, None, 1, |_| {}).unwrap();
        assert!(kuhn.nash_conv(&kuhn.profile(&trainer.strategy)) < 0.02);
        assert!(*trainer.regrets.iter().min().unwrap() >= -600); // the floor
        drop(trainer);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn bytes(trainer: &Trainer) -> (Vec<i32>, Vec<u64>) {
        (trainer.regrets.clone(), trainer.strategy.iter().map(|x| x.to_bits()).collect())
    }

    #[test]
    fn a_run_is_the_same_whatever_the_workers_and_where_it_was_resumed() {
        // Python's `test_a_run_does_not_depend_on_the_number_of_workers` and
        // `test_resuming_reproduces_an_uninterrupted_run`, on both walks.
        let linear = Settings { prune_after: 8_000, discount_every: 1_600, discount_until: 8_000, ..settings() };
        let predictive = Settings { scheme: Scheme::Predictive, discount_every: 400, ..linear.clone() };
        for (players, settings) in [(2, &linear), (3, &linear), (2, &predictive), (3, &predictive)] {
            let kuhn = Kuhn::new(players);
            let game = if players == 2 { kuhn.heads_up() } else { kuhn.game() };
            let dealer = KuhnDealer { cards: kuhn.cards() };
            let (one, many, split) = (run_dir("one"), run_dir("many"), run_dir("split"));
            let mut straight = Trainer::new(&one, settings.clone(), &game, &dealer, 1).unwrap();
            straight.train(16_000, None, 1, |_| {}).unwrap();
            let mut wide = Trainer::new(&many, settings.clone(), &game, &dealer, 3).unwrap();
            wide.train(16_000, None, 1, |_| {}).unwrap();
            assert!(bytes(&straight) == bytes(&wide), "{players} players");
            assert!(straight.prediction == wide.prediction);
            let mut first = Trainer::new(&split, settings.clone(), &game, &dealer, 2).unwrap();
            first.train(5_900, Some(2_400), 3, |_| {}).unwrap(); // stops at 6,000: whole batches of 400
            assert_eq!(first.iteration, 6_000);
            drop(first);
            // Another test's child process, forked before it execs `git`, can hold a copy of
            // the lock's descriptor for a moment under heavy load: wait for it, bounded by time.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            let mut resumed = loop {
                match Trainer::resume(&split, &game, &dealer, 4) {
                    Err(e) if e.starts_with("another trainer") && std::time::Instant::now() < deadline => {
                        std::thread::sleep(std::time::Duration::from_millis(20));
                    }
                    other => break other.unwrap(),
                }
            };
            assert_eq!((resumed.iteration, &resumed.settings), (6_000, settings));
            resumed.train(16_000, None, 1, |_| {}).unwrap();
            assert!(bytes(&straight) == bytes(&resumed), "{players} players, resumed");
            assert!(straight.prediction == resumed.prediction);
            if settings.scheme == Scheme::Predictive {
                // CFR+'s floor: no regret below zero, and the prediction is used.
                assert!(*straight.regrets.iter().min().unwrap() >= 0);
                assert!(straight.prediction.iter().any(|&m| m < 0));
            }
            drop((straight, wide, resumed));
            for dir in [one, many, split] {
                std::fs::remove_dir_all(dir).unwrap();
            }
        }
    }

    #[test]
    fn mccfr_finds_three_player_kuhn_pokers_equilibrium() {
        // The multiway walk on three-player Kuhn poker: NashConv 0.029 after
        // 300,000 iterations, 0.013 after 1,000,000, 0.0054 after 10,000,000.
        // MCCFR's guarantee is for two players; here it is measured.
        let kuhn = Kuhn::new(3);
        let sums = train(&kuhn.game(), &KuhnDealer { cards: 4 }, settings(), 1_000_000, "three");
        let profile = kuhn.profile(&sums);
        let (conv, values) = (kuhn.nash_conv(&profile), kuhn.values(&profile));
        eprintln!("three-player Kuhn: NashConv {conv:.5}, values {values:?}");
        assert!(conv < 0.02, "{conv}");
        assert!(values.iter().sum::<f64>().abs() < 1e-9 && values[2] > 0.0, "{values:?}");
    }

    #[test]
    fn discounted_and_predictive_cfr_beat_linear_cfr_on_kuhn_poker() {
        // P9.3b's third criterion. At two and three players, discounting at every
        // batch, three seeds and 300,000 iterations each: DCFR's and predictive
        // CFR+'s mean NashConv are well below linear CFR's, and at two players
        // predictive CFR+'s is well below DCFR's (`measure_schemes`, five seeds:
        // linear 0.0119, DCFR 0.0086, PCFR+ 0.0045 at two players; 0.0310,
        // 0.0165 and 0.0174 at three).
        for players in [2, 3] {
            let kuhn = Kuhn::new(players);
            let game = if players == 2 { kuhn.heads_up() } else { kuhn.game() };
            let dealer = KuhnDealer { cards: kuhn.cards() };
            let mean = |scheme: Scheme| -> f64 {
                (0..3u64)
                    .map(|seed| {
                        let st =
                            Settings { seed, scheme, discount_every: 400, discount_until: u64::MAX / 2, ..settings() };
                        let name = format!("{}-{players}-{seed}", scheme.name());
                        kuhn.nash_conv(&kuhn.profile(&train(&game, &dealer, st, 300_000, &name)))
                    })
                    .sum::<f64>()
                    / 3.0
            };
            let (linear, discounted, predictive) =
                (mean(Scheme::Linear), mean(Scheme::Discounted), mean(Scheme::Predictive));
            eprintln!("{players}-player Kuhn: linear {linear:.5}, dcfr {discounted:.5}, pcfr+ {predictive:.5}");
            assert!(discounted < 0.85 * linear, "{players} players: dcfr {discounted}, linear {linear}");
            assert!(predictive < 0.85 * linear, "{players} players: pcfr+ {predictive}, linear {linear}");
            if players == 2 {
                assert!(predictive < 0.75 * discounted, "pcfr+ {predictive}, dcfr {discounted}");
            }
        }
    }

    #[test]
    #[ignore = "a measurement: cargo test --release --lib kuhn::tests::measure_schemes -- --ignored --nocapture"]
    fn measure_schemes() {
        // Mean NashConv over five seeds, batches of 400, discounting at every
        // batch, for each scheme at 100,000, 300,000 and 1,000,000 iterations.
        for players in [2, 3] {
            let kuhn = Kuhn::new(players);
            let game = if players == 2 { kuhn.heads_up() } else { kuhn.game() };
            let dealer = KuhnDealer { cards: kuhn.cards() };
            for scheme in [Scheme::Linear, Scheme::Discounted, Scheme::Predictive] {
                let cells: Vec<String> = [100_000u64, 300_000, 1_000_000]
                    .iter()
                    .map(|&until| {
                        let mean = (0..5u64)
                            .map(|seed| {
                                let st = Settings {
                                    seed,
                                    scheme,
                                    discount_every: 400,
                                    discount_until: u64::MAX / 2,
                                    ..settings()
                                };
                                let name = format!("m-{}-{players}-{seed}-{until}", scheme.name());
                                kuhn.nash_conv(&kuhn.profile(&train(&game, &dealer, st, until, &name)))
                            })
                            .sum::<f64>()
                            / 5.0;
                        format!("{mean:.4}")
                    })
                    .collect();
                eprintln!("{players} players, {}: {}", scheme.name(), cells.join(", "));
            }
        }
    }
}
