# LBR: 6max-s2-s0-6000m-lbr

Local best response at 6 seats against the serving bundle `artifacts/models/6max-s2-s0-6000m/bundle` (6,000,000,000 iterations), 100,000 deals (600,000 hands) at 100 big blinds, seed 0.

**LBR wins +67.16 bb/100 (+63.99 to +70.33) more than the policy in its seat, +671.6 mbb a hand.** That is a lower bound on how much one player could gain by changing its strategy at a table of these copies of the policy. Its plain winnings were +68.22 bb/100 (+65.04 to +71.39); LBR played its own decisions in 25.6% of hands.

| LBR's seat | bb/100 more than the policy |
| --- | --- |
| BTN | +50.52 |
| SB | +67.30 |
| BB | +171.61 |
| UTG | +33.52 |
| HJ | +35.68 |
| CO | +44.34 |

Showdowns: 15.2% of hands. The policy's decisions from trained info sets: 99.9%.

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
| flop all in | 8,145 |
| flop call | 3,104 |
| flop check | 11,986 |
| flop fold | 6,425 |
| flop raise | 76,453 |
| preflop all in | 2,452 |
| preflop call | 4,857 |
| preflop check | 2,808 |
| preflop fold | 4,789 |
| preflop raise | 102,904 |
| river all in | 4,512 |
| river call | 1,091 |
| river check | 9,414 |
| river fold | 4,350 |
| river raise | 10,265 |
| turn all in | 4,565 |
| turn call | 2,121 |
| turn check | 15,264 |
| turn fold | 5,070 |
| turn raise | 24,184 |

## Reproduce

```sh
crates/target/release/blueprint lbr artifacts/models/6max-s2-s0-6000m/bundle --name 6max-s2-s0-6000m-lbr --out docs/evaluations --deals 100000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1
```

Software: commit `1dad0daf799e18840f8cfe295cb490ebe4b6b890` (dirty), rivermind-core 0.1.0. Engine source `1ad0077937a1`.
