//! AIVAT for heads-up duplicate matches (P9.1; in Rust, P9.3c): a port of
//! `rivermind/bots/aivat.py` with its default, chance corrections only.
//!
//! AIVAT (Burch et al., 2018) lowers the variance of a match's result without
//! biasing it. From each hand's winnings it subtracts correction terms with
//! expectation zero: at every chance event, the value after it less the value
//! expected over every way it could have fallen. Any value function keeps the
//! estimate unbiased; a good one removes much of the luck.
//!
//! The value function is the **check-down value** for the seat on the button,
//! with both hands known: its showdown equity on the board so far, times the
//! pot once the bets are matched, less its own matched chips; a fold is the
//! hand's real result. The equity is exact from the flop on, enumerating every
//! runout, and estimated before it from 1,000 random boards drawn as NumPy's
//! `choice` draws them, so a match's AIVAT result is Python's to the last bit.
//! Chance events are the flop, turn and river cards, a board run out after an
//! all-in included. The deal itself is left to the duplicate format.
//!
//! Python can also correct a blueprint's decisions (`correct_actions`); its
//! check-down value takes every raise as called, which measured worse, so it
//! is off by default there and not ported.

use std::collections::HashMap;

use crate::cards::Card;
use crate::evaluator::evaluate;
use crate::nprandom::Pcg64;
use crate::pyrandom::PythonRandom;
use crate::simple::Bot;
use crate::state::{HandConfig, HandState, apply, start_hand};
use crate::view::seat_view;

/// Random boards for the equity before the flop (`lbr.SAMPLES`).
pub const SAMPLES: usize = 1_000;

/// The button's check-down value in one hand, both hands known.
pub struct CheckDown {
    hole: [Card; 2],
    other: [Card; 2],
    start: [i64; 2],
    rng: Pcg64,
    samples: usize,
    equity: HashMap<Vec<Card>, f64>,
}

fn choose(n: u64, k: u64) -> u64 {
    (0..k).fold(1, |acc, i| acc * (n - i) / (i + 1))
}

/// Every `k`-card combination of `cards`, in `itertools.combinations` order.
fn combinations(cards: &[Card], k: usize, out: &mut Vec<Vec<Card>>) {
    fn go(cards: &[Card], k: usize, start: usize, current: &mut Vec<Card>, out: &mut Vec<Vec<Card>>) {
        if current.len() == k {
            out.push(current.clone());
            return;
        }
        for i in start..cards.len() {
            current.push(cards[i]);
            go(cards, k, i + 1, current, out);
            current.pop();
        }
    }
    go(cards, k, 0, &mut Vec::with_capacity(k), out);
}

impl CheckDown {
    pub fn new(state: &HandState, rng: Pcg64, samples: usize) -> Result<CheckDown, String> {
        let (Some(hole), Some(other)) = (state.hole_cards[0], state.hole_cards[1]) else {
            return Err("AIVAT needs both hands".into());
        };
        let start = [state.starting_stacks[0].unwrap_or(0), state.starting_stacks[1].unwrap_or(0)];
        Ok(CheckDown { hole, other, start, rng, samples, equity: HashMap::new() })
    }

