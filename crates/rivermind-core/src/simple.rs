//! The simple bots (P9.3c, rebuilt Easy at P10.2): random, calling station,
//! the min-bet and shove probes, the frozen legacy Chen-score probe
//! (`heuristic_v1` for historical report reproducibility), and the rebuilt
//! coherent recreational RiverMind Easy (`heuristic`).
//!
//! Every bot draws from the generator the caller passes in, in an exact
//! deterministic order mirrored line for line by `web/src/lib/server/bots/policies.ts`
//! and checked by `pnpm bots:parity`.

use std::collections::{BTreeMap, HashMap};

use crate::cards::{Card, rank, suit};
use crate::evaluator::{MAX_FULL_HOUSE, evaluate};
use crate::policy::PolicyError;
use crate::pyrandom::PythonRandom;
use crate::state::{Action, ActionKind, LegalActions, Street};
use crate::view::SeatView;

/// A bot that chooses a legal action for the seat to act.
pub trait Bot: Send {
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

/// Legacy frozen Chen-score tight-aggressive bot (`heuristic_v1`, P10.2).
/// Preserved byte for byte as an evaluation-only probe so every historical
/// report in `docs/evaluations/` and `docs/models.json` stays reproducible.
#[derive(Default)]
pub struct HeuristicV1 {
    strength: Memo<f64>,
    nuts: Memo<bool>,
}

impl HeuristicV1 {
    pub fn new() -> HeuristicV1 {
        HeuristicV1::default()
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

impl Bot for HeuristicV1 {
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

// ---------------------------------------------------------------------------
// Coherent recreational & intermediate cash-game primitives (P10.2)
// Shared identically with `web/src/lib/server/bots/policies.ts` & `levels.ts`.
// ---------------------------------------------------------------------------

/// Calibrated preflop equity `[0.31, 0.855]` of `hole` against a uniformly
/// random opponent hand (`AA ~ 0.85`, `KK ~ 0.82`, `QQ ~ 0.79`, `JJ ~ 0.76`,
/// `TT ~ 0.74`, `88 ~ 0.68`, `77 ~ 0.65`, `22 ~ 0.50`, `AKs ~ 0.68`,
/// `AQs ~ 0.68`, `AJo ~ 0.64`, `KQs ~ 0.67`, `96s ~ 0.45`, `32o ~ 0.32`).
pub fn preflop_equity_vs_random(hole: [Card; 2]) -> f64 {
    let r0 = rank(hole[0]) as f64;
    let r1 = rank(hole[1]) as f64;
    let (hi, lo) = if r0 >= r1 { (r0, r1) } else { (r1, r0) };
    let suited = suit(hole[0]) == suit(hole[1]);
    if (hi - lo).abs() < 0.5 {
        return (0.503 + 0.029 * hi).clamp(0.50, 0.855);
    }
    let gap = hi - lo;
    let suit_bonus = if suited { 0.032 } else { 0.0 };
    let conn_bonus = if gap <= 1.0 {
        0.022
    } else if gap <= 2.0 {
        0.012
    } else if gap <= 3.0 {
        0.005
    } else {
        0.0
    };
    let eq = 0.315 + 0.0195 * hi + 0.0095 * lo + suit_bonus + conn_bonus;
    eq.clamp(0.31, 0.68)
}

/// Draw potential bonus on the flop or turn (0 on preflop/river): detects flush
/// draws (with nut-flush bonus), open-ended / gutshot straight draws, and two
/// overcards to the board. Identical in Rust and TypeScript.
pub fn postflop_draw_bonus(hole: [Card; 2], board: &[Card]) -> f64 {
    if board.len() != 3 && board.len() != 4 {
        return 0.0;
    }
    let is_flop = board.len() == 3;
    let mut bonus = 0.0;

    // 1. Flush draw: 4 cards of one suit across hole + board, with >= 1 in hole.
    let mut suit_total = [0u8; 4];
    let mut suit_hole = [0u8; 4];
    let mut hole_has_ace_of_suit = [false; 4];
    for &c in &hole {
        let s = suit(c) as usize;
        suit_total[s] += 1;
        suit_hole[s] += 1;
        if rank(c) == 12 {
            hole_has_ace_of_suit[s] = true;
        }
    }
    for &c in board {
        suit_total[suit(c) as usize] += 1;
    }
    for s in 0..4 {
        if suit_total[s] == 4 && suit_hole[s] >= 1 {
            let b = if hole_has_ace_of_suit[s] {
                if is_flop { 0.17 } else { 0.095 }
            } else if is_flop {
                0.145
            } else {
                0.08
            };
            if b > bonus {
                bonus = b;
            }
        }
    }

    // 2. Straight draw: count how many distinct rank values (0..13) complete a
    // 5-card straight using at least one hole rank, when we don't already have one.
    let mut present = [false; 14]; // 0 = Ace-low, 1..=13 = 2..=Ace-high
    let mut hole_rank_mask = [false; 14];
    for &c in &hole {
        let r = rank(c) as usize;
        present[r + 1] = true;
        hole_rank_mask[r + 1] = true;
        if r == 12 {
            present[0] = true;
            hole_rank_mask[0] = true;
        }
    }
    for &c in board {
        let r = rank(c) as usize;
        present[r + 1] = true;
        if r == 12 {
            present[0] = true;
        }
    }
    let already_straight = (0..=9).any(|start| (start..start + 5).all(|idx| present[idx]));
    if !already_straight {
        let mut completing_ranks = [false; 13];
        for start in 0..=9 {
            let mut count = 0u8;
            let mut missing = 0usize;
            let mut uses_hole = false;
            for idx in start..start + 5 {
                if present[idx] {
                    count += 1;
                    if hole_rank_mask[idx] {
                        uses_hole = true;
                    }
                } else {
                    missing = idx;
                }
            }
            if count == 4 && uses_hole {
                let canonical = if missing == 0 { 12 } else { missing - 1 };
                completing_ranks[canonical] = true;
            }
        }
        let outs_ranks = completing_ranks.iter().filter(|&&b| b).count();
        if outs_ranks >= 2 {
            bonus += if is_flop { 0.12 } else { 0.06 };
        } else if outs_ranks == 1 {
            bonus += if is_flop { 0.05 } else { 0.025 };
        }
    }

    // 3. Two clean overcards to the board (minor equity / semi-bluff potential).
    let max_board = board.iter().map(|&c| rank(c)).max().unwrap_or(0);
    if rank(hole[0]) > max_board && rank(hole[1]) > max_board {
        bonus += if is_flop { 0.04 } else { 0.02 };
    }

    let cap = if is_flop { 0.25 } else { 0.13 };
    if bonus > cap { cap } else { bonus }
}

/// Board scare / wetness score in `[0.0, 1.0]` used for realistic bluffing and
/// sizing decisions: flush-possible, paired, connected straight-possible, and
/// Ace/King-high boards.
pub fn board_scare_factor(board: &[Card]) -> f64 {
    if board.len() < 3 {
        return 0.0;
    }
    let mut suit_counts = [0u8; 4];
    let mut rank_counts = [0u8; 13];
    let mut present = [false; 14];
    let mut high_broadway = false;
    for &c in board {
        let s = suit(c) as usize;
        let r = rank(c) as usize;
        suit_counts[s] += 1;
        rank_counts[r] += 1;
        present[r + 1] = true;
        if r == 12 {
            present[0] = true;
        }
        if r >= 11 {
            high_broadway = true;
        }
    }
    let mut scare = 0.0;
    let max_suit = suit_counts.into_iter().max().unwrap_or(0);
    if max_suit >= 4 {
        scare += 0.45;
    } else if max_suit == 3 {
        scare += 0.30;
    }
    if rank_counts.into_iter().any(|c| c >= 2) {
        scare += 0.25;
    }
    let max_window = (0..=9).map(|start| (start..start + 5).filter(|&i| present[i]).count()).max().unwrap_or(0);
    if max_window >= 4 {
        scare += 0.30;
    } else if max_window == 3 {
        scare += 0.18;
    }
    if high_broadway {
        scare += 0.15;
    }
    if scare > 1.0 { 1.0 } else { scare }
}

/// Round a chip target to clean cash-game increments using exact integer math
/// so Rust and TypeScript match identically.
pub fn round_clean_chips(target: i64, view: &SeatView, legal: &LegalActions) -> i64 {
    let bb = view.config.big_blind.max(1);
    let sb = view.config.small_blind.max(1);
    let step = if bb >= 100 {
        (bb / 4).max(1)
    } else if bb >= 10 {
        (bb / 2).max(1)
    } else {
        sb.max(1)
    };
    let clamped_in = if target < 0 { 0 } else { target };
    let rounded = ((clamped_in + step / 2) / step) * step;
    rounded.clamp(legal.min_to, legal.max_to)
}

/// Clean non-all-in raise helper: rounds to cash-game chip increments and snaps
/// to all-in when committing `>= commit_frac` of remaining stack (avoiding tiny
/// leftover dust).
pub fn clean_raise_to(view: &SeatView, legal: &LegalActions, target: i64, commit_frac: f64) -> Action {
    let kind = legal.raise_kind.expect("a raise is legal");
    let rounded = round_clean_chips(target, view, legal);
    let my_bet = view.street_bets[view.seat];
    let my_stack = view.stack().max(1);
    let added = (rounded - my_bet).max(0);
    if (added as f64) >= commit_frac * (my_stack as f64) {
        Action { kind, amount: Some(legal.max_to) }
    } else {
        Action { kind, amount: Some(rounded) }
    }
}

/// Number of preflop calls before the first preflop bet/raise.
pub fn count_preflop_limpers(view: &SeatView) -> i64 {
    let mut limpers = 0i64;
    for a in &view.actions {
        if a.street != Street::Preflop {
            break;
        }
        if matches!(a.kind, ActionKind::Bet | ActionKind::Raise) {
            break;
        }
        if a.kind == ActionKind::Call {
            limpers += 1;
        }
    }
    limpers
}

/// Number of preflop cold-callers after the most recent preflop raise.
pub fn count_cold_callers(view: &SeatView) -> i64 {
    let mut last_raise = None;
    for (idx, a) in view.actions.iter().enumerate() {
        if a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise) {
            last_raise = Some(idx);
        }
    }
    let Some(start) = last_raise else {
        return 0;
    };
    view.actions[start + 1..].iter().filter(|a| a.street == Street::Preflop && a.kind == ActionKind::Call).count()
        as i64
}

/// Whether `view.seat` acts last postflop among non-folded players.
pub fn is_in_position(view: &SeatView) -> bool {
    view.seat_order.iter().rev().copied().find(|&s| !view.folded[s]) == Some(view.seat)
}

/// Number of players still left to act behind `view.seat` preflop (0 on BB/last).
pub fn seats_behind_preflop(view: &SeatView) -> usize {
    let n = view.seat_order.len();
    if n == 2 {
        return if view.seat == view.button { 1 } else { 0 };
    }
    // In 3+ seats, `seat_order` is `[SB, BB, UTG, ..., CO, BTN]`.
    // Preflop order is `UTG..BTN, SB, BB`.
    let idx = view.seat_order.iter().position(|&s| s == view.seat).unwrap_or(0);
    if idx == 1 {
        0 // BB acts last preflop
    } else if idx == 0 {
        1 // SB has only BB behind
    } else {
        // UTG (2) has n-1 behind, BTN (n-1) has 2 behind (SB, BB)
        (n - 1 - idx) + 2
    }
}

/// Whether `hole` + `board` is a full house or better (never folded postflop).
pub fn is_full_house_or_better(hole: [Card; 2], board: &[Card]) -> bool {
    if board.len() < 3 {
        return false;
    }
    evaluate(&with(hole, board)) <= MAX_FULL_HOUSE
}

/// Whether `view` is facing a large preflop shove / all-in (`>= 15 bb` call or
/// `>= 45%` of stack or an opponent's all-in for `>= 12 bb`).
pub fn facing_preflop_shove(view: &SeatView, legal: &LegalActions) -> bool {
    if view.street != Street::Preflop || legal.can_check {
        return false;
    }
    let bb = view.config.big_blind.max(1) as f64;
    let call_bb = legal.call as f64 / bb;
    let my_stack = view.stack().max(1) as f64;
    let last_all_in = view
        .actions
        .iter()
        .rev()
        .find(|a| a.street == Street::Preflop && matches!(a.kind, ActionKind::Bet | ActionKind::Raise))
        .is_some_and(|a| a.all_in && a.to as f64 >= 12.0 * bb);
    call_bb >= 15.0 || (legal.call as f64) >= 0.45 * my_stack || last_all_in
}

/// Stack-aware preflop equity-vs-random threshold for calling a preflop shove.
/// Calibrated so both Easy and Medium beat `shover` at 40, 100, and 200 bb
/// across 2, 6, and 9 seats while never calling deep shoves with trash (`96s`/`32o`).
pub fn shove_call_threshold(view: &SeatView, legal: &LegalActions, raises: usize, tighter_shift: f64) -> f64 {
    let bb = view.config.big_blind.max(1) as f64;
    let my_bet = view.street_bets[view.seat];
    let total_risk_bb = (legal.call + my_bet) as f64 / bb;
    let multiway = view.seat_order.len() > 2;
    let mut need = if total_risk_bb <= 25.0 {
        if multiway { 0.575 } else { 0.555 }
    } else if total_risk_bb <= 55.0 {
        if multiway { 0.615 } else { 0.595 }
    } else if total_risk_bb <= 125.0 {
        if multiway { 0.650 } else { 0.635 }
    } else if multiway {
        0.675
    } else {
        0.662
    };
    // If other active players remain behind us in a multiway pot, tighten slightly.
    if multiway {
        let behind_active = seats_behind_preflop(view).min(2);
        need += 0.010 * (behind_active as f64);
    }
    // If we already invested a raise (facing a 3-bet jam), call a touch wider;
    // facing a 4-bet+ jam, tighten slightly.
    if raises == 2 && my_bet > view.config.big_blind {
        need -= 0.012;
    } else if raises >= 3 {
        need += 0.015;
    }
    (need + tighter_shift).clamp(0.50, 0.78)
}

/// Coherent, stochastic, stack-aware, position- and draw-aware recreational
/// poker opponent: the rebuilt **RiverMind Easy** (`P10.2`, calibrated from
/// `P10.1` human recreational data).
///
/// Key properties:
/// - Beats `shover` cleanly at 40, 100, and 200 bb across 2–9 seats.
/// - Uses position- and limper-aware open sizes (`2.5x-4x BB + 1 BB/limper`),
///   realistic non-all-in 3-bets (`~3x IP / 3.5x-4x OOP`), and non-all-in
///   4-bets at 100+ bb.
/// - Detects flush/straight draws and scare boards for sensible semi-bluffs and
///   occasional bluffs; never folds the river nuts.
/// - Keeps readable recreational leaks (loose-passive preflop flatting/limping,
///   sticky flop/turn calls with weak pairs, straightforward value sizing) so
///   beginners can learn and beat it, and Medium/Hard beat it cleanly.
#[derive(Default)]
pub struct Heuristic {
    strength: Memo<f64>,
    nuts: Memo<bool>,
}

impl Heuristic {
    pub fn new() -> Heuristic {
        Heuristic::default()
    }

    fn preflop(view: &SeatView, legal: &LegalActions, hole: [Card; 2], rng: &mut PythonRandom) -> Action {
        let bb = view.config.big_blind.max(1);
        let bb_f = bb as f64;
        let my_bet = view.street_bets[view.seat];
        let my_stack = view.stack();
        let eff_stack_bb = (my_stack + my_bet) as f64 / bb_f;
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

        // Two fixed uniform draws for every preflop decision (easy exact Rust/TS parity).
        let u1 = rng.random();
        let u2 = rng.random();

        if raises == 0 {
            let limpers = count_preflop_limpers(view);
            // Short-stack push/fold below 12 bb.
            if eff_stack_bb <= 12.0 && can_raise {
                let jam_need = if n_dealt == 2 {
                    0.53
                } else if behind <= 2 {
                    0.56
                } else {
                    0.60
                };
                if eq >= jam_need {
                    return Action { kind: legal.raise_kind.unwrap(), amount: Some(legal.max_to) };
                }
                return fold_or_check;
            }

            // Position-calibrated recreational open/limp ranges (P10.1 PHH-calibrated):
            // realistic recreational leaks — limps speculative hands, calls slightly too wide
            // with dominated offsuit broadways & medium pairs, and plays slightly passively.
            let (open_eq, limp_eq, limp_prob) = if n_dealt == 2 {
                if view.seat == view.button { (0.505, 0.390, 0.34) } else { (0.585, 0.0, 0.0) }
            } else if view.seat == view.big_blind_seat {
                (0.620, 0.0, 0.0)
            } else if view.seat == view.small_blind_seat {
                (0.565, 0.430, 0.48)
            } else if behind <= 2 {
                (0.550, 0.440, 0.36)
            } else if behind <= 4 {
                (0.585, 0.485, 0.30)
            } else {
                (0.615, 0.520, 0.25)
            };

            // Recreational open-raise (or occasional limp with speculative hands).
            let playability_bonus = if suited { 0.018 } else { 0.0 } + if paired { 0.025 } else { 0.0 };
            let eff_open = eq + playability_bonus * 0.5;
            if eff_open >= open_eq && can_raise {
                // Recreational leak: occasionally limp small pairs / suited connectors instead of raising.
                let speculative = (paired && rank(hole[0]) <= 5) || (suited && eq < open_eq + 0.05 && score >= 4);
                if !legal.can_check && speculative && u1 < limp_prob && eff_stack_bb >= 25.0 {
                    return Action::CALL;
                }
                // Position- and limper-aware open sizing: 2.5x-4x BB + 1 BB per limper.
                let base_mult = if n_dealt == 2 || behind <= 2 {
                    if u2 < 0.60 { 2.5 } else { 3.0 }
                } else if behind <= 4 {
                    if u2 < 0.25 {
                        2.5
                    } else if u2 < 0.80 {
                        3.0
                    } else {
                        3.5
                    }
                } else if u2 < 0.45 {
                    3.0
                } else if u2 < 0.80 {
                    3.5
                } else {
                    4.0
                };
                let target = ((base_mult + limpers as f64) * bb_f) as i64;
                // Never open-shove deep (> 18 bb).
                let safe_target = if eff_stack_bb > 18.0 && target >= legal.max_to {
                    (legal.max_to - bb).max(legal.min_to)
                } else {
                    target
                };
                return clean_raise_to(view, legal, safe_target, 0.80);
            }

            // Recreational limping leak (calling 1 bb to see a flop with playable hands).
            if !legal.can_check && (eq + playability_bonus) >= limp_eq && legal.call <= bb {
                let limper_boost = if limpers > 0 { 0.20 } else { 0.0 };
                if u1 < (limp_prob + limper_boost).min(0.70) {
                    return Action::CALL;
                }
            }
            return fold_or_check;
        }

        // Facing a preflop shove (open-shove or big 3-bet/4-bet jam): stack-aware call!
        if facing_preflop_shove(view, legal) {
            let need = shove_call_threshold(view, legal, raises, 0.015);
            if eq >= need {
                return passive(legal);
            }
            return fold_or_check;
        }

        let call_bb = legal.call as f64 / bb_f;
        let cold = count_cold_callers(view);

        if raises == 1 {
            // Facing a normal open raise: realistic 3-bet (IP ~3x / OOP ~3.5x-4x) or loose recreational flat.
            let val_3b = if n_dealt == 2 { 0.645 } else { 0.705 };
            let bluff_3b = suited && score >= 6 && eq >= 0.50 && u1 < (if n_dealt == 2 { 0.14 } else { 0.06 });
            let should_3b = (eq >= val_3b && u1 < 0.82) || bluff_3b;
            if should_3b && can_raise && call_bb <= 12.0 {
                let mult = if in_pos {
                    if u2 < 0.55 { 3.0 } else { 3.25 }
                } else if u2 < 0.50 {
                    3.6
                } else {
                    4.0
                };
                let target = (view.current_bet as f64 * (mult + cold as f64)) as i64;
                return clean_raise_to(view, legal, target, 0.75);
            }

            // Recreational calling leak: calls slightly too wide with dominated hands & suited/paired
            // holdings while staying in realistic human VPIP bands (~60% HU, ~35% 6-max, ~27% 9-max).
            let mut call_need = if n_dealt == 2 {
                0.480
            } else if n_dealt <= 6 {
                if in_pos || view.seat == view.big_blind_seat { 0.560 } else { 0.595 }
            } else if in_pos || view.seat == view.big_blind_seat {
                0.580
            } else {
                0.610
            };
            if suited {
                call_need -= 0.022;
            }
            if paired {
                call_need -= 0.035;
            }
            call_need += 0.020 * (cold.min(3) as f64);
            if call_bb > 4.0 {
                call_need += (call_bb - 4.0) * 0.018;
            }
            if eq >= call_need && call_bb <= 13.0 {
                return Action::CALL;
            }
            return fold_or_check;
        }

        if raises == 2 {
            // Facing a non-all-in 3-bet: realistic non-all-in 4-bet at 100+ bb!
            let should_4b = eq >= 0.770 || (eq >= 0.690 && u1 < 0.35);
            if should_4b && can_raise {
                let mult = if u2 < 0.55 { 2.35 } else { 2.60 };
                let target = (view.current_bet as f64 * mult) as i64;
                let commit = if eff_stack_bb <= 42.0 { 0.45 } else { 0.72 };
                return clean_raise_to(view, legal, target, commit);
            }
            // Recreational slightly loose 3-bet flatting (leak: flats dominated broadways / medium pairs).
            let mut call_need = if n_dealt == 2 { 0.555 } else { 0.590 };
            if paired {
                call_need -= 0.030;
            }
            if suited {
                call_need -= 0.018;
            }
            if call_bb > 10.0 {
                call_need += (call_bb - 10.0) * 0.015;
            }
            if eq >= call_need && call_bb <= 17.0 {
                return Action::CALL;
            }
            return fold_or_check;
        }

        // Facing a 4-bet+: jam premiums, call strong pairs/AK if affordable.
        if eq >= 0.790 {
            return if can_raise {
                Action { kind: legal.raise_kind.unwrap(), amount: Some(legal.max_to) }
            } else {
                passive(legal)
            };
        }
        if eq >= 0.675 && call_bb <= 24.0 {
            return Action::CALL;
        }
        fold_or_check
    }

    fn postflop(view: &SeatView, legal: &LegalActions, hole: [Card; 2], hs: f64, rng: &mut PythonRandom) -> Action {
        let pot = view.pot.max(1);
        let opps = view.opponents().len().max(1);
        let can_raise = legal.raise_kind.is_some();
        let u1 = rng.random();
        let u2 = rng.random();
        let u3 = rng.random();

        // Recreational leak: imperfect / noisy hand-strength perception (~+/-0.11)
        // instead of exact 1081-combo solver equity, plus under-adjusting for
        // multiway pots when calling ("sticky recreational one-pair calls").
        let perception_noise = (u3 - 0.5) * 0.22;
        let eff_hs = (hs.powf(1.0 + 0.72 * (opps - 1) as f64) + perception_noise).clamp(0.0, 1.0);
        let call_hs = (hs.powf(1.0 + 0.25 * (opps - 1) as f64) + perception_noise * 0.75).clamp(0.0, 1.0);
        let draw = postflop_draw_bonus(hole, &view.board);
        let scare = board_scare_factor(&view.board);
        let eff_eq = (call_hs + draw * 1.15).min(0.99);
        let street_raises =
            view.street_actions().filter(|a| matches!(a.kind, ActionKind::Bet | ActionKind::Raise)).count();

        if legal.can_check {
            // Strong value: straightforward recreational sizing (bets big with monsters, misses medium value).
            if eff_hs >= 0.84 && can_raise {
                if eff_hs >= 0.94 && u1 < 0.14 {
                    return Action::CHECK; // occasional slow-play
                }
                let frac = if eff_hs >= 0.91 {
                    if u2 < 0.45 { 0.80 } else { 1.05 }
                } else if u2 < 0.55 {
                    0.55
                } else {
                    0.75
                };
                let target = (pot as f64 * frac) as i64;
                return clean_raise_to(view, legal, target, 0.78);
            }
            // Medium value: passive recreational leak — checks back most one-pair hands.
            if eff_hs >= 0.68 && can_raise && u1 < 0.28 {
                let frac = if u2 < 0.65 { 0.40 } else { 0.58 };
                let target = (pot as f64 * frac) as i64;
                return clean_raise_to(view, legal, target, 0.78);
            }
            // Sensible semi-bluffs on flop/turn with real draws.
            if draw >= 0.08 && can_raise && u1 < 0.40 {
                let frac = if u2 < 0.50 { 0.50 } else { 0.70 };
                let target = (pot as f64 * frac) as i64;
                return clean_raise_to(view, legal, target, 0.78);
            }
            // Recreational bluffs on scare boards when checked to (slightly leaky frequency).
            if eff_hs < 0.34 && scare >= 0.25 && can_raise {
                let bluff_prob = if view.street == Street::River { 0.26 } else { 0.18 };
                if u1 < bluff_prob {
                    let frac = if u2 < 0.50 { 0.60 } else { 0.80 };
                    let target = (pot as f64 * frac) as i64;
                    return clean_raise_to(view, legal, target, 0.78);
                }
            }
            return Action::CHECK;
        }

        // Facing a bet or raise postflop.
        let odds = legal.call as f64 / (pot + legal.call) as f64;
        let called_pot = pot + legal.call;

        // Strong value raise: non-all-in 2.5x-3.0x raise before jamming!
        if eff_hs >= 0.92 && can_raise && street_raises <= 2 {
            let raise_prob = if street_raises == 1 { 0.42 } else { 0.22 };
            if u1 < raise_prob {
                let mult_target = (view.current_bet as f64 * (if u2 < 0.55 { 2.5 } else { 3.0 })) as i64;
                let pot_target = view.current_bet + (called_pot as f64 * 0.75) as i64;
                let target = mult_target.max(pot_target);
                return clean_raise_to(view, legal, target, 0.76);
            }
            return Action::CALL;
        }

        // Occasional semi-bluff raise with strong draws facing a single bet.
        if draw >= 0.13 && can_raise && street_raises == 1 && u1 < 0.14 {
            let target = (view.current_bet as f64 * 2.5) as i64;
            return clean_raise_to(view, legal, target, 0.76);
        }

        // Recreational calling leak: calls too wide on flop/turn/river with weak pairs
        // and draws ("sticky recreational station"), paying off strong value bets from
        // beginners, Medium, and Hard while still folding total air to big bets.
        let overbet = (legal.call as f64) > 1.35 * (pot as f64);
        let margin = if overbet {
            -0.04
        } else if view.street == Street::Flop {
            -0.14
        } else if view.street == Street::Turn {
            -0.11
        } else {
            -0.08
        };
        if eff_eq >= odds + margin {
            return Action::CALL;
        }
        Action::FOLD
    }
}

impl Bot for Heuristic {
    fn act(&mut self, view: &SeatView, rng: &mut PythonRandom) -> Result<Action, PolicyError> {
        let legal = legal(view)?;
        let hole = view.hole_cards.ok_or_else(|| PolicyError("the seat holds no cards".into()))?;
        if view.street == Street::Preflop {
            return Ok(Self::preflop(view, &legal, hole, rng));
        }
        let hs = self.strength.get(hole, &view.board, hand_strength);
        let action = Self::postflop(view, &legal, hole, hs, rng);
        if action.kind == ActionKind::Fold
            && (is_full_house_or_better(hole, &view.board)
                || (view.street == Street::River && self.nuts.get(hole, &view.board, unbeatable)))
        {
            return Ok(Action::CALL);
        }
        Ok(action)
    }
}

/// A simple bot by the name the differential outputs and evaluations use.
/// `"heuristic"` is the rebuilt coherent RiverMind Easy (P10.2);
/// `"heuristic_v1"` is the frozen legacy Chen-score probe for historical reports.
pub fn simple_bot(name: &str) -> Option<Box<dyn Bot>> {
    Some(match name {
        "random" => Box::new(RandomBot),
        "calling_station" => Box::new(CallingStation),
        "heuristic" => Box::new(Heuristic::new()),
        "heuristic_v1" => Box::new(HeuristicV1::new()),
        "min_bettor" => Box::new(MinBettor),
        "shover" => Box::new(Shover),
        _ => return None,
    })
}

/// The active simple bots' names (used in fuzz/parity hands).
pub const SIMPLE: [&str; 5] = ["random", "calling_station", "heuristic", "min_bettor", "shover"];

/// All simple bot names accepted by `duplicate::Spec::parse` (including frozen `heuristic_v1`).
pub const SIMPLE_ALL: [&str; 6] = ["random", "calling_station", "heuristic", "heuristic_v1", "min_bettor", "shover"];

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

    #[test]
    fn heuristic_v1_preserved_and_easy_v2_is_stack_limper_and_draw_aware() {
        use crate::state::{HandConfig, apply, start_hand};
        use crate::view::seat_view;

        // Legacy probe `heuristic_v1` is still wired and reproduces legacy 2.5x open / tight shove calls.
        assert!(simple_bot("heuristic_v1").is_some());
        let config = HandConfig::new(50, 100, 0).unwrap();
        let hole_kk = pair("Ks Kd");
        let hole_88 = pair("8s 8d");
        let hole_32 = pair("3c 2d");
        let opp = pair("5h 4c");
        let make_shove_state = |hero: [Card; 2], stack: i64| {
            let mut deck = vec![hero[0], opp[0], hero[1], opp[1]];
            for c in 0..52u8 {
                if !deck.contains(&c) {
                    deck.push(c);
                }
            }
            let s = start_hand(config, &[Some(stack), Some(stack)], 0, &deck).unwrap();
            apply(&s, Action { kind: ActionKind::Raise, amount: Some(stack) }).unwrap()
        };

        // At 40 bb, legacy `heuristic_v1` folds 88 to an open-shove, whereas rebuilt `Heuristic` calls!
        let s40 = make_shove_state(hole_88, 4_000);
        let v40 = seat_view(&s40, 1);
        let mut rng = PythonRandom::new(7);
        assert_eq!(HeuristicV1::new().act(&v40, &mut rng).unwrap().kind, ActionKind::Fold);
        assert_eq!(Heuristic::new().act(&v40, &mut rng).unwrap().kind, ActionKind::Call);

        // At 100 bb, rebuilt `Heuristic` calls KK and folds 32o.
        let s100_kk = make_shove_state(hole_kk, 10_000);
        assert_eq!(Heuristic::new().act(&seat_view(&s100_kk, 1), &mut rng).unwrap().kind, ActionKind::Call);
        let s100_32 = make_shove_state(hole_32, 10_000);
        assert_eq!(Heuristic::new().act(&seat_view(&s100_32, 1), &mut rng).unwrap().kind, ActionKind::Fold);

        // Draw detection: nut flush draw on flop > non-nut flush draw > gutshot > air.
        let flop = cards("Kh 7h 2c").unwrap();
        assert!(postflop_draw_bonus(pair("Ah 4h"), &flop) > postflop_draw_bonus(pair("Qh 4h"), &flop));
        assert!(postflop_draw_bonus(pair("Qh 4h"), &flop) > postflop_draw_bonus(pair("9d 8c"), &flop));
        assert!(postflop_draw_bonus(pair("6d 5c"), &cards("8s 7d 2h").unwrap()) >= 0.12);
    }
}
