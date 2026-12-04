# Evaluation: hu-m2-s0-3500m-search-20k

Candidate: the serving bundle `artifacts/models/hu-m2-s0-3500m/bundle` (3,500,032,000 iterations, `strategy.u8` `14e01724…`) with real-time search: it plays the blueprint until the turn or river and re-solves every river decision (`crates/rivermind-core/src/search.rs`), with the report's recorded settings and no time limit.
Game: no-limit Texas hold'em, 52-card deck, heads-up, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played twice with the seats swapped, fresh stacks each hand.
Seed 0, 20,000 deals (40,000 hands) per matchup; evaluated at `unknown`.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +72.17 | +55.73 to +88.61 | +78.17 | +66.17 | 100.0% |
| heuristic_v1 | 100 | +50.80 | +42.34 to +59.27 | +57.14 | +44.47 | 100.0% |
| calling_station | 100 | +239.45 | +220.60 to +258.30 | +252.34 | +226.56 | 100.0% |
| bundle:artifacts/models/hu-m2-s0-3500m/bundle | 100 | +9.61 | -0.00 to +19.21 | +13.23 | +5.98 | 100.0% |
| search:artifacts/models/hu-m1-s0-1024m/bundle | 100 | +1.10 | -9.05 to +11.25 | +0.72 | +1.47 | 100.0% |
| search:artifacts/models/hu-m1-s0-1024m/bundle | 200 | +6.65 | -7.89 to +21.20 | +1.04 | +12.27 | 100.0% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

With AIVAT (Burch et al., 2018) beside the plain result, from the same hands: its chance corrections take out the luck of the board, so the interval is narrower (`crates/rivermind-core/src/aivat.rs`). “Variance kept” is AIVAT's variance over deals as a share of the plain one.

| Opponent | Stacks (bb) | Plain bb/100 | Plain 95% | AIVAT bb/100 | AIVAT 95% | Variance kept |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +72.17 | +55.73 to +88.61 | +77.63 | +63.64 to +91.62 | 72.4% |
| heuristic_v1 | 100 | +50.80 | +42.34 to +59.27 | +47.37 | +40.52 to +54.23 | 65.5% |
| calling_station | 100 | +239.45 | +220.60 to +258.30 | +240.48 | +223.16 to +257.81 | 84.5% |
| bundle:artifacts/models/hu-m2-s0-3500m/bundle | 100 | +9.61 | -0.00 to +19.21 | +8.79 | +0.59 to +17.00 | 72.9% |
| search:artifacts/models/hu-m1-s0-1024m/bundle | 100 | +1.10 | -9.05 to +11.25 | +1.06 | -7.57 to +9.70 | 72.4% |
| search:artifacts/models/hu-m1-s0-1024m/bundle | 200 | +6.65 | -7.89 to +21.20 | +5.42 | -6.47 to +17.31 | 66.8% |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/hu-m2-s0-3500m/bundle --name hu-m2-s0-3500m-search-20k --out docs/evaluations --deals 20000 --seed 0 --against heuristic@100 --against heuristic_v1@100 --against calling_station@100 --against bundle:artifacts/models/hu-m2-s0-3500m/bundle@100 --against search:artifacts/models/hu-m1-s0-1024m/bundle@100 --against search:artifacts/models/hu-m1-s0-1024m/bundle@200 --level search --aivat
```
