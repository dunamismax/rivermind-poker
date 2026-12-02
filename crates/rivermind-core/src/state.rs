//! The no-limit hold'em hand as a state machine: a port of
//! `rivermind/engine/state.py`; the reference since that was deleted (P9.3c).
//!
//! `start_hand` posts antes and blinds, deals hole cards and returns the first
//! `HandState`. `legal_actions` describes what the player to act may do, and
//! `apply` returns the next state, leaving the old one as it was. Every rule
//! number refers to `docs/rules.md`. The engine takes randomness only from its
//! caller: `start_hand` takes a complete deck order.

use crate::cards::{Card, DECK_SIZE};
use crate::evaluator;
use crate::pots::{Pot, build_pots, split, uncalled_bet};
use crate::seating::{blind_seats, deal_order};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Street {
    Preflop = 0,
    Flop = 1,
    Turn = 2,
    River = 3,
}

impl Street {
    pub const ALL: [Street; 4] = [Street::Preflop, Street::Flop, Street::Turn, Street::River];

    /// The name the JSON documents use.
    pub fn name(self) -> &'static str {
        ["preflop", "flop", "turn", "river"][self as usize]
    }

    pub fn from_name(name: &str) -> Option<Street> {
        Street::ALL.into_iter().find(|s| s.name() == name)
    }

    pub fn next(self) -> Street {
        Street::ALL[(self as usize + 1).min(3)]
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ActionKind {
    Fold,
    Check,
    Call,
    Bet,
    Raise,
}

impl ActionKind {
    pub fn name(self) -> &'static str {
        match self {
            ActionKind::Fold => "fold",
            ActionKind::Check => "check",
            ActionKind::Call => "call",
            ActionKind::Bet => "bet",
            ActionKind::Raise => "raise",
        }
    }

    pub fn from_name(name: &str) -> Option<ActionKind> {
        [ActionKind::Fold, ActionKind::Check, ActionKind::Call, ActionKind::Bet, ActionKind::Raise]
            .into_iter()
            .find(|k| k.name() == name)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PostKind {
    Ante,
    SmallBlind,
    BigBlind,
}

impl PostKind {
    pub fn name(self) -> &'static str {
        match self {
            PostKind::Ante => "ante",
            PostKind::SmallBlind => "small_blind",
            PostKind::BigBlind => "big_blind",
        }
    }
}

/// An action the engine refused, or inputs it cannot start a hand from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IllegalAction(pub String);

impl std::fmt::Display for IllegalAction {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for IllegalAction {}

/// Stakes for one hand, in whole chips.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandConfig {
    pub small_blind: i64,
    pub big_blind: i64,
    pub ante: i64,
}

impl HandConfig {
    pub fn new(small_blind: i64, big_blind: i64, ante: i64) -> Result<HandConfig, IllegalAction> {
        if !(0 < small_blind && small_blind <= big_blind) {
            return Err(IllegalAction("blinds must satisfy 0 < small blind <= big blind".into()));
        }
        if ante < 0 {
            return Err(IllegalAction("ante must not be negative".into()));
        }
        Ok(HandConfig { small_blind, big_blind, ante })
    }
}

/// A decision. For a bet or raise, `amount` is the new street total.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Action {
    pub kind: ActionKind,
    pub amount: Option<i64>,
}

impl Action {
    pub const FOLD: Action = Action { kind: ActionKind::Fold, amount: None };
    pub const CHECK: Action = Action { kind: ActionKind::Check, amount: None };
    pub const CALL: Action = Action { kind: ActionKind::Call, amount: None };

    pub fn bet(to: i64) -> Action {
        Action { kind: ActionKind::Bet, amount: Some(to) }
    }

    pub fn raise_to(to: i64) -> Action {
        Action { kind: ActionKind::Raise, amount: Some(to) }
    }
}

/// An ante or blind posted before the cards are dealt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Post {
    pub seat: usize,
    pub kind: PostKind,
    pub amount: i64,
    pub all_in: bool,
}

/// An applied action. `to` is the seat's street bet afterwards.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionRecord {
    pub seat: usize,
    pub street: Street,
    pub kind: ActionKind,
    pub to: i64,
    pub added: i64,
    pub all_in: bool,
}

