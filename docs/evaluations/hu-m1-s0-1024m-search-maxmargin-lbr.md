# LBR: hu-m1-s0-1024m-search-maxmargin-lbr

Local best response against the serving bundle `artifacts/models/hu-m1-s0-1024m/bundle` (1,024,000,000 iterations) searching its river in real time with the Maxmargin safety gadget, 20,000 deals (40,000 hands) at 100 big blinds, seed 0.

**LBR wins +91.93 bb/100 (+72.98 to +110.89), +919.3 mbb a hand.** That is a lower bound on how much a best response would win: the policy is at least this exploitable.

| | bb/100 |
| --- | --- |
| LBR on the button | +49.94 |
| LBR in the big blind | +133.92 |

Showdowns: 9.2% of hands. The policy's decisions from trained info sets: 100.0%.

## Method

- **name:** local best response (Lisý and Bowling, 2017)
- **raises:** 1/2, 1, all-in
- **raise unit:** fractions of the called pot, before the flop as after it
- **equity:** exact on the flop, turn and river; 1000 random boards before the flop
- **assumes:** the hand is checked or called to the showdown after LBR's action; the policy's folds to each raise are read from its strategy
- **raise equity:** a raise is valued by LBR's equity against the part of the range that does not fold to it, not the whole range
- **range:** even over the pairs LBR's cards and the board leave, times the policy's probability of each action it took
- **known advantage:** LBR reads the policy's node after the policy's own random mapping of off-tree sizes, not only its probabilities
- **search model:** at a searched decision LBR reads every pair's probabilities from the bot's solve of it, the solve the bot plays from (a second solve of the same inputs, without the bot's own earlier actions held for its real hand, where it had acted on that street), and probes each of its raises with a solve of the bot's decision after it; elsewhere it reads the blueprint as for a bundle. After a searched turn the river's ranges are the ones the bot carries from its own turn solve

## LBR's actions

| Street and action | Count |
| --- | --- |
| flop all in | 1,364 |
| flop call | 612 |
| flop check | 3,131 |
| flop fold | 987 |
| flop raise | 15,494 |
| preflop all in | 1,630 |
| preflop call | 37 |
| preflop fold | 795 |
| preflop raise | 42,122 |
| river all in | 606 |
| river call | 516 |
| river check | 2,681 |
| river fold | 1,591 |
| river raise | 1,604 |
| turn all in | 696 |
| turn call | 484 |
| turn check | 4,459 |
| turn fold | 1,023 |
| turn raise | 4,689 |

## Reproduce

```sh
crates/target/release/blueprint lbr artifacts/models/hu-m1-s0-1024m/bundle --name hu-m1-s0-1024m-search-maxmargin-lbr --out docs/evaluations --deals 20000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1 --level search-maxmargin
```

Software: commit `b88a83615e079183896bbebb313771ae974caefa`, rivermind-core 0.1.0. Engine source `126e586b21a3`.
