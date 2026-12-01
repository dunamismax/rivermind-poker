# LBR: hu-m1-s0-128m-lbr

Local best response against the serving bundle `artifacts/models/hu-m1-s0-128m/bundle` (128,000,000 iterations), 100,000 deals (200,000 hands) at 100 big blinds, seed 0.

**LBR wins +111.89 bb/100 (+103.25 to +120.53), +1118.9 mbb a hand.** That is a lower bound on how much a best response would win: the policy is at least this exploitable.

| | bb/100 |
| --- | --- |
| LBR on the button | +103.20 |
| LBR in the big blind | +120.58 |

Showdowns: 7.8% of hands. The policy's decisions from trained info sets: 100.0%.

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
| flop all in | 6,809 |
| flop call | 4,187 |
| flop check | 12,878 |
| flop fold | 6,968 |
| flop raise | 74,929 |
| preflop all in | 8,539 |
| preflop call | 274 |
| preflop fold | 4,023 |
| preflop raise | 207,270 |
| river all in | 2,915 |
| river call | 1,356 |
| river check | 10,148 |
| river fold | 4,866 |
| river raise | 7,032 |
| turn all in | 3,015 |
| turn call | 2,987 |
| turn check | 19,188 |
| turn fold | 6,581 |
| turn raise | 18,700 |

## Reproduce

```sh
uv run --locked rivermind-poker blueprint lbr artifacts/models/hu-m1-s0-128m/bundle --name hu-m1-s0-128m-lbr --out docs/evaluations --deals 100000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1
```

Software: commit `63cd75c6ce581c07cedca23e63302c79e650672f`, Python 3.12.15, NumPy 2.5.5. Engine source `20a4dc21165b`.
