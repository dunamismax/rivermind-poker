//! The simple bots (P9.3c): random, calling station, the min-bet and shove
//! probes, and the tight-aggressive heuristic that is RiverMind Easy. A port of
//! `rivermind/bots/policies.py`, whose recorded hands they played again byte for
//! byte before they became the bots' reference (`reference`, `bots-reference`),
//! which `pnpm bots:parity` holds the TypeScript bots to.
//!
//! Every bot draws from the generator the caller passes in, in Python's order
//! (only the random bot draws at all).

use std::collections::{BTreeMap, HashMap};

use crate::cards::{Card, rank, suit};
use crate::evaluator::evaluate;
use crate::policy::PolicyError;
use crate::pyrandom::PythonRandom;
use crate::state::{Action, ActionKind, LegalActions, Street};
use crate::view::SeatView;

/// A bot that chooses a legal action for the seat to act.
pub trait Bot {
    fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError>;

    /// Forget what the bot has worked out about earlier hands, where it keeps any.
    fn new_hand(&mut self) {}

    /// What happened at its decisions, for a bot that counts (by Python's names).
    fn stats(&self) -> Option<BTreeMap<String, u64>> {
        None
    }

    /// The probabilities of its last decision, for a blueprint that had data.
    fn last_probabilities(&self) -> Option<Vec<f64>> {
        None
    }

    /// For a mixed level, whether its last decision was the strong bot's.
    fn last_strong(&self) -> Option<bool> {
        None
    }
}

fn legal(view: &SeatView) -> Result<LegalActions, PolicyError> {
    view.legal.ok_or_else(|| PolicyError(format!("S{} is not the seat to act", view.seat)))
}

fn passive(legal: &LegalActions) -> Action {
    if legal.can_check { Action::CHECK } else { Action::CALL }
}

/// Picks uniformly among fold, check or call, and bet or raise, then a uniform
/// size. It never folds when it could check.
pub struct RandomBot;

impl Bot for RandomBot {
    fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        let legal = legal(view)?;
        let mut kinds = vec!["passive"];
        if legal.can_fold {
            kinds.push("fold");
        }
        if legal.raise_kind.is_some() {
            kinds.push("raise");
        }
        Ok(match *rng.choice(&kinds) {
            "fold" => Action::FOLD,
            "raise" => {
                Action { kind: legal.raise_kind.unwrap(), amount: Some(rng.randint(legal.min_to, legal.max_to)) }
            }
            _ => passive(&legal),
        })
    }
}

/// Checks when it can and calls otherwise.
pub struct CallingStation;

impl Bot for CallingStation {
    fn act(&mut self, view: &SeatView, _rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        Ok(passive(&legal(view)?))
    }
}

/// An evaluation probe: the minimum bet or raise whenever nobody has bet or
/// raised on the street yet, and otherwise check or call.
pub struct MinBettor;

impl Bot for MinBettor {
    fn act(&mut self, view: &SeatView, _rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        let legal = legal(view)?;
        let opened = view.street_actions().any(|a| matches!(a.kind, ActionKind::Bet | ActionKind::Raise));
        Ok(match legal.raise_kind {
            Some(kind) if !opened => Action { kind, amount: Some(legal.min_to) },
            _ => passive(&legal),
        })
    }
}

/// An evaluation probe: all-in whenever it may bet or raise, and otherwise
/// check or call.
pub struct Shover;

impl Bot for Shover {
    fn act(&mut self, view: &SeatView, _rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        let legal = legal(view)?;
        Ok(match legal.raise_kind {
            Some(kind) => Action { kind, amount: Some(legal.max_to) },
            None => passive(&legal),
        })
    }
}

/// Bill Chen's pre-flop score, from -1 (7-2 offsuit) to 20 (aces).
pub fn chen_score(hole: [Card; 2]) -> i64 {
    let (a, b) = (rank(hole[0]) as i64, rank(hole[1]) as i64);
    let (high, low) = (a.max(b), a.min(b));
    let mut value = match high {
        12 => 10.0,
        11 => 8.0,
        10 => 7.0,
        9 => 6.0,
        _ => (high + 2) as f64 / 2.0,
    };
    if high == low {
        return 5i64.max((value * 2.0).ceil() as i64);
    }
    if suit(hole[0]) == suit(hole[1]) {
        value += 2.0;
    }
    let gap = high - low - 1;
    value -= if gap < 4 { [0.0, 1.0, 2.0, 4.0][gap as usize] } else { 5.0 };
    if gap <= 1 && high < 10 {
        value += 1.0;
    }
    value.ceil() as i64
}

