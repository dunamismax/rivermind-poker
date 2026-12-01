# LBR: 9max-o1-s0-lbr

Local best response at 9 seats against the serving bundle `artifacts/models/9max-o1-s0/bundle` (30,000,000 iterations), 100,000 deals (900,000 hands) at 100 big blinds, seed 0.

**LBR wins +50.68 bb/100 (+48.46 to +52.90) more than the policy in its seat, +506.8 mbb a hand.** That is a lower bound on how much one player could gain by changing its strategy at a table of these copies of the policy. Its plain winnings were +50.78 bb/100 (+47.00 to +54.55); LBR played its own decisions in 16.1% of hands.

| LBR's seat | bb/100 more than the policy |
| --- | --- |
| BTN | +50.62 |
| SB | +57.06 |
| BB | +139.57 |
| UTG | +36.37 |
| UTG+1 | +23.76 |
| UTG+2 | +36.23 |
| LJ | +33.35 |
| HJ | +35.89 |
| CO | +43.25 |

Showdowns: 23.0% of hands. The policy's decisions from trained info sets: 99.7%.

## Method

- **name:** local best response from heads-up (after Lisý and Bowling, 2017)
- **deviator:** LBR sits in one seat and the policy in every other; LBR plays the policy's own strategy until every opponent but one has folded, then the local best response against that opponent
- **ranges:** one per opponent, kept from its own actions since the deal, without the cards the other opponents hold
- **value:** LBR's winnings less those of the same seat when the policy plays the same hand with the same draws in every seat; that hand is played only when LBR took over, since otherwise it is the same hand
- **why paired:** the policy against copies of itself wins nothing on average over the seats of a deal, so the paired value estimates the same gain with less variance; the plain winnings are reported beside it
- **raises:** 1/2, 1, all-in
- **raise unit:** fractions of the called pot
- **equity:** exact on the flop, turn and river; 1000 random boards before the flop
- **assumes:** the hand is checked or called to the showdown after LBR's action; the policy's folds to each raise are read from its strategy
- **raise equity:** a raise is valued by LBR's equity against the part of the range that does not fold to it, not the whole range
- **known advantage:** LBR reads the policy's node after the policy's own random mapping of off-tree sizes, not only its probabilities
- **known gaps:** LBR never deviates while two or more opponents are in, and a decision the policy hands to RiverMind Easy (nine seats) leaves that opponent's range as it was

## LBR's actions

| Street and action | Count |
| --- | --- |
| flop all in | 9,907 |
| flop call | 2,948 |
| flop check | 9,651 |
| flop fold | 4,818 |
| flop raise | 72,071 |
| preflop all in | 2,983 |
| preflop call | 6,644 |
| preflop check | 1,381 |
| preflop fold | 13,095 |
| preflop raise | 64,543 |
| river all in | 5,470 |
| river call | 1,366 |
| river check | 8,719 |
| river fold | 4,336 |
| river raise | 11,951 |
| turn all in | 5,674 |
| turn call | 2,683 |
| turn check | 13,943 |
| turn fold | 5,603 |
| turn raise | 26,650 |

## Reproduce

```sh
uv run --locked rivermind-poker blueprint lbr artifacts/models/9max-o1-s0/bundle --name 9max-o1-s0-lbr --out docs/evaluations --deals 100000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1
```

Software: commit `f4e9c08875f2acf5fe4e9e62581419e0616340cf`, Python 3.12.15, NumPy 2.5.5. Engine source `20a4dc21165b`.
