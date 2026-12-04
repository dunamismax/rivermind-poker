//! Difficulty levels (P5.7, rebuilt coherent Medium at P10.2):
//!
//! **`CoherentMedium`** replaces the legacy 50/50 per-hand Hard/Easy coin-flip
//! (`Mixed`) with a single coherent intermediate cash-game regular built on the
//! format's champion blueprint (`hu-m1`/`hu-m2`, `6max-s1`/`6max-s2`,
//! `9max-o1`/`9max-s2`) plus calibrated intermediate-regular play, realistic
//! position/limper-aware cash-game sizing, stack-aware shove defense, and a
//! strict river-nuts guard.
//!
//! Mirrored line for line in `web/src/lib/server/bots/levels.ts` and verified
//! seed-for-seed by `pnpm bots:parity` (`bots-reference medium`).

use std::collections::{BTreeMap, HashMap};

use crate::cards::{Card, rank, suit};
use crate::policy::{HandKey, PolicyError, hand_key};
use crate::pyrandom::PythonRandom;
use crate::simple::{
    Bot, Heuristic, board_scare_factor, chen_score, clean_raise_to, count_cold_callers, count_preflop_limpers,
    facing_preflop_shove, hand_strength, is_full_house_or_better, is_in_position, postflop_draw_bonus,
    preflop_equity_vs_random, seats_behind_preflop, shove_call_threshold, unbeatable,
};
use crate::state::{Action, ActionKind, ActionRecord, LegalActions, Street};
use crate::view::SeatView;

/// Legacy share constant preserved for historical registry replay (`registry.rs`).
pub const MEDIUM_SHARE: f64 = 0.5;
/// Per-decision blueprint weight for `CoherentMedium` (P10.2): calibrated so
/// Medium plays coherently on every street, beats Easy and `shover` at 40/100/200 bb
/// across 2/6/9 seats, and loses cleanly to Hard at every format.
pub const MEDIUM_BP_WEIGHT: f64 = 0.44;
/// Hands remembered at once; a table has one in progress per seat.
pub const MEMORY: usize = 64;

fn passive(legal: &LegalActions) -> Action {
    if legal.can_check { Action::CHECK } else { Action::CALL }
}

fn sorted_cards(cards: &[Card]) -> Vec<Card> {
    let mut v = cards.to_vec();
    v.sort_unstable();
    v
}

#[derive(Default)]
struct Memo<T> {
    map: HashMap<(Vec<Card>, Vec<Card>), T>,
}

