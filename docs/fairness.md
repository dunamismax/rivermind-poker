# Fair dealing: the shuffle, proved (P7.9)

RiverMind promises that every live hand is dealt from a full, fair shuffle (D-8). This document shows it rather than asserting it: it gives the exact odds of the deals players notice, the statistical tests the live dealer passes, the audit of every hand the site has stored, and the guard that keeps a seeded dealer away from live tables. [`/fairness`](https://rivermindpoker.com/fairness) quotes the main figures in plain words.

It began with a playtest ([notes](playtest-2026-12-02.md)): a player saw four aces twice in a session and asked whether the shuffle was broken.

## How a hand is dealt

- A live table deals from `cryptoDealer` (`web/src/lib/server/table/runner.ts`), whose draws are `crypto.randomInt` from Node: the operating system's cryptographic generator, sampled by rejection, so every number below a bound is equally likely.
- Each hand, `Table.startHand` calls `engine.startHand`, which shuffles all 52 cards with Fisher–Yates from the end (`shuffle`, `web/src/lib/server/engine/random.ts`): 51 draws, `below(i + 1)` for `i` from 51 down to 1. Every one of the 52! orders is equally likely.
- Cards come off the deck in order. With `n` players dealt in, player `i` (counting from the left of the button) holds places `i` and `n + i`, the burns are `2n`, `2n + 4` and `2n + 6`, the flop `2n + 1` to `2n + 3`, the turn `2n + 5` and the river `2n + 7` (`engine/state.ts`).

## Exact odds

Computed by counting, never by simulation, with exact fractions (`web/src/lib/server/fairness/odds.ts`). `node scripts/fairness.ts odds` (from `web/`) writes them to `web/src/lib/fairness-odds.json`, which the page and the tests read; it takes about half a minute.

### One player's seven cards

Every one of the C(52, 7) = 133,784,560 sets of seven cards is evaluated. The counts are the published ones.

| Category | Hands of seven cards | Chance | One in |
| --- | ---: | ---: | ---: |
| Straight flush (royal flush included) | 41,584 | 0.000311 | 3,217.2 |
| Four of a kind | 224,848 | 0.001681 | 595.0 |
| Full house | 3,473,184 | 0.025961 | 38.5 |
| Flush | 4,047,644 | 0.030255 | 33.1 |
| Straight | 6,180,020 | 0.046194 | 21.6 |
| Three of a kind | 6,461,620 | 0.048299 | 20.7 |
| Two pair | 31,433,400 | 0.234955 | 4.3 |
| Pair | 58,627,800 | 0.438225 | 2.3 |
| High card | 23,294,460 | 0.174119 | 5.7 |

A table of `n` players shows each category `n` times as often on average: at nine seats, with every hand run out, 9 × 224,848 / 133,784,560 = one four of a kind per 66 hands. The chance that *anyone* shows it is a little lower, because the players share a board.

### Pocket pairs

One player is dealt a given pocket pair, such as aces, in 6 of the C(52, 2) = 1,326 two-card hands: **1 in 221**. Any pocket pair: 78 of 1,326, **1 in 17**.

For anyone at a table, by inclusion and exclusion over the players: if `W_j` is the number of ways `j` given players can all hold one, the chance is Σ (−1)^(j+1) C(n, j) W_j / D_j, with `D_j` the ways to deal `j` two-card hands. One rank's pairs have the exponential generating function 1 + 6x + 3x² over labelled players (nobody; one player, 6 ways; two players, 6 ordered ways), so `W_j` is j! times the x^j coefficient of that polynomial (aces) or of its 13th power (any pair).

### Four of a kind with every hand run out

Of the C(52, 4) = 270,725 equally likely sets of places the four cards of one rank take in a deal, someone at a table of `n` shows four of a kind of that rank when all four are on the board (5 sets), three are on the board and the fourth is someone's hole card (10 × 2n), or two are on the board and the other two are one player's hole cards (10 × n): **(5 + 30n) / 270,725**. For one player alone that is 35 / 270,725, the seven-card count of four of a kind divided by 13, as it must be.

Ranks can complete together (a board A-A-A-K-K with one player's ace and another's two kings), so four of a kind of *any* rank is counted directly: for every board, by its ranks, the outstanding cards of each rank the board holds two or more of are placed in every way among the 47 unseen places, 2n of them hole cards in pairs. For one player this gives 224,848 / 133,784,560, the seven-card count again.

| Players | Anyone dealt AA | Anyone dealt a pocket pair | Anyone shows four aces | Anyone shows four of a kind |
| ---: | ---: | ---: | ---: | ---: |
| 2 | 1 in 110.5 | 1 in 8.8 | 1 in 4,165.0 | 1 in 320.4 |
| 3 | 1 in 73.7 | 1 in 6.0 | 1 in 2,849.7 | 1 in 219.2 |
| 4 | 1 in 55.3 | 1 in 4.6 | 1 in 2,165.8 | 1 in 166.6 |
| 5 | 1 in 44.3 | 1 in 3.8 | 1 in 1,746.6 | 1 in 134.4 |
| 6 | 1 in 36.9 | 1 in 3.3 | 1 in 1,463.4 | 1 in 112.6 |
| 7 | 1 in 31.6 | 1 in 2.9 | 1 in 1,259.2 | 1 in 96.9 |
| 8 | 1 in 27.7 | 1 in 2.6 | 1 in 1,105.0 | 1 in 85.0 |
| 9 | 1 in 24.6 | 1 in 2.4 | 1 in 984.5 | 1 in 75.8 |

The "anyone" columns are exact for pocket pairs and four of a kind, the events players notice. For the other categories this document gives the exact one-player chance and the exact average per table above: an exact "anyone" chance for, say, a flush means counting the ways to deal disjoint hole cards that avoid it on every board, a matching count that buys nothing a reader needs.

So the playtester's two hands of four aces: at a full table, with every hand run out, someone holds four aces about once in 985 hands, and four of a kind of some rank once in 76. Players see only the hands shown, so fewer. The audit below counts how often it really happened in his session, and across every stored hand.

## The live dealer tested

`web/src/lib/server/fairness/dealer.ts` deals hands through the real path, `Table.startHand` from the generator under test at full tables of 9, 6 and 2 seats in turn (a new table every 500 hands), plays each out with checks and folds, and counts the deck each hand used. Three chi-square tests:

- **Positions.** Where each card lands: a 52 × 52 table, expected `H / 52` in every cell after `H` hands. Each hand adds one random permutation matrix, whose cells are not independent: their covariance is C ⊗ C / 51 with C = I − J / 52, a projection of rank 51² scaled by 1/51. So Pearson's statistic Σ (O − E)² / E follows 52/51 times a chi-square with 51² = 2,601 degrees of freedom, and the test scales it by 51/52 (its mean, 2,652 unscaled, checks this).
- **Pairs.** One ordered pair of neighbouring cards per hand, at a place that moves by one each hand, so the pairs are independent draws from the 52 × 51 = 2,652 ordered pairs: 2,651 degrees of freedom.
- **Categories.** The first dealt player's seven cards with every card run out (one player per hand, so the hands are independent), against the exact odds above: eight degrees of freedom.

A test fails below a p-value of 10⁻⁶. To show the tests have power, two generators wrong on purpose run through the same path: **off by one** (`below(bound)` draws below `bound − 1`, so Fisher–Yates never leaves a card where it is: Sattolo's algorithm, which deals only cyclic orders), and **modulo byte** (a random byte reduced modulo the bound, so low numbers come up more often).

`web/src/lib/server/fairness/fairness.spec.ts` runs 30,000 hands of each in Vitest: the live dealer passes all three tests, and both biased generators fail the positions test below 10⁻¹². The long runs are by hand, from `web/`:

```sh
nice -n 19 node scripts/fairness.ts dealer --hands 5000000
nice -n 19 node scripts/fairness.ts dealer --generator off-by-one --hands 1000000
nice -n 19 node scripts/fairness.ts dealer --generator modulo-byte --hands 1000000
```

Results (2026-12-02, at `web/` on this Mac, the live dealer twice):

| Generator | Hands | Positions (2,601 df) | Pairs (2,651 df) | Categories (8 df) |
| --- | ---: | --- | --- | --- |
| `cryptoDealer` (live), run 1 | 5,000,000 | 2,629.6, p = 0.343 | 2,839.5, p = 0.0056 | 4.4, p = 0.816 |
| `cryptoDealer` (live), run 2 | 5,000,000 | 2,529.6, p = 0.839 | 2,738.0, p = 0.117 | 5.6, p = 0.696 |
| off by one | 1,000,000 | 1,002,528.5, **p ≈ 0 (fails)** | 2,736.3, p = 0.12 | 5.0, p = 0.76 |
| modulo byte | 1,000,000 | 88,542.4, **p ≈ 0 (fails)** | 2,665.0, p = 0.42 | 30.5, p = 0.00017 |

The live dealer passes every test both times; run 1's pairs p-value of 0.0056 is the kind of value one test in a couple of hundred gives by chance, and run 2 did not repeat it. Both biased generators fail the positions test by a vast margin (the off-by-one generator never leaves a card in place; the modulo bias favours low draws). Neither bias shows in the neighbouring pairs or, at a million hands, in the categories, which is why positions is the test that guards the shuffle and the others guard what players see. Each run of 5,000,000 hands took three to four minutes.

## Stored deals audited

Every finished hand stores its history, deck order included (`hand_histories`, P4.6). On ubuntu-vm, `build/fairness.js audit` (the same script, bundled into each release) reads every stored deck in one read-only transaction and runs the three tests on them, then counts how often anyone would have shown four of a kind, and four aces, with every card run out, against the exact chance for each hand's number of players (a Poisson tail, since the hands are independent and the events rare). It prints counts and p-values only, never a hand, a card or a player (Q-6, Q-18); `--player`, `--from` and `--to` narrow it to one guest's hands or a time window, again printing only counts.

```sh
set -a; . /etc/web-apps/rivermind_poker/web.env; set +a
/opt/node-26/bin/node /srv/rivermindpoker.com/current/build/fairness.js audit
```

Results (2026-12-02, release `20261202T200525Z-399bc1f62877`):

| Hands | Positions | Pairs | Categories | Four of a kind, anyone | Four aces, anyone |
| --- | --- | --- | --- | --- | --- |
| All 6,393 stored (2 to 9 players; 4,641 heads-up, 530 at nine) | 2,489.9 on 2,601 df, p = 0.94 | 2,711.2 on 2,651, p = 0.20 | 9.0 on 7, p = 0.25 | 26 seen, 29.84 expected, p = 0.78 | 5 seen, 2.30 expected, p = 0.083 |
| The playtester's 139 (2026-12-02, 138 at nine seats) | 2,590.7, p = 0.55 | 2,627.5, p = 0.62 | 2.2 on 5, p = 0.82 | 6 seen, 1.82 expected, p = 0.011 | 2 seen, 0.14 expected, p = 0.0089 |

(The categories test merges the rarest categories until each expects five hands, hence fewer degrees of freedom.) The playtester's session really did run hot: with every hand run out, someone held four of a kind in 6 of his 139 hands where 1.8 were expected, and four aces in 2 where 0.14 were. His decks pass every test, and the site's 6,393 hands match the odds, so the shuffle is not the cause. A run like his is rare for one session (about 1 in 100), but the site has had about 1,600 guests play, and it is the run that gets noticed that gets reported.

That question deserved a direct answer, so the live dealer was also checked for exactly this event at nine seats (`--seats 9`; the dealer runs print the same four-of-a-kind lines as the audit). Over 2,000,000 hands four aces came up 2,150 times against 2,031.6 expected (p = 0.0047), so the count was repeated, independently, per rank: over 20,000,000 more nine-seat hands, four aces came 20,213 times against 20,315.8 expected (z = −0.72), the thirteen ranks fit (chi-square 16.3 on 13 degrees of freedom), and each rank's count on the board fits its exact hypergeometric chance (38.5 on 52). The first excess was chance.

## No seeded dealer outside tests

Seeded generators exist for tests, training and evaluation only (D-8). Since P7.9:

- `seededDealer` lives in `table/dealer.testing.ts` and `seededRandom` in `engine/random.testing.ts`. `fairness/guard.spec.ts` fails if any production module under `src/` or `server/` names either or imports any `*.testing.ts` file, and, after `pnpm build`, if the built server holds either.
- `cryptoDealer` is frozen and is `runnerOptions`'s default; the live runtime (`api/runtime.ts`) refuses to start with any other dealer.
- A restored hand keeps its stored deck (a restart never reshuffles a hand in progress), and the next hand draws a fresh shuffle from the table's dealer: the guard test checks both, counting the dealer's 51 draws.

## A deal anyone can verify (commit and reveal)

Every live hand is sealed when it is dealt, and each player can check afterwards that the cards they saw are the cards that were sealed, in the browser or with two standard tools.

**The commitment.** When `Table.startHand` deals a hand with salts (the live runner always passes them: `runnerOptions().dealSalts` is `cryptoSalts`), each of the deck's 52 places gets a secret salt of 16 bytes from `crypto.randomBytes`. Then (`web/src/lib/deal.ts`, `table/deal.ts`):

```text
leaf[k]    = SHA-256("rivermind-deal-v1:" + k + ":" + card[k] + ":" + salt[k])     k = 0 … 51, card as "As"
commitment = SHA-256(leaf[0] + ":" + leaf[1] + ":" + … + ":" + leaf[51])            hex digests
```

The commitment is in every seat's view of the hand from its first message to its last (`HandInfo.commitment`, protocol v2, optional), so it is fixed before anyone acts. The browser keeps the commitments it saw (`localStorage`, the newest 500).

**The opening.** A finished hand's history (`GET /api/hands/{id}`, `HandDetail.deal`) gives all 52 leaves and opens, with card and salt, only the places the viewer may see: their own hole cards, the board dealt and the hole cards shown at showdown (AGENTS.md section 11). A folded or mucked hand, the burns and an undealt runout stay sealed, and a sealed leaf reveals nothing: guessing its card means guessing a 128-bit salt. Checking a deal means three things: the leaves hash to the commitment; each opened card and salt hash to its leaf; and the opened cards are the cards the history shows. "Check the deal", under the replay on the hand's page and in the table's review, does all three with Web Crypto, and says whether this browser saw the same commitment at the deal. "Download the proof" saves the JSON, and `/fairness` gives the command that checks it with `jq` and `shasum` alone.

**Why this design.** One salted hash per place, under a single hash of all 52, is the simplest scheme that opens some cards and keeps the rest sealed: each place opens on its own, and anyone can recompute every hash with `shasum`. A Merkle tree would make a proof shorter (six hashes a card instead of 52 leaves, about 3 KB), which does not matter for one hand's page. Salting each place, rather than hashing the deck once, is what keeps unopened cards secret: without salts a leaf could be matched against the 52 possible cards.

**What it proves, and what it does not.** The commitment shows that the deck was fixed when the hand was dealt and never changed while it was played: no card could be swapped for another after anyone acted. It does not on its own show that the shuffle was random; the tests and the audit above show that. A scheme where players add their own randomness to the shuffle would show both, at the cost of trusting each client's part; it is not in 1.0.

**Stored and saved.** The salts are saved with a table's snapshot while its hand is in progress (`deal_salts`, read only when present), so a restart keeps the commitment, and go into the hand's stored record (`deal: {format: 1, salts}`). Hands dealt before P7.9, and the recorded test sessions, which deal without salts (`dealSalts: null`), have no proof and show none.
