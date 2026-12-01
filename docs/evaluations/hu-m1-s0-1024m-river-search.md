# River search on `hu-m1-s0-1024m` against its blueprint (P5.8)

The first measurement of real-time search. The candidate plays the heads-up champion's served bundle, `hu-m1-s0-1024m`, to the river and re-solves every river decision (`crates/rivermind-core/src/search.rs`); the opponent is the same bundle played as a blueprint alone. Both run in the Rust core, whose blueprint policy plays decision for decision as Python's does (`policy-parity`). This is not a promotion: search is not yet reachable from Python's `blueprint evaluate` and the gate, and the turn and earlier streets still play the blueprint.

## Result

| Seed | Deals | Searches | Result (bb/100) | 95% interval | Paired (bb/100) | 95% interval | Button | Big blind |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | 20,000 | 14,283 | +8.93 | -1.01 to +18.87 | +2.43 | -4.94 to +9.80 | +11.28 | +6.58 |
| 1 | 40,000 | 28,433 | +13.29 | +6.63 to +19.94 | +10.68 | +5.59 to +15.78 | +21.41 | +5.16 |
| Both | 60,000 | 42,716 | **+11.84** | **+6.30 to +17.37** | **+7.93** | **+3.74 to +12.12** | | |

Search beats the blueprint it starts from. Seed 0 was run first and was inconclusive; seed 1 was then run at twice the size, and both are reported and pooled (weighted by deals, intervals combined as independent samples). No search fell back to the blueprint.

**Paired** is each deal's result less a control's: the same deal played again with the blueprint in the candidate's seat, on the same decks and the same generators. The blueprint against itself is worth exactly zero in expectation, and the searching bot plays its blueprint, drawing the same numbers, until its first river decision, so every hand without one cancels exactly (`search-match --candidate blueprint` gives exactly 0.00). The plain and paired results estimate the same thing; the paired one has the narrower interval.

## Method

- **Match.** `rivermind.bots.match`'s duplicate format: each deal one deck played twice with the seats swapped, 100 big blinds each (blinds 50 and 100), a deal's value the candidate's mean over its two hands, the interval over deals. The decks and the seat generators are Python's (`deck_for` and `_seed_int`, checked against Python in `search-match`'s tests).
- **The subgame.** The river from its real start: the real pot and stacks, the engine's rules, bet sizes of 1/3, 2/3, 1 and 3/2 of the pot, raises of 1/2 and 1 of the called pot, a re-raise of the pot, then all-in only, and every real river action at the size it was made.
- **Ranges.** Each player's weight for each of the 1,081 hands the board leaves is the product, over that player's pre-river actions on the path the blueprint's mapping walked, of the probability the bundle serves that hand's bucket there, floored at 0.002.
- **Solve.** CFR+ with alternating updates and linear averaging, 400 iterations, single precision, the bot's earlier river actions held for its real hand. It plays the average strategy for its hand. Without the safety gadget of Brown and Sandholm (2017).
- **Time.** On this Mac (Apple silicon, 4 performance and 6 efficiency cores) with ten matches' threads at `nice -n 19` and other work running: 0.79 to 0.84 s a search on average, 1.26 to 1.36 s at the 95th percentile, 3.7 to 7.5 s at most. One thread on an idle machine: 0.39 s on average, 0.59 s at the 95th percentile. The serving budget on ubuntu-vm is still to be measured.

## Reproduce

From `crates/` at commit `06fd03b` (seed 0 ran on the same code, built before the report recorded its commit):

```sh
cargo build --release
nice -n 19 target/release/search-match ../artifacts/models/hu-m1-s0-1024m/bundle --deals 20000 --seed 0 --threads 10 --out seed0.json
nice -n 19 target/release/search-match ../artifacts/models/hu-m1-s0-1024m/bundle --deals 40000 --seed 1 --threads 10 --out seed1.json
```

A match's numbers do not depend on the thread count. Raw results: [seed 0](hu-m1-s0-1024m-river-search-seed0.json), [seed 1](hu-m1-s0-1024m-river-search-seed1.json); the search times in them depend on the machine and its load.
