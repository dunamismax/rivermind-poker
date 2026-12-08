# Evaluation: hu-m2-s0-3500m-turn-search-r500-32k-10k

Candidate: the serving bundle `artifacts/models/hu-m2-s0-3500m/bundle` (3,500,032,000 iterations, `strategy.u8` `14e01724…`) with real-time search: it plays the blueprint until the turn or river and solves every turn decision to a depth limit (`crates/rivermind-core/src/turn.rs`) and re-solves every river decision (`crates/rivermind-core/src/search.rs`), with the report's recorded settings, using PBS value network `artifacts/pbs/hu-m2-net-r500-32k-256x4-wd2e4.json` (`8819df19…`) and no time limit.
Game: no-limit Texas hold'em, 52-card deck, heads-up, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played twice with the seats swapped, fresh stacks each hand.
Seed 0, 10,000 deals (20,000 hands) per matchup; evaluated at `005d509`.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +83.25 | +60.13 to +106.36 | +93.06 | +73.44 | 100.0% |
| calling_station | 100 | +220.58 | +195.88 to +245.27 | +250.20 | +190.95 | 100.0% |
| bundle:artifacts/models/hu-m2-s0-3500m/bundle | 100 | +15.25 | +1.27 to +29.22 | +28.05 | +2.45 | 100.0% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

With AIVAT (Burch et al., 2018) beside the plain result, from the same hands: its chance corrections take out the luck of the board, so the interval is narrower (`crates/rivermind-core/src/aivat.rs`). “Variance kept” is AIVAT's variance over deals as a share of the plain one.

| Opponent | Stacks (bb) | Plain bb/100 | Plain 95% | AIVAT bb/100 | AIVAT 95% | Variance kept |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +83.25 | +60.13 to +106.36 | +89.16 | +69.67 to +108.65 | 71.1% |
| calling_station | 100 | +220.58 | +195.88 to +245.27 | +223.87 | +201.52 to +246.22 | 81.9% |
| bundle:artifacts/models/hu-m2-s0-3500m/bundle | 100 | +15.25 | +1.27 to +29.22 | +8.73 | -2.81 to +20.28 | 68.3% |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/hu-m2-s0-3500m/bundle --name hu-m2-s0-3500m-turn-search-r500-32k-10k --out docs/evaluations --deals 10000 --seed 0 --against heuristic@100 --against calling_station@100 --against bundle:artifacts/models/hu-m2-s0-3500m/bundle@100 --level turn-search --value-net artifacts/pbs/hu-m2-net-r500-32k-256x4-wd2e4.json --aivat
```
