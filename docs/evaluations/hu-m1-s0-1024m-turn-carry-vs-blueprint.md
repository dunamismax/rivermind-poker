# Carrying turn ranges into river search, on `hu-m1-s0-1024m` (P5.8)

What carrying the turn solve's ranges into the river search adds to searching the turn. Both arms play the heads-up champion's served bundle, `hu-m1-s0-1024m`, solving every turn decision to a depth limit as in the [first turn report](hu-m1-s0-1024m-turn-search.md) and solving every river decision afterward. The candidate carries both players' ranges from the turn solve's average strategy into the river search (`--carry both`, `TurnSolve::ranges_after`); the control takes the river's ranges from the blueprint's mapping as the first turn report did (`--control turn --control-carry blueprint`). Because both arms solve the exact same turn decisions with the same random draws, every hand without a river search cancels exactly. The opponent in both arms is the bundle as a blueprint alone. Everything runs in the Rust core. This is not a promotion.

## Result

| Seed | Deals | Turn searches | River searches | Result (bb/100) | 95% interval | Paired against uncarried turn search (bb/100) | 95% interval | Button | Big blind |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | 20,000 | 20,110 | 13,889 | +6.17 | −3.72 to +16.06 | **−0.91** | **−7.18 to +5.37** | +15.83 | −3.49 |

**Inconclusive, with no sign of a gain.** Over these 20,000 deals, carrying both players' ranges from the turn solve into the river search is statistically indistinguishable from taking the river's ranges from the blueprint's mapping (−0.91 bb/100, −7.18 to +5.37). The candidate's plain result (+6.17 bb/100, +15.83 button, −3.49 big blind) matches the [turn-vs-river report](hu-m1-s0-1024m-turn-carry-vs-river.md) to the hundredth of a big blind, as expected on the same seed and deals, and the control (+7.08 bb/100) matches the [first turn report](hu-m1-s0-1024m-turn-search.md). Every river search after a searched turn carried its ranges (13,889 of 13,889); none fell back to the blueprint.

## Method

- **Match.** `search-match`'s duplicate format at 100 big blinds (blinds 50 and 100), seed 0, a deal's value the candidate's mean over its two hands.
- **Turn search.** Identical in both arms: the real turn from its start, bets of 1/2 and 1 of the pot (`search-turn`), every real turn action at its size; four continuations at the depth limit (the blueprint, and fold, call and raise biases of 5); discounted CFR, 100 iterations of 3 river cards each.
- **River search.** 400 iterations of CFR+ with the finer river sizes (`search-river`), starting from `TurnSolve::ranges_after` (floored at 0.002) in the candidate and from `blueprint_ranges` in the control.
- **Time.** Five threads at `nice -n 19` on this Mac beside the other match, the gate evaluation and other work: 29,126.0 s total (both arms solve the turn), turn search 2.82 s mean / 6.11 s p95, river search 1.15 s mean / 2.40 s p95. These times say nothing about serving; [docs/bots.md](../bots.md#turn-search-p58) has ubuntu-vm's.

## Reproduce

From `crates/` at commit `0243a41`, whose binary played it (the JSON's `commit` reads `2452f1a…-dirty` because `search-match` reads the checkout when it finishes, and the checkout had moved on; nothing after `0243a41` changed what this match plays):

```sh
cargo build --release
nice -n 19 target/release/search-match ../artifacts/models/hu-m1-s0-1024m/bundle --turn --carry both --control turn --control-carry blueprint --deals 20000 --seed 0 --threads 5 --out seed0.json
```

A match's numbers do not depend on the thread count. Raw result: [seed 0](hu-m1-s0-1024m-turn-carry-vs-blueprint-seed0.json); its times depend on the machine and its load.