fn sorted(cards: &[Card]) -> Vec<Card> {
    let mut v = cards.to_vec();
    v.sort_unstable();
    v
}

fn rest(seen: &[Card]) -> Vec<Card> {
    (0..52).filter(|c| !seen.contains(c)).collect()
}

fn with(pair: [Card; 2], board: &[Card]) -> Vec<Card> {
    let mut cards = pair.to_vec();
    cards.extend_from_slice(board);
    cards
}

/// Share of possible opponent hands that this hand beats now, ties counting
/// half (Billings et al.): every two-card holding on this board.
pub fn hand_strength(hole: [Card; 2], board: &[Card]) -> f64 {
    let mine = evaluate(&with(hole, board));
    let rest = rest(&with(hole, board));
    let (mut wins, mut ties, mut total) = (0u64, 0u64, 0u64);
    for (i, &a) in rest.iter().enumerate() {
        for &b in &rest[i + 1..] {
            let theirs = evaluate(&with([a, b], board));
            total += 1;
            if mine < theirs {
                wins += 1;
            } else if mine == theirs {
                ties += 1;
            }
        }
    }
    (wins as f64 + ties as f64 / 2.0) / total as f64
}

/// Whether no two cards an opponent could hold beat this hand on this board.
pub fn unbeatable(hole: [Card; 2], board: &[Card]) -> bool {
    let mine = evaluate(&with(hole, board));
    let rest = rest(&with(hole, board));
    rest.iter().enumerate().all(|(i, &a)| rest[i + 1..].iter().all(|&b| evaluate(&with([a, b], board)) >= mine))
}

/// Results already worked out, by sorted hole cards and board. Bounded like
/// Python's `lru_cache(4096)`; what is kept never changes a result.
#[derive(Default)]
struct Memo<T> {
    map: HashMap<(Vec<Card>, Vec<Card>), T>,
}

impl<T: Copy> Memo<T> {
    fn get(&mut self, hole: [Card; 2], board: &[Card], work: impl Fn([Card; 2], &[Card]) -> T) -> T {
        let key = (sorted(&hole), sorted(board));
        if let Some(&v) = self.map.get(&key) {
            return v;
        }
        let v = work(hole, board);
        if self.map.len() >= 4096 {
            self.map.clear();
        }
        self.map.insert(key, v);
        v
    }
}

/// A rule-based tight-aggressive bot: RiverMind Easy and an evaluation
/// opponent. Pre-flop it opens and re-raises by Chen score, looser in late
/// position, and folds the rest. After the flop it uses hand strength
/// against each opponent still in: it bets strong hands, raises very strong
/// ones, calls when its strength beats the pot odds by a margin, and
/// otherwise checks or folds. It never draws.
#[derive(Default)]
pub struct Heuristic {
    strength: Memo<f64>,
    nuts: Memo<bool>,
}

impl Heuristic {
    pub fn new() -> Heuristic {
        Heuristic::default()
    }

    fn raise_to(legal: &LegalActions, target: i64) -> Action {
        Action {
            kind: legal.raise_kind.expect("a raise is legal"),
            amount: Some(target.max(legal.min_to).min(legal.max_to)),
        }
    }

