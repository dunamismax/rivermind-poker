# LBR: 6max-s2-s0-6000m-mw-search-lbr

Local best response at 6 seats against the serving bundle `artifacts/models/6max-s2-s0-6000m/bundle` (6,000,000,000 iterations) searching multiway river and unequal-stack preflop subgames in real time, 5,000 deals (30,000 hands) at 100 big blinds, seed 0.

**LBR wins +58.95 bb/100 (+44.51 to +73.39) more than the policy in its seat, +589.5 mbb a hand.** That is a lower bound on how much one player could gain by changing its strategy at a table of these copies of the policy. Its plain winnings were +64.08 bb/100 (+49.06 to +79.11); LBR played its own decisions in 25.6% of hands.

| LBR's seat | bb/100 more than the policy |
| --- | --- |
| BTN | +14.56 |
| SB | +61.55 |
| BB | +148.74 |
| UTG | +35.81 |
| HJ | +51.15 |
| CO | +41.92 |

Showdowns: 14.1% of hands. The policy's decisions from trained info sets: 99.9%.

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
- **search model:** at a searched decision LBR reads every pair's probabilities from the bot's solve of it, the solve the bot plays from (a second solve of the same inputs, without the bot's own earlier actions held for its real hand, where it had acted on that street), and probes each of its raises with a solve of the bot's decision after it; elsewhere it reads the blueprint as for a bundle. After a searched turn the river's ranges are the ones the bot carries from its own turn solve

## LBR's actions

| Street and action | Count |
| --- | --- |
| flop all in | 365 |
| flop call | 176 |
| flop check | 605 |
| flop fold | 333 |
| flop raise | 3,766 |
| preflop all in | 114 |
| preflop call | 248 |
| preflop check | 143 |
| preflop fold | 235 |
| preflop raise | 5,128 |
| range emptied | 497 |
| river all in | 190 |
| river call | 80 |
| river check | 602 |
| river fold | 365 |
| river raise | 380 |
| turn all in | 221 |
| turn call | 129 |
| turn check | 761 |
| turn fold | 280 |
| turn raise | 1,183 |

## Reproduce

```sh
crates/target/release/blueprint lbr artifacts/models/6max-s2-s0-6000m/bundle --name 6max-s2-s0-6000m-mw-search-lbr --out docs/evaluations --deals 5000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1 --level multiway-search
```

Software: commit `4d67ce7f8da616d888f445cad523d36c78c96f35` (dirty), rivermind-core 0.1.0. Engine source `1ad0077937a1`.