impl<T: Copy> Memo<T> {
    fn get(&mut self, hole: [Card; 2], board: &[Card], work: impl Fn([Card; 2], &[Card]) -> T) -> T {
        let key = (sorted_cards(&hole), sorted_cards(board));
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

/// Sanitize a champion blueprint action so `CoherentMedium` always uses
/// realistic cash-game sizing even on `v1` bundles (`6max-s1`/`9max-o1`):
/// - No deep unopened open-shoves (`> 18 bb`);
/// - Limper-adjusted iso-raises (`+1 BB/limper`);
/// - Realistic IP (`~3x`) / OOP (`~3.7x`) 3-bets and non-all-in 4-bets deep;
/// - Non-all-in postflop raises when stacks are deep relative to the pot.
fn sanitize_blueprint_action(view: &SeatView, legal: &LegalActions, action: Action, u2: f64) -> (Action, bool) {
    let Some(kind) = legal.raise_kind else {
        return (action, false);
    };
    if !matches!(action.kind, ActionKind::Bet | ActionKind::Raise) {
        return (action, false);
    }
    let Some(amount) = action.amount else {
        return (action, false);
    };
    let bb = view.config.big_blind.max(1);
    let bb_f = bb as f64;
    let my_bet = view.street_bets[view.seat];
    let eff_stack_bb = (view.stack() + my_bet) as f64 / bb_f;
    let is_all_in = amount >= legal.max_to;

    if view.street == Street::Preflop {
        let raises = view.street_actions().filter(|a| matches!(a.kind, ActionKind::Bet | ActionKind::Raise)).count();
        if raises == 0 {
            let limpers = count_preflop_limpers(view);
            let behind = seats_behind_preflop(view);
            // Eliminate deep open-shove spam (e.g., `9max-o1` early-table shoves).
            if is_all_in && eff_stack_bb > 18.0 {
                let base_mult = if behind <= 2 {
                    if u2 < 0.60 { 2.5 } else { 3.0 }
                } else if u2 < 0.55 {
                    3.0
                } else {
                    3.5
                };
                let target = ((base_mult + limpers as f64) * bb_f) as i64;
                let safe = if target >= legal.max_to { (legal.max_to - bb).max(legal.min_to) } else { target };
                return (clean_raise_to(view, legal, safe, 0.80), true);
            }
            // Add +1 BB/limper when a v1 blueprint fixates on a bare 2.5x open over limpers.
            if limpers > 0 {
                let min_iso = ((2.5 + limpers as f64) * bb_f) as i64;
                if amount < min_iso && amount < legal.max_to {
                    let target = ((2.75 + limpers as f64) * bb_f) as i64;
                    let safe = if eff_stack_bb > 18.0 && target >= legal.max_to {
                        (legal.max_to - bb).max(legal.min_to)
                    } else {
                        target
                    };
                    return (clean_raise_to(view, legal, safe, 0.80), true);
                }
            }
            return (action, false);
        }
        if raises == 1 {
            // Convert nuclear 100+ bb 3-bet jams into realistic IP (~3x) / OOP (~3.7x) 3-bets.
            let in_pos = is_in_position(view);
            let cold = count_cold_callers(view) as f64;
            if is_all_in && eff_stack_bb > 32.0 {
                let mult = if in_pos {
                    if u2 < 0.55 { 3.0 } else { 3.25 }
                } else if u2 < 0.50 {
                    3.6
                } else {
                    4.0
                };
                let target = (view.current_bet as f64 * (mult + cold)) as i64;
                return (clean_raise_to(view, legal, target, 0.75), true);
            }
            // Give OOP 3-bets realistic extra sizing when a v1 blueprint only has a single 3x multiple.
            if !in_pos && !is_all_in {
                let want_min = (view.current_bet as f64 * (3.4 + cold)) as i64;
                if amount < want_min {
                    let mult = if u2 < 0.50 { 3.6 } else { 4.0 };
                    let target = (view.current_bet as f64 * (mult + cold)) as i64;
                    return (clean_raise_to(view, legal, target, 0.75), true);
                }
            }
            return (action, false);
        }
        if raises == 2 && is_all_in && eff_stack_bb >= 45.0 {
            let mult = if u2 < 0.55 { 2.35 } else { 2.55 };
            let target = (view.current_bet as f64 * mult) as i64;
            return (clean_raise_to(view, legal, target, 0.72), true);
        }
        return (action, false);
    }

    // Postflop: convert deep nuclear re-raises (e.g., `6max-s1` having no non-all-in re-raise)
    // into clean non-all-in raises when stacks are deep relative to the pot.
    let called_pot = view.pot + legal.call;
    if !legal.can_check && is_all_in && eff_stack_bb >= 30.0 && legal.max_to > view.current_bet + 2 * called_pot {
        let mult_target = (view.current_bet as f64 * (if u2 < 0.55 { 2.5 } else { 2.9 })) as i64;
        let pot_target = view.current_bet + (called_pot as f64 * 0.75) as i64;
        let target = mult_target.max(pot_target);
        if target < legal.max_to {
            return (clean_raise_to(view, legal, target, 0.78), true);
        }
    }
    let _ = kind;
    (action, false)
}

/// Coherent intermediate-regular action (tighter, sharper, more disciplined than
/// Easy, with authentic intermediate-regular sizing and mild non-solver leaks).
fn regular_preflop(view: &SeatView, legal: &LegalActions, hole: [Card; 2], u1: f64, u2: f64) -> Action {
    let bb = view.config.big_blind.max(1);
    let bb_f = bb as f64;
    let my_bet = view.street_bets[view.seat];
    let eff_stack_bb = (view.stack() + my_bet) as f64 / bb_f;
    let can_raise = legal.raise_kind.is_some();
    let fold_or_check = if legal.can_check { passive(legal) } else { Action::FOLD };

    let eq = preflop_equity_vs_random(hole);
    let score = chen_score(hole);
    let suited = suit(hole[0]) == suit(hole[1]);
    let paired = rank(hole[0]) == rank(hole[1]);
    let raises = view.street_actions().filter(|a| matches!(a.kind, ActionKind::Bet | ActionKind::Raise)).count();
    let n_dealt = view.seat_order.len();
    let behind = seats_behind_preflop(view);
    let in_pos = is_in_position(view);

    if raises == 0 {
        let limpers = count_preflop_limpers(view);
        if eff_stack_bb <= 12.0 && can_raise {
            let jam_need = if n_dealt == 2 {
                0.515
            } else if behind <= 2 {
                0.555
            } else {
                0.595
            };
            if eq >= jam_need {
                return Action { kind: legal.raise_kind.unwrap(), amount: Some(legal.max_to) };
            }
            return fold_or_check;
        }
        // Tighter, more aggressive regular RFI ranges (rarely open-limps!).
        let open_eq = if n_dealt == 2 {
            if view.seat == view.button { 0.465 } else { 0.560 }
        } else if view.seat == view.big_blind_seat {
            0.595
        } else if view.seat == view.small_blind_seat {
            0.530
        } else if behind <= 2 {
            0.520
        } else if behind <= 4 {
            0.560
        } else {
            0.590
        };
        let bonus = if suited { 0.022 } else { 0.0 } + if paired { 0.025 } else { 0.0 };
        if (eq + bonus * 0.5) >= open_eq && can_raise {
            let base_mult = if n_dealt == 2 || behind <= 2 {
                if u2 < 0.70 { 2.5 } else { 3.0 }
            } else if behind <= 4 {
                if u2 < 0.45 { 2.5 } else { 3.0 }
            } else if u2 < 0.65 {
                3.0
            } else {
                3.5
            };
            let target = ((base_mult + limpers as f64) * bb_f) as i64;
            let safe_target = if eff_stack_bb > 18.0 && target >= legal.max_to {
                (legal.max_to - bb).max(legal.min_to)
            } else {
                target
            };
            return clean_raise_to(view, legal, safe_target, 0.80);
        }
        // Complete SB or over-limp with small pairs/suited connectors occasionally.
        if !legal.can_check && legal.call <= bb && (paired || (suited && score >= 5)) {
            if view.seat == view.small_blind_seat && u1 < 0.40 {
                return Action::CALL;
            }
            if limpers > 0 && u1 < 0.25 {
                return Action::CALL;
            }
        }
        return fold_or_check;
    }

    let call_bb = legal.call as f64 / bb_f;
    let cold = count_cold_callers(view);

    if raises == 1 {
        let val_3b = if n_dealt == 2 { 0.650 } else { 0.685 };
        let bluff_3b = suited && score >= 6 && eq >= 0.51 && u1 < (if n_dealt == 2 { 0.14 } else { 0.08 });
        if ((eq >= val_3b && u1 < 0.88) || bluff_3b) && can_raise && call_bb <= 12.0 {
            let mult = if in_pos {
                if u2 < 0.60 { 3.0 } else { 3.25 }
            } else if u2 < 0.55 {
                3.6
            } else {
                4.0
            };
            let target = (view.current_bet as f64 * (mult + cold as f64)) as i64;
            return clean_raise_to(view, legal, target, 0.75);
        }
        let mut call_need = if n_dealt == 2 {
            0.495
        } else if n_dealt <= 6 {
            if in_pos || view.seat == view.big_blind_seat { 0.560 } else { 0.595 }
        } else if in_pos || view.seat == view.big_blind_seat {
            0.585
        } else {
            0.615
        };
        if suited {
            call_need -= 0.018;
        }
        if paired {
            call_need -= 0.032;
        }
        call_need += 0.025 * (cold.min(3) as f64);
        if call_bb > 4.0 {
            call_need += (call_bb - 4.0) * 0.022;
        }
        if eq >= call_need && call_bb <= 13.0 {
            return Action::CALL;
        }
        return fold_or_check;
    }

    if raises == 2 {
        let should_4b = eq >= 0.745 || (eq >= 0.665 && u1 < 0.45) || (suited && rank(hole[0]) == 12 && u1 < 0.10);
        if should_4b && can_raise {
            let mult = if u2 < 0.55 { 2.30 } else { 2.55 };
            let target = (view.current_bet as f64 * mult) as i64;
            let commit = if eff_stack_bb <= 42.0 { 0.45 } else { 0.72 };
            return clean_raise_to(view, legal, target, commit);
        }
        let mut call_need = if n_dealt == 2 { 0.555 } else { 0.590 };
        if paired {
            call_need -= 0.030;
        }
        if suited {
            call_need -= 0.020;
        }
        if call_bb > 10.0 {
            call_need += (call_bb - 10.0) * 0.018;
        }
        if eq >= call_need && call_bb <= 17.0 {
            return Action::CALL;
        }
        return fold_or_check;
    }

    if eq >= 0.785 {
        return if can_raise {
            Action { kind: legal.raise_kind.unwrap(), amount: Some(legal.max_to) }
        } else {
            passive(legal)
        };
    }
    if eq >= 0.680 && call_bb <= 24.0 {
        return Action::CALL;
    }
    fold_or_check
}

fn regular_postflop(view: &SeatView, legal: &LegalActions, hole: [Card; 2], hs: f64, u1: f64, u2: f64) -> Action {
    let pot = view.pot.max(1);
    let opps = view.opponents().len().max(1);
    let can_raise = legal.raise_kind.is_some();
    // Mild intermediate hand-reading noise (~2x sharper than Easy's) so Medium
    // plays solid regular poker yet reliably yields EV to Hard's solver accuracy.
    let noise = (u2 - 0.5) * 0.12;
    let eff_hs = (hs.powf(1.0 + 0.55 * (opps - 1) as f64) + noise).clamp(0.0, 1.0);
    let draw = postflop_draw_bonus(hole, &view.board);
    let scare = board_scare_factor(&view.board);
    let eff_eq = (eff_hs + draw).min(0.99);
    let street_raises = view.street_actions().filter(|a| matches!(a.kind, ActionKind::Bet | ActionKind::Raise)).count();

    if legal.can_check {
        if eff_hs >= 0.73 && can_raise {
            if eff_hs >= 0.92 && u1 < 0.14 {
                return Action::CHECK;
            }
            let frac = if eff_hs >= 0.86 {
                if u2 < 0.45 { 0.70 } else { 0.92 }
            } else if u2 < 0.55 {
                0.52
            } else {
                0.70
            };
            let target = (pot as f64 * frac) as i64;
            return clean_raise_to(view, legal, target, 0.78);
        }
        if eff_hs >= 0.56 && can_raise && u1 < 0.52 {
            let frac = if u2 < 0.65 { 0.38 } else { 0.55 };
            let target = (pot as f64 * frac) as i64;
            return clean_raise_to(view, legal, target, 0.78);
        }
        if draw >= 0.08 && can_raise && opps <= 2 && u1 < 0.50 {
            let frac = if u2 < 0.50 { 0.48 } else { 0.68 };
            let target = (pot as f64 * frac) as i64;
            return clean_raise_to(view, legal, target, 0.78);
        }
        if eff_hs < 0.32 && scare >= 0.28 && can_raise && opps == 1 {
            let bluff_prob = if view.street == Street::River { 0.18 } else { 0.14 };
            if u1 < bluff_prob {
                let frac = if u2 < 0.50 { 0.55 } else { 0.75 };
                let target = (pot as f64 * frac) as i64;
                return clean_raise_to(view, legal, target, 0.78);
            }
        }
        return Action::CHECK;
    }

    let odds = legal.call as f64 / (pot + legal.call) as f64;
    let called_pot = pot + legal.call;

    if eff_hs >= 0.86 && can_raise && street_raises <= 2 {
        let raise_prob = if street_raises == 1 { 0.64 } else { 0.40 };
        if u1 < raise_prob {
            let mult_target = (view.current_bet as f64 * (if u2 < 0.55 { 2.5 } else { 3.0 })) as i64;
            let pot_target = view.current_bet + (called_pot as f64 * 0.75) as i64;
            let target = mult_target.max(pot_target);
            return clean_raise_to(view, legal, target, 0.78);
        }
        return Action::CALL;
    }

    if draw >= 0.12 && can_raise && street_raises == 1 && opps <= 2 && u1 < 0.20 {
        let target = (view.current_bet as f64 * 2.6) as i64;
        return clean_raise_to(view, legal, target, 0.78);
    }

    // Sharper pot-odds discipline than Easy (beats Easy's sticky calls cleanly across 2/6/9 seats),
    // while keeping authentic intermediate regular leaks against Hard.
    let overbet = (legal.call as f64) > 1.35 * (pot as f64);
    let margin = if overbet {
        0.07
    } else if view.street == Street::Flop {
        -0.015
    } else if view.street == Street::Turn {
        0.015
    } else {
        0.045
    };
    if eff_eq >= odds + margin {
        return Action::CALL;
    }
    Action::FOLD
}

/// Coherent **RiverMind Medium** (`P10.2`): a single consistent intermediate
/// regular built on the format's champion blueprint (`v1` or `v2`, 2–9 seats).
/// Retires the 50/50 per-hand Hard/Easy coin-flip in favor of per-decision
/// blueprint anchoring, cash-game sizing sanitization, stack-aware shove
/// defense, and a river-nuts safeguard.
pub struct CoherentMedium<'a> {
    pub champion: Box<dyn Bot + 'a>,
    pub bp_weight: f64,
    /// Decision counts (`decisions_blueprint`, `decisions_regular`, `sanitized`, `shove_defense`).
    pub decisions: BTreeMap<String, u64>,
    /// Whether the last decision used the blueprint anchor (`true`) or regular baseline (`false`).
    pub last_blueprint: Option<bool>,
    strength: Memo<f64>,
    nuts: Memo<bool>,
}

impl<'a> CoherentMedium<'a> {
    pub fn new(champion: Box<dyn Bot + 'a>, bp_weight: f64) -> Result<CoherentMedium<'a>, PolicyError> {
        if !(0.0..=1.0).contains(&bp_weight) {
            return Err(PolicyError("bp_weight must be between 0 and 1".into()));
        }
        Ok(CoherentMedium {
            champion,
            bp_weight,
            decisions: BTreeMap::new(),
            last_blueprint: None,
            strength: Memo::default(),
            nuts: Memo::default(),
        })
    }

    fn bump(&mut self, key: &str) {
        *self.decisions.entry(key.to_string()).or_insert(0) += 1;
    }
}

impl Bot for CoherentMedium<'_> {
    fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        let legal = view.legal.ok_or_else(|| PolicyError(format!("S{} is not the seat to act", view.seat)))?;
        let hole = view.hole_cards.ok_or_else(|| PolicyError("the seat holds no cards".into()))?;

