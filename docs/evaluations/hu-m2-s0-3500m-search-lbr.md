# LBR: hu-m2-s0-3500m-search-lbr

Local best response against the serving bundle `artifacts/models/hu-m2-s0-3500m/bundle` (3,500,032,000 iterations) searching its river in real time, 20,000 deals (40,000 hands) at 100 big blinds, seed 0.

**LBR wins +69.01 bb/100 (+50.66 to +87.37), +690.1 mbb a hand.** That is a lower bound on how much a best response would win: the policy is at least this exploitable.

| | bb/100 |
| --- | --- |
| LBR on the button | +52.18 |
| LBR in the big blind | +85.85 |

Showdowns: 9.4% of hands. The policy's decisions from trained info sets: 100.0%.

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
| flop all in | 1,373 |
| flop call | 644 |
| flop check | 2,972 |
| flop fold | 865 |
| flop raise | 14,718 |
| preflop all in | 1,244 |
| preflop call | 271 |
| preflop fold | 1,081 |
| preflop raise | 42,739 |
| river all in | 434 |
| river call | 378 |
| river check | 2,658 |
| river fold | 1,457 |
| river raise | 1,800 |
| turn all in | 597 |
| turn call | 469 |
| turn check | 4,425 |
| turn fold | 969 |
| turn raise | 4,558 |

## Reproduce

```sh
crates/target/release/blueprint lbr artifacts/models/hu-m2-s0-3500m/bundle --name hu-m2-s0-3500m-search-lbr --out docs/evaluations --deals 20000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1 --level search
```

Software: commit `unknown`, rivermind-core 0.1.0. Engine source `1ad0077937a1`.
