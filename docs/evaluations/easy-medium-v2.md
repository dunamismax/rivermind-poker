# Coherent RiverMind Easy and Medium Evaluation (`P10.2`)

Published evaluation for the rebuilt **RiverMind Easy** (`heuristic`, coherent stochastic recreational player) and **RiverMind Medium** (`medium`, coherent blueprint-backed regular, retiring the legacy 50/50 Hard/Easy per-hand coin-flip) across 2-, 6-, and 9-seat no-limit Texas hold'em (D-7, D-35).

The legacy Chen-score rule bot is preserved unchanged as evaluation-only probe `heuristic_v1` in `crates/rivermind-core` so every historical evaluation in `docs/evaluations/` and `docs/models.json` stays reproducible byte for byte.

## Reproducibility

```sh
cd crates && cargo build --release --bin easy-medium-eval && cd ..
nice -n 19 crates/target/release/easy-medium-eval \
  --hu-bundle artifacts/models/hu-m1-s0-1024m/bundle \
  --hu-m2-bundle artifacts/models/hu-m2-s0-1500m/bundle \
  --six-bundle artifacts/models/6max-s1-s0-3600m/bundle \
  --nine-model artifacts/models/9max-o1-e50-s0/bundle \
  --deals-hu 6000 --deals-6max 4000 --deals-9max 4000 \
  --shover-deals-hu 3000 --shover-deals-6max 2000 --shover-deals-9max 2000 \
  --audit-hands 1500 --seed 20261204 --bp-weight 0.44 --threads 3 \
  --json artifacts/easy-medium-v2-eval.json
```

- **Blinds:** 50 / 100 (no ante). Duplicate deals: every deal is played from every seat (2 hands/deal heads-up, 6 hands/deal 6-max, 9 hands/deal 9-max).
- **Seed:** `20261204`, `MEDIUM_BP_WEIGHT = 0.44`, runtime `80.1 s` on 3 threads at `nice -n 19`.
- **Rust / TypeScript parity:** verified byte-identical across 2,000 simple-bot hands (`heuristic` and `heuristic_v1`) and 6,008 Medium decisions across 2, 6, and 9 seats (`pnpm bots:parity`, `largest_difference: 0`).

---

## 1. Skill Ladder (100 bb): `Hard > Medium > Easy` at Every Format

Every row below reports the first bot's win rate in **bb/100** with its 95% confidence interval. Every rung of the skill ladder (`Hard > Medium > Easy`) has a 95% lower bound strictly above zero across 2, 6, and 9 seats — including heads-up against the `hu-m2-s0-1500m` v2 blueprint.

### Heads-up (`hu-m1-s0-1024m`, 6,000 deals = 12,000 hands per matchup)

| Matchup | Hands | Won per 100 | 95% interval | Gate |
| --- | ---: | ---: | ---: | :---: |
| **RiverMind Hard** vs RiverMind Medium | 12,000 | **+60.29** | +35.61 to +84.97 | PASS |
| **RiverMind Medium** vs RiverMind Easy | 12,000 | **+89.46** | +64.80 to +114.11 | PASS |
| **RiverMind Hard** vs RiverMind Easy | 12,000 | **+88.24** | +57.93 to +118.56 | PASS |
| **RiverMind Easy** vs Calling bot | 12,000 | **+331.92** | +311.07 to +352.77 | PASS |
| **RiverMind Medium** vs Calling bot | 12,000 | **+314.20** | +291.51 to +336.88 | PASS |

### Heads-up on v2 Blueprint (`hu-m2-s0-1500m`, 6,000 deals = 12,000 hands per matchup)

| Matchup | Hands | Won per 100 | 95% interval | Gate |
| --- | ---: | ---: | ---: | :---: |
| **RiverMind Hard (`hu-m2`)** vs RiverMind Medium (`hu-m2`) | 12,000 | **+70.45** | +45.22 to +95.68 | PASS |
| **RiverMind Medium (`hu-m2`)** vs RiverMind Easy | 12,000 | **+69.51** | +45.19 to +93.83 | PASS |
| **RiverMind Hard (`hu-m2`)** vs RiverMind Easy | 12,000 | **+87.91** | +57.94 to +117.88 | PASS |

### 6-max (`6max-s1-s0-3600m`, 4,000 deals = 24,000 hands per matchup)

