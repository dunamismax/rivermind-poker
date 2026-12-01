//! Uncalled bets, side pots, split pots and odd chips (rules 9 and 11): a port
//! of `rivermind/engine/pots.py`.

/// One pot, as built by rule 9.2 and awarded by rule 11.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pot {
    pub amount: i64,
    pub eligible: Vec<usize>,
    pub winners: Vec<usize>,
    /// Chips each winner receives, in the same order as `winners`.
    pub shares: Vec<i64>,
}

/// Rule 9.1: the seat and amount of an uncalled excess, or `None`.
///
/// The excess is the largest contribution minus the next largest, counting
/// every player, folded or not.
pub fn uncalled_bet(contributions: &[i64]) -> Option<(usize, i64)> {
    let (mut top, mut second, mut top_seat) = (-1i64, -1i64, 0usize);
    for (seat, &amount) in contributions.iter().enumerate() {
        if amount > top {
            second = top;
            top = amount;
            top_seat = seat;
        } else if amount > second {
            second = amount;
        }
    }
    let second = second.max(0);
    (top > second).then_some((top_seat, top - second))
}

/// Rule 9.2: split contributions into a main pot and side pots.
///
/// `contributions` is indexed by seat with any uncalled bet already removed;
/// `live` lists the seats that have not folded. Each pot lists its eligible
/// seats in ascending order.
pub fn build_pots(contributions: &[i64], live: &[usize]) -> Vec<Pot> {
    let mut levels: Vec<i64> = live.iter().map(|&s| contributions[s]).collect();
    levels.sort_unstable();
    levels.dedup();
    let mut pots = Vec::new();
    let mut previous = 0;
    for (i, &level) in levels.iter().enumerate() {
        let last = i == levels.len() - 1;
        let mut amount = 0;
        for &paid in contributions {
            let above = paid - previous;
            if above > 0 {
                amount += if last { above } else { above.min(level - previous) };
            }
        }
        let mut eligible: Vec<usize> = live.iter().copied().filter(|&s| contributions[s] >= level).collect();
        eligible.sort_unstable();
        if amount != 0 {
            pots.push(Pot { amount, eligible, winners: Vec::new(), shares: Vec::new() });
        }
        previous = level;
    }
    pots
}

/// Rule 11.2: share a pot among winners, odd chips clockwise from the button.
///
/// Returns the winners in clockwise order from the seat left of the button and
/// each one's share.
pub fn split(amount: i64, winners: &[usize], button: usize, num_seats: usize) -> (Vec<usize>, Vec<i64>) {
    let mut ordered = winners.to_vec();
    ordered.sort_by_key(|&seat| (seat + 2 * num_seats - button - 1) % num_seats);
    let n = ordered.len() as i64;
    let (base, odd) = (amount.div_euclid(n), amount.rem_euclid(n));
    let shares = (0..n).map(|i| base + i64::from(i < odd)).collect();
    (ordered, shares)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_pots_and_odd_chips() {
        assert_eq!(uncalled_bet(&[100, 300, 0]), Some((1, 200)));
        assert_eq!(uncalled_bet(&[100, 100]), None);
        let pots = build_pots(&[50, 100, 100, 30], &[0, 1, 2]);
        assert_eq!(pots.iter().map(|p| p.amount).collect::<Vec<_>>(), vec![180, 100]);
        assert_eq!(pots[1].eligible, vec![1, 2]);
        assert_eq!(split(101, &[3, 1], 2, 4), (vec![3, 1], vec![51, 50]));
    }
}
