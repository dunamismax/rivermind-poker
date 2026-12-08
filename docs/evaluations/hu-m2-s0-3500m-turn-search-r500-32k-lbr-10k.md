# LBR: hu-m2-s0-3500m-turn-search-r500-32k-lbr-10k

Local best response against the serving bundle `artifacts/models/hu-m2-s0-3500m/bundle` (3,500,032,000 iterations) searching its turn and river in real time, 10,000 deals (20,000 hands) at 100 big blinds, seed 0.

**LBR wins +21.13 bb/100 (-4.79 to +47.05), +211.3 mbb a hand.** That is a lower bound on how much a best response would win: the policy is at least this exploitable.

| | bb/100 |
| --- | --- |
| LBR on the button | +23.98 |
| LBR in the big blind | +18.28 |

Showdowns: 10.6% of hands. The policy's decisions from trained info sets: 100.0%.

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
| flop all in | 660 |
| flop call | 329 |
| flop check | 1,479 |
| flop fold | 432 |
| flop raise | 7,364 |
| preflop all in | 605 |
| preflop call | 142 |
| preflop fold | 547 |
| preflop raise | 21,415 |
| river all in | 207 |
| river call | 218 |
| river check | 1,533 |
| river fold | 776 |
| river raise | 981 |
| turn all in | 143 |
| turn call | 577 |
| turn check | 2,568 |
| turn fold | 677 |
| turn raise | 1,678 |

## Reproduce

```sh
crates/target/release/blueprint lbr artifacts/models/hu-m2-s0-3500m/bundle --name hu-m2-s0-3500m-turn-search-r500-32k-lbr-10k --out docs/evaluations --deals 10000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1 --level turn-search --value-net artifacts/pbs/hu-m2-net-r500-32k-256x4-wd2e4.json
```

Software: commit `005d50964d6f21a12ae5c4b3e12f5ffc4642cd76` (dirty), rivermind-core 0.1.0. Engine source `0a48dbdd4b22`.
