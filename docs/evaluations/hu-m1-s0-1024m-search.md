# Evaluation: hu-m1-s0-1024m-search

Candidate: the serving bundle `artifacts/models/hu-m1-s0-1024m/bundle` (1,024,000,000 iterations, `strategy.u8` `31a782ea…`) with real-time search: it plays the blueprint until the turn or river and re-solves every river decision (`crates/rivermind-core/src/search.rs`), with the report's recorded settings and no time limit.
Game: no-limit Texas hold'em, 52-card deck, heads-up, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played twice with the seats swapped, fresh stacks each hand.
Seed 0, 20,000 deals (40,000 hands) per matchup; evaluated at `c7ac808` with local changes.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +57.94 | +49.28 to +66.59 | +66.38 | +49.49 | 100.0% |
| calling_station | 100 | +244.13 | +225.42 to +262.85 | +284.73 | +203.53 | 100.0% |
| bundle:artifacts/models/hu-m1-s0-1024m/bundle | 100 | +8.93 | -1.01 to +18.87 | +11.28 | +6.58 | 100.0% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/hu-m1-s0-1024m/bundle --name hu-m1-s0-1024m-search --out docs/evaluations --deals 20000 --seed 0 --against heuristic@100 --against calling_station@100 --against bundle:artifacts/models/hu-m1-s0-1024m/bundle@100 --level search
```
