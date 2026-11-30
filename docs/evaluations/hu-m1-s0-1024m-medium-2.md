# Evaluation: hu-m1-s0-1024m-medium-2

Candidate: RiverMind Medium, which plays each hand as the serving bundle `artifacts/models/hu-m1-s0-1024m/bundle` (1,024,000,000 iterations, `strategy.u8` `31a782ea…`) with probability 0.5 and as RiverMind Easy (the heuristic) otherwise, drawn once a hand (`rivermind/bots/levels.py`). “Trained data” counts the model’s decisions only.
Game: no-limit Texas hold'em, 52-card deck, heads-up, no ante (docs/rules.md); blinds 50/100; duplicate: each deal played twice with the seats swapped, fresh stacks each hand.
Seed 0, 20,000 deals (40,000 hands) per matchup; evaluated at `5ab263e`.

| Opponent | Stacks (bb) | bb/100 | 95% interval | On the button | In the big blind | Trained data |
| --- | --- | --- | --- | --- | --- | --- |
| heuristic | 100 | +26.23 | +20.01 to +32.45 | +10.44 | +42.02 | 100.0% |
| calling_station | 100 | +261.93 | +246.94 to +276.92 | +191.84 | +332.02 | 100.0% |
| random | 100 | +189.93 | +171.08 to +208.77 | +146.07 | +233.78 | 100.0% |
| min_bettor | 100 | +167.94 | +148.19 to +187.69 | +176.95 | +158.93 | 100.0% |
| shover | 100 | +82.01 | +60.40 to +103.62 | +32.16 | +131.86 | 100.0% |
| bundle:artifacts/models/hu-m1-s0-1024m/bundle | 100 | -38.36 | -48.14 to -28.58 | -34.07 | -42.65 | 100.0% |
| heuristic | 40 | +20.46 | +16.66 to +24.26 | +1.44 | +39.48 | 100.0% |
| heuristic | 150 | +29.66 | +21.30 to +38.03 | +15.04 | +44.29 | 100.0% |
| calling_station | 40 | +201.80 | +191.90 to +211.71 | +130.91 | +272.70 | 100.0% |
| calling_station | 150 | +282.68 | +263.93 to +301.43 | +217.84 | +347.52 | 100.0% |

“Trained data” is the share of the candidate’s decisions whose own info set had average-strategy data; the rest borrowed the nearest bucket, or checked or called (docs/bots.md). The JSON beside this file has every count, the checkpoint’s and opponents’ hashes and the decision statistics.

Reproduce with:

```sh
uv run --locked rivermind-poker blueprint evaluate artifacts/models/hu-m1-s0-1024m/bundle --name hu-m1-s0-1024m-medium-2 --out docs/evaluations --deals 20000 --seed 0 --against heuristic@100 --against calling_station@100 --against random@100 --against min_bettor@100 --against shover@100 --against bundle:artifacts/models/hu-m1-s0-1024m/bundle@100 --against heuristic@40 --against heuristic@150 --against calling_station@40 --against calling_station@150 --level medium
```
