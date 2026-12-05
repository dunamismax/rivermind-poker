# Evaluation: 9max-s2-s0-6000m-served

Candidate: the serving bundle `artifacts/models/9max-s2-s0-6000m/bundle`, 6,000,000,000 iterations: the strategy the site serves, rounded to multiples of 1/255 (`strategy.u8` `e0c3c3ea…`), on the bundle’s own card tables (table set `c1975de0…`).
Game: no-limit Texas hold'em, 52-card deck, 9 seats, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played 9 times, the candidate once in every seat against 8 copies of the opponent, fresh stacks each hand.
Seed 0, 20,000 deals (180,000 hands) per matchup; evaluated at `4d67ce7` with local changes.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +52.02 | +40.84 to +63.21 | +77.65 | -62.22 | 97.4% |
| heuristic_v1 | 100 | +13.44 | +8.91 to +17.97 | +36.49 | -28.70 | 100.0% |
| calling_station | 100 | +259.63 | +208.84 to +310.43 | +367.21 | +55.86 | 99.3% |
| shover | 100 | +275.69 | +219.16 to +332.21 | +322.62 | +111.33 | 99.8% |
| shover | 40 | +95.77 | +73.18 to +118.36 | +105.30 | -12.22 | 100.0% |
| shover | 200 | +479.31 | +365.90 to +592.72 | +151.00 | +118.75 | 100.0% |
| nine:artifacts/models/9max-o1-e50-s0/bundle | 100 | -9.47 | -16.70 to -2.24 | +0.33 | -102.96 | 99.2% |
| heuristic | 40 | +21.61 | +16.18 to +27.04 | +32.68 | -79.67 | 98.0% |
| heuristic | 200 | +78.91 | +59.41 to +98.41 | +125.93 | -86.57 | 97.2% |
| calling_station | 40 | +85.97 | +64.91 to +107.02 | +138.41 | -14.93 | 97.1% |
| calling_station | 200 | +402.79 | +300.37 to +505.20 | +428.44 | -7.04 | 99.4% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

The candidate’s result in each seat, in big blinds per 100 hands:

| Opponent | Stacks (bb) | button | small blind | big blind | utg | utg+1 | utg+2 | lojack | hijack | cutoff |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +77.65 | +5.98 | -62.22 | +91.29 | +79.21 | +54.34 | +68.59 | +59.92 | +93.46 |
| heuristic_v1 | 100 | +36.49 | -12.63 | -28.70 | +25.97 | +27.71 | +10.27 | +18.17 | +15.07 | +28.63 |
| calling_station | 100 | +367.21 | +202.62 | +55.86 | +21.90 | +33.08 | +196.91 | +544.85 | +358.98 | +555.26 |
| shover | 100 | +322.62 | +357.39 | +111.33 | +313.34 | +407.25 | +342.00 | +325.62 | +22.75 | +278.88 |
| shover | 40 | +105.30 | +67.77 | -12.22 | +70.89 | +205.30 | +143.30 | +84.10 | +54.70 | +142.80 |
| shover | 200 | +151.00 | +434.69 | +118.75 | +707.08 | +675.50 | +800.50 | +235.00 | +724.75 | +466.50 |
| nine:artifacts/models/9max-o1-e50-s0/bundle | 100 | +0.33 | -71.67 | -102.96 | +44.17 | +22.64 | +4.93 | +22.28 | -6.72 | +1.81 |
| heuristic | 40 | +32.68 | -29.14 | -79.67 | +63.67 | +46.05 | +35.97 | +41.24 | +33.61 | +50.06 |
| heuristic | 200 | +125.93 | +18.18 | -86.57 | +138.09 | +85.05 | +102.46 | +103.42 | +77.34 | +146.29 |
| calling_station | 40 | +138.41 | +45.92 | -14.93 | +23.65 | +24.52 | +121.63 | +270.93 | +80.31 | +83.25 |
| calling_station | 200 | +428.44 | +178.62 | -7.04 | +25.69 | +49.83 | +289.76 | +1146.67 | +807.43 | +705.68 |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/9max-s2-s0-6000m/bundle --name 9max-s2-s0-6000m-served --out docs/evaluations --deals 20000 --seed 0 --against heuristic@100 --against heuristic_v1@100 --against calling_station@100 --against shover@100 --against shover@40 --against shover@200 --against nine:artifacts/models/9max-o1-e50-s0/bundle@100 --against heuristic@40 --against heuristic@200 --against calling_station@40 --against calling_station@200
```