        // Always advance the champion blueprint so its hand-mapping stays exact across streets.
        let bp_action = self.champion.act(view, rng)?;

        // Fixed draws in exact order (mirrored identically by TypeScript `CoherentMediumPolicy`).
        let u_mix = rng.random();
        let u1 = rng.random();
        let u2 = rng.random();

        // 1. Facing a preflop shove: consistent stack-aware shove defense on every hand.
        if facing_preflop_shove(view, &legal) {
            let raises =
                view.street_actions().filter(|a| matches!(a.kind, ActionKind::Bet | ActionKind::Raise)).count();
            let eq = preflop_equity_vs_random(hole);
            let need = shove_call_threshold(view, &legal, raises, -0.005);
            self.last_blueprint = Some(false);
            self.bump("shove_defense");
            return Ok(if eq >= need {
                passive(&legal)
            } else if legal.can_check {
                Action::CHECK
            } else {
                Action::FOLD
            });
        }

        // 2. Per-decision coherent blend between sanitized blueprint and intermediate regular.
        let chosen = if u_mix < self.bp_weight {
            self.last_blueprint = Some(true);
            self.bump("blueprint");
            let (sanitized, changed) = sanitize_blueprint_action(view, &legal, bp_action, u2);
            if changed {
                self.bump("sanitized");
            }
            sanitized
        } else {
            self.last_blueprint = Some(false);
            self.bump("regular");
            if view.street == Street::Preflop {
                regular_preflop(view, &legal, hole, u1, u2)
            } else {
                let hs = self.strength.get(hole, &view.board, hand_strength);
                regular_postflop(view, &legal, hole, hs, u1, u2)
            }
        };

