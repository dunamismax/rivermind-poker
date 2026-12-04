# LBR: hu-m2-s0-1500m-lbr

Local best response against the serving bundle `artifacts/models/hu-m2-s0-1500m/bundle` (1,500,032,000 iterations), 20,000 deals (40,000 hands) at 100 big blinds, seed 0.

**LBR wins +111.76 bb/100 (+92.90 to +130.63), +1117.6 mbb a hand.** That is a lower bound on how much a best response would win: the policy is at least this exploitable.

| | bb/100 |
| --- | --- |
| LBR on the button | +96.09 |
| LBR in the big blind | +127.43 |

Showdowns: 8.6% of hands. The policy's decisions from trained info sets: 100.0%.

## Method

- **name:** local best response (Lisý and Bowling, 2017)
- **raises:** 1/2, 1, all-in
- **raise unit:** fractions of the called pot, before the flop as after it
- **equity:** exact on the flop, turn and river; 1000 random boards before the flop
- **assumes:** the hand is checked or called to the showdown after LBR's action; the policy's folds to each raise are read from its strategy
- **raise equity:** a raise is valued by LBR's equity against the part of the range that does not fold to it, not the whole range
- **range:** even over the pairs LBR's cards and the board leave, times the policy's probability of each action it took
- **known advantage:** LBR reads the policy's node after the policy's own random mapping of off-tree sizes, not only its probabilities

## LBR's actions

| Street and action | Count |
| --- | --- |
| flop all in | 1,340 |
| flop call | 706 |
| flop check | 2,865 |
| flop fold | 972 |
| flop raise | 14,649 |
| preflop all in | 1,331 |
| preflop call | 235 |
| preflop fold | 1,019 |
| preflop raise | 42,766 |
| river all in | 637 |
| river call | 278 |
| river check | 2,383 |
| river fold | 1,026 |
| river raise | 2,043 |
| turn all in | 595 |
| turn call | 490 |
| turn check | 4,271 |
| turn fold | 1,031 |
| turn raise | 4,340 |

## Reproduce

```sh
crates/target/release/blueprint lbr artifacts/models/hu-m2-s0-1500m/bundle --name hu-m2-s0-1500m-lbr --out docs/evaluations --deals 20000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1
```

Software: commit `3eea6214a9f3b188cd3de048b452af26e691a9ec` (dirty), rivermind-core 0.1.0. Engine source `1ad0077937a1`.
