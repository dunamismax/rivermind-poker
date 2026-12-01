# LBR: 9max-o1-e50-s0-lbr

Local best response at 9 seats against the serving bundle `artifacts/bundles/9max-o1-e50-s0` (30,000,000 iterations), 100,000 deals (900,000 hands) at 100 big blinds, seed 0.

**LBR wins +56.53 bb/100 (+54.31 to +58.76) more than the policy in its seat, +565.3 mbb a hand.** That is a lower bound on how much one player could gain by changing its strategy at a table of these copies of the policy. Its plain winnings were +56.32 bb/100 (+53.02 to +59.61); LBR played its own decisions in 16.9% of hands.

| LBR's seat | bb/100 more than the policy |
| --- | --- |
| BTN | +53.86 |
| SB | +58.33 |
| BB | +151.17 |
| UTG | +33.52 |
| UTG+1 | +47.79 |
| UTG+2 | +48.35 |
| LJ | +36.70 |
| HJ | +35.86 |
| CO | +43.23 |

Showdowns: 23.3% of hands. The policy's decisions from trained info sets: 99.8%.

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
| flop all in | 10,740 |
| flop call | 3,527 |
| flop check | 11,396 |
| flop fold | 5,789 |
| flop raise | 76,286 |
| preflop all in | 8,620 |
| preflop call | 6,418 |
| preflop check | 4,563 |
| preflop fold | 6,331 |
| preflop raise | 58,899 |
| river all in | 6,398 |
| river call | 1,506 |
| river check | 9,305 |
| river fold | 4,745 |
| river raise | 13,438 |
| turn all in | 6,475 |
| turn call | 3,053 |
| turn check | 15,325 |
| turn fold | 6,231 |
| turn raise | 28,453 |

## Reproduce

```sh
uv run --locked rivermind-poker blueprint lbr artifacts/bundles/9max-o1-e50-s0 --name 9max-o1-e50-s0-lbr --out docs/evaluations --deals 100000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1
```

Software: commit `977251f625101b2dbee94155b648125acec96f7d`, Python 3.12.15, NumPy 2.5.5. Engine source `20a4dc21165b`.
