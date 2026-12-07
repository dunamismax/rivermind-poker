# Evaluation: 9max-s2-s0-12000m-mw-search-10k

Candidate: the multiway model `artifacts/models/9max-s2-s0-12000m/bundle` (12,000,000,000 iterations) with real-time search: solves river and preflop unequal-stack shoves with Pluribus multiway real-time search (`crates/rivermind-core/src/multiway_search.rs`), with the report's recorded settings and no time limit.
Game: no-limit Texas hold'em, 52-card deck, 9 seats, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played 9 times, the candidate once in every seat against 8 copies of the opponent, fresh stacks each hand.
Seed 0, 10,000 deals (90,000 hands) per matchup; evaluated at `f9b07ee`.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| bundle:artifacts/models/9max-s2-s0-12000m/bundle | 100 | +12.76 | +5.78 to +19.74 | +45.96 | -60.00 | 100.0% |
| heuristic | 100 | +81.45 | +66.08 to +96.82 | +124.48 | -14.39 | 98.2% |
| calling_station | 100 | +1283.62 | +1198.85 to +1368.38 | +474.93 | +3015.85 | 99.6% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

The candidate’s result in each seat, in big blinds per 100 hands:

| Opponent | Stacks (bb) | button | small blind | big blind | utg | utg+1 | utg+2 | lojack | hijack | cutoff |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| bundle:artifacts/models/9max-s2-s0-12000m/bundle | 100 | +45.96 | -23.06 | -60.00 | +27.09 | +31.29 | +12.97 | +31.42 | +13.03 | +36.11 |
| heuristic | 100 | +124.48 | +76.92 | -14.39 | +93.13 | +86.77 | +80.93 | +68.12 | +91.17 | +125.90 |
| calling_station | 100 | +474.93 | +617.36 | +3015.85 | +1199.52 | +1084.01 | +1134.82 | +1555.74 | +1349.22 | +1121.13 |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/9max-s2-s0-12000m/bundle --name 9max-s2-s0-12000m-mw-search-10k --out docs/evaluations --deals 10000 --seed 0 --against bundle:artifacts/models/9max-s2-s0-12000m/bundle@100 --against heuristic@100 --against calling_station@100 --level multiway-search
```
