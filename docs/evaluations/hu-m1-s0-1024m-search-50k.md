# Evaluation: hu-m1-s0-1024m-search-50k

Candidate: the serving bundle `artifacts/models/hu-m1-s0-1024m/bundle` (1,024,000,000 iterations, `strategy.u8` `31a782ea…`) with real-time search: it plays the blueprint until the turn or river and re-solves every river decision (`crates/rivermind-core/src/search.rs`), with the report's recorded settings and no time limit.
Game: no-limit Texas hold'em, 52-card deck, heads-up, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played twice with the seats swapped, fresh stacks each hand.
Seed 0, 50,000 deals (100,000 hands) per matchup; evaluated at `d701571` with local changes.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +54.93 | +49.45 to +60.42 | +70.32 | +39.55 | 100.0% |
| calling_station | 100 | +252.93 | +241.12 to +264.73 | +308.26 | +197.59 | 100.0% |
| bundle:artifacts/models/hu-m1-s0-1024m/bundle | 100 | +7.03 | +0.81 to +13.25 | +18.95 | -4.89 | 100.0% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

With AIVAT (Burch et al., 2018) beside the plain result, from the same hands: its chance corrections take out the luck of the board, so the interval is narrower (`crates/rivermind-core/src/aivat.rs`). “Variance kept” is AIVAT's variance over deals as a share of the plain one.

| Opponent | Stacks (bb) | Plain bb/100 | Plain 95% | AIVAT bb/100 | AIVAT 95% | Variance kept |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +54.93 | +49.45 to +60.42 | +53.08 | +48.65 to +57.52 | 65.5% |
| calling_station | 100 | +252.93 | +241.12 to +264.73 | +253.51 | +242.66 to +264.35 | 84.4% |
| bundle:artifacts/models/hu-m1-s0-1024m/bundle | 100 | +7.03 | +0.81 to +13.25 | +5.00 | -0.36 to +10.37 | 74.4% |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/hu-m1-s0-1024m/bundle --name hu-m1-s0-1024m-search-50k --out docs/evaluations --deals 50000 --seed 0 --against heuristic@100 --against calling_station@100 --against bundle:artifacts/models/hu-m1-s0-1024m/bundle@100 --level search --aivat
```
