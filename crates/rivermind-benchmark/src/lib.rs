//! Outside benchmarks (P9.2): a heads-up serving bundle plays Slumbot and the
//! GTO Wizard Benchmark over their public APIs (`benchmark`, in `src/bin`).
//!
//! Both services describe a hand the same way: the hero's two cards, the
//! board so far, and the betting as tokens, `k` check, `c` call, `f` fold and
//! `bN` a bet or raise to N chips on the street, with a mark between betting
//! rounds (`/` for Slumbot, `_` for GTO Wizard). Neither sends the hand's
//! state, so at each of the hero's decisions [`rebuild`] deals the same hand
//! into the Rust engine (the hero's cards and the board where the engine
//! deals them, the opponent's from cards nobody has seen) and replays the
//! tokens through it. The engine then checks every token is legal and that
//! its rounds and board are the service's, and the policy decides from the
//! engine's own seat view, as it does at the site's tables.
//!
//! Only the hand's cards and actions go to a service, never anything about a
//! player (P9.2). The services' records are kept per hand ([`Record`] lines
//! in a run's `hands.jsonl`), and [`summary`] turns them into big blinds a
//! hundred hands with 95% intervals.

use std::collections::BTreeMap;

use rivermind_core::cards::{Card, cards, cards_str};
use rivermind_core::policy::coverage;
use rivermind_core::state::{Action, ActionKind, HandConfig, HandState, apply, start_hand};
use serde_json::{Value, json};

/// The hero's seat in the rebuilt hand; the service's agent sits in the other.
pub const HERO: usize = 0;
pub const VILLAIN: usize = 1;

/// The engine deals the board from these places in a heads-up deck.
const BOARD_SLOTS: [usize; 5] = [5, 6, 7, 9, 11];

/// The game a service plays, in the engine's chips, where the big blind is
/// 100 chips; `unit` is how many of the service's chips one engine chip is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Game {
    pub small_blind: i64,
    pub big_blind: i64,
    pub stack: i64,
    pub unit: f64,
}

impl Game {
    /// Slumbot: blinds of 50 and 100 and 200 big blinds each hand.
    pub const SLUMBOT: Game = Game { small_blind: 50, big_blind: 100, stack: 20_000, unit: 1.0 };

    /// The game a service names by its blinds and starting stack.
    pub fn from_service(small_blind: f64, big_blind: f64, stack: f64) -> Result<Game, String> {
        if !(big_blind > 0.0 && small_blind > 0.0 && small_blind <= big_blind && stack > 0.0) {
            return Err(format!("no game has blinds {small_blind}/{big_blind} and stacks of {stack}"));
        }
        let unit = big_blind / 100.0;
        let game = Game { small_blind: 0, big_blind: 100, stack: 0, unit };
        Ok(Game { small_blind: game.chips(small_blind)?, stack: game.chips(stack)?, ..game })
    }

    /// The engine's chips for an amount in the service's.
    pub fn chips(&self, amount: f64) -> Result<i64, String> {
        let chips = amount / self.unit;
        if (chips - chips.round()).abs() > 1e-6 {
            return Err(format!("{amount} is not a whole number of chips"));
        }
        Ok(chips.round() as i64)
    }

    /// The service's chips for an amount in the engine's.
    pub fn service(&self, chips: i64) -> f64 {
        chips as f64 * self.unit
    }

    /// A result in the service's chips as big blinds.
    pub fn big_blinds(&self, amount: f64) -> f64 {
        amount / self.unit / self.big_blind as f64
    }

    pub fn config(&self) -> HandConfig {
        HandConfig { small_blind: self.small_blind, big_blind: self.big_blind, ante: 0, run_it_twice: false }
    }
}

/// One token of a service's betting.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Token {
    Fold,
    Check,
    Call,
    /// A bet or raise to this many engine chips on the street.
    BetTo(i64),
    /// The end of a betting round.
    EndRound,
}

/// Slumbot's betting string, such as `b200c/kb250c/kk/b500f`.
pub fn parse_slumbot(action: &str) -> Result<Vec<Token>, String> {
    let bytes = action.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        i += 1;
        tokens.push(match c {
            b'k' => Token::Check,
            b'c' => Token::Call,
            b'f' => Token::Fold,
            b'/' => Token::EndRound,
            b'b' => {
                let start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                let to = action[start..i].parse().map_err(|_| format!("a bet without an amount in {action:?}"))?;
                Token::BetTo(to)
            }
            _ => return Err(format!("{:?} in Slumbot's action {action:?}", c as char)),
        });
    }
    Ok(tokens)
}

