# LBR: hu-m1-s0-1024m-lbr

Local best response against the serving bundle `artifacts/models/hu-m1-s0-1024m/bundle` (1,024,000,000 iterations), 200,000 deals (400,000 hands) at 100 big blinds, seed 0.

**LBR wins +126.52 bb/100 (+120.41 to +132.63), +1265.2 mbb a hand.** That is a lower bound on how much a best response would win: the policy is at least this exploitable.

| | bb/100 |
| --- | --- |
| LBR on the button | +101.47 |
| LBR in the big blind | +151.57 |

Showdowns: 9.0% of hands. The policy's decisions from trained info sets: 100.0%.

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
| flop all in | 13,448 |
| flop call | 6,650 |
| flop check | 31,961 |
| flop fold | 9,654 |
| flop raise | 156,077 |
| preflop all in | 16,489 |
| preflop call | 288 |
| preflop fold | 7,893 |
| preflop raise | 420,924 |
| river all in | 8,863 |
| river call | 2,826 |
| river check | 23,912 |
| river fold | 9,643 |
| river raise | 22,061 |
| turn all in | 7,219 |
| turn call | 5,075 |
| turn check | 45,473 |
| turn fold | 10,859 |
| turn raise | 46,931 |

## Reproduce

```sh
uv run --locked rivermind-poker blueprint lbr artifacts/models/hu-m1-s0-1024m/bundle --name hu-m1-s0-1024m-lbr --out docs/evaluations --deals 200000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1
```

Software: commit `8571c364351152f4f4ab83240d4cda733cbb7c4c`, Python 3.12.15, NumPy 2.5.5. Engine source `20a4dc21165b`.
