//! Cards as small integers, with text forms: a port of `rivermind/engine/cards.py`.
//!
//! A card is a `u8` from 0 to 51: `rank * 4 + suit`, where rank 0 is a deuce
//! and 12 an ace, and suit is 0 to 3 for clubs, diamonds, hearts and spades.

pub type Card = u8;

pub const DECK_SIZE: usize = 52;
pub const RANKS: &[u8; 13] = b"23456789TJQKA";
pub const SUITS: &[u8; 4] = b"cdhs";
const SUIT_SYMBOLS: [&str; 4] = ["♣", "♦", "♥", "♠"];

/// Rank from 0 (deuce) to 12 (ace).
pub fn rank(card: Card) -> u8 {
    card >> 2
}

/// Suit from 0 to 3: clubs, diamonds, hearts, spades.
pub fn suit(card: Card) -> u8 {
    card & 3
}

/// Parse one card such as `"As"` or `"td"` (the rank may be lower case).
pub fn card(text: &str) -> Option<Card> {
    let bytes = text.as_bytes();
    if bytes.len() != 2 {
        return None;
    }
    let r = RANKS.iter().position(|&c| c == bytes[0].to_ascii_uppercase())?;
    let s = SUITS.iter().position(|&c| c == bytes[1].to_ascii_lowercase())?;
    Some((r * 4 + s) as Card)
}

/// Parse cards from `"As Kd 7c"` or `"AsKd7c"`.
pub fn cards(text: &str) -> Option<Vec<Card>> {
    let compact: String = text.split_whitespace().collect();
    if !compact.len().is_multiple_of(2) || !compact.is_ascii() {
        return None;
    }
    (0..compact.len()).step_by(2).map(|i| card(&compact[i..i + 2])).collect()
}

/// Text form of a card, such as `"As"`.
pub fn card_str(card: Card) -> String {
    let mut text = String::with_capacity(2);
    text.push(RANKS[(card >> 2) as usize] as char);
    text.push(SUITS[(card & 3) as usize] as char);
    text
}

/// Space-separated text form, such as `"As Kd"`.
pub fn cards_str(cards: &[Card]) -> String {
    cards.iter().map(|&c| card_str(c)).collect::<Vec<_>>().join(" ")
}

/// Rank and suit symbol, such as `"A♠"`.
pub fn pretty(card: Card) -> String {
    format!("{}{}", RANKS[(card >> 2) as usize] as char, SUIT_SYMBOLS[(card & 3) as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_round_trips() {
        for c in 0..52u8 {
            assert_eq!(card(&card_str(c)), Some(c));
        }
        assert_eq!(card("As"), Some(51));
        assert_eq!(card("2c"), Some(0));
        assert_eq!(card("td"), Some(8 * 4 + 1));
        assert_eq!(card("1s"), None);
        assert_eq!(cards("As Kd7c"), Some(vec![51, 45, 20]));
        assert_eq!(cards_str(&[51, 45]), "As Kd");
        assert_eq!(pretty(51), "A♠");
    }
}