/// What the player to act may do (rule 7.7). `call` is the chips a call adds
/// (0 when there is nothing to call); `raise_kind` is `Bet` or `Raise` when
/// the player may bet or raise, between `min_to` and `max_to`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LegalActions {
    pub seat: usize,
    pub can_fold: bool,
    pub can_check: bool,
    pub call: i64,
    pub raise_kind: Option<ActionKind>,
    pub min_to: i64,
    pub max_to: i64,
}

impl LegalActions {
    pub fn allows(&self, action: &Action) -> bool {
        match action.kind {
            ActionKind::Fold => self.can_fold && action.amount.is_none(),
            ActionKind::Check => self.can_check && action.amount.is_none(),
            ActionKind::Call => self.call > 0 && action.amount.is_none(),
            kind => {
                Some(kind) == self.raise_kind && action.amount.is_some_and(|a| self.min_to <= a && a <= self.max_to)
            }
        }
    }

    /// The legal actions, with a bet or raise at its minimum and maximum.
    pub fn options(&self) -> Vec<Action> {
        let mut found = Vec::new();
        if self.can_fold {
            found.push(Action::FOLD);
        }
        if self.can_check {
            found.push(Action::CHECK);
        }
        if self.call > 0 {
            found.push(Action::CALL);
        }
        if let Some(kind) = self.raise_kind {
            found.push(Action { kind, amount: Some(self.min_to) });
            if self.max_to != self.min_to {
                found.push(Action { kind, amount: Some(self.max_to) });
            }
        }
        found
    }
}

/// How a finished hand was settled (rules 9, 11 and 12).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandResult {
    /// Seat and amount of an uncalled bet returned before the pots were formed.
    pub uncalled: Option<(usize, i64)>,
    pub pots: Vec<Pot>,
    /// Whether two or more players reached showdown.
    pub showdown: bool,
    /// Whether every hand was turned face up at once (rule 12.1).
    pub tabled: bool,
    /// Seats whose hands were shown, in showing order.
    pub shown: Vec<usize>,
    /// Seats whose hands were mucked unseen (rule 12.3), in showing order.
    pub mucked: Vec<usize>,
    /// Evaluator rank per seat for players at showdown.
    pub hand_ranks: Vec<Option<u16>>,
    /// Chips won from the pots per seat, not counting a returned uncalled bet.
    pub winnings: Vec<i64>,
}

/// One moment of a hand. Per-seat vectors are indexed by seat number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandState {
    pub config: HandConfig,
    pub button: usize,
    pub small_blind_seat: usize,
    pub big_blind_seat: usize,
    pub starting_stacks: Vec<Option<i64>>,
    pub deck: Vec<Card>,
    pub dealt_in: Vec<bool>,
    pub hole_cards: Vec<Option<[Card; 2]>>,
    /// Chips behind for players dealt in, and 0 for every other seat.
    pub stacks: Vec<i64>,
    pub street_bets: Vec<i64>,
    pub contributions: Vec<i64>,
    pub folded: Vec<bool>,
    /// The current bet just after each seat last acted on this street (rule 8.1).
    pub acted_at: Vec<Option<i64>>,
    pub street: Street,
    pub board: Vec<Card>,
    pub current_bet: i64,
    /// The minimum raise increment on this street (rule 7.4).
    pub min_raise: i64,
    pub to_act: Option<usize>,
    pub posts: Vec<Post>,
    pub actions: Vec<ActionRecord>,
    pub result: Option<HandResult>,
}

impl HandState {
    pub fn num_seats(&self) -> usize {
        self.starting_stacks.len()
    }

    pub fn is_over(&self) -> bool {
        self.result.is_some()
    }

    /// Everything put in so far, including the current street's bets.
    pub fn pot(&self) -> i64 {
        self.contributions.iter().sum()
    }

    /// Players dealt in, clockwise from the player left of the button.
    pub fn seat_order(&self) -> Vec<usize> {
        deal_order(self.button, &self.dealt_in)
    }

    /// Stacks for the seats dealt in, `None` elsewhere; final once the hand is over.
    pub fn final_stacks(&self) -> Vec<Option<i64>> {
        self.stacks.iter().zip(&self.dealt_in).map(|(&s, &d)| d.then_some(s)).collect()
    }
}

