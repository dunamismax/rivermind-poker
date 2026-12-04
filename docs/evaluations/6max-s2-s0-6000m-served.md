# Evaluation: 6max-s2-s0-6000m-served

Candidate: the serving bundle `artifacts/models/6max-s2-s0-6000m/bundle`, 6,000,000,000 iterations: the strategy the site serves, rounded to multiples of 1/255 (`strategy.u8` `1e9fe74a…`), on the bundle’s own card tables (table set `c1975de0…`).
Game: no-limit Texas hold'em, 52-card deck, 6 seats, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played 6 times, the candidate once in every seat against 5 copies of the opponent, fresh stacks each hand.
Seed 0, 20,000 deals (120,000 hands) per matchup; evaluated at `4646358` with local changes.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +73.96 | +62.36 to +85.55 | +121.15 | +41.54 | 99.6% |
| heuristic_v1 | 100 | +20.94 | +15.77 to +26.10 | +60.81 | -4.80 | 99.9% |
| calling_station | 100 | +644.89 | +585.14 to +704.64 | +715.57 | +357.82 | 89.9% |
| shover | 100 | +322.48 | +269.15 to +375.81 | +331.00 | +121.36 | 100.0% |
| shover | 40 | +136.51 | +115.70 to +157.32 | +176.30 | +33.41 | 100.0% |
| shover | 200 | +731.75 | +625.49 to +838.01 | +1079.00 | +462.82 | 100.0% |
| bundle:artifacts/models/6max-s1-s0-3600m/bundle | 100 | -2.58 | -7.64 to +2.48 | +29.04 | -49.04 | 100.0% |
| bundle:artifacts/models/6max-s1-s0-3600m/bundle | 200 | -2.50 | -10.70 to +5.70 | +35.16 | -44.43 | 100.0% |
| heuristic | 40 | +42.89 | +37.03 to +48.76 | +71.84 | -0.61 | 99.6% |
| heuristic | 200 | +111.94 | +92.39 to +131.50 | +191.74 | +48.32 | 99.7% |
| calling_station | 40 | +253.04 | +228.52 to +277.56 | +296.50 | +129.63 | 89.4% |
| calling_station | 200 | +1175.43 | +1054.13 to +1296.72 | +1340.69 | +644.74 | 89.6% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

The candidate’s result in each seat, in big blinds per 100 hands:

| Opponent | Stacks (bb) | button | small blind | big blind | utg | hijack | cutoff |
| --- | --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +121.15 | +11.36 | +41.54 | +92.14 | +84.47 | +93.08 |
| heuristic_v1 | 100 | +60.81 | -0.18 | -4.80 | +16.81 | +19.53 | +33.47 |
| calling_station | 100 | +715.57 | +655.95 | +357.82 | +916.68 | +704.63 | +518.69 |
| shover | 100 | +331.00 | +204.59 | +121.36 | +539.93 | +336.00 | +402.00 |
| shover | 40 | +176.30 | -1.56 | +33.41 | +166.12 | +219.40 | +225.40 |
| shover | 200 | +1079.00 | +526.74 | +462.82 | +969.96 | +443.00 | +909.00 |
| bundle:artifacts/models/6max-s1-s0-3600m/bundle | 100 | +29.04 | -24.23 | -49.04 | +13.13 | +14.12 | +1.49 |
| bundle:artifacts/models/6max-s1-s0-3600m/bundle | 200 | +35.16 | -23.41 | -44.43 | -0.19 | +8.34 | +9.55 |
| heuristic | 40 | +71.84 | +11.59 | -0.61 | +56.04 | +54.43 | +64.07 |
| heuristic | 200 | +191.74 | +86.78 | +48.32 | +98.73 | +105.56 | +140.53 |
| calling_station | 40 | +296.50 | +238.15 | +129.63 | +373.75 | +248.37 | +231.82 |
| calling_station | 200 | +1340.69 | +1044.78 | +644.74 | +1779.64 | +1284.66 | +958.04 |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/6max-s2-s0-6000m/bundle --name 6max-s2-s0-6000m-served --out docs/evaluations --deals 20000 --seed 0 --against heuristic@100 --against heuristic_v1@100 --against calling_station@100 --against shover@100 --against shover@40 --against shover@200 --against bundle:artifacts/models/6max-s1-s0-3600m/bundle@100 --against bundle:artifacts/models/6max-s1-s0-3600m/bundle@200 --against heuristic@40 --against heuristic@200 --against calling_station@40 --against calling_station@200
```
