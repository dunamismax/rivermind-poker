# Evaluation: hu-m2-s0-1500m-served

Candidate: the serving bundle `artifacts/models/hu-m2-s0-1500m/bundle`, 1,500,032,000 iterations: the strategy the site serves, rounded to multiples of 1/255 (`strategy.u8` `b38a324d…`), on the bundle’s own card tables (table set `12ee502a…`).
Game: no-limit Texas hold'em, 52-card deck, heads-up, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played twice with the seats swapped, fresh stacks each hand.
Seed 0, 50,000 deals (100,000 hands) per matchup; evaluated at `3eea621` with local changes.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +50.43 | +44.64 to +56.21 | +60.69 | +40.16 | 100.0% |
| calling_station | 100 | +250.09 | +239.32 to +260.87 | +278.93 | +221.26 | 100.0% |
| bundle:artifacts/models/hu-m1-s0-1024m/bundle | 100 | +1.36 | -5.13 to +7.84 | +10.04 | -7.33 | 100.0% |
| bundle:artifacts/models/hu-m1-s0-1024m/bundle | 200 | +12.84 | +2.86 to +22.83 | +20.67 | +5.01 | 100.0% |
| heuristic | 40 | +39.72 | +36.31 to +43.14 | +44.78 | +34.67 | 100.0% |
| heuristic | 200 | +56.74 | +48.88 to +64.60 | +71.39 | +42.10 | 100.0% |
| calling_station | 40 | +195.04 | +188.24 to +201.84 | +204.27 | +185.81 | 100.0% |
| calling_station | 200 | +270.94 | +257.32 to +284.57 | +329.12 | +212.76 | 100.0% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

With AIVAT (Burch et al., 2018) beside the plain result, from the same hands: its chance corrections take out the luck of the board, so the interval is narrower (`crates/rivermind-core/src/aivat.rs`). “Variance kept” is AIVAT's variance over deals as a share of the plain one.

| Opponent | Stacks (bb) | Plain bb/100 | Plain 95% | AIVAT bb/100 | AIVAT 95% | Variance kept |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +50.43 | +44.64 to +56.21 | +48.30 | +43.60 to +52.99 | 65.8% |
| calling_station | 100 | +250.09 | +239.32 to +260.87 | +249.51 | +239.93 to +259.10 | 79.1% |
| bundle:artifacts/models/hu-m1-s0-1024m/bundle | 100 | +1.36 | -5.13 to +7.84 | +0.59 | -4.85 to +6.04 | 70.6% |
| bundle:artifacts/models/hu-m1-s0-1024m/bundle | 200 | +12.84 | +2.86 to +22.83 | +9.10 | +0.60 to +17.60 | 72.5% |
| heuristic | 40 | +39.72 | +36.31 to +43.14 | +39.48 | +36.88 to +42.09 | 57.9% |
| heuristic | 200 | +56.74 | +48.88 to +64.60 | +56.46 | +49.89 to +63.04 | 70.0% |
| calling_station | 40 | +195.04 | +188.24 to +201.84 | +192.92 | +187.32 to +198.52 | 67.8% |
| calling_station | 200 | +270.94 | +257.32 to +284.57 | +268.80 | +256.30 to +281.30 | 84.2% |

Reproduce with:

```sh
crates/target/release/blueprint evaluate artifacts/models/hu-m2-s0-1500m/bundle --name hu-m2-s0-1500m-served --out docs/evaluations --deals 50000 --seed 0 --against heuristic@100 --against calling_station@100 --against bundle:artifacts/models/hu-m1-s0-1024m/bundle@100 --against bundle:artifacts/models/hu-m1-s0-1024m/bundle@200 --against heuristic@40 --against heuristic@200 --against calling_station@40 --against calling_station@200 --aivat
```
