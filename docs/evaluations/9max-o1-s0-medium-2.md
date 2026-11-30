# Evaluation: 9max-o1-s0-medium-2

Candidate: RiverMind Medium, which plays each hand as the model below with probability 0.5 and as RiverMind Easy (the heuristic) otherwise, drawn once a hand (`rivermind/bots/levels.py`). The nine-seat model `artifacts/models/9max-o1-s0/bundle` (9max-o1, bundle, 30,000,000 deals of training): its early-seat table, its strategy rounded to multiples of 1/255, as the site serves it, on the six-seat serving bundle `artifacts/models/6max-s1-s0-3600m/bundle` (3,600,000,000 iterations, `strategy.u8` `32fdd163…`).
Game: no-limit Texas hold'em, 52-card deck, 9 seats, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played 9 times, the candidate once in every seat against 8 copies of the opponent, fresh stacks each hand.
Seed 0, 20,000 deals (180,000 hands) per matchup; evaluated at `5ab263e`.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | -0.78 | -4.37 to +2.80 | +25.31 | -35.33 | 99.9% |
| calling_station | 100 | +1125.80 | +1082.70 to +1168.91 | +1048.89 | +2741.63 | 25.9% |
| random | 100 | +227.82 | +201.98 to +253.66 | +259.08 | +303.32 | 69.9% |
| min_bettor | 100 | +331.55 | +301.41 to +361.70 | +271.75 | +100.20 | 37.6% |
| shover | 100 | +377.32 | +339.93 to +414.72 | +393.75 | +234.14 | 43.8% |
| nine:artifacts/models/9max-o1-s0/bundle | 100 | +7.36 | +0.40 to +14.33 | +32.66 | -74.39 | 99.7% |
| heuristic | 40 | +2.76 | +0.90 to +4.62 | +24.01 | -30.53 | 99.9% |
| heuristic | 150 | -0.66 | -5.62 to +4.30 | +31.93 | -34.78 | 99.9% |
| calling_station | 40 | +503.23 | +484.44 to +522.02 | +468.27 | +1344.02 | 26.5% |
| calling_station | 150 | +1530.68 | +1469.20 to +1592.17 | +1421.64 | +3503.62 | 25.9% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

The candidate’s result in each seat, in big blinds per 100 hands:

| Opponent | Stacks (bb) | button | small blind | big blind | utg | utg+1 | utg+2 | lojack | hijack | cutoff |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +25.31 | -25.57 | -35.33 | -2.41 | -0.38 | -11.65 | +14.99 | +14.08 | +13.94 |
| calling_station | 100 | +1048.89 | +933.53 | +2741.63 | +811.71 | +995.16 | +1087.64 | +648.75 | +822.59 | +1042.33 |
| random | 100 | +259.08 | +209.60 | +303.32 | +432.46 | +272.18 | +169.86 | +72.14 | +133.96 | +197.74 |
| min_bettor | 100 | +271.75 | +315.83 | +100.20 | +424.50 | +590.78 | +480.23 | +375.94 | +189.59 | +235.12 |
| shover | 100 | +393.75 | +278.11 | +234.14 | +430.67 | +583.38 | +535.12 | +302.50 | +254.00 | +384.25 |
| nine:artifacts/models/9max-o1-s0/bundle | 100 | +32.66 | -20.94 | -74.39 | +55.62 | +12.95 | -20.06 | +27.67 | +22.70 | +30.07 |
| heuristic | 40 | +24.01 | -28.96 | -30.53 | +11.09 | +7.72 | +1.81 | +8.99 | +15.01 | +15.70 |
| heuristic | 150 | +31.93 | -24.91 | -34.78 | -6.55 | -9.03 | -17.27 | +20.03 | +15.35 | +19.29 |
| calling_station | 40 | +468.27 | +374.31 | +1344.02 | +344.70 | +410.88 | +404.80 | +314.27 | +388.06 | +479.77 |
| calling_station | 150 | +1421.64 | +1277.65 | +3503.62 | +1130.97 | +1420.09 | +1530.14 | +905.00 | +1146.59 | +1440.45 |

Reproduce with:

```sh
uv run --locked rivermind-poker blueprint evaluate artifacts/models/9max-o1-s0/bundle --name 9max-o1-s0-medium-2 --out docs/evaluations --deals 20000 --seed 0 --against heuristic@100 --against calling_station@100 --against random@100 --against min_bettor@100 --against shover@100 --against nine:artifacts/models/9max-o1-s0/bundle@100 --against heuristic@40 --against heuristic@150 --against calling_station@40 --against calling_station@150 --level medium
```
