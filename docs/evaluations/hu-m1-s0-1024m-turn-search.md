# Turn and river search on `hu-m1-s0-1024m` against its blueprint (P5.8)

The first measurement of depth-limited search on the turn. The candidate plays the heads-up champion's served bundle, `hu-m1-s0-1024m`, to the turn, solves every turn decision to a depth limit (`crates/rivermind-core/src/turn.rs`) and re-solves every river decision as the [river search](hu-m1-s0-1024m-river-search.md) does; the opponent is the same bundle played as a blueprint alone. Both run in the Rust core. This is not a promotion.

## Result

| Seed | Deals | Turn searches | River searches | Result (bb/100) | 95% interval | Paired (bb/100) | 95% interval | Button | Big blind |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | 20,000 | 20,110 | 13,953 | +7.08 | −2.97 to +17.12 | **+0.58** | **−9.08 to +10.24** | +10.16 | +4.00 |

**Inconclusive.** Over these 20,000 deals, searching the turn as well as the river is not measurably better than the blueprint alone. River search alone was inconclusive on the same deals too (seed 0: +8.93, paired +2.43, −4.94 to +9.80) and became significant only over a further 40,000 (seed 1), so this run neither shows that the turn search helps nor that it hurts. What it does not show is a gain from the turn on top of the river's: the paired point estimate is below river search's on the same deals, and its interval is wider, because a hand now leaves the blueprint at its first turn decision rather than at its first river one, and fewer hands cancel against the control. No search fell back to the blueprint.

**Paired** is each deal's result less a control's: the same deal played again with the blueprint in the candidate's seat, on the same decks and generators (see the river report). The candidate plays its blueprint, drawing the same numbers, until its first turn decision.

## Method

- **Match.** As the river report: `rivermind.bots.match`'s duplicate format at 100 big blinds (blinds 50 and 100), Python's decks and seat seeds, a deal's value the candidate's mean over its two hands.
- **The turn subgame.** The turn from its real start: the real pot and stacks, bets of 1/2 and 1 of the pot, a raise of the called pot, then all-in only, and every real turn action at the size it was made. Ranges over the 1,128 hands the board leaves come from the blueprint's pre-turn play on the path its mapping walked, floored at 0.002. Folds are exact; an all-in deals out the river.
- **The depth limit.** Where the turn's betting closes with chips behind, each player chooses per hand, without seeing the other's choice, one of four continuations for the river: the blueprint, or the blueprint with its fold, check-or-call or bet-and-raise probabilities multiplied by 5 and renormalized (Brown, Sandholm and Amos, 2018). A leaf's value is the blueprint's river tree, entered at the start whose stack-to-pot ratio is closest, its sizes played at the leaf's chips, each hand's river bucket from the bundle.
- **Solve.** Discounted CFR (α 1.5, β 0, γ 2), 100 iterations, each valuing the leaves and all-ins on 3 of the 48 river cards in a fixed shuffled order, scaled to stay unbiased. The bot's earlier turn actions are held for its real hand; it plays the average strategy. On a checked turn this leaves a best response 7.7 chips a hand in the depth-limited game against a 1,000-chip pot (`time_a_turn_solve`).
- **The river.** River search as published (400 iterations of CFR+, the finer river sizes), its ranges still from the blueprint's mapping of every pre-river action, the bot's own searched turn actions included.
- **Time.** With ten matches' threads at `nice -n 19` on this Mac (4 performance and 6 efficiency cores) and other work running: a turn search took 2.10 s on average, 3.67 s at the 95th percentile and 14.2 s at most; a river search 0.89 s and 1.56 s. One turn search on a lightly loaded core takes about 0.75 s. The run took 5,472 s; river search alone took 1,209 s on the same deals.

## What may hold it back

These are the next things to measure, not findings:

- The river search does not know what the turn search did: it reads the bot's own turn range from the blueprint's mapping of its actions, not from the turn solve that chose them.
- The turn search has two bet sizes where the blueprint has three, and its leaves value the river by the blueprint's own coarser river (three bets, one raise), where the real river is then searched with four bets and two raises.
- 100 iterations with sampled rivers leave the turn's solution well short of converged (7.7 chips a hand, against under 5 for the river's 400).
- A paired match of the turn search against river search alone (`search-match --turn --control river`) measures what the turn adds directly, without the river's gain in both arms.

## Reproduce

From `crates/` at commit `4a80005` (the report records `c6be652`, whose later commits changed only `BUILD.md` and docs):

```sh
cargo build --release
nice -n 19 target/release/search-match ../artifacts/models/hu-m1-s0-1024m/bundle --turn --deals 20000 --seed 0 --threads 10 --out seed0.json
```

A match's numbers do not depend on the thread count. Raw result: [seed 0](hu-m1-s0-1024m-turn-search-seed0.json); its times depend on the machine and its load.
