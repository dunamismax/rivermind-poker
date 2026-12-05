# Evaluation: 6max-s2-s0-6000m-mw-search-40k

Candidate: the multiway model `artifacts/models/6max-s2-s0-6000m/bundle` (6,000,000,000 iterations) with real-time search: solves river and preflop unequal-stack shoves with Pluribus multiway real-time search (`crates/rivermind-core/src/multiway_search.rs`), with the report's recorded settings and no time limit.
Game: no-limit Texas hold'em, 52-card deck, 6 seats, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played 6 times, the candidate once in every seat against 5 copies of the opponent, fresh stacks each hand.
Seed 1, 40,000 deals (240,000 hands) per matchup; evaluated at `20e0ac1`.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| bundle:artifacts/models/6max-s2-s0-6000m/bundle | 100 | +2.86 | -0.66 to +6.37 | +20.73 | -36.37 | 100.0% |
| heuristic | 100 | +108.95 | +100.22 to +117.67 | +130.06 | +80.34 | 99.7% |
| calling_station | 100 | +776.37 | +734.61 to +818.13 | +807.51 | +613.32 | 94.8% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

The candidate’s result in each seat, in big blinds per 100 hands:

| Opponent | Stacks (bb) | button | small blind | big blind | utg | hijack | cutoff |
| --- | --- | --- | --- | --- | --- | --- | --- |
| bundle:artifacts/models/6max-s2-s0-6000m/bundle | 100 | +20.73 | -15.85 | -36.37 | +15.43 | +15.56 | +17.64 |
| heuristic | 100 | +130.06 | +62.76 | +80.34 | +111.67 | +124.27 | +144.57 |
| calling_station | 100 | +807.51 | +782.69 | +613.32 | +982.57 | +738.22 | +733.93 |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/6max-s2-s0-6000m/bundle --name 6max-s2-s0-6000m-mw-search-40k --out docs/evaluations --deals 40000 --seed 1 --against bundle:artifacts/models/6max-s2-s0-6000m/bundle@100 --against heuristic@100 --against calling_station@100 --level multiway-search
```