/// Post antes and blinds and deal hole cards for a new hand.
///
/// `stacks` has one entry per seat (2 to 9 seats); a seat with `None` or 0
/// chips is not dealt in (rule 2.1). `button` must be a seat dealt in, and
/// `deck` a full 52-card order.
pub fn start_hand(
    config: HandConfig,
    stacks: &[Option<i64>],
    button: usize,
    deck: &[Card],
) -> Result<HandState, IllegalAction> {
    let num_seats = stacks.len();
    if !(2..=9).contains(&num_seats) {
        return Err(IllegalAction("a table has 2 to 9 seats".into()));
    }
    if stacks.iter().any(|s| s.is_some_and(|s| s < 0)) {
        return Err(IllegalAction("stacks must be None or whole numbers of chips".into()));
    }
    let dealt: Vec<bool> = stacks.iter().map(|s| s.is_some_and(|s| s > 0)).collect();
    if dealt.iter().filter(|&&d| d).count() < 2 {
        return Err(IllegalAction("a hand needs at least two players dealt in".into()));
    }
    if button >= num_seats || !dealt[button] {
        return Err(IllegalAction("the button must be a player dealt in".into()));
    }
    let mut seen = [false; DECK_SIZE];
    if deck.len() != DECK_SIZE
        || deck.iter().any(|&c| (c as usize) >= DECK_SIZE || std::mem::replace(&mut seen[c as usize], true))
    {
        return Err(IllegalAction("deck must be an order of all 52 cards".into()));
    }

    let (small_seat, big_seat) = blind_seats(button, &dealt);
    let order = deal_order(button, &dealt);
    let mut chips: Vec<i64> = stacks.iter().map(|s| s.unwrap_or(0)).collect();
    let mut bets = vec![0i64; num_seats];
    let mut contributed = vec![0i64; num_seats];
    let mut posts = Vec::new();
    let mut post = |seat: usize, kind: PostKind, amount: i64, street_bet: bool| {
        let paid = amount.min(chips[seat]);
        chips[seat] -= paid;
        contributed[seat] += paid;
        if street_bet {
            bets[seat] += paid;
        }
        posts.push(Post { seat, kind, amount: paid, all_in: chips[seat] == 0 });
    };
    if config.ante != 0 {
        for &seat in &order {
            post(seat, PostKind::Ante, config.ante, false);
        }
    }
    post(small_seat, PostKind::SmallBlind, config.small_blind, true);
    post(big_seat, PostKind::BigBlind, config.big_blind, true);

    let n = order.len();
    let mut holes = vec![None; num_seats];
    for (i, &seat) in order.iter().enumerate() {
        holes[seat] = Some([deck[i], deck[n + i]]);
    }
    let state = HandState {
        config,
        button,
        small_blind_seat: small_seat,
        big_blind_seat: big_seat,
        starting_stacks: stacks.to_vec(),
        deck: deck.to_vec(),
        dealt_in: dealt,
        hole_cards: holes,
        stacks: chips,
        street_bets: bets,
        contributions: contributed,
        folded: vec![false; num_seats],
        acted_at: vec![None; num_seats],
        street: Street::Preflop,
        board: Vec::new(),
        current_bet: config.big_blind,
        min_raise: config.big_blind,
        to_act: None,
        posts,
        actions: Vec::new(),
        result: None,
    };
    // Rule 6.2: pre-flop the first to act is left of the big blind, or the
    // button heads-up.
    let first = if n == 2 { button } else { order[2 % n] };
    Ok(advance(state, first))
}

