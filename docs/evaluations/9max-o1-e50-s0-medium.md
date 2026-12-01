# Evaluation: 9max-o1-e50-s0-medium

Candidate: RiverMind Medium, which plays each hand as the model below with probability 0.5 and as RiverMind Easy (the heuristic) otherwise, drawn once a hand (`rivermind/bots/levels.py`). The nine-seat model `artifacts/bundles/9max-o1-e50-s0` (9max-o1, bundle, 30,000,000 deals of training): its early-seat table, its strategy rounded to multiples of 1/255, as the site serves it, on the six-seat serving bundle `artifacts/models/6max-s1-s0-3600m/bundle` (3,600,000,000 iterations, `strategy.u8` `32fdd163…`).
Game: no-limit Texas hold'em, 52-card deck, 9 seats, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played 9 times, the candidate once in every seat against 8 copies of the opponent, fresh stacks each hand.
Seed 0, 20,000 deals (180,000 hands) per matchup; evaluated at `977251f`.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +4.38 | +0.96 to +7.80 | +25.31 | -35.33 | 99.9% |
| calling_station | 100 | +1099.29 | +1058.03 to +1140.54 | +1048.89 | +2741.63 | 25.6% |
| random | 100 | +202.04 | +177.89 to +226.19 | +259.08 | +303.32 | 70.1% |
| min_bettor | 100 | +309.77 | +281.92 to +337.62 | +271.75 | +100.20 | 37.4% |
| shover | 100 | +331.19 | +294.76 to +367.62 | +393.75 | +234.14 | 43.8% |
| nine:artifacts/bundles/9max-o1-e50-s0 | 100 | +0.06 | -5.58 to +5.70 | +24.90 | -84.37 | 99.8% |
| heuristic | 40 | +3.98 | +2.09 to +5.87 | +24.01 | -30.53 | 99.9% |
| heuristic | 150 | +6.78 | +2.11 to +11.45 | +31.93 | -34.78 | 99.9% |
| calling_station | 40 | +503.44 | +485.06 to +521.82 | +468.27 | +1344.02 | 26.3% |
| calling_station | 150 | +1487.77 | +1429.42 to +1546.13 | +1421.64 | +3503.62 | 25.6% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

The candidate’s result in each seat, in big blinds per 100 hands:

| Opponent | Stacks (bb) | button | small blind | big blind | utg | utg+1 | utg+2 | lojack | hijack | cutoff |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +25.31 | -25.57 | -35.33 | +12.61 | +17.67 | +1.69 | +14.99 | +14.08 | +13.94 |
| calling_station | 100 | +1048.89 | +933.53 | +2741.63 | +730.72 | +960.32 | +964.84 | +648.75 | +822.59 | +1042.33 |
| random | 100 | +259.08 | +209.60 | +303.32 | +332.48 | +195.01 | +115.04 | +72.14 | +133.96 | +197.74 |
| min_bettor | 100 | +271.75 | +315.83 | +100.20 | +312.39 | +460.04 | +527.07 | +375.94 | +189.59 | +235.12 |
| shover | 100 | +393.75 | +278.11 | +234.14 | +275.19 | +464.88 | +393.88 | +302.50 | +254.00 | +384.25 |
| nine:artifacts/bundles/9max-o1-e50-s0 | 100 | +24.90 | -33.78 | -84.37 | +37.09 | +1.35 | -8.68 | +22.14 | +20.39 | +21.50 |
| heuristic | 40 | +24.01 | -28.96 | -30.53 | +16.24 | +11.07 | +4.27 | +8.99 | +15.01 | +15.70 |
| heuristic | 150 | +31.93 | -24.91 | -34.78 | +14.22 | +18.41 | +1.50 | +20.03 | +15.35 | +19.29 |
| calling_station | 40 | +468.27 | +374.31 | +1344.02 | +326.82 | +359.92 | +475.52 | +314.27 | +388.06 | +479.77 |
| calling_station | 150 | +1421.64 | +1277.65 | +3503.62 | +1007.69 | +1348.70 | +1338.63 | +905.00 | +1146.59 | +1440.45 |

Reproduce with:

```sh
uv run --locked rivermind-poker blueprint evaluate artifacts/bundles/9max-o1-e50-s0 --name 9max-o1-e50-s0-medium --out docs/evaluations --deals 20000 --seed 0 --against heuristic@100 --against calling_station@100 --against random@100 --against min_bettor@100 --against shover@100 --against nine:artifacts/bundles/9max-o1-e50-s0@100 --against heuristic@40 --against heuristic@150 --against calling_station@40 --against calling_station@150 --level medium
```
