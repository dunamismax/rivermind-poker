//! The engine's differential reference (P9.3c, ported from Python's deleted
//! `rivermind/engine/differential.py`, whose bytes it writes): fuzzed hands
//! with a digest of every state, legal-action set and text history, and
//! evaluator digests. `web/src/lib/server/engine/parity.ts` computes the same
//! for the TypeScript engine, which `pnpm engine:parity` holds to this.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::cards::Card;
use crate::evaluator::{combinations, evaluate, rank_class};
use crate::history::{dumps, format_text, hand_record, history_of, state_to_dict};
use crate::state::{HandState, LegalActions, apply, legal_actions, start_hand};

/// The legal actions as a list, the form both digests use.
pub fn legal_doc(legal: &LegalActions) -> Value {
    json!([
        legal.seat,
        legal.can_fold,
        legal.can_check,
        legal.call,
        legal.raise_kind.map(|k| k.name()),
        legal.min_to,
        legal.max_to
    ])
}

/// Every state of a finished hand, replayed from its history.
pub fn states(final_state: &HandState) -> Vec<HandState> {
    let history = history_of(final_state);
    let mut state = start_hand(history.config, &history.starting_stacks, history.button, &history.deck)
        .expect("a recorded hand starts");
    let mut out = vec![state.clone()];
    for &action in &history.actions {
        state = apply(&state, action).expect("a recorded action applies");
        out.push(state.clone());
    }
    out
}

/// SHA-256 over the `dumps` text of every state, the legal actions at every
/// decision and the finished hand's text history for the server and every
/// seat dealt in, exactly as `differential.hand_digest` computes it.
pub fn hand_digest(final_state: &HandState) -> String {
    let mut digest = Sha256::new();
    for state in states(final_state) {
        digest.update(dumps(&state_to_dict(&state)).as_bytes());
        digest.update(b"\n");
        if state.to_act.is_some() {
            digest.update(dumps(&legal_doc(&legal_actions(&state).unwrap())).as_bytes());
            digest.update(b"\n");
        }
    }
    digest.update(format_text(final_state, None).as_bytes());
    for seat in final_state.seat_order() {
        digest.update(format_text(final_state, Some(seat)).as_bytes());
    }
    hex(&digest.finalize())
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The three tab-separated fields of a line of `differential hands`.
pub fn hand_line(final_state: &HandState) -> [String; 3] {
    [dumps(&hand_record(final_state)), dumps(&state_to_dict(final_state)), hand_digest(final_state)]
}

/// Write `hands` fuzzed hands per seat count, one line each (`hand_line`'s
/// fields, tab-separated); each count's generator is
/// `random.Random(f"differential:{seed}:{num_seats}")`. Returns the number
/// written.
pub fn write_hands(
    out: &mut impl std::io::Write,
    hands: usize,
    seat_counts: &[usize],
    seed: i64,
) -> std::io::Result<usize> {
    let mut written = 0;
    for &num_seats in seat_counts {
        let mut rng = crate::pyrandom::PythonRandom::from_text(&format!("differential:{seed}:{num_seats}"));
        for _ in 0..hands {
            let state = crate::fuzz::play_random_hand(num_seats, &mut rng, false).map_err(std::io::Error::other)?;
            let [record, final_state, digest] = hand_line(&state);
            writeln!(out, "{record}\t{final_state}\t{digest}")?;
            written += 1;
        }
    }
    Ok(written)
}

/// SplitMix32, the sampler both evaluator digests use (not for dealing).
pub struct SplitMix32(u32);

impl SplitMix32 {
    pub fn new(seed: u32) -> SplitMix32 {
        SplitMix32(seed)
    }

    #[allow(clippy::should_implement_trait)]
    pub fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9);
        let mut z = self.0;
        z = (z ^ (z >> 16)).wrapping_mul(0x21F0_AAAD);
        z = (z ^ (z >> 15)).wrapping_mul(0x735A_2D97);
        z ^ (z >> 15)
    }
}

/// `count` hands of `size` distinct cards: each card is `next() % 52`, repeats redrawn.
pub fn sample_hands(size: usize, count: usize, seed: u32) -> impl Iterator<Item = Vec<Card>> {
    let mut generator = SplitMix32::new(seed);
    (0..count).map(move |_| {
        let mut hand = Vec::with_capacity(size);
        while hand.len() < size {
            let c = (generator.next() % 52) as Card;
            if !hand.contains(&c) {
                hand.push(c);
            }
        }
        hand
    })
}

pub fn all_five_card_hands() -> impl Iterator<Item = Vec<Card>> {
    let deck: Vec<Card> = (0..52).collect();
    combinations(&deck, 5).into_iter()
}

/// Digest the ranks (two bytes each, little-endian) and count the hand classes.
pub fn evaluator_report(hands: impl Iterator<Item = Vec<Card>>, description: Map<String, Value>) -> Value {
    let mut digest = Sha256::new();
    let mut classes = [0u64; 9];
    let mut count = 0u64;
    for hand in hands {
        let value = evaluate(&hand);
        digest.update(value.to_le_bytes());
        classes[rank_class(value) - 1] += 1;
        count += 1;
    }
    let mut report = description;
    report.insert("hands".into(), count.into());
    report.insert("classes".into(), json!(classes));
    report.insert("sha256".into(), hex(&digest.finalize()).into());
    Value::Object(report)
}