/// GTO Wizard's `action_history`, such as `["b250", "c", "_", "k", "b400"]`,
/// with amounts in the service's chips.
pub fn parse_history(items: &[String], game: &Game) -> Result<Vec<Token>, String> {
    items
        .iter()
        .map(|item| match item.as_str() {
            "k" => Ok(Token::Check),
            "c" => Ok(Token::Call),
            "f" => Ok(Token::Fold),
            "_" => Ok(Token::EndRound),
            other => {
                let amount = other
                    .strip_prefix('b')
                    .and_then(|x| x.parse::<f64>().ok())
                    .ok_or_else(|| format!("{other:?} in GTO Wizard's history"))?;
                Ok(Token::BetTo(game.chips(amount)?))
            }
        })
        .collect()
}

/// The token for an engine action.
pub fn token_for(action: Action) -> Token {
    match (action.kind, action.amount) {
        (ActionKind::Fold, _) => Token::Fold,
        (ActionKind::Check, _) => Token::Check,
        (ActionKind::Call, _) => Token::Call,
        (_, Some(to)) => Token::BetTo(to),
        (_, None) => unreachable!("a bet or raise has an amount"),
    }
}

/// Slumbot's text for a token (`incr`).
pub fn slumbot_text(token: Token) -> String {
    match token {
        Token::Fold => "f".into(),
        Token::Check => "k".into(),
        Token::Call => "c".into(),
        Token::BetTo(to) => format!("b{to}"),
        Token::EndRound => "/".into(),
    }
}

/// Cards a service writes as `"AsKd"`, `"As Kd"`, `"As,Kd"` or a list.
pub fn parse_cards(value: &Value) -> Result<Vec<Card>, String> {
    let text = match value {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        Value::Array(items) => items.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(""),
        other => return Err(format!("cards as {other}")),
    };
    let compact: String = text.chars().filter(char::is_ascii_alphanumeric).collect();
    cards(&compact).ok_or_else(|| format!("cards {text:?}"))
}

/// A hand as a service shows it to the hero.
#[derive(Clone, Debug, PartialEq)]
pub struct Seen {
    /// Whether the hero has the button (and the small blind).
    pub hero_button: bool,
    pub hole: [Card; 2],
    pub board: Vec<Card>,
    pub tokens: Vec<Token>,
}

/// The hand a service describes, dealt and played through the engine: the
/// hero in seat [`HERO`], the cards the hero cannot see chosen from those no
/// one has seen. Fails if a token is illegal or the engine's rounds or board
/// are not the service's.
pub fn rebuild(game: &Game, seen: &Seen) -> Result<HandState, String> {
    if seen.board.len() > 5 || ![0, 3, 4, 5].contains(&seen.board.len()) {
        return Err(format!("a board of {} cards", seen.board.len()));
    }
    let mut deck: Vec<Option<Card>> = vec![None; 52];
    let mut used = [false; 52];
    let mut place = |deck: &mut Vec<Option<Card>>, at: usize, card: Card| -> Result<(), String> {
        if std::mem::replace(&mut used[card as usize], true) {
            return Err(format!("{} is dealt twice", cards_str(&[card])));
        }
        deck[at] = Some(card);
        Ok(())
    };
    // Heads-up the player left of the button, the big blind, is dealt first.
    let (first, second) = if seen.hero_button { (1, 3) } else { (0, 2) };
    place(&mut deck, first, seen.hole[0])?;
    place(&mut deck, second, seen.hole[1])?;
    for (&slot, &card) in BOARD_SLOTS.iter().zip(&seen.board) {
        place(&mut deck, slot, card)?;
    }
    let mut unseen = (0..52u8).filter(|&c| !used[c as usize]);
    let deck: Vec<Card> = deck.into_iter().map(|c| c.or_else(|| unseen.next()).unwrap()).collect();

    let button = if seen.hero_button { HERO } else { VILLAIN };
    let stacks = [Some(game.stack), Some(game.stack)];
    let mut state = start_hand(game.config(), &stacks, button, &deck).map_err(|e| e.0)?;
    let mut rounds = 0;
    for (i, &token) in seen.tokens.iter().enumerate() {
        let action = match token {
            Token::EndRound => {
                rounds += 1;
                if !state.is_over() && state.street as usize != rounds {
                    return Err(format!(
                        "the service ended round {rounds} at token {i}, the engine is on the {}",
                        state.street.name()
                    ));
                }
                continue;
            }
            Token::Fold => Action::FOLD,
            Token::Check => Action::CHECK,
            Token::Call => Action::CALL,
            Token::BetTo(to) if state.current_bet == 0 => Action::bet(to),
            Token::BetTo(to) => Action::raise_to(to),
        };
        if state.is_over() {
            return Err(format!("token {i} ({token:?}) after the hand ended"));
        }
        state = apply(&state, action).map_err(|e| format!("token {i} ({token:?}): {}", e.0))?;
    }
    if !state.is_over() && state.board != seen.board {
        return Err(format!(
            "the engine is on the {} with board [{}], the service shows [{}]",
            state.street.name(),
            cards_str(&state.board),
            cards_str(&seen.board)
        ));
    }
    Ok(state)
}

