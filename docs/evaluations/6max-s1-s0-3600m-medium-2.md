# Evaluation: 6max-s1-s0-3600m-medium-2

Candidate: RiverMind Medium, which plays each hand as the serving bundle `artifacts/models/6max-s1-s0-3600m/bundle` (3,600,000,000 iterations, `strategy.u8` `32fdd163…`) with probability 0.5 and as RiverMind Easy (the heuristic) otherwise, drawn once a hand (`rivermind/bots/levels.py`). “Trained data” counts the model’s decisions only.
Game: no-limit Texas hold'em, 52-card deck, 6 seats, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played 6 times, the candidate once in every seat against 5 copies of the opponent, fresh stacks each hand.
Seed 0, 20,000 deals (120,000 hands) per matchup; evaluated at `5ab263e`.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +10.05 | +6.06 to +14.03 | +36.75 | +6.06 | 99.9% |
| calling_station | 100 | +773.54 | +725.49 to +821.58 | +590.01 | +1453.77 | 82.7% |
| random | 100 | +381.05 | +353.19 to +408.90 | +365.44 | +546.08 | 91.9% |
| min_bettor | 100 | +269.01 | +232.35 to +305.68 | +331.50 | +203.66 | 90.3% |
| shover | 100 | +259.79 | +219.97 to +299.61 | +186.75 | +264.51 | 100.0% |
| bundle:artifacts/models/6max-s1-s0-3600m/bundle | 100 | -4.92 | -9.54 to -0.30 | +27.94 | -62.36 | 100.0% |
| heuristic | 40 | +7.43 | +5.22 to +9.64 | +29.38 | +2.17 | 100.0% |
| heuristic | 150 | +11.67 | +6.39 to +16.95 | +40.73 | +12.14 | 99.9% |
| calling_station | 40 | +343.60 | +323.16 to +364.05 | +291.52 | +704.91 | 83.9% |
| calling_station | 150 | +1104.23 | +1032.82 to +1175.64 | +847.76 | +2043.65 | 82.7% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

The candidate’s result in each seat, in big blinds per 100 hands:

| Opponent | Stacks (bb) | button | small blind | big blind | utg | hijack | cutoff |
| --- | --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +36.75 | -30.92 | +6.06 | +6.88 | +18.32 | +23.20 |
| calling_station | 100 | +590.01 | +676.56 | +1453.77 | +677.36 | +662.94 | +580.59 |
| random | 100 | +365.44 | +418.47 | +546.08 | +373.14 | +285.25 | +297.90 |
| min_bettor | 100 | +331.50 | +382.46 | +203.66 | +289.86 | +209.47 | +197.13 |
| shover | 100 | +186.75 | +186.09 | +264.51 | +343.40 | +248.00 | +330.00 |
| bundle:artifacts/models/6max-s1-s0-3600m/bundle | 100 | +27.94 | -32.35 | -62.36 | +14.11 | +8.63 | +14.50 |
| heuristic | 40 | +29.38 | -27.22 | +2.17 | +6.82 | +17.00 | +16.43 |
| heuristic | 150 | +40.73 | -32.48 | +12.14 | +7.16 | +16.60 | +25.86 |
| calling_station | 40 | +291.52 | +226.81 | +704.91 | +303.17 | +293.73 | +241.48 |
| calling_station | 150 | +847.76 | +1012.56 | +2043.65 | +970.16 | +925.62 | +825.65 |

Reproduce with:

```sh
uv run --locked rivermind-poker blueprint evaluate artifacts/models/6max-s1-s0-3600m/bundle --name 6max-s1-s0-3600m-medium-2 --out docs/evaluations --deals 20000 --seed 0 --against heuristic@100 --against calling_station@100 --against random@100 --against min_bettor@100 --against shover@100 --against bundle:artifacts/models/6max-s1-s0-3600m/bundle@100 --against heuristic@40 --against heuristic@150 --against calling_station@40 --against calling_station@150 --level medium
```
