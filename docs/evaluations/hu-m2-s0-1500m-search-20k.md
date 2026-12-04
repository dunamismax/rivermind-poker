# Evaluation: hu-m2-s0-1500m-search-20k

Candidate: the serving bundle `artifacts/models/hu-m2-s0-1500m/bundle` (1,500,032,000 iterations, `strategy.u8` `b38a324d…`) with real-time search: it plays the blueprint until the turn or river and re-solves every river decision (`crates/rivermind-core/src/search.rs`), with the report's recorded settings and no time limit.
Game: no-limit Texas hold'em, 52-card deck, heads-up, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played twice with the seats swapped, fresh stacks each hand.
Seed 0, 20,000 deals (40,000 hands) per matchup; evaluated at `7a90818` with local changes.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +53.20 | +44.24 to +62.15 | +55.73 | +50.66 | 100.0% |
| calling_station | 100 | +265.44 | +245.98 to +284.91 | +285.35 | +245.54 | 100.0% |
| bundle:artifacts/models/hu-m2-s0-1500m/bundle | 100 | +4.94 | -4.95 to +14.84 | +4.28 | +5.61 | 100.0% |
| search:artifacts/models/hu-m1-s0-1024m/bundle | 100 | +4.00 | -6.40 to +14.40 | -2.24 | +10.24 | 100.0% |
| search:artifacts/models/hu-m1-s0-1024m/bundle | 200 | +6.49 | -8.04 to +21.01 | +2.06 | +10.92 | 100.0% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

With AIVAT (Burch et al., 2018) beside the plain result, from the same hands: its chance corrections take out the luck of the board, so the interval is narrower (`crates/rivermind-core/src/aivat.rs`). “Variance kept” is AIVAT's variance over deals as a share of the plain one.

| Opponent | Stacks (bb) | Plain bb/100 | Plain 95% | AIVAT bb/100 | AIVAT 95% | Variance kept |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +53.20 | +44.24 to +62.15 | +49.55 | +42.37 to +56.72 | 64.2% |
| calling_station | 100 | +265.44 | +245.98 to +284.91 | +266.52 | +248.68 to +284.36 | 84.1% |
| bundle:artifacts/models/hu-m2-s0-1500m/bundle | 100 | +4.94 | -4.95 to +14.84 | +2.64 | -5.80 to +11.09 | 72.8% |
| search:artifacts/models/hu-m1-s0-1024m/bundle | 100 | +4.00 | -6.40 to +14.40 | +3.97 | -4.82 to +12.76 | 71.5% |
| search:artifacts/models/hu-m1-s0-1024m/bundle | 200 | +6.49 | -8.04 to +21.01 | +6.66 | -5.39 to +18.71 | 68.8% |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/hu-m2-s0-1500m/bundle --name hu-m2-s0-1500m-search-20k --out docs/evaluations --deals 20000 --seed 0 --against heuristic@100 --against calling_station@100 --against bundle:artifacts/models/hu-m2-s0-1500m/bundle@100 --against search:artifacts/models/hu-m1-s0-1024m/bundle@100 --against search:artifacts/models/hu-m1-s0-1024m/bundle@200 --level search --aivat
```
