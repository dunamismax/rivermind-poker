# Evaluation: 9max-s2-s0-6000m-mw-search

Candidate: the multiway model `artifacts/models/9max-s2-s0-6000m/bundle` (6,000,000,000 iterations) with real-time search: solves river and preflop unequal-stack shoves with Pluribus multiway real-time search (`crates/rivermind-core/src/multiway_search.rs`), with the report's recorded settings and no time limit.
Game: no-limit Texas hold'em, 52-card deck, 9 seats, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played 9 times, the candidate once in every seat against 8 copies of the opponent, fresh stacks each hand.
Seed 0, 10,000 deals (90,000 hands) per matchup; evaluated at `2d7450e`.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| nine:artifacts/models/9max-o1-e50-s0/bundle | 100 | -17.04 | -28.60 to -5.48 | +9.38 | -108.76 | 99.5% |
| bundle:artifacts/models/9max-s2-s0-6000m/bundle | 100 | +7.84 | -0.41 to +16.09 | +44.41 | -82.50 | 100.0% |
| heuristic | 100 | +76.95 | +60.32 to +93.59 | +82.08 | -11.34 | 98.1% |
| calling_station | 100 | +1089.75 | +1005.86 to +1173.63 | +508.31 | +1983.86 | 99.5% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

The candidate’s result in each seat, in big blinds per 100 hands:

| Opponent | Stacks (bb) | button | small blind | big blind | utg | utg+1 | utg+2 | lojack | hijack | cutoff |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| nine:artifacts/models/9max-o1-e50-s0/bundle | 100 | +9.38 | -66.20 | -108.76 | +50.89 | +6.80 | -34.10 | +6.35 | -12.94 | -4.76 |
| bundle:artifacts/models/9max-s2-s0-6000m/bundle | 100 | +44.41 | -21.96 | -82.50 | +30.07 | +23.22 | +6.40 | +25.05 | -10.65 | +56.49 |
| heuristic | 100 | +82.08 | +73.07 | -11.34 | +80.37 | +105.66 | +85.68 | +61.02 | +91.73 | +124.32 |
| calling_station | 100 | +508.31 | +640.54 | +1983.86 | +858.67 | +1001.26 | +1133.67 | +1510.49 | +1259.12 | +911.77 |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/9max-s2-s0-6000m/bundle --name 9max-s2-s0-6000m-mw-search --out docs/evaluations --deals 10000 --seed 0 --against nine:artifacts/models/9max-o1-e50-s0/bundle@100 --against bundle:artifacts/models/9max-s2-s0-6000m/bundle@100 --against heuristic@100 --against calling_station@100 --level multiway-search
```