/// The legal actions for the player to act (rules 7 and 8).
pub fn legal_actions(state: &HandState) -> Result<LegalActions, IllegalAction> {
    let seat = state.to_act.ok_or_else(|| IllegalAction("the hand is over".into()))?;
    let stack = state.stacks[seat];
    let street_bet = state.street_bets[seat];
    let current = state.current_bet;
    let owed = current - street_bet;
    let (can_fold, can_check, call) = if owed > 0 { (true, false, owed.min(stack)) } else { (false, true, 0) };
    if stack > owed {
        // Rule 8: a player who has acted may raise again only after a full
        // raise in total. Rule 7.8: there must be someone left to call it.
        let reopened = state.acted_at[seat].is_none_or(|acted| current - acted >= state.min_raise);
        if reopened && anyone_else_has_chips(state, seat) {
            let most = street_bet + stack;
            let least = (current + state.min_raise).min(most);
            let kind = if current == 0 { ActionKind::Bet } else { ActionKind::Raise };
            return Ok(LegalActions {
                seat,
                can_fold,
                can_check,
                call,
                raise_kind: Some(kind),
                min_to: least,
                max_to: most,
            });
        }
    }
    Ok(LegalActions { seat, can_fold, can_check, call, raise_kind: None, min_to: 0, max_to: 0 })
}

/// Rule 13.1: when the clock runs out, check if possible, otherwise fold.
pub fn timeout_action(state: &HandState) -> Result<Action, IllegalAction> {
    Ok(if legal_actions(state)?.can_check { Action::CHECK } else { Action::FOLD })
}

fn anyone_else_has_chips(state: &HandState, seat: usize) -> bool {
    (0..state.stacks.len())
        .any(|other| other != seat && state.dealt_in[other] && !state.folded[other] && state.stacks[other] > 0)
}

/// Apply a legal action and return the next state, or refuse anything
/// `legal_actions` does not allow.
pub fn apply(state: &HandState, action: Action) -> Result<HandState, IllegalAction> {
    let legal = legal_actions(state)?;
    if !legal.allows(&action) {
        return Err(IllegalAction(format!("{action:?} is not legal; legal actions are {legal:?}")));
    }
    let seat = legal.seat;
    let mut next = state.clone();
    let added = match action.kind {
        ActionKind::Fold => {
            next.folded[seat] = true;
            0
        }
        ActionKind::Check => 0,
        ActionKind::Call => legal.call,
        ActionKind::Bet | ActionKind::Raise => {
            let to = action.amount.expect("checked by allows");
            let increment = to - state.current_bet;
            if increment >= state.min_raise {
                next.min_raise = increment;
            }
            next.current_bet = to;
            to - state.street_bets[seat]
        }
    };
    next.stacks[seat] -= added;
    next.street_bets[seat] += added;
    next.contributions[seat] += added;
    next.acted_at[seat] = Some(next.current_bet);
    next.actions.push(ActionRecord {
        seat,
        street: state.street,
        kind: action.kind,
        to: next.street_bets[seat],
        added,
        all_in: next.stacks[seat] == 0 && action.kind != ActionKind::Fold,
    });
    next.to_act = None;
    Ok(advance(next, (seat + 1) % state.num_seats()))
}

/// Find the next player to act from `start` clockwise, or move the hand on.
fn advance(mut s: HandState, mut start: usize) -> HandState {
    let num_seats = s.dealt_in.len();
    loop {
        let live: Vec<usize> = (0..num_seats).filter(|&i| s.dealt_in[i] && !s.folded[i]).collect();
        if live.len() == 1 {
            settle(&mut s, &live, false, false);
            return s;
        }
        let active: Vec<usize> = live.iter().copied().filter(|&i| s.stacks[i] > 0).collect();
        let current = s.current_bet;
        // Rule 6.4: no more betting once at most one player still in has
        // chips and has matched the current bet.
        if active.is_empty() || (active.len() == 1 && s.street_bets[active[0]] >= current) {
            deal_through(&mut s, Street::River);
            settle(&mut s, &live, true, true);
            return s;
        }
        for step in 0..num_seats {
            let seat = (start + step) % num_seats;
            if s.stacks[seat] > 0
                && s.dealt_in[seat]
                && !s.folded[seat]
                && (s.acted_at[seat].is_none() || s.street_bets[seat] < current)
            {
                s.to_act = Some(seat);
                return s;
            }
        }
        // Rule 6.3: the betting round is complete.
        if s.street == Street::River {
            settle(&mut s, &live, true, false);
            return s;
        }
        let next = s.street.next();
        deal_through(&mut s, next);
        s.street_bets = vec![0; num_seats];
        s.acted_at = vec![None; num_seats];
        s.current_bet = 0;
        s.min_raise = s.config.big_blind;
        start = (s.button + 1) % num_seats;
    }
}

