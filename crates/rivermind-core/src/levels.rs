//! Difficulty levels (P5.7): RiverMind Medium, a format's champion mixed with
//! RiverMind Easy. A port of `rivermind/bots/levels.py` (P9.3c), which wrote
//! Python's hands of Medium byte for byte; `bots-reference medium` writes them now.
//!
//! Medium plays each hand as one bot or the other: at its first decision in a
//! hand it draws once from the generator it is given, and plays the whole hand
//! as the champion when the draw is below `share` and as RiverMind Easy
//! otherwise. A hand is never split between them. A hand is told from the next
//! as the blueprint policies tell them.

use std::collections::BTreeMap;

use crate::policy::{HandKey, PolicyError, hand_key};
use crate::pyrandom::PythonRandom;
use crate::simple::{Bot, Heuristic};
use crate::state::{Action, ActionRecord};
use crate::view::SeatView;

/// The share of hands Medium plays as the champion.
pub const MEDIUM_SHARE: f64 = 0.5;
/// Hands remembered at once; a table has one in progress per seat.
pub const MEMORY: usize = 64;

/// Plays each hand as `strong` with probability `share`, otherwise as `weak`.
pub struct Mixed<'a> {
    pub strong: Box<dyn Bot + 'a>,
    pub weak: Box<dyn Bot + 'a>,
    pub share: f64,
    /// Hands played as each bot: `strong` and `weak`.
    pub hands: BTreeMap<String, u64>,
    /// Whether the last decision was the strong bot's.
    pub last_strong: Option<bool>,
    memory: Vec<(HandKey, bool, Vec<ActionRecord>)>,
}

impl<'a> Mixed<'a> {
    pub fn new(strong: Box<dyn Bot + 'a>, weak: Box<dyn Bot + 'a>, share: f64) -> Result<Mixed<'a>, PolicyError> {
        if !(0.0..=1.0).contains(&share) {
            return Err(PolicyError("share must be between 0 and 1".into()));
        }
        Ok(Mixed { strong, weak, share, hands: BTreeMap::new(), last_strong: None, memory: Vec::new() })
    }

    fn choice(&mut self, view: &SeatView, rng: &mut PythonRandom) -> bool {
        let key = hand_key(view);
        let found = self.memory.iter().position(|(k, _, _)| *k == key);
        let fresh =
            |seen: &Vec<ActionRecord>| view.actions.len() < seen.len() || view.actions[..seen.len()] != seen[..];
        let at = match found {
            Some(i) if !fresh(&self.memory[i].2) => {
                let entry = self.memory.remove(i);
                self.memory.push(entry);
                self.memory.len() - 1
            }
            _ => {
                let strong = rng.random() < self.share;
                *self.hands.entry(if strong { "strong" } else { "weak" }.into()).or_insert(0) += 1;
                match found {
                    // A later hand with the same key keeps the old one's place, as an `OrderedDict` does.
                    Some(i) => {
                        self.memory[i].1 = strong;
                        i
                    }
                    None => {
                        self.memory.push((key, strong, Vec::new()));
                        while self.memory.len() > MEMORY {
                            self.memory.remove(0);
                        }
                        self.memory.len() - 1
                    }
                }
            }
        };
        self.memory[at].2 = view.actions.clone();
        self.memory[at].1
    }
}

impl Bot for Mixed<'_> {
    fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        if view.legal.is_none() {
            return Err(PolicyError(format!("S{} is not the seat to act", view.seat)));
        }
        let strong = self.choice(view, rng);
        self.last_strong = Some(strong);
        if strong { self.strong.act(view, rng) } else { self.weak.act(view, rng) }
    }

    fn new_hand(&mut self) {
        self.memory.clear();
        self.strong.new_hand();
        self.weak.new_hand();
    }

    /// The strong bot's statistics, with the hands played as each bot (`hands_strong`, `hands_weak`).
    fn stats(&self) -> Option<BTreeMap<String, u64>> {
        let mut out = self.strong.stats().unwrap_or_default();
        for (kind, &count) in &self.hands {
            out.insert(format!("hands_{kind}"), count);
        }
        Some(out)
    }

    fn last_strong(&self) -> Option<bool> {
        self.last_strong
    }

    /// The strong bot's probabilities when it made the last decision.
    fn last_probabilities(&self) -> Option<Vec<f64>> {
        if self.last_strong == Some(true) { self.strong.last_probabilities() } else { None }
    }
}

/// RiverMind Medium for a champion: half its hands as the champion, half as RiverMind Easy.
pub fn medium<'a>(champion: Box<dyn Bot + 'a>) -> Mixed<'a> {
    Mixed::new(champion, Box::new(Heuristic::new()), MEDIUM_SHARE).expect("the share is valid")
}
