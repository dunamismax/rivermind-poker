# Evaluation: 9max-o1-e50-s0

Candidate: the nine-seat model `artifacts/nine/9max-o1-e50-s0` (9max-o1, checkpoint, 30,000,000 deals of training): its early-seat table, its average strategy, on the six-seat serving bundle `artifacts/models/6max-s1-s0-3600m/bundle` (3,600,000,000 iterations, `strategy.u8` `32fdd163…`).
Game: no-limit Texas hold'em, 52-card deck, 9 seats, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played 9 times, the candidate once in every seat against 8 copies of the opponent, fresh stacks each hand.
Seed 0, 20,000 deals (180,000 hands) per matchup; evaluated at `a68e30e`.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +8.99 | +4.47 to +13.50 | +35.58 | -36.59 | 99.9% |
| calling_station | 100 | +1218.73 | +1174.44 to +1263.01 | +1048.89 | +2741.63 | 25.6% |
| random | 100 | +187.05 | +157.60 to +216.51 | +253.60 | +294.63 | 70.1% |
| min_bettor | 100 | +375.17 | +341.86 to +408.47 | +271.75 | +100.20 | 37.3% |
| shover | 100 | +351.48 | +309.01 to +393.96 | +393.75 | +234.14 | 43.7% |
| heuristic | 40 | +6.67 | +4.10 to +9.24 | +26.69 | -34.71 | 99.9% |
| calling_station | 40 | +564.44 | +545.04 to +583.83 | +468.27 | +1344.02 | 26.2% |
| heuristic | 150 | +15.94 | +9.88 to +22.00 | +48.98 | -28.32 | 99.9% |
| calling_station | 150 | +1647.12 | +1584.09 to +1710.14 | +1421.64 | +3503.62 | 25.6% |
| nine:artifacts/models/9max-o1-s0/checkpoint | 100 | +0.01 | -7.58 to +7.60 | +44.40 | -73.86 | 99.8% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

The candidate’s result in each seat, in big blinds per 100 hands:

| Opponent | Stacks (bb) | button | small blind | big blind | utg | utg+1 | utg+2 | lojack | hijack | cutoff |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +35.58 | -9.87 | -36.59 | +17.42 | +12.66 | +13.75 | +16.72 | +13.34 | +17.86 |
| calling_station | 100 | +1048.89 | +933.53 | +2741.63 | +1022.83 | +1241.06 | +1349.20 | +766.47 | +822.59 | +1042.33 |
| random | 100 | +253.60 | +221.83 | +294.63 | +379.95 | +309.62 | +25.31 | -17.37 | +50.92 | +165.00 |
| min_bettor | 100 | +271.75 | +315.83 | +100.20 | +403.30 | +609.23 | +655.80 | +595.66 | +189.59 | +235.12 |
| shover | 100 | +393.75 | +278.11 | +234.14 | +328.23 | +597.50 | +377.62 | +315.75 | +254.00 | +384.25 |
| heuristic | 40 | +26.69 | -14.21 | -34.71 | +13.16 | +11.40 | +8.45 | +11.20 | +15.83 | +22.25 |
| calling_station | 40 | +468.27 | +374.31 | +1344.02 | +460.75 | +514.10 | +664.99 | +385.66 | +388.06 | +479.77 |
| heuristic | 150 | +48.98 | -1.27 | -28.32 | +22.83 | +18.03 | +18.82 | +24.10 | +16.26 | +24.05 |
| calling_station | 150 | +1421.64 | +1277.65 | +3503.62 | +1393.28 | +1733.95 | +1833.00 | +1073.87 | +1146.59 | +1440.45 |
| nine:artifacts/models/9max-o1-s0/checkpoint | 100 | +44.40 | -33.67 | -73.86 | +42.08 | +2.69 | -43.96 | +20.83 | +11.87 | +29.72 |

Reproduce with:

```sh
uv run --locked rivermind-poker blueprint evaluate artifacts/nine/9max-o1-e50-s0 --name 9max-o1-e50-s0 --out docs/evaluations --deals 20000 --seed 0 --against heuristic@100 --against calling_station@100 --against random@100 --against min_bettor@100 --against shover@100 --against heuristic@40 --against calling_station@40 --against heuristic@150 --against calling_station@150 --against nine:artifacts/models/9max-o1-s0/checkpoint@100
```
