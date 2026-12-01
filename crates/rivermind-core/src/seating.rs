//! Button and blind positions between hands (rules 4 and 5): a port of
//! `rivermind/engine/seating.py`.

/// Rule 5.2: the first player dealt in clockwise from the previous button seat.
pub fn next_button(previous: usize, dealt_in: &[bool]) -> usize {
    let n = dealt_in.len();
    assert!(dealt_in.iter().filter(|&&d| d).count() >= 2, "a hand needs at least two players dealt in");
    (1..=n).map(|step| (previous + step) % n).find(|&s| dealt_in[s]).expect("unreachable")
}

/// Players dealt in, clockwise from the player left of the button. The last
/// entry is the button. Cards are dealt in this order (rule 1.2).
pub fn deal_order(button: usize, dealt_in: &[bool]) -> Vec<usize> {
    let n = dealt_in.len();
    (1..=n).map(|step| (button + step) % n).filter(|&s| dealt_in[s]).collect()
}

/// The small-blind and big-blind seats for a hand (rules 3.1 and 4.1).
pub fn blind_seats(button: usize, dealt_in: &[bool]) -> (usize, usize) {
    assert!(dealt_in[button], "the button must be a player dealt in");
    let order = deal_order(button, dealt_in);
    assert!(order.len() >= 2, "a hand needs at least two players dealt in");
    if order.len() == 2 { (button, order[0]) } else { (order[0], order[1]) }
}