| Matchup | Hands | Won per 100 | 95% interval | Gate |
| --- | ---: | ---: | ---: | :---: |
| **RiverMind Hard** vs RiverMind Medium | 24,000 | **+41.50** | +22.81 to +60.20 | PASS |
| **RiverMind Medium** vs RiverMind Easy | 24,000 | **+70.60** | +41.67 to +99.54 | PASS |
| **RiverMind Hard** vs RiverMind Easy | 24,000 | **+76.37** | +49.15 to +103.59 | PASS |
| **RiverMind Easy** vs Calling bot | 24,000 | **+1,104.79** | +1,019.86 to +1,189.72 | PASS |
| **RiverMind Medium** vs Calling bot | 24,000 | **+1,097.31** | +996.72 to +1,197.89 | PASS |

### 9-max (`9max-o1-e50-s0`, 4,000 deals = 36,000 hands per matchup)

| Matchup | Hands | Won per 100 | 95% interval | Gate |
| --- | ---: | ---: | ---: | :---: |
| **RiverMind Hard** vs RiverMind Medium | 36,000 | **+25.02** | +6.97 to +43.07 | PASS |
| **RiverMind Medium** vs RiverMind Easy | 36,000 | **+117.13** | +90.85 to +143.41 | PASS |
| **RiverMind Hard** vs RiverMind Easy | 36,000 | **+63.13** | +37.02 to +89.24 | PASS |
| **RiverMind Easy** vs Calling bot | 36,000 | **+1,327.39** | +1,226.78 to +1,427.99 | PASS |
| **RiverMind Medium** vs Calling bot | 36,000 | **+1,832.93** | +1,727.64 to +1,938.21 | PASS |

---

## 2. Anti-Shover Gauntlet (40, 100, and 200 bb across 2, 6, and 9 Seats)

Previously (`docs/evaluations/betting-audit-2026-12-02.md`), legacy `heuristic_v1` called only 2.11% of shoves and lost **−66.0 bb/100** at 40 bb and **−39.0 bb/100** at 100 bb to `shover`. Both rebuilt RiverMind Easy and RiverMind Medium now beat `shover` decisively at **40, 100, and 200 bb across all 18 cells** (every 95% lower bound strictly > 0):

| Format | Stack | Hands | Easy vs `shover` (bb/100) | Easy 95% CI | Medium vs `shover` (bb/100) | Medium 95% CI |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Heads-up | 40 bb | 6,000 | **+104.21** | +64.56 to +143.86 | **+168.81** | +124.61 to +213.00 |
| Heads-up | 100 bb | 6,000 | **+184.56** | +115.53 to +253.59 | **+263.01** | +182.07 to +343.95 |
| Heads-up | 200 bb | 6,000 | **+335.40** | +229.75 to +441.05 | **+424.15** | +298.52 to +549.78 |
| 6-max | 40 bb | 12,000 | **+230.42** | +174.92 to +285.91 | **+309.07** | +244.62 to +373.52 |
| 6-max | 100 bb | 12,000 | **+359.98** | +255.95 to +464.01 | **+517.17** | +390.91 to +643.44 |
| 6-max | 200 bb | 12,000 | **+598.80** | +421.90 to +775.71 | **+667.51** | +472.70 to +862.33 |
| 9-max | 40 bb | 18,000 | **+268.13** | +210.57 to +325.70 | **+369.07** | +302.75 to +435.40 |
| 9-max | 100 bb | 18,000 | **+372.26** | +269.33 to +475.18 | **+556.68** | +427.66 to +685.69 |
| 9-max | 200 bb | 18,000 | **+568.03** | +389.50 to +746.56 | **+714.89** | +515.85 to +913.93 |

---

## 3. Sizing, Shove-Range & Nuts Sanity Audit

Measured over 1,500 self-play audit hands per format at 100 bb (plus 200 bb open-shove check), 100 trials per hand for 100 bb shove defense, and 500 river nuts probes (`AA` on `As Ad Ks Qd Jc` facing pot and all-in):

