# Evaluation: 9max-s2-s0-12000m-mw-search

Candidate: the multiway model `artifacts/models/9max-s2-s0-12000m/bundle` (12,000,000,000 iterations) with real-time search: solves river and preflop unequal-stack shoves with Pluribus multiway real-time search (`crates/rivermind-core/src/multiway_search.rs`), with the report's recorded settings and no time limit.
Game: no-limit Texas hold'em, 52-card deck, 9 seats, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played 9 times, the candidate once in every seat against 8 copies of the opponent, fresh stacks each hand.
Seed 0, 5,000 deals (45,000 hands) per matchup; evaluated at `66e38fb` with local changes.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| nine:artifacts/models/9max-o1-e50-s0/bundle | 100 | +8.03 | -3.29 to +19.35 | +21.31 | -105.96 | 99.4% |
| bundle:artifacts/models/9max-s2-s0-12000m/bundle | 100 | +12.83 | +3.12 to +22.55 | +36.76 | -65.03 | 100.0% |
| heuristic | 100 | +72.87 | +51.13 to +94.62 | +109.93 | -103.15 | 98.3% |
| calling_station | 100 | +1296.69 | +1177.26 to +1416.12 | +486.32 | +3046.54 | 99.6% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

The candidate’s result in each seat, in big blinds per 100 hands:

| Opponent | Stacks (bb) | button | small blind | big blind | utg | utg+1 | utg+2 | lojack | hijack | cutoff |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| nine:artifacts/models/9max-o1-e50-s0/bundle | 100 | +21.31 | -39.41 | -105.96 | +46.37 | +28.25 | +6.32 | +81.02 | +20.23 | +14.13 |
| bundle:artifacts/models/9max-s2-s0-12000m/bundle | 100 | +36.76 | -23.80 | -65.03 | +30.30 | +18.07 | +15.64 | +49.05 | +2.91 | +51.62 |
| heuristic | 100 | +109.93 | +59.24 | -103.15 | +95.93 | +78.88 | +112.61 | +127.31 | +58.67 | +116.45 |
| calling_station | 100 | +486.32 | +842.62 | +3046.54 | +1182.03 | +1064.29 | +1210.76 | +1610.31 | +1296.49 | +930.85 |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/9max-s2-s0-12000m/bundle --name 9max-s2-s0-12000m-mw-search --out docs/evaluations --deals 5000 --seed 0 --against nine:artifacts/models/9max-o1-e50-s0/bundle@100 --against bundle:artifacts/models/9max-s2-s0-12000m/bundle@100 --against heuristic@100 --against calling_station@100 --level multiway-search
```