    /// Seat 0's chance of winning a showdown (ties half) against seat 1's hand, the board finished
    /// as `lbr.Showdowns` finishes it: every runout from the flop on, or when there are few enough;
    /// otherwise `samples` drawn without replacement from the cards seat 0 cannot see in use.
    pub fn equity(&mut self, board: &[Card]) -> f64 {
        if let Some(&found) = self.equity.get(board) {
            return found;
        }
        let seen: Vec<Card> = self.hole.iter().chain(board).copied().collect();
        let unseen: Vec<Card> = (0..52).filter(|c| !seen.contains(c)).collect();
        let need = 5 - board.len();
        let mut runouts = Vec::new();
        if board.len() >= 3 || choose(unseen.len() as u64, need as u64) <= self.samples as u64 {
            combinations(&unseen, need, &mut runouts);
        } else {
            for _ in 0..self.samples {
                let picked = self.rng.choice_without_replacement(unseen.len(), need);
                runouts.push(picked.into_iter().map(|i| unseen[i]).collect());
            }
        }
        let (mut wins, mut counted) = (0.0f64, 0.0f64);
        let mut mine: Vec<Card> = self.hole.iter().chain(board).copied().collect();
        let mut theirs: Vec<Card> = self.other.iter().chain(board).copied().collect();
        let fixed = mine.len();
        for runout in &runouts {
            if runout.iter().any(|c| self.other.contains(c)) {
                continue;
            }
            mine.truncate(fixed);
            theirs.truncate(fixed);
            mine.extend(runout);
            theirs.extend(runout);
            let (ours, them) = (evaluate(&mine), evaluate(&theirs));
            wins += if ours < them {
                1.0
            } else if ours == them {
                0.5
            } else {
                0.0
            };
            counted += 1.0;
        }
        let found = if counted > 0.0 { wins / counted } else { 0.5 };
        self.equity.insert(board.to_vec(), found);
        found
    }

    /// Seat 0's value of `state` with its equity on `board`: the real result after a fold, otherwise the matched pot's share.
    pub fn value(&mut self, state: &HandState, board: &[Card]) -> f64 {
        if let Some(result) = &state.result
            && !result.showdown
        {
            return (state.final_stacks()[0].unwrap_or(0) - self.start[0]) as f64;
        }
        let top = state.contributions.iter().copied().max().unwrap_or(0);
        let matched = top.min(self.start[0]).min(top.min(self.start[1])) as f64;
        self.equity(board) * 2.0 * matched - matched
    }
}

