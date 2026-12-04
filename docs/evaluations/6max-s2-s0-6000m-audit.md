# Betting & Raising Sanity Audit: `6max-s2-s0-6000m` vs `6max-s1-s0-3600m` (`P9.13`)

Measured verification of the 6-max `P9.13` `bet-audit` sanity thresholds for the 6,000,000,000-iteration `6max-s2` serving bundle (`artifacts/models/6max-s2-s0-6000m/bundle`, `strategy.u8` `1e9fe74a…`, `trees.json` `959a1931…`, card table set `c1975de0…` from `artifacts/tables/c200-emd`) side by side with the `v1.0.0` 6-max champion `6max-s1-s0-3600m` (`artifacts/models/6max-s1-s0-3600m/bundle`).

- **Rust/TS serving parity (`pnpm bots:parity`):** `20,000` Hard decisions across `4,948` hands (`50/100/200 bb`) and `20,002` coherent Medium decisions across `4,699` hands on `artifacts/models/6max-s2-s0-6000m/bundle` — **`largest_difference: 0`, `identical: true`** (`98.7%` trained info sets, `2.2 s` bundle load).
- **Bundle & checkpoint verification:** `blueprint info --verify` (`verified: true`) and `blueprint tree --abstraction 6max-s2 --against artifacts/models/6max-s2-s0-6000m/bundle` (`identical: true`, 3 trees).

## Summary of `P9.13` 6-Max Thresholds (7/7 Passed)

| Threshold (`P9.13`) | `6max-s1-s0-3600m` (v1.0.0) | `6max-s2-s0-6000m` (v2) | Status |
| --- | --- | --- | --- |
| `<0.1%` 100 bb UTG open-shoves | `0.018%` static / `0.050%` live | **`0.005%` static (`0.000%` at 200 bb) / `0.000% (0/2000)` live** | **PASS** |
| `>=90%` `KK` call vs 100 bb open-shove | `45%` UTG->HJ, `17%` UTG->BB; `76% (16/21)` live | **`100%` across all 6 static spots; `100% (22/22)` live** | **PASS** |
| `>0%` non-all-in postflop re-raises (`rr`) | `0.00% (0/171)` @100 bb, `0.00% (0/154)` @200 bb | **`3.45% (4/116)` @100 bb, `4.32% (6/139)` @200 bb** | **PASS** |
| Limper-adjusted iso-raises `> bare 2.5×` | `2.50 bb` across `0L / 1L / 2L+` everywhere | **`2.80 / 4.51 / 4.50 bb` self; `2.72 / 4.95 / 4.90 bb` vs Easy; `2.94 / 4.61 / 7.01 bb` vs Calling** | **PASS** |
| Non-all-in 3-bets dominating nuclear 3-bets (100+ bb) | `96.7%` (IP `3.00×` / OOP `3.00×`) | **`97.9% (279/285)` @100 bb, `98.5% (322/327)` @200 bb (IP `3.00×` / OOP `4.00×`; non-all-in 4-bets `87.7%` @100 bb / `96.5%` @200 bb)** | **PASS** |
| `0%` top-bucket river folds in live play | `1/1` fold vs Easy (`20.82%` static mean, 53 nodes `>50%`) | **`0/14 (0.0%)` across all live cells** (`17.12%` static mean @100 bb, 16 nodes `>50%`) | **PASS** |
| Zero `32o`/`96s` 100+ bb open-shove calls | `0%` static; `6% (1/17)` `96s` live @200 bb | **`0%` static across all 6 100 bb spots; `0% (0/6)` `96s` & `0% (0/34)` `32o` live @100 bb; `0% (0/14)` & `0% (0/36)` @200 bb** | **PASS** |

## Static Inspection (Combo-Weighted over All 1,326 Combos)

### UTG Root Open Frequencies (Node 0)

| Depth | `f` | `c` | `r0` (`2.5×`) | `r1` (`4.5×`) | `a` (open-shove) |
| --- | ---: | ---: | ---: | ---: | ---: |
| 50 bb | 81.570% | 5.553% | 9.707% | 3.161% | **0.010%** |
| 100 bb | 81.671% | 6.894% | 9.639% | 1.790% | **0.005%** |
| 200 bb | 82.476% | 6.419% | 9.002% | 2.103% | **0.000%** |