        // 3. Never fold the river nuts or a full house+.
        if chosen.kind == ActionKind::Fold
            && view.street != Street::Preflop
            && (is_full_house_or_better(hole, &view.board)
                || (view.street == Street::River && self.nuts.get(hole, &view.board, unbeatable)))
        {
            return Ok(Action::CALL);
        }
        Ok(chosen)
    }

    fn new_hand(&mut self) {
        self.champion.new_hand();
    }

    fn stats(&self) -> Option<BTreeMap<String, u64>> {
        let mut out = self.champion.stats().unwrap_or_default();
        for (kind, &count) in &self.decisions {
            out.insert(format!("decisions_{kind}"), count);
        }
        Some(out)
    }

    fn last_strong(&self) -> Option<bool> {
        self.last_blueprint
    }

    fn last_probabilities(&self) -> Option<Vec<f64>> {
        if self.last_blueprint == Some(true) { self.champion.last_probabilities() } else { None }
    }
}

/// Legacy per-hand coin-flip wrapper (`P5.7`, retired at `P10.2`), kept only for
/// historical reference and unit tests.
pub struct Mixed<'a> {
    pub strong: Box<dyn Bot + 'a>,
    pub weak: Box<dyn Bot + 'a>,
    pub share: f64,
    pub hands: BTreeMap<String, u64>,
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

    fn last_probabilities(&self) -> Option<Vec<f64>> {
        if self.last_strong == Some(true) { self.strong.last_probabilities() } else { None }
    }
}

