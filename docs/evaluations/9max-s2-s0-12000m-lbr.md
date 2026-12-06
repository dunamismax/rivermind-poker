# LBR: 9max-s2-s0-12000m-lbr

Local best response at 9 seats against the serving bundle `artifacts/models/9max-s2-s0-12000m/bundle` (12,000,000,000 iterations), 100,000 deals (900,000 hands) at 100 big blinds, seed 0.

**LBR wins +47.37 bb/100 (+45.26 to +49.47) more than the policy in its seat, +473.7 mbb a hand.** That is a lower bound on how much one player could gain by changing its strategy at a table of these copies of the policy. Its plain winnings were +47.45 bb/100 (+45.04 to +49.87); LBR played its own decisions in 16.7% of hands.

| LBR's seat | bb/100 more than the policy |
| --- | --- |
| BTN | +46.47 |
| SB | +51.96 |
| BB | +166.21 |
| UTG | +18.40 |
| UTG+1 | +23.73 |
| UTG+2 | +27.99 |
| LJ | +25.30 |
| HJ | +27.47 |
| CO | +38.78 |

Showdowns: 19.4% of hands. The policy's decisions from trained info sets: 100.0%.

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
| flop all in | 8,390 |
| flop call | 3,674 |
| flop check | 13,154 |
| flop fold | 7,933 |
| flop raise | 76,036 |
| preflop all in | 1,668 |
| preflop call | 2,328 |
| preflop check | 6,357 |
| preflop fold | 4,613 |
| preflop raise | 83,330 |
| river all in | 4,748 |
| river call | 1,212 |
| river check | 8,277 |
| river fold | 5,100 |
| river raise | 10,950 |
| turn all in | 5,148 |
| turn call | 2,492 |
| turn check | 14,915 |
| turn fold | 5,966 |
| turn raise | 24,132 |

## Reproduce

```sh
crates/target/release/blueprint lbr artifacts/models/9max-s2-s0-12000m/bundle --name 9max-s2-s0-12000m-lbr --out docs/evaluations --deals 100000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1
```

Software: commit `d89e86cf98c8231ae85835ba11a7119109d46ea0` (dirty), rivermind-core 0.1.0. Engine source `1ad0077937a1`.
