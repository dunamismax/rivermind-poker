# LBR: 9max-s2-s0-6000m-lbr

Local best response at 9 seats against the serving bundle `artifacts/models/9max-s2-s0-6000m/bundle` (6,000,000,000 iterations), 100,000 deals (900,000 hands) at 100 big blinds, seed 0.

**LBR wins +45.35 bb/100 (+43.28 to +47.41) more than the policy in its seat, +453.5 mbb a hand.** That is a lower bound on how much one player could gain by changing its strategy at a table of these copies of the policy. Its plain winnings were +45.09 bb/100 (+42.45 to +47.74); LBR played its own decisions in 16.5% of hands.

| LBR's seat | bb/100 more than the policy |
| --- | --- |
| BTN | +40.07 |
| SB | +50.47 |
| BB | +162.21 |
| UTG | +16.75 |
| UTG+1 | +22.84 |
| UTG+2 | +22.97 |
| LJ | +26.41 |
| HJ | +28.92 |
| CO | +37.45 |

Showdowns: 19.9% of hands. The policy's decisions from trained info sets: 100.0%.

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
| flop all in | 7,913 |
| flop call | 3,778 |
| flop check | 12,917 |
| flop fold | 8,475 |
| flop raise | 74,853 |
| preflop all in | 1,704 |
| preflop call | 2,577 |
| preflop check | 6,621 |
| preflop fold | 5,377 |
| preflop raise | 80,949 |
| river all in | 4,655 |
| river call | 1,169 |
| river check | 7,983 |
| river fold | 4,906 |
| river raise | 10,799 |
| turn all in | 4,992 |
| turn call | 2,526 |
| turn check | 14,517 |
| turn fold | 6,268 |
| turn raise | 23,602 |

## Reproduce

```sh
crates/target/release/blueprint lbr artifacts/models/9max-s2-s0-6000m/bundle --name 9max-s2-s0-6000m-lbr --out docs/evaluations --deals 100000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1
```

Software: commit `4d67ce7f8da616d888f445cad523d36c78c96f35` (dirty), rivermind-core 0.1.0. Engine source `1ad0077937a1`.
