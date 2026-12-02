# Turn search with carried ranges against river search alone, on `hu-m1-s0-1024m` (P5.8)

What searching the turn adds to searching the river. The candidate plays the heads-up champion's served bundle, `hu-m1-s0-1024m`, solves every turn decision to a depth limit as the [first turn report](hu-m1-s0-1024m-turn-search.md) did, and carries the turn solve's ranges for both players into the river search (`--carry both`, `TurnSolve::ranges_after`); the control is the same bundle searching its river alone, as the [river report](hu-m1-s0-1024m-river-search.md) and the gate's evaluation play it. The opponent in both arms is the bundle as a blueprint alone. Everything runs in the Rust core. This is not a promotion.

## Result

| Seed | Deals | Turn searches | River searches | Result (bb/100) | 95% interval | Paired against river search (bb/100) | 95% interval | Button | Big blind |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | 20,000 | 20,110 | 13,889 | +6.17 | −3.72 to +16.06 | **−2.76** | **−11.66 to +6.14** | +15.83 | −3.49 |

**Inconclusive, with no sign of a gain.** Over these 20,000 deals, searching the turn and carrying its ranges into the river is not measurably better than searching the river alone, and the point estimate is below it. Against the blueprint the candidate won +6.17 bb/100, where river search alone won +8.93 on the same deals (seed 0 of the river report) and the turn search without carried ranges +7.08 (the first turn report). Every river search after a searched turn started from the turn solve's ranges (13,889 carried); none fell back to the blueprint.

So the level put to the gate is river search alone (`blueprint evaluate --level search`), and turn search stays off at the tables until a change to it measures better than this.

**Paired** is each deal's result less the control's: the same deal played again with river search alone in the candidate's seat, on the same decks and generators. Both arms play the blueprint, drawing the same numbers, until the candidate's first turn decision, so a deal that never reaches a turn decision cancels exactly.

## Method

- **Match.** `search-match`'s duplicate format at 100 big blinds (blinds 50 and 100), the decks and seat seeds of the river report, a deal's value the candidate's mean over its two hands.
- **Turn search.** As the first turn report: the real turn from its start, bets of 1/2 and 1 of the pot (`search-turn`), every real turn action at its size; four continuations at the depth limit (the blueprint, and fold, call and raise biases of 5); discounted CFR, 100 iterations of 3 river cards each.
- **Carried ranges.** After a searched turn, the river search's ranges for both players are the turn solve's average strategy along the turn's real actions, from its ranges at the turn's start, floored at 0.002 (`--carry both`, the default since `73101e5`).
- **River search.** 400 iterations of CFR+ with the finer river sizes (`search-river`), in both arms.
- **Time.** Five threads at `nice -n 19` on this Mac beside a second match, an evaluation and other projects' tests (load average 600 to 780): a turn search took 2.75 s on average and 5.57 s at the 95th percentile, a river search 1.12 s and 2.23 s. The run took 17,426 s. These times say nothing about serving; [docs/bots.md](../bots.md#turn-search-p58) has ubuntu-vm's.

## Reproduce

From `crates/` at commit `73101e5`, whose binary played it (the report's `commit` reads `ed0c7aa…-dirty` because `search-match` reads the checkout when it finishes, and the checkout had moved on; nothing after `73101e5` changes what this match plays, as `bots-reference search` and `search-match` wrote the same bytes at each later search change):

```sh
cargo build --release
nice -n 19 target/release/search-match ../artifacts/models/hu-m1-s0-1024m/bundle --turn --carry both --control river --deals 20000 --seed 0 --threads 5 --out seed0.json
```

A match's numbers do not depend on the thread count. Raw result: [seed 0](hu-m1-s0-1024m-turn-carry-vs-river-seed0.json); its times depend on the machine and its load.