/// A heads-up hand with seat 0 on the button, played as the duplicate match
/// plays it, with AIVAT's chance corrections: each seat's winnings, whether it
/// reached showdown, and seat 0's corrected winnings (`aivat.play_hand`).
pub fn play_hand(
    bots: &mut [&mut (dyn Bot + '_)],
    rngs: &mut [PythonRandom],
    deck: &[Card],
    stack: i64,
    config: HandConfig,
    cards: Pcg64,
) -> Result<(i64, i64, bool, f64), String> {
    for bot in bots.iter_mut() {
        bot.new_hand();
    }
    let mut state = start_hand(config, &[Some(stack), Some(stack)], 0, deck).map_err(|e| e.0)?;
    let mut values = CheckDown::new(&state, cards, SAMPLES)?;
    let mut correction = 0.0;
    while let Some(seat) = state.to_act {
        let action = bots[seat].act(&seat_view(&state, seat), &mut rngs[seat]).map_err(|e| e.0)?;
        let after = apply(&state, action).map_err(|e| e.0)?;
        let showdown = after.result.as_ref().is_some_and(|r| r.showdown);
        if after.board != state.board || showdown {
            // Chance: the cards just dealt, against every way they could have fallen.
            let actual = if after.result.is_some() {
                (after.final_stacks()[0].unwrap_or(0) - stack) as f64
            } else {
                values.value(&after, &after.board)
            };
            correction += actual - values.value(&after, &state.board);
        }
        state = after;
    }
    let result = state.result.as_ref().ok_or("a finished hand without a result")?;
    let finals = state.final_stacks();
    let w0 = finals[0].unwrap_or(0) - stack;
    Ok((w0, finals[1].unwrap_or(0) - stack, result.showdown, w0 as f64 - correction))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::cards;
    use crate::state::Action;

    fn hand(deck_front: &str) -> HandState {
        // Heads-up the big blind (seat 1) is dealt first: seat 1 gets the first and third cards, seat 0 the others.
        let front = cards(deck_front).unwrap();
        let mut deck = front.clone();
        deck.extend((0..52).filter(|c| !front.contains(c)));
        start_hand(HandConfig::new(50, 100, 0).unwrap(), &[Some(10_000), Some(10_000)], 0, &deck).unwrap()
    }

    #[test]
    fn equity_is_exact_on_a_finished_board() {
        let state = hand("Kd As Kc Ah");
        let mut values = CheckDown::new(&state, Pcg64::default_rng(&[0]), SAMPLES).unwrap();
        assert_eq!(values.hole, cards("As Ah").unwrap()[..]);
        assert_eq!(values.equity(&cards("2c 7d 9h Js 3s").unwrap()), 1.0);
        assert_eq!(values.equity(&cards("Kh Ks 2d 7c 9d").unwrap()), 0.0);
        // A board that plays for both splits the pot.
        assert_eq!(values.equity(&cards("2c 3d 4h 5s 6c").unwrap()), 0.5);
    }

    #[test]
    fn equity_enumerates_the_flop() {
        // Aces against kings with no king or ace to come: only runouts that beat aces count against them.
        let state = hand("Kd As Kc Ah");
        let mut values = CheckDown::new(&state, Pcg64::default_rng(&[0]), SAMPLES).unwrap();
        let flop = cards("2c 7d 9h").unwrap();
        let equity = values.equity(&flop);
        let (mut wins, mut counted) = (0.0, 0.0);
        let unseen: Vec<Card> = (0..52).filter(|c| !values.hole.contains(c) && !flop.contains(c)).collect();
        for (i, &a) in unseen.iter().enumerate() {
            for &b in &unseen[i + 1..] {
                if values.other.contains(&a) || values.other.contains(&b) {
                    continue;
                }
                let mine = [values.hole[0], values.hole[1], flop[0], flop[1], flop[2], a, b];
                let theirs = [values.other[0], values.other[1], flop[0], flop[1], flop[2], a, b];
                let (x, y) = (evaluate(&mine), evaluate(&theirs));
                wins += if x < y {
                    1.0
                } else if x == y {
                    0.5
                } else {
                    0.0
                };
                counted += 1.0;
            }
        }
        assert_eq!(counted, 990.0); // C(45, 2): the 47 unseen less the opponent's two
        assert_eq!(equity, wins / counted);
    }

    /// A hand checked down to a board of `count` cards, from a deck shuffled by `seed`.
    fn checked_to(count: usize, seed: u64) -> HandState {
        let mut deck: Vec<Card> = (0..52).collect();
        PythonRandom::new(seed).shuffle(&mut deck);
        let config = HandConfig::new(50, 100, 0).unwrap();
        let mut state = start_hand(config, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        state = apply(&state, Action::CALL).unwrap();
        while state.board.len() < count {
            state = apply(&state, Action::CHECK).unwrap();
        }
        state
    }

    /// The check-down value before a card is exactly the mean of its values after every card that could come.
    #[test]
    fn the_chance_correction_has_expectation_zero() {
        for count in [3, 4] {
            for seed in 0..3 {
                let state = checked_to(count, seed);
                let mut values = CheckDown::new(&state, Pcg64::default_rng(&[0]), SAMPLES).unwrap();
                let before = values.value(&state, &state.board);
                let hidden: Vec<Card> = state.hole_cards.iter().flatten().flatten().copied().collect();
                let mut after = Vec::new();
                for c in (0..52).filter(|c| !state.board.contains(c) && !hidden.contains(c)) {
                    let mut board = state.board.clone();
                    board.push(c);
                    after.push(values.value(&state, &board));
                }
                let mean = after.iter().sum::<f64>() / after.len() as f64;
                assert!((mean - before).abs() < 1e-9, "{count} cards, seed {seed}: {mean} against {before}");
            }
        }
    }

    #[test]
    fn values_a_fold_by_its_result() {
        let state = hand("Kd As Kc Ah");
        let mut values = CheckDown::new(&state, Pcg64::default_rng(&[0]), SAMPLES).unwrap();
        assert_eq!(values.value(&apply(&state, Action::FOLD).unwrap(), &[]), -50.0);
        let raised = apply(&state, Action::raise_to(300)).unwrap();
        let folded = apply(&raised, Action::FOLD).unwrap();
        assert_eq!(values.value(&folded, &folded.board), 100.0); // the button wins the big blind
        let called = apply(&raised, Action::CALL).unwrap();
        let equity = values.equity(&[]);
        assert_eq!(values.value(&called, &[]), equity * 2.0 * 300.0 - 300.0);
    }
}
