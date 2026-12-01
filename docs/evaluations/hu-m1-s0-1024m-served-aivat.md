# Evaluation: hu-m1-s0-1024m-served-aivat

Candidate: the serving bundle `artifacts/models/hu-m1-s0-1024m/bundle`, 1,024,000,000 iterations: the strategy the site serves, rounded to multiples of 1/255 (`strategy.u8` `31a782ea…`), on the bundle’s own card tables (table set `4ff8b0ef…`).
Game: no-limit Texas hold'em, 52-card deck, heads-up, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played twice with the seats swapped, fresh stacks each hand.
Seed 0, 20,000 deals (40,000 hands) per matchup; evaluated at `63cd75c`.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +58.79 | +50.09 to +67.48 | +69.02 | +48.55 | 100.0% |
| calling_station | 100 | +224.92 | +208.64 to +241.20 | +245.73 | +204.10 | 100.0% |
| bundle:artifacts/models/hu-m1-s0-128m/bundle | 100 | +21.14 | +10.45 to +31.84 | +26.59 | +15.70 | 100.0% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

With AIVAT (Burch et al., 2018) beside the plain result, from the same hands: its chance corrections take out the luck of the board, so the interval is narrower (`rivermind/bots/aivat.py`). “Variance kept” is AIVAT's variance over deals as a share of the plain one.

| Opponent | Stacks (bb) | Plain bb/100 | Plain 95% | AIVAT bb/100 | AIVAT 95% | Variance kept |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +58.79 | +50.09 to +67.48 | +56.09 | +49.13 to +63.05 | 64.0% |
| calling_station | 100 | +224.92 | +208.64 to +241.20 | +224.48 | +209.90 to +239.06 | 80.2% |
| bundle:artifacts/models/hu-m1-s0-128m/bundle | 100 | +21.14 | +10.45 to +31.84 | +15.28 | +6.47 to +24.10 | 68.0% |

Reproduce with:

```sh
uv run --locked rivermind-poker blueprint evaluate artifacts/models/hu-m1-s0-1024m/bundle --name hu-m1-s0-1024m-served-aivat --out docs/evaluations --deals 20000 --seed 0 --against heuristic@100 --against calling_station@100 --against bundle:artifacts/models/hu-m1-s0-128m/bundle@100 --aivat
```