| Metric | Easy HU | Easy 6m | Easy 9m | Medium HU | Medium 6m | Medium 9m |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Open-shove rate at 100 bb / 200 bb | 0.00% / 0.00% | 0.00% / 0.00% | 0.00% / 0.00% | 0.00% / 0.00% | 0.00% / 0.00% | 0.00% / 0.00% |
| Mean open size (0 / 1 / 2 limpers, bb) | 2.70 / 3.69 / — | 2.99 / 3.82 / 5.08 | 3.24 / 4.01 / 5.37 | 2.69 / 3.82 / — | 2.75 / 3.71 / 4.83 | 2.93 / 3.83 / 4.84 |
| Non-all-in 3-bet share | 100.0% | 100.0% | 100.0% | 100.0% | 100.0% | 100.0% |
| Mean 3-bet multiplier (IP / OOP) | — / 3.78× | 3.33× / 4.06× | 3.76× / 4.22× | 3.04× / 4.03× | 3.09× / 3.95× | 3.25× / 4.16× |
| Non-all-in 4-bet share (`non-AI / total`) | 100.0% (`2/2`) | 100.0% (`7/7`) | 100.0% (`11/11`) | 100.0% (`14/14`) | 100.0% (`17/17`) | 100.0% (`37/37`) |
| Postflop non-all-in raise rate | 2.15% | 1.32% | 1.99% | 6.90% | 5.17% | 6.31% |
| VPIP / PFR / Limp / 3-bet | 62.3% / 35.5% / 5.6% / 7.2% | 37.6% / 15.6% / 9.7% / 2.7% | 28.5% / 11.6% / 7.8% / 2.3% | 69.8% / 41.8% / 9.0% / 11.1% | 30.3% / 17.4% / 3.0% / 4.7% | 22.3% / 12.8% / 2.2% / 4.2% |
| Postflop aggression factor (AF) | 1.12 | 0.74 | 0.73 | 1.58 | 1.19 | 1.31 |

### 100 bb Shove Call Range & River Nuts Guard

| Spot | Easy | Medium |
| --- | ---: | ---: |
| Call 100 bb open-shove with `AA`, `KK`, `QQ`, `JJ`, `TT`, `AKs`, `AKo` | 100% | 100% |
| Call 100 bb open-shove with `96s`, `32o` | 0% | 0% |
| River nuts fold rate (500 probes) | **0.00%** | **0.00%** |

## 4. Design Summary

- **RiverMind Easy (`Heuristic` / `HeuristicPolicy`)**: Stochastic recreational player calibrated against `P10.1`'s PHH recreational profiles (`docs/evaluations/phh-human-prior.md`). Uses stack-aware open/call/shove thresholds, position- and limper-aware open sizes (`2.5×–4× BB + 1 BB/limper`), realistic non-all-in 3-bets (`~3×–3.8× IP / 3.8×–4.2× OOP`) and 4-bets, flush/straight draw awareness and scare-board bluffs, and a river nuts guard, while intentionally keeping readable recreational leaks (looser preflop VPIP, some limping, sticky postflop calling, lower aggression factor ~0.73–1.12) so beginners can learn and win.
- **RiverMind Medium (`CoherentMedium` / `CoherentMediumPolicy`)**: Replaces the legacy 50/50 Hard/Easy per-hand coin-flip (`MixedPolicy`) with a single coherent intermediate strategy built over each format's champion blueprint (`hu-m1`/`hu-m2`, `6max-s1`/`6max-s2`, `9max-o1`/`9max-s2`) blended at `MEDIUM_BP_WEIGHT = 0.44` with a disciplined intermediate cash-game regular policy and v1-blueprint sizing guardrails (no deep open-shoves, realistic `+1 BB/limper` opens, non-all-in 3-bets/4-bets, stack-aware shove defense, never folds river nuts). Automatically upgrades whenever a v2 champion promotes.

---

## 5. The v2 champions (D-38, 2026-12-04)

`hu-m2-s0-3500m` and `6max-s2-s0-6000m` became the heads-up and six-seat champions on 2026-12-04 (D-38), so RiverMind Medium on the site is now made from them. The same evaluation, with the same seed (`20261204`), `MEDIUM_BP_WEIGHT = 0.44` and deal counts, on those bundles; 9-max is still `9max-o1-e50-s0` and its rows reproduce section 1's exactly. Raw JSON: [`easy-medium-v2-champions.json`](easy-medium-v2-champions.json).