/// The tokens of a hand the engine played, with a round mark after every
/// round that the hand went past: how a service would write it. For tests,
/// and to write the betting into a run's records in one form.
pub fn tokens_of(state: &HandState) -> Vec<Token> {
    let mut tokens = Vec::new();
    let mut street = 0;
    for record in &state.actions {
        while (record.street as usize) > street {
            tokens.push(Token::EndRound);
            street += 1;
        }
        tokens.push(match record.kind {
            ActionKind::Fold => Token::Fold,
            ActionKind::Check => Token::Check,
            ActionKind::Call => Token::Call,
            ActionKind::Bet | ActionKind::Raise => Token::BetTo(record.to),
        });
    }
    tokens
}

/// One finished hand of a run, as `hands.jsonl` keeps it.
#[derive(Clone, Debug, PartialEq)]
pub struct Record {
    pub hand: u64,
    pub hero_button: bool,
    /// The hero's result in big blinds.
    pub winnings: f64,
    /// Slumbot's baseline (its own result in the hero's seat on the same
    /// cards), in big blinds.
    pub baseline: Option<f64>,
    /// GTO Wizard's AIVAT score for the hand, in big blinds.
    pub aivat: Option<f64>,
    /// The hero's decisions.
    pub decisions: u64,
    /// How the policy met them, by its own names (`lost`, `off_tree`,
    /// `resized`, `reentered`, `trained` and so on): what a deeper stack
    /// than the trees' costs. Runs recorded before it was kept have none.
    pub stats: Option<BTreeMap<String, u64>>,
    /// What the service returned at the end, for the record.
    pub service: Value,
}

impl Record {
    pub fn to_json(&self) -> Value {
        json!({
            "hand": self.hand,
            "hero_button": self.hero_button,
            "winnings_bb": self.winnings,
            "baseline_bb": self.baseline,
            "aivat_bb": self.aivat,
            "decisions": self.decisions,
            "stats": self.stats,
            "service": self.service,
        })
    }

    pub fn from_json(value: &Value) -> Result<Record, String> {
        let number = |key: &str| value[key].as_f64();
        Ok(Record {
            hand: value["hand"].as_u64().ok_or("a record without its hand")?,
            hero_button: value["hero_button"].as_bool().ok_or("a record without hero_button")?,
            winnings: number("winnings_bb").ok_or("a record without winnings_bb")?,
            baseline: number("baseline_bb"),
            aivat: number("aivat_bb"),
            decisions: value["decisions"].as_u64().unwrap_or(0),
            stats: value["stats"]
                .as_object()
                .map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_u64().unwrap_or(0))).collect()),
            service: value["service"].clone(),
        })
    }
}

/// A mean in big blinds a hundred hands with its 95% interval (normal, over hands).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Interval {
    pub hands: usize,
    pub mean: f64,
    pub low: f64,
    pub high: f64,
}

impl Interval {
    pub fn of(values_bb: &[f64]) -> Interval {
        let n = values_bb.len();
        if n == 0 {
            return Interval { hands: 0, mean: 0.0, low: 0.0, high: 0.0 };
        }
        let mean = values_bb.iter().sum::<f64>() / n as f64;
        let variance =
            if n > 1 { values_bb.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / (n - 1) as f64 } else { 0.0 };
        let half = 1.96 * (variance / n as f64).sqrt();
        Interval { hands: n, mean: 100.0 * mean, low: 100.0 * (mean - half), high: 100.0 * (mean + half) }
    }

    pub fn to_json(self) -> Value {
        let round = |x: f64| (x * 100.0).round() / 100.0;
        json!({"hands": self.hands, "bb_per_100": round(self.mean), "low": round(self.low), "high": round(self.high)})
    }

    pub fn text(self) -> String {
        format!("{:+.2} bb/100 ({:+.2} to {:+.2}) over {} hands", self.mean, self.low, self.high, self.hands)
    }
}