/// Deal board cards up to `street` (rules 1.3 and 1.4).
fn deal_through(s: &mut HandState, street: Street) {
    let n = s.dealt_in.iter().filter(|&&d| d).count();
    if street >= Street::Flop && s.board.len() < 3 {
        s.board.extend_from_slice(&s.deck[2 * n + 1..2 * n + 4]);
    }
    if street >= Street::Turn && s.board.len() < 4 {
        s.board.push(s.deck[2 * n + 5]);
    }
    if street >= Street::River && s.board.len() < 5 {
        s.board.push(s.deck[2 * n + 7]);
    }
    s.street = s.street.max(street);
}

fn settle(s: &mut HandState, live: &[usize], showdown: bool, tabled: bool) {
    let num_seats = s.dealt_in.len();
    let mut contributions = s.contributions.clone();
    let uncalled = uncalled_bet(&contributions);
    if let Some((seat, amount)) = uncalled {
        contributions[seat] -= amount;
        s.stacks[seat] += amount;
        s.contributions[seat] -= amount;
    }
    let pots = build_pots(&contributions, live);
    let mut ranks: Vec<Option<u16>> = vec![None; num_seats];
    let (mut shown, mut mucked) = (Vec::new(), Vec::new());
    if showdown {
        for &seat in live {
            let hole = s.hole_cards[seat].expect("a live seat has cards");
            let mut cards = vec![hole[0], hole[1]];
            cards.extend_from_slice(&s.board);
            ranks[seat] = Some(evaluator::evaluate(&cards));
        }
        (shown, mucked) = show_order(s, live, &pots, &ranks, tabled);
    }
    let mut winnings = vec![0i64; num_seats];
    let mut awarded = Vec::with_capacity(pots.len());
    for pot in pots {
        let winners: Vec<usize> = if showdown {
            let best = pot.eligible.iter().map(|&i| ranks[i].unwrap()).min().unwrap();
            pot.eligible.iter().copied().filter(|&i| ranks[i] == Some(best)).collect()
        } else {
            pot.eligible.clone()
        };
        let (ordered, shares) = split(pot.amount, &winners, s.button, num_seats);
        for (&seat, &share) in ordered.iter().zip(&shares) {
            winnings[seat] += share;
            s.stacks[seat] += share;
        }
        awarded.push(Pot { amount: pot.amount, eligible: pot.eligible, winners: ordered, shares });
    }
    s.to_act = None;
    s.result =
        Some(HandResult { uncalled, pots: awarded, showdown, tabled, shown, mucked, hand_ranks: ranks, winnings });
}

/// Rule 12: which hands are shown, in order, and which are mucked.
fn show_order(
    s: &HandState,
    live: &[usize],
    pots: &[Pot],
    ranks: &[Option<u16>],
    tabled: bool,
) -> (Vec<usize>, Vec<usize>) {
    let num_seats = s.dealt_in.len();
    let mut first = (s.button + 1) % num_seats;
    if !tabled {
        for record in s.actions.iter().rev() {
            if record.street != Street::River {
                break;
            }
            if matches!(record.kind, ActionKind::Bet | ActionKind::Raise) {
                first = record.seat;
                break;
            }
        }
    }
    let mut order = live.to_vec();
    order.sort_by_key(|&seat| (seat + num_seats - first) % num_seats);
    if tabled {
        return (order, Vec::new());
    }
    let mut best: Vec<Option<u16>> = vec![None; pots.len()];
    let (mut shown, mut mucked) = (Vec::new(), Vec::new());
    for seat in order {
        let rank = ranks[seat].expect("a seat at showdown has a rank");
        let eligible: Vec<usize> = (0..pots.len()).filter(|&i| pots[i].eligible.contains(&seat)).collect();
        if eligible.iter().any(|&i| best[i].is_none_or(|b| rank <= b)) {
            shown.push(seat);
            for i in eligible {
                if best[i].is_none_or(|b| rank < b) {
                    best[i] = Some(rank);
                }
            }
        } else {
            mucked.push(seat);
        }
    }
    (shown, mucked)
}