/// Coherent RiverMind Medium for a champion (`P10.2`): replaces the 50/50
/// per-hand coin-flip with a single coherent intermediate strategy built on
/// the champion blueprint.
pub fn medium<'a>(champion: Box<dyn Bot + 'a>) -> CoherentMedium<'a> {
    CoherentMedium::new(champion, MEDIUM_BP_WEIGHT).expect("bp_weight is valid")
}

/// Legacy `Mixed` constructor kept for explicit v1 testing only.
pub fn medium_v1<'a>(champion: Box<dyn Bot + 'a>) -> Mixed<'a> {
    Mixed::new(champion, Box::new(Heuristic::new()), MEDIUM_SHARE).expect("the share is valid")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::cards;
    use crate::simple::CallingStation;
    use crate::state::{HandConfig, apply, start_hand};
    use crate::view::seat_view;

    #[test]
    fn coherent_medium_defends_shoves_and_sanitizes_deep_open_shoves() {
        struct AlwaysJam;
        impl Bot for AlwaysJam {
            fn act(&mut self, view: &SeatView, _rng: &mut PythonRandom) -> Result<Action, PolicyError> {
                let l = view.legal.unwrap();
                Ok(Action { kind: l.raise_kind.unwrap(), amount: Some(l.max_to) })
            }
        }

        let config = HandConfig::new(50, 100, 0).unwrap();
        let kk = cards("KsKd").unwrap();
        let opp = cards("5h4c").unwrap();
        let mut deck = vec![opp[0], kk[0], opp[1], kk[1]];
        for c in 0..52u8 {
            if !deck.contains(&c) {
                deck.push(c);
            }
        }
        // Deep 100 bb unopened spot: even if underlying blueprint proposes all-in, CoherentMedium
        // sanitizes it into a realistic non-all-in open raise!
        let state = start_hand(config, &[Some(10_000), Some(10_000)], 0, &deck).unwrap();
        let view = seat_view(&state, 0);
        let mut med = CoherentMedium::new(Box::new(AlwaysJam), 1.0).unwrap();
        let mut rng = PythonRandom::new(1);
        let a = med.act(&view, &mut rng).unwrap();
        assert_eq!(a.kind, ActionKind::Raise);
        assert!(a.amount.unwrap() < 10_000 && a.amount.unwrap() >= 250 && a.amount.unwrap() <= 400);

        // Facing a 40 bb open-shove: CoherentMedium calls with 88 consistently regardless of blueprint.
        let eights = cards("8s8d").unwrap();
        let mut deck2 = vec![eights[0], opp[0], eights[1], opp[1]];
        for c in 0..52u8 {
            if !deck2.contains(&c) {
                deck2.push(c);
            }
        }
        let s40 = start_hand(config, &[Some(4_000), Some(4_000)], 0, &deck2).unwrap();
        let s40 = apply(&s40, Action { kind: ActionKind::Raise, amount: Some(4_000) }).unwrap();
        let mut med2 = medium(Box::new(CallingStation));
        let a2 = med2.act(&seat_view(&s40, 1), &mut rng).unwrap();
        assert_eq!(a2.kind, ActionKind::Call);
    }
}
