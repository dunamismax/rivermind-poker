# LBR: 6max-s1-s0-3600m-lbr

Local best response at 6 seats against the serving bundle `artifacts/models/6max-s1-s0-3600m/bundle` (3,600,000,000 iterations), 100,000 deals (600,000 hands) at 100 big blinds, seed 0.

**LBR wins +77.14 bb/100 (+73.92 to +80.35) more than the policy in its seat, +771.4 mbb a hand.** That is a lower bound on how much one player could gain by changing its strategy at a table of these copies of the policy. Its plain winnings were +77.83 bb/100 (+74.63 to +81.03); LBR played its own decisions in 26.3% of hands.

| LBR's seat | bb/100 more than the policy |
| --- | --- |
| BTN | +69.85 |
| SB | +72.06 |
| BB | +176.89 |
| UTG | +46.23 |
| HJ | +47.31 |
| CO | +50.49 |

Showdowns: 19.1% of hands. The policy's decisions from trained info sets: 99.9%.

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
| flop all in | 10,373 |
| flop call | 3,034 |
| flop check | 10,678 |
| flop fold | 5,425 |
| flop raise | 89,273 |
| preflop all in | 1,474 |
| preflop call | 5,508 |
| preflop check | 909 |
| preflop fold | 2,605 |
| preflop raise | 91,730 |
| river all in | 5,930 |
| river call | 1,461 |
| river check | 10,034 |
| river fold | 4,841 |
| river raise | 13,930 |
| turn all in | 6,122 |
| turn call | 2,958 |
| turn check | 16,479 |
| turn fold | 6,392 |
| turn raise | 31,439 |

## Reproduce

```sh
uv run --locked rivermind-poker blueprint lbr artifacts/models/6max-s1-s0-3600m/bundle --name 6max-s1-s0-3600m-lbr --out docs/evaluations --deals 100000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1
```

Software: commit `f4e9c08875f2acf5fe4e9e62581419e0616340cf`, Python 3.12.15, NumPy 2.5.5. Engine source `20a4dc21165b`.
