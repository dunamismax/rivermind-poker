# Evaluation: hu-m2-s0-3500m-search-50k

Candidate: the serving bundle `artifacts/models/hu-m2-s0-3500m/bundle` (3,500,032,000 iterations, `strategy.u8` `14e01724…`) with real-time search: it plays the blueprint until the turn or river and re-solves every river decision (`crates/rivermind-core/src/search.rs`), with the report's recorded settings and no time limit.
Game: no-limit Texas hold'em, 52-card deck, heads-up, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played twice with the seats swapped, fresh stacks each hand.
Seed 0, 50,000 deals (100,000 hands) per matchup; evaluated at `82dc755`.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +78.52 | +68.15 to +88.89 | +105.86 | +51.18 | 100.0% |
| calling_station | 100 | +247.54 | +235.70 to +259.37 | +278.24 | +216.83 | 100.0% |
| bundle:artifacts/models/hu-m2-s0-3500m/bundle | 100 | +6.09 | -0.13 to +12.30 | +22.56 | -10.38 | 100.0% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

With AIVAT (Burch et al., 2018) beside the plain result, from the same hands: its chance corrections take out the luck of the board, so the interval is narrower (`crates/rivermind-core/src/aivat.rs`). “Variance kept” is AIVAT's variance over deals as a share of the plain one.

| Opponent | Stacks (bb) | Plain bb/100 | Plain 95% | AIVAT bb/100 | AIVAT 95% | Variance kept |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +78.52 | +68.15 to +88.89 | +80.91 | +72.10 to +89.73 | 72.3% |
| calling_station | 100 | +247.54 | +235.70 to +259.37 | +247.31 | +236.41 to +258.20 | 84.8% |
| bundle:artifacts/models/hu-m2-s0-3500m/bundle | 100 | +6.09 | -0.13 to +12.30 | +7.05 | +1.78 to +12.32 | 71.8% |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/hu-m2-s0-3500m/bundle --name hu-m2-s0-3500m-search-50k --out docs/evaluations --deals 50000 --seed 0 --against heuristic@100 --against calling_station@100 --against bundle:artifacts/models/hu-m2-s0-3500m/bundle@100 --level search --aivat
```