```sh
nice -n 19 crates/target/release/easy-medium-eval \
  --hu artifacts/models/hu-m2-s0-3500m/bundle --six artifacts/models/6max-s2-s0-6000m/bundle \
  --nine artifacts/models/9max-o1-e50-s0/bundle \
  --deals-hu 6000 --deals-six 4000 --deals-nine 4000 --seed 20261204 --threads 3 \
  --out docs/evaluations/easy-medium-v2-champions.json
```

`easy-medium-eval` reads `--hu`, `--six`, `--nine`, `--hu2`, `--deals-hu`, `--deals-six`, `--deals-nine`, `--threads`, `--seed`, `--bp-weight` and `--out`, and ignores any other `--name value` pair, so the command in [Reproducibility](#reproducibility) above runs with the defaults for most of its flags. Since D-38 it plays a legacy `--nine` over the six-seat bundle its manifest names when `--six` is another one, and takes a native nine-seat bundle.

| Matchup (100 bb) | Heads-up `hu-m2-s0-3500m` (12,000 hands) | 6-max `6max-s2-s0-6000m` (24,000 hands) |
| --- | ---: | ---: |
| **RiverMind Hard** vs RiverMind Medium | **+68.54** (+43.65 to +93.43) | **+33.79** (+15.35 to +52.23) |
| **RiverMind Medium** vs RiverMind Easy | **+81.89** (+57.97 to +105.81) | **+78.74** (+50.13 to +107.35) |
| **RiverMind Hard** vs RiverMind Easy | **+88.22** (+58.81 to +117.62) | **+89.27** (+62.58 to +115.96) |
| **RiverMind Medium** vs Calling bot | **+310.19** (+287.79 to +332.59) | **+1,007.33** (+902.61 to +1,112.04) |
| **RiverMind Medium** vs `shover` at 100 bb | **+268.43** (+187.32 to +349.53), 6,000 hands | **+514.05** (+387.70 to +640.39), 12,000 hands |

Every rung of the ladder still has its 95% lower bound above zero on both. Medium on the v2 bundles opens 0% of hands all-in at 100 and 200 bb in every format, calls a 100 bb shove with `KK`, `QQ`, `JJ` and `AKs` and never with `96s` or `32o`, and never folds the river nuts.

---

## 6. The native nine-seat model (D-40, 2026-12-06)

`9max-s2-s0-12000m` became the nine-seat champion on 2026-12-06 (D-40), so RiverMind Medium at seven to nine dealt in is now made from it. The same evaluation as section 5, with the same seed (`20261204`), `MEDIUM_BP_WEIGHT = 0.44` and deal counts, with the native bundle as `--nine`; the heads-up and 6-max rows reproduce section 5's exactly. Raw JSON: [`easy-medium-v2-nine-s2.json`](easy-medium-v2-nine-s2.json).

```sh
nice -n 19 crates/target/release/easy-medium-eval \
  --hu artifacts/models/hu-m2-s0-3500m/bundle --six artifacts/models/6max-s2-s0-6000m/bundle \
  --nine artifacts/models/9max-s2-s0-12000m/bundle \
  --deals-hu 6000 --deals-six 4000 --deals-nine 4000 --seed 20261204 --threads 3 \
  --out docs/evaluations/easy-medium-v2-nine-s2.json
```

| Matchup (100 bb) | 9-max `9max-s2-s0-12000m` (36,000 hands) |
| --- | ---: |
| **RiverMind Hard** vs RiverMind Medium | **+50.20** (+33.10 to +67.31) |
| **RiverMind Medium** vs RiverMind Easy | **+45.61** (+20.69 to +70.52) |
| **RiverMind Hard** vs RiverMind Easy | **+46.30** (+23.04 to +69.56) |
| **RiverMind Medium** vs Calling bot | **+1,214.48** (+1,128.70 to +1,300.25) |
| **RiverMind Medium** vs `shover` at 100 bb | **+569.18** (+439.45 to +698.92), 18,000 hands |

Medium sits strictly between Easy and Hard at nine seats, every lower bound above zero. Its nine-seat sizing audit: VPIP `21.0%`, PFR `12.3%`, limps `1.7%`, opens `3.01 / 3.78 / 4.67` bb with 0 / 1 / 2+ limpers, 3-bets `3.15×` in position and `4.09×` out of position, every 3-bet and 4-bet non-all-in, and no 100 or 200 bb open-shoves.
