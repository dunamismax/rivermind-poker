# Evaluation: 9max-s2-s0-12000m-served

Candidate: the serving bundle `artifacts/models/9max-s2-s0-12000m/bundle`, 12,000,000,000 iterations: the strategy the site serves, rounded to multiples of 1/255 (`strategy.u8` `0c6fedb5…`), on the bundle’s own card tables (table set `c1975de0…`).
Game: no-limit Texas hold'em, 52-card deck, 9 seats, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played 9 times, the candidate once in every seat against 8 copies of the opponent, fresh stacks each hand.
Seed 0, 20,000 deals (180,000 hands) per matchup; evaluated at `d89e86c` with local changes.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +58.20 | +47.73 to +68.67 | +99.88 | -78.56 | 97.6% |
| heuristic_v1 | 100 | +14.34 | +10.01 to +18.67 | +46.50 | -25.39 | 100.0% |
| calling_station | 100 | +262.77 | +212.51 to +313.02 | +275.17 | +101.90 | 99.5% |
| shover | 100 | +263.03 | +206.82 to +319.24 | +320.12 | +112.33 | 99.8% |
| shover | 40 | +95.17 | +72.59 to +117.75 | +106.10 | -12.03 | 100.0% |
| shover | 200 | +453.32 | +340.39 to +566.25 | +171.50 | +118.70 | 100.0% |
| nine:artifacts/models/9max-o1-e50-s0/bundle | 100 | -2.92 | -9.99 to +4.16 | +27.23 | -100.72 | 99.3% |
| heuristic | 40 | +25.00 | +19.85 to +30.15 | +47.09 | -71.59 | 98.1% |
| heuristic | 200 | +76.43 | +58.64 to +94.22 | +146.15 | -94.80 | 97.3% |
| calling_station | 40 | +78.11 | +57.36 to +98.86 | +131.05 | -8.30 | 98.1% |
| calling_station | 200 | +376.16 | +274.94 to +477.38 | +458.30 | +9.38 | 99.6% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

The candidate’s result in each seat, in big blinds per 100 hands:

| Opponent | Stacks (bb) | button | small blind | big blind | utg | utg+1 | utg+2 | lojack | hijack | cutoff |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +99.88 | +17.70 | -78.56 | +97.08 | +69.14 | +62.21 | +66.90 | +74.65 | +114.81 |
| heuristic_v1 | 100 | +46.50 | -10.63 | -25.39 | +27.37 | +20.44 | +5.55 | +18.20 | +15.78 | +31.25 |
| calling_station | 100 | +275.17 | +208.42 | +101.90 | +16.80 | +31.89 | +150.51 | +527.07 | +386.77 | +666.38 |
| shover | 100 | +320.12 | +353.88 | +112.33 | +295.66 | +338.00 | +339.00 | +312.38 | +8.00 | +287.88 |
| shover | 40 | +106.10 | +68.71 | -12.03 | +72.65 | +201.60 | +139.60 | +91.60 | +42.50 | +145.80 |
| shover | 200 | +171.50 | +425.18 | +118.70 | +674.22 | +651.50 | +695.00 | +195.50 | +673.75 | +474.50 |
| nine:artifacts/models/9max-o1-e50-s0/bundle | 100 | +27.23 | -68.62 | -100.72 | +52.05 | +24.24 | +4.58 | +23.96 | +5.27 | +5.77 |
| heuristic | 40 | +47.09 | -21.91 | -71.59 | +59.27 | +40.41 | +36.75 | +37.61 | +39.70 | +57.64 |
| heuristic | 200 | +146.15 | -29.85 | -94.80 | +118.62 | +117.09 | +98.62 | +78.42 | +104.16 | +149.45 |
| calling_station | 40 | +131.05 | +26.62 | -8.30 | +19.43 | +21.32 | +83.31 | +257.14 | +103.78 | +68.67 |
| calling_station | 200 | +458.30 | +191.44 | +9.38 | +18.40 | +32.53 | +220.05 | +989.50 | +757.22 | +708.62 |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/9max-s2-s0-12000m/bundle --name 9max-s2-s0-12000m-served --out docs/evaluations --deals 20000 --seed 0 --against heuristic@100 --against heuristic_v1@100 --against calling_station@100 --against shover@100 --against shover@40 --against shover@200 --against nine:artifacts/models/9max-o1-e50-s0/bundle@100 --against heuristic@40 --against heuristic@200 --against calling_station@40 --against calling_station@200
```