/// What a run's records say: the plain result, by position, and the
/// service's lower-variance figure where it gives one (Slumbot's result less
/// its baseline, GTO Wizard's AIVAT).
pub fn summary(records: &[Record]) -> Value {
    let all: Vec<f64> = records.iter().map(|r| r.winnings).collect();
    let by =
        |button: bool| -> Vec<f64> { records.iter().filter(|r| r.hero_button == button).map(|r| r.winnings).collect() };
    let mut out = json!({
        "winnings": Interval::of(&all).to_json(),
        "on_the_button": Interval::of(&by(true)).to_json(),
        "in_the_big_blind": Interval::of(&by(false)).to_json(),
        "decisions": records.iter().map(|r| r.decisions).sum::<u64>(),
    });
    let baseline: Vec<f64> = records.iter().filter_map(|r| r.baseline.map(|b| r.winnings - b)).collect();
    if !baseline.is_empty() {
        out["less_baseline"] = Interval::of(&baseline).to_json();
    }
    let aivat: Vec<f64> = records.iter().filter_map(|r| r.aivat).collect();
    if !aivat.is_empty() {
        out["aivat"] = Interval::of(&aivat).to_json();
    }
    let counted: Vec<&BTreeMap<String, u64>> = records.iter().filter_map(|r| r.stats.as_ref()).collect();
    if !counted.is_empty() {
        let mut total = BTreeMap::new();
        for stats in &counted {
            for (k, v) in *stats {
                *total.entry(k.clone()).or_insert(0) += v;
            }
        }
        out["policy"] = coverage(&total);
        out["policy"]["hands"] = json!(counted.len());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rivermind_core::duplicate::deck_for;
    use rivermind_core::pyrandom::PythonRandom;
    use rivermind_core::state::legal_actions;

    #[test]
    fn slumbot_strings_parse() {
        let tokens = parse_slumbot("b200c/kb250c/kk/b500f").unwrap();
        use Token::*;
        assert_eq!(
            tokens,
            vec![
                BetTo(200),
                Call,
                EndRound,
                Check,
                BetTo(250),
                Call,
                EndRound,
                Check,
                Check,
                EndRound,
                BetTo(500),
                Fold
            ]
        );
        assert!(parse_slumbot("b").is_err());
        assert!(parse_slumbot("x").is_err());
        assert_eq!(slumbot_text(BetTo(1250)), "b1250");
    }

    #[test]
    fn gto_wizard_histories_parse_in_engine_chips() {
        let game = Game::from_service(0.5, 1.0, 200.0).unwrap();
        assert_eq!((game.small_blind, game.big_blind, game.stack), (50, 100, 20_000));
        let items: Vec<String> = ["b2.5", "c", "_", "k", "b4", "f"].iter().map(|s| s.to_string()).collect();
        use Token::*;
        assert_eq!(parse_history(&items, &game).unwrap(), vec![BetTo(250), Call, EndRound, Check, BetTo(400), Fold]);
        assert_eq!(game.service(250), 2.5);
        assert!(parse_history(&["b2.555".to_string()], &game).is_err());
        let same = Game::from_service(50.0, 100.0, 20_000.0).unwrap();
        assert_eq!(same, Game::SLUMBOT);
        // A small blind above the big blind is refused (GTO Wizard lists the big one first).
        assert!(Game::from_service(100.0, 50.0, 20_000.0).is_err());
    }

    #[test]
    fn cards_parse_in_every_form() {
        let want = cards("AsKd").unwrap();
        for value in [json!("AsKd"), json!("As Kd"), json!("As,Kd"), json!(["As", "Kd"])] {
            assert_eq!(parse_cards(&value).unwrap(), want, "{value}");
        }
        assert!(parse_cards(&json!(null)).unwrap().is_empty());
        assert!(parse_cards(&json!("Ax")).is_err());
    }

    #[test]
    fn the_big_blind_faces_a_raise() {
        let seen = Seen {
            hero_button: false,
            hole: [cards("Jc").unwrap()[0], cards("4h").unwrap()[0]],
            board: vec![],
            tokens: parse_slumbot("b200").unwrap(),
        };
        let state = rebuild(&Game::SLUMBOT, &seen).unwrap();
        assert_eq!(state.to_act, Some(HERO));
        assert_eq!(state.hole_cards[HERO], Some(seen.hole));
        assert_eq!(state.current_bet, 200);
        assert_eq!(state.big_blind_seat, HERO);
        let legal = legal_actions(&state).unwrap();
        assert_eq!(legal.call, 100);
    }

    #[test]
    fn a_wrong_round_or_board_is_refused() {
        let hole: [Card; 2] = cards("AsKd").unwrap().try_into().unwrap();
        let base = Seen { hero_button: true, hole, board: vec![], tokens: vec![] };
        // The button calls and the big blind checks: the flop, which the service must show.
        let mut seen = Seen { tokens: parse_slumbot("ck/").unwrap(), ..base.clone() };
        assert!(rebuild(&Game::SLUMBOT, &seen).unwrap_err().contains("board"));
        seen.board = cards("2c3c4c").unwrap();
        assert!(rebuild(&Game::SLUMBOT, &seen).is_ok());
        // A round mark the engine did not reach.
        let early = Seen { tokens: parse_slumbot("c/").unwrap(), ..base.clone() };
        assert!(rebuild(&Game::SLUMBOT, &early).unwrap_err().contains("ended round"));
        // A card dealt twice.
        let twice = Seen { board: cards("As5c6c").unwrap(), tokens: parse_slumbot("ck/").unwrap(), ..base };
        assert!(rebuild(&Game::SLUMBOT, &twice).unwrap_err().contains("twice"));
    }

    /// Hands played in the engine with random legal actions, written as a
    /// service writes them and rebuilt at every one of the hero's decisions,
    /// rebuild to the same state as far as the hero can see it.
    #[test]
    fn rebuilt_hands_are_the_hands_played() {
        let mut rng = PythonRandom::new(7);
        let mut decisions = 0;
        for deal in 0..400u64 {
            let deck = deck_for(11, deal);
            let hero_button = deal % 2 == 0;
            let button = if hero_button { HERO } else { VILLAIN };
            let game = Game::SLUMBOT;
            let mut state = start_hand(game.config(), &[Some(game.stack), Some(game.stack)], button, &deck).unwrap();
            while !state.is_over() {
                if state.to_act == Some(HERO) {
                    let mut tokens = tokens_of(&state);
                    // A service marks the end of the round just played.
                    if state.actions.last().is_some_and(|a| (a.street as usize) < state.street as usize) {
                        tokens.push(Token::EndRound);
                    }
                    let seen =
                        Seen { hero_button, hole: state.hole_cards[HERO].unwrap(), board: state.board.clone(), tokens };
                    let rebuilt = rebuild(&game, &seen).unwrap();
                    assert_eq!(rebuilt.to_act, Some(HERO));
                    assert_eq!(rebuilt.board, state.board);
                    assert_eq!(rebuilt.stacks, state.stacks);
                    assert_eq!(rebuilt.street_bets, state.street_bets);
                    assert_eq!(rebuilt.actions, state.actions);
                    assert_eq!(legal_actions(&rebuilt).unwrap(), legal_actions(&state).unwrap());
                    decisions += 1;
                }
                let legal = legal_actions(&state).unwrap();
                let options = legal.options();
                let mut action = options[(rng.random() * options.len() as f64) as usize];
                if let (Some(kind), true) = (legal.raise_kind, rng.random() < 0.3) {
                    let to = legal.min_to + ((legal.max_to - legal.min_to) as f64 * rng.random() * 0.2) as i64;
                    action = Action { kind, amount: Some(to) };
                }
                state = apply(&state, action).unwrap();
            }
        }
        assert!(decisions > 500, "{decisions} decisions");
    }

    #[test]
    fn intervals_and_summaries() {
        let i = Interval::of(&[1.0, -1.0, 1.0, -1.0]);
        assert_eq!(i.mean, 0.0);
        assert!(i.low < 0.0 && i.high > 0.0);
        let record = |hand, hero_button, winnings, baseline| Record {
            hand,
            hero_button,
            winnings,
            baseline: Some(baseline),
            aivat: None,
            decisions: 2,
            stats: Some(BTreeMap::from([("decisions".to_string(), 2), ("trained".to_string(), 1)])),
            service: json!({}),
        };
        let records = vec![record(0, false, 1.0, 0.5), record(1, true, -0.5, -0.5)];
        let s = summary(&records);
        assert_eq!(s["winnings"]["bb_per_100"], 25.0);
        assert_eq!(s["less_baseline"]["bb_per_100"], 25.0);
        assert_eq!(s["in_the_big_blind"]["hands"], 1);
        assert_eq!(s["decisions"], 4);
        assert!(s.get("aivat").is_none());
        assert_eq!(s["policy"]["decisions"], 4);
        assert_eq!(s["policy"]["trained_share"], 0.5);
        assert_eq!(s["policy"]["hands"], 2);
        for r in &records {
            assert_eq!(&Record::from_json(&r.to_json()).unwrap(), r);
        }
    }
}
