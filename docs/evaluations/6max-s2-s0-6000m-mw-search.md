# Evaluation: 6max-s2-s0-6000m-mw-search

Candidate: the multiway model `artifacts/models/6max-s2-s0-6000m/bundle` (6,000,000,000 iterations) with real-time search: solves river and preflop unequal-stack shoves with Pluribus multiway real-time search (`crates/rivermind-core/src/multiway_search.rs`), with the report's recorded settings and no time limit.
Game: no-limit Texas hold'em, 52-card deck, 6 seats, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played 6 times, the candidate once in every seat against 5 copies of the opponent, fresh stacks each hand.
Seed 0, 10,000 deals (60,000 hands) per matchup; evaluated at `4d67ce7` with local changes.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| bundle:artifacts/models/6max-s2-s0-6000m/bundle | 100 | +2.21 | -4.64 to +9.06 | +35.07 | -37.48 | 100.0% |
| heuristic | 100 | +106.97 | +89.65 to +124.28 | +141.01 | +74.30 | 99.8% |
| calling_station | 100 | +754.25 | +670.49 to +838.00 | +856.24 | +692.18 | 94.7% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

The candidate’s result in each seat, in big blinds per 100 hands:

| Opponent | Stacks (bb) | button | small blind | big blind | utg | hijack | cutoff |
| --- | --- | --- | --- | --- | --- | --- | --- |
| bundle:artifacts/models/6max-s2-s0-6000m/bundle | 100 | +35.07 | -27.99 | -37.48 | +3.77 | +7.26 | +32.61 |
| heuristic | 100 | +141.01 | +38.78 | +74.30 | +109.94 | +125.01 | +152.78 |
| calling_station | 100 | +856.24 | +752.68 | +692.18 | +810.14 | +766.14 | +648.10 |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/6max-s2-s0-6000m/bundle --name 6max-s2-s0-6000m-mw-search --out docs/evaluations --deals 10000 --seed 0 --against bundle:artifacts/models/6max-s2-s0-6000m/bundle@100 --against heuristic@100 --against calling_station@100 --level multiway-search
```
