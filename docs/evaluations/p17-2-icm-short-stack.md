# Evaluation: Tournament ICM, Short-Stack (<25 bb) & Ante-Aware Bot AI (P17.2)

Measured at `671bdaf` (`seed = 20261207`, `1000` paired deals per spot scenario, `500` paired 4-seat SNGs). Every scenario compares RiverMind's ante-aware `<= 25 bb` Malmuth-Harville ICM push/fold & bubble solver (`crates/rivermind-core/src/icm.rs`, wired into `ServedBot` / `botAct` via optional `TournamentContext`) directly against the promoted cash-game champion blueprints (`hu-m2-s0-3500m`, `6max-s2-s0-6000m`, `9max-s2-s0-12000m`) on identical paired decks, seat rotations, and opponent RNG seeds (D-7).

## 1. Paired Spot Scenarios (ICM-EV in Prize-Pool % per 100 Hands & Chip-EV bb/100)

| Scenario | Tier | Seats | Ante | Deals (Hands) | ICM-EV Δ (pp/100) | 95% CI | t-stat | Chip-EV Δ (bb/100) | ICM Applied | p95 Latency | Pass (CI > 0) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| HU 10 bb + 12.5% Ante | Hard | 2 | 12 | 1000 (2000) | +81.065 | +54.460 to +107.670 | +5.97 | +54.04 | 89.2% | 5.15 ms | PASS |
| HU 15 bb + 12.5% Ante | Hard | 2 | 12 | 1000 (2000) | +61.200 | +37.287 to +85.113 | +5.02 | +61.20 | 82.9% | 9.97 ms | PASS |
| HU 25 bb + 12.5% Ante | Hard | 2 | 12 | 1000 (2000) | +5.427 | -12.798 to +23.652 | +0.58 | +9.05 | 57.6% | 5.43 ms | — |
| 4-Player SNG Stone Bubble (3 paid, 15 bb avg + ante) | Hard | 4 | 12 | 1000 (4000) | +31.466 | +20.588 to +42.344 | +5.67 | +39.62 | 85.4% | 15.04 ms | PASS |
| 6-Max SNG Bubble (2 paid, 10 bb avg + 20% ante) | Hard | 6 | 20 | 1000 (6000) | +100.427 | +86.520 to +114.333 | +14.15 | +69.00 | 97.3% | 20.12 ms | PASS |
| 6-Max SNG Bubble (3 paid, 15 bb avg + 12.5% ante) | Hard | 6 | 12 | 1000 (6000) | +30.848 | +21.722 to +39.975 | +6.62 | +39.80 | 93.1% | 18.57 ms | PASS |
| 9-Max MTT Final Table Bubble (4 paid, 15 bb avg + ante) | Hard | 9 | 12 | 1000 (9000) | +31.780 | +26.263 to +37.298 | +11.29 | +52.84 | 92.7% | 28.61 ms | PASS |
| 4-Player SNG Stone Bubble (Medium Tier) | Medium | 4 | 12 | 1000 (4000) | +4.210 | -11.445 to +19.865 | +0.53 | +1.00 | 83.6% | 13.48 ms | — |
| 4-Player SNG Stone Bubble (Lifelike Tier) | Lifelike | 4 | 12 | 1000 (4000) | +16.124 | +5.927 to +26.320 | +3.10 | +21.53 | 85.6% | 13.08 ms | PASS |

## 2. Full Bubble-to-Finish 4-Player SNG Tournament ROI

Asymmetric 4-player stone-bubble SNGs (`[3500, 2000, 1500, 1000]`, 3 paid `[50, 30, 20]`, blinds escalating every 8 hands from `50/100/12` to `150/300/40`): 1 seat of ICM Hard vs 3 seats of Cash Hard rotated across all 4 starting seats (`500` paired tournaments = `2000` seat entries).

| Metric | ICM Hard | Cash Hard (`hu-m2` / `6max-s2`) | Paired Delta | 95% CI | t-stat | Pass (CI > 0) |
| --- | --- | --- | --- | --- | --- | --- |
| Tournament ROI | +36.98% | +0.80% | +36.18% | +32.18% to +40.18% | +17.72 | PASS |
| In-The-Money (ITM) Rate | 83.05% | 75.95% | +7.10% | — | — | — |

## 3. Method & Serving Parity Notes

- **Exact Malmuth-Harville ICM & Card-Removal Equilibrium:** `solve_push_fold_equilibrium` solves multi-seat (`2..=9`) ante-aware push/fold Nash equilibrium over all 169 canonical hands using exact `unblocked_combos` card removal and exact `icm_equity_after_hand` payoffs (subset DP for `<= 10` alive seats, Plackett-Luce exponential-race MC fallback for larger MTT fields).
- **Depth Coverage (`10 / 15 / 25 bb`) & Bubble Adjustment:** Pure push/fold activates `<= 15.5 bb`, shallow open-raise + shove + resteal operates at `15.5–25 bb`, exact ICM call-vs-shove operates on all short/bubble all-ins, and postflop bubble risk-premium filtering (`BF > 1.06`) prevents marginal bubble punts while leaving zero-pressure cash spots untouched.
- **Zero Cash-Game Drift:** `TournamentContext` is strictly optional on `ServedBot::act_json` and `rivermind-node`'s `botAct`; omitting `tournament` executes the byte-identical cash-game code path and RNG sequence.

## Reproduce

```sh
nice -n 19 crates/target/release/icm-eval --hu artifacts/models/hu-m2-s0-3500m/bundle --six artifacts/models/6max-s2-s0-6000m/bundle --nine artifacts/models/9max-s2-s0-12000m/bundle --deals 1000 --tournaments 500 --seed 20261207 --threads 3 --out-json docs/evaluations/p17-2-icm-short-stack.json --out-md docs/evaluations/p17-2-icm-short-stack.md
```
