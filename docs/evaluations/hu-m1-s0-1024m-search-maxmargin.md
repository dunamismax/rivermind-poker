# Evaluation: hu-m1-s0-1024m-search-maxmargin

Candidate: the serving bundle `artifacts/models/hu-m1-s0-1024m/bundle` (1,024,000,000 iterations, `strategy.u8` `31a782ea…`) with real-time search: it plays the blueprint until the turn or river and re-solves every river decision with the Maxmargin safety gadget (`crates/rivermind-core/src/search.rs`), with the report's recorded settings and no time limit.
Game: no-limit Texas hold'em, 52-card deck, heads-up, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played twice with the seats swapped, fresh stacks each hand.
Seed 0, 40,000 deals (80,000 hands) per matchup; evaluated at `b7db936`.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +52.54 | +46.44 to +58.64 | +70.53 | +34.56 | 100.0% |
| calling_station | 100 | +240.57 | +228.50 to +252.63 | +283.71 | +197.43 | 100.0% |
| bundle:artifacts/models/hu-m1-s0-1024m/bundle | 100 | -1.93 | -8.78 to +4.92 | +10.92 | -14.77 | 100.0% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

With AIVAT (Burch et al., 2018) beside the plain result, from the same hands: its chance corrections take out the luck of the board, so the interval is narrower (`crates/rivermind-core/src/aivat.rs`). “Variance kept” is AIVAT's variance over deals as a share of the plain one.

| Opponent | Stacks (bb) | Plain bb/100 | Plain 95% | AIVAT bb/100 | AIVAT 95% | Variance kept |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +52.54 | +46.44 to +58.64 | +50.76 | +45.85 to +55.66 | 64.6% |
| calling_station | 100 | +240.57 | +228.50 to +252.63 | +240.34 | +229.36 to +251.33 | 82.9% |
| bundle:artifacts/models/hu-m1-s0-1024m/bundle | 100 | -1.93 | -8.78 to +4.92 | -5.72 | -11.58 to +0.14 | 73.1% |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/hu-m1-s0-1024m/bundle --name hu-m1-s0-1024m-search-maxmargin --out docs/evaluations --deals 40000 --seed 0 --against heuristic@100 --against calling_station@100 --against bundle:artifacts/models/hu-m1-s0-1024m/bundle@100 --level search-maxmargin --aivat
```
