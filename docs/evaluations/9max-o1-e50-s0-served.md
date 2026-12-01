# Evaluation: 9max-o1-e50-s0-served

Candidate: the nine-seat model `artifacts/bundles/9max-o1-e50-s0` (9max-o1, bundle, 30,000,000 deals of training): its early-seat table, its strategy rounded to multiples of 1/255, as the site serves it, on the six-seat serving bundle `artifacts/models/6max-s1-s0-3600m/bundle` (3,600,000,000 iterations, `strategy.u8` `32fdd163…`).
Game: no-limit Texas hold'em, 52-card deck, 9 seats, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played 9 times, the candidate once in every seat against 8 copies of the opponent, fresh stacks each hand.
Seed 0, 20,000 deals (180,000 hands) per matchup; evaluated at `a68e30e`.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +9.13 | +4.61 to +13.64 | +35.58 | -36.59 | 99.9% |
| calling_station | 100 | +1219.28 | +1174.99 to +1263.57 | +1048.89 | +2741.63 | 25.6% |
| random | 100 | +186.53 | +157.09 to +215.97 | +253.60 | +294.63 | 70.1% |
| min_bettor | 100 | +375.67 | +342.37 to +408.97 | +271.75 | +100.20 | 37.3% |
| shover | 100 | +352.15 | +309.66 to +394.64 | +393.75 | +234.14 | 43.7% |
| heuristic | 40 | +6.73 | +4.16 to +9.30 | +26.69 | -34.71 | 99.9% |
| calling_station | 40 | +564.27 | +544.88 to +583.67 | +468.27 | +1344.02 | 26.2% |
| heuristic | 150 | +16.14 | +10.09 to +22.19 | +48.98 | -28.32 | 99.9% |
| calling_station | 150 | +1647.78 | +1584.76 to +1710.81 | +1421.64 | +3503.62 | 25.6% |
| nine:artifacts/models/9max-o1-s0/checkpoint | 100 | +0.22 | -7.38 to +7.81 | +44.40 | -73.86 | 99.8% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

The candidate’s result in each seat, in big blinds per 100 hands:

| Opponent | Stacks (bb) | button | small blind | big blind | utg | utg+1 | utg+2 | lojack | hijack | cutoff |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +35.58 | -9.87 | -36.59 | +17.58 | +13.59 | +13.93 | +16.72 | +13.34 | +17.86 |
| calling_station | 100 | +1048.89 | +933.53 | +2741.63 | +1026.77 | +1240.90 | +1350.41 | +766.47 | +822.59 | +1042.33 |
| random | 100 | +253.60 | +221.83 | +294.63 | +382.48 | +306.12 | +21.54 | -17.37 | +50.92 | +165.00 |
| min_bettor | 100 | +271.75 | +315.83 | +100.20 | +407.32 | +612.65 | +652.91 | +595.66 | +189.59 | +235.12 |
| shover | 100 | +393.75 | +278.11 | +234.14 | +332.25 | +597.50 | +379.62 | +315.75 | +254.00 | +384.25 |
| heuristic | 40 | +26.69 | -14.21 | -34.71 | +13.18 | +11.69 | +8.67 | +11.20 | +15.83 | +22.25 |
| calling_station | 40 | +468.27 | +374.31 | +1344.02 | +460.34 | +512.52 | +665.52 | +385.66 | +388.06 | +479.77 |
| heuristic | 150 | +48.98 | -1.27 | -28.32 | +22.99 | +19.46 | +18.99 | +24.10 | +16.26 | +24.05 |
| calling_station | 150 | +1421.64 | +1277.65 | +3503.62 | +1399.22 | +1734.04 | +1832.96 | +1073.87 | +1146.59 | +1440.45 |
| nine:artifacts/models/9max-o1-s0/checkpoint | 100 | +44.40 | -33.67 | -73.86 | +42.15 | +4.13 | -43.63 | +20.83 | +11.87 | +29.72 |

Reproduce with:

```sh
uv run --locked rivermind-poker blueprint evaluate artifacts/bundles/9max-o1-e50-s0 --name 9max-o1-e50-s0-served --out docs/evaluations --deals 20000 --seed 0 --against heuristic@100 --against calling_station@100 --against random@100 --against min_bettor@100 --against shover@100 --against heuristic@40 --against calling_station@40 --against heuristic@150 --against calling_station@150 --against nine:artifacts/models/9max-o1-s0/checkpoint@100
```