    fn preflop(view: &SeatView, legal: &LegalActions, score: i64) -> Action {
        let big = view.config.big_blind;
        let raises = view.street_actions().filter(|a| matches!(a.kind, ActionKind::Bet | ActionKind::Raise)).count();
        let can_raise = legal.raise_kind.is_some();
        let fold_or_check = if legal.can_check { passive(legal) } else { Action::FOLD };
        if raises == 0 {
            let limpers = view.street_actions().filter(|a| a.kind == ActionKind::Call).count() as i64;
            let order = &view.seat_order;
            let behind = order.iter().position(|&s| s == view.seat).map_or(0, |i| order.len() - 1 - i);
            let need = if view.seat == view.big_blind_seat {
                9
            } else if behind <= 2 || view.seat == view.small_blind_seat {
                8
            } else if behind <= 4 {
                9
            } else {
                10
            };
            if score >= need {
                // `int(2.5 * big)` truncates toward zero.
                let target = (2.5 * big as f64) as i64 + limpers * big;
                return if can_raise { Self::raise_to(legal, target) } else { passive(legal) };
            }
            return fold_or_check;
        }
        let call_share = legal.call as f64 / 1i64.max(view.stack()) as f64;
        // A hand it would raise with it calls with where no raise is legal.
        if raises == 1 {
            if score >= 12 {
                return if can_raise { Self::raise_to(legal, 3 * view.current_bet) } else { passive(legal) };
            }
            if score >= 10 && call_share <= 0.15 {
                return Action::CALL;
            }
        } else {
            if score >= 14 {
                return if can_raise { Self::raise_to(legal, legal.max_to) } else { passive(legal) };
            }
            if score >= 12 && call_share <= 0.3 {
                return Action::CALL;
            }
        }
        fold_or_check
    }

    fn postflop(view: &SeatView, legal: &LegalActions, strength: f64) -> Action {
        let pot = view.pot;
        let can_raise = legal.raise_kind.is_some();
        if legal.can_check {
            if strength >= 0.6 && can_raise {
                return Self::raise_to(legal, if strength < 0.85 { (2 * pot).div_euclid(3) } else { pot });
            }
            return Action::CHECK;
        }
        let odds = legal.call as f64 / (pot + legal.call) as f64;
        if strength >= 0.9 && can_raise {
            return Self::raise_to(legal, view.current_bet + pot + legal.call);
        }
        if strength >= odds + 0.15 {
            return Action::CALL;
        }
        Action::FOLD
    }
}

impl Bot for Heuristic {
    fn act(&mut self, view: &SeatView, _rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        let legal = legal(view)?;
        let hole = view.hole_cards.ok_or_else(|| PolicyError("the seat holds no cards".into()))?;
        if view.street == Street::Preflop {
            return Ok(Self::preflop(view, &legal, chen_score(hole)));
        }
        // Python's float `**` and Rust's `powf` both call the C library's `pow`.
        let strength = self.strength.get(hole, &view.board, hand_strength).powf(view.opponents().len().max(1) as f64);
        let action = Self::postflop(view, &legal, strength);
        if action.kind == ActionKind::Fold
            && view.street == Street::River
            && self.nuts.get(hole, &view.board, unbeatable)
        {
            return Ok(Action::CALL); // nothing can beat it, though a tie may split the pot (P6A.2)
        }
        Ok(action)
    }
}

/// A simple bot by the name the differential outputs use.
pub fn simple_bot(name: &str) -> Option<Box<dyn Bot>> {
    Some(match name {
        "random" => Box::new(RandomBot),
        "calling_station" => Box::new(CallingStation),
        "heuristic" => Box::new(Heuristic::new()),
        "min_bettor" => Box::new(MinBettor),
        "shover" => Box::new(Shover),
        _ => return None,
    })
}

/// The simple bots' names, as `differential.SIMPLE` lists them.
pub const SIMPLE: [&str; 5] = ["random", "calling_station", "heuristic", "min_bettor", "shover"];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::cards;

    fn pair(text: &str) -> [Card; 2] {
        let c = cards(text).unwrap();
        [c[0], c[1]]
    }

    #[test]
    fn chen_scores_by_hand() {
        assert_eq!(chen_score(pair("As Ah")), 20);
        assert_eq!(chen_score(pair("7d 2c")), -1);
        assert_eq!(chen_score(pair("Ks Qs")), 10); // 8 + 2 suited, gap 0
        assert_eq!(chen_score(pair("5h 4h")), 6); // 3.5 + 2 + 1, rounded up
        assert_eq!(chen_score(pair("2c 2d")), 5);
    }

    #[test]
    fn strength_against_every_holding() {
        // The nut flush on this board loses to no holding and ties none.
        let board = cards("Kh Qh 2h 7c 9d").unwrap();
        assert_eq!(hand_strength(pair("Ah 3h"), &board), 1.0);
        assert!(unbeatable(pair("Ah 3h"), &board));
        assert!(!unbeatable(pair("Kc Kd"), &board));
    }
}