### Facing Preflop Open-Shove at 100 bb (`untr=0` Everywhere)

| Spot | Overall call | `AA` | `KK` | `QQ` | `JJ` | `AKs` | `AKo` | `96s` | `32o` |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| UTG shove -> HJ | 3.90% | 100% | **100%** | 70% | 100% | 7% | 16% | **0%** | **0%** |
| UTG shove -> BB | 1.86% | 100% | **100%** | 100% | 15% | 15% | 16% | **0%** | **0%** |
| HJ shove -> BB | 2.03% | 100% | **100%** | 100% | 16% | 34% | 21% | **0%** | **0%** |
| CO shove -> BB | 3.72% | 100% | **100%** | 100% | 100% | 6% | 100% | **0%** | **0%** |
| BTN shove -> BB | 4.70% | 100% | **100%** | 100% | 19% | 100% | 100% | **0%** | **0%** |
| SB shove -> BB | 6.66% | 100% | **100%** | 100% | 100% | 100% | 100% | **0%** | **0%** |

## Live 6-Max Simulation Audit (2,000 Deals / Cell, Seed 0)

| Cell | UTG shv | Opens (`0L / 1L / 2L+`) | 3-bet non-AI (IP / OOP) | 4-bet non-AI | Postflop `r1` / `rr` | River top-bkt folds |
| --- | ---: | --- | --- | ---: | --- | ---: |
| `40 bb self` | `0.000% (0)` | `2.94 / 4.30 / 4.59 bb` | `88.0% (257/292)` (`3.00× / 4.00×`) | `15/55` | `5.06%` / `0.00% (0/122)` | `0/5` |
| `100 bb self` | `0.000% (0)` | `2.80 / 4.51 / 4.50 bb` | `97.9% (279/285)` (`3.00× / 4.00×`) | `50/57` | `5.36%` / **`3.45% (4/116)`** | `0/2` |
| `200 bb self` | `0.000% (0)` | `2.80 / 4.32 / 4.50 bb` | `98.5% (322/327)` (`3.00× / 4.00×`) | `55/57` | `7.38%` / **`4.32% (6/139)`** | `0/7` |
| `100 bb vs Easy` | `0.000% (0)` | `2.72 / 4.95 / 4.90 bb` | `77.8% (49/63)` (`3.00× / 4.00×`) | `2/5` | `3.93%` / `0.00% (0/5)` | `0/0` |
| `100 bb vs Calling` | `0.000% (0)` | `2.94 / 4.61 / 7.01 bb` | — | — | — | `0/0` |

### Against `shover` Probe (5 Copies of Hard vs 1 `shover`, 2,000 Deals / Cell)

| Cell | Overall call | `AA` | `KK` | `QQ` | `JJ` | `AKs` | `AKo` | `96s` | `32o` |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `40 bb vs shover` | 7.0% (302/4318) | 100% (21/21) | 100% (26/26) | 95% (21/22) | 89% (16/18) | 85% (11/13) | 90% (28/31) | 0% (0/8) | 0% (0/35) |
| `100 bb vs shover` | 4.4% (194/4438) | **100% (21/21)** | **100% (22/22)** | 76% (19/25) | 71% (10/14) | 50% (6/12) | 46% (19/41) | **0% (0/6)** | **0% (0/34)** |
| `200 bb vs shover` | 3.1% (133/4352) | **100% (19/19)** | 59% (10/17) | 29% (8/28) | 19% (4/21) | 50% (13/26) | 18% (7/38) | **0% (0/14)** | **0% (0/36)** |
| `150 bb vs 35 bb shover` | 4.1% (180/4362) | 100% (26/26) | 84% (16/19) | 56% (10/18) | 32% (6/19) | 94% (17/18) | 27% (9/33) | 0% (0/17) | 2% (1/52) |

*(Note: `150 bb vs 35 bb shover` is the unequal-stack blueprint-only stress test where a 35 bb shove maps onto a 100/200 bb `"a"` token; `P9.14` multiway search solves real unequal stacks directly.)*
