//! What one seat may know about a hand (P5.8): the fields of
//! `rivermind/engine/view.py`'s `SeatView` that the bots read.
//!
//! Bots decide from a `SeatView`, never from a `HandState`: a view holds the
//! seat's own hole cards and public information only, never the deck or
//! another seat's cards.

use crate::cards::Card;
use crate::state::{ActionRecord, HandConfig, HandState, LegalActions, Post, Street, legal_actions};

#[derive(Clone, Debug)]
pub struct SeatView {
    pub seat: usize,
    pub config: HandConfig,
    pub hole_cards: Option<[Card; 2]>,
    pub board: Vec<Card>,
    pub street: Street,
    pub button: usize,
    pub small_blind_seat: usize,
    pub big_blind_seat: usize,
    /// Players dealt in, clockwise from the player left of the button.
    pub seat_order: Vec<usize>,
    /// Chips behind per seat, `None` for seats not dealt in.
    pub stacks: Vec<Option<i64>>,
    pub street_bets: Vec<i64>,
    pub contributions: Vec<i64>,
    pub folded: Vec<bool>,
    pub pot: i64,
    pub current_bet: i64,
    pub to_act: Option<usize>,
    /// The seat's legal actions when it is to act.
    pub legal: Option<LegalActions>,
    pub posts: Vec<Post>,
    pub actions: Vec<ActionRecord>,
    pub is_over: bool,
}

impl SeatView {
    pub fn num_seats(&self) -> usize {
        self.stacks.len()
    }

    /// The seat's chips behind.
    pub fn stack(&self) -> i64 {
        self.stacks[self.seat].unwrap_or(0)
    }

    /// Other seats still in the hand.
    pub fn opponents(&self) -> Vec<usize> {
        self.seat_order.iter().copied().filter(|&s| s != self.seat && !self.folded[s]).collect()
    }

    /// This street's actions.
    pub fn street_actions(&self) -> impl Iterator<Item = &ActionRecord> {
        self.actions.iter().filter(move |a| a.street == self.street)
    }
}

/// The view of `state` for `seat`.
pub fn seat_view(state: &HandState, seat: usize) -> SeatView {
    assert!(seat < state.num_seats(), "not a seat at this table");
    SeatView {
        seat,
        config: state.config,
        hole_cards: state.hole_cards[seat],
        board: state.board.clone(),
        street: state.street,
        button: state.button,
        small_blind_seat: state.small_blind_seat,
        big_blind_seat: state.big_blind_seat,
        seat_order: state.seat_order(),
        stacks: state.final_stacks(),
        street_bets: state.street_bets.clone(),
        contributions: state.contributions.clone(),
        folded: state.folded.clone(),
        pot: state.pot(),
        current_bet: state.current_bet,
        to_act: state.to_act,
        legal: if state.to_act == Some(seat) { legal_actions(state).ok() } else { None },
        posts: state.posts.clone(),
        actions: state.actions.clone(),
        is_over: state.is_over(),
    }
}
