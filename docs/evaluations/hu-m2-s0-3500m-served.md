# Evaluation: hu-m2-s0-3500m-served

Candidate: the serving bundle `artifacts/models/hu-m2-s0-3500m/bundle`, 3,500,032,000 iterations: the strategy the site serves, rounded to multiples of 1/255 (`strategy.u8` `14e01724…`), on the bundle’s own card tables (table set `12ee502a…`).
Game: no-limit Texas hold'em, 52-card deck, heads-up, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played twice with the seats swapped, fresh stacks each hand.
Seed 0, 50,000 deals (100,000 hands) per matchup; evaluated at `unknown`.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +77.10 | +67.11 to +87.08 | +102.49 | +51.70 | 100.0% |
| heuristic_v1 | 100 | +48.35 | +42.90 to +53.79 | +59.22 | +37.47 | 100.0% |
| calling_station | 100 | +224.75 | +214.43 to +235.07 | +249.99 | +199.51 | 100.0% |
| bundle:artifacts/models/hu-m1-s0-1024m/bundle | 100 | +1.09 | -5.30 to +7.48 | +13.49 | -11.30 | 100.0% |
| bundle:artifacts/models/hu-m1-s0-1024m/bundle | 200 | +16.37 | +6.37 to +26.36 | +24.23 | +8.50 | 100.0% |
| heuristic | 40 | +46.40 | +40.62 to +52.19 | +60.74 | +32.07 | 100.0% |
| heuristic | 200 | +93.65 | +79.70 to +107.60 | +128.40 | +58.89 | 100.0% |
| calling_station | 40 | +183.39 | +176.79 to +189.99 | +188.03 | +178.75 | 100.0% |
| calling_station | 200 | +242.27 | +229.54 to +254.99 | +292.05 | +192.48 | 100.0% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

With AIVAT (Burch et al., 2018) beside the plain result, from the same hands: its chance corrections take out the luck of the board, so the interval is narrower (`crates/rivermind-core/src/aivat.rs`). “Variance kept” is AIVAT's variance over deals as a share of the plain one.

| Opponent | Stacks (bb) | Plain bb/100 | Plain 95% | AIVAT bb/100 | AIVAT 95% | Variance kept |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +77.10 | +67.11 to +87.08 | +79.49 | +71.11 to +87.88 | 70.5% |
| heuristic_v1 | 100 | +48.35 | +42.90 to +53.79 | +46.76 | +42.35 to +51.18 | 65.7% |
| calling_station | 100 | +224.75 | +214.43 to +235.07 | +224.52 | +215.30 to +233.73 | 79.7% |
| bundle:artifacts/models/hu-m1-s0-1024m/bundle | 100 | +1.09 | -5.30 to +7.48 | -0.49 | -5.95 to +4.96 | 72.9% |
| bundle:artifacts/models/hu-m1-s0-1024m/bundle | 200 | +16.37 | +6.37 to +26.36 | +13.98 | +5.47 to +22.49 | 72.5% |
| heuristic | 40 | +46.40 | +40.62 to +52.19 | +47.27 | +42.69 to +51.85 | 62.7% |
| heuristic | 200 | +93.65 | +79.70 to +107.60 | +97.00 | +84.87 to +109.12 | 75.5% |
| calling_station | 40 | +183.39 | +176.79 to +189.99 | +180.98 | +175.53 to +186.44 | 68.3% |
| calling_station | 200 | +242.27 | +229.54 to +254.99 | +240.82 | +229.11 to +252.52 | 84.6% |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/hu-m2-s0-3500m/bundle --name hu-m2-s0-3500m-served --out docs/evaluations --deals 50000 --seed 0 --against heuristic@100 --against heuristic_v1@100 --against calling_station@100 --against bundle:artifacts/models/hu-m1-s0-1024m/bundle@100 --against bundle:artifacts/models/hu-m1-s0-1024m/bundle@200 --against heuristic@40 --against heuristic@200 --against calling_station@40 --against calling_station@200 --aivat
```
