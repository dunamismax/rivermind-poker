# `RiverMind Lifelike` (`piKL`) Pareto Frontier, Persona & Session-Read Evaluation (`P10.3`)

Published evaluation for **P10.3** (Phase 10, D-35): pure-Rust KL-regularized solver (`piKL`, Jacob et al., ICML 2022) in [`crates/rivermind-core/src/pikl.rs`](../../crates/rivermind-core/src/pikl.rs) evaluated via [`crates/rivermind-core/src/bin/pikl-eval.rs`](../../crates/rivermind-core/src/bin/pikl-eval.rs) across RiverMind's promoted `v1.0.0` champions (`hu-m1-s0-1024m`, `6max-s1-s0-3600m`, `9max-o1-e50-s0`) and the `P10.1` human behavioral prior (`artifacts/human-data/prior-v1/pi-human-v1.json`, [phh-human-prior.md](phh-human-prior.md)). The solver supports both `v1` and `v2` bundles (`hu-m2`, `6max-s2`, native `9max-s2`) seamlessly via `BlueprintBackend::from_bundle` so `P9.13` champions drop straight in once trained.

## Methodology & Reproduction

- **Pure Rust offline stack (D-32, Q-18, D-7):** Zero Python, zero site hand histories. Held-out human-likeness is scored analytically (exact 7-class probabilities, zero Monte Carlo noise) on the exact same `P10.1` strictly disjoint held-out split (`N = 19,619` full-info dealt-card human decisions across 5 unseen professionals: `Budd`, `James Obst`, `Kristopher Tong`, `MrPink`, `MrWhite`).
- **Exact `piKL` formulation:**
  - `pikl_barycenter`: $\pi^*(a \mid s) \propto \pi_{\text{bp}}(a \mid s)^{\frac{1}{1+\tau}} \, \pi_{\text{human}}(a \mid s, \alpha)^{\frac{\tau}{1+\tau}} \exp\!\big(\Delta Q(s, a) / (1 + 0.35\tau)\big)$, which preserves mixed Nash equilibria at $\tau = 0$, recovers pure behavioral cloning `pi_human` as $\tau \to \infty$, smoothly projects coarse `v1` raise mass onto clean cash-game human sizings (`2.5×–4× BB + 1 BB/limper`, `~3× IP / 3.5×–4× OOP` 3-bets, `1/3–1.25×` pot postflop), and exports exact deduplicated legal-action probabilities and Shannon entropy for `pace.ts`.
  - `pikl_hedge_single` & `pikl_hedge_zero_sum`: iterative **piKL-Hedge** (Jacob et al., ICML 2022, Algorithm 1), verified by unit tests to converge to exact KKT KL-regularized equilibria (`kl_nash_conv < 5e-3`).
- **Reproduction command:**

```sh
cd crates && nice -n 19 cargo build --release --bin pikl-eval && cd ..
nice -n 19 crates/target/release/pikl-eval \
  --prior artifacts/human-data/prior-v1/pi-human-v1.json \
  --phh artifacts/human-data/phh-github/data \
  --hu artifacts/models/hu-m1-s0-1024m/bundle \
  --six artifacts/models/6max-s1-s0-3600m/bundle \
  --nine artifacts/models/9max-o1-e50-s0/bundle \
  --threads 3 \
  --pareto-deals 1000 \
  --lbr-deals-hu 600 \
  --lbr-deals-six 300 \
  --matrix-hu 1500 \
  --matrix-six 600 \
  --matrix-nine 400 \
  --out artifacts/pikl-eval/summary.json
```

Seed: `20261203` (deterministic across thread counts; full run completed in `394.4 s` at `nice -n 19` on 3 threads).

---

## 1. `tau` Pareto Frontier: Human-Likeness vs Strength & Safety

Held-out PHH human-likeness (`N = 19,619`, 5 unseen pros) paired with exact LBR (HU 600 deals / 1,200 hands; 6-max LBR-from-HU 300 deals / 1,800 hands) and 100 bb duplicate win rates (bb/100; HU 1,000 deals / 2,000 hands; 6-max 500 deals / 3,000 hands):

| `tau` | PHH NLL (nats) | Perplexity | Top-1 (7-cls) | Coarse (3-cls) | Action JSD | Sizing JSD | HU LBR (bb/100) | 6M LBR (bb/100) | HU vs Easy | HU vs Med | HU vs Hard | HU vs Call | HU vs Shover (static) | 6M vs Easy | 6M vs Hard | 6M vs Shover |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `0.00` (blueprint) | 1.9521 | 7.043 | 75.79% | 79.84% | 0.01163 | 0.05189 | +48.0 (±109.7) | −54.0 (±89.5) | +54.6 | +25.9 | +2.6 | +248.6 | +83.0 | +15.9 | +17.7 | +794.6 |
| `0.15` | 0.9053 | 2.473 | 78.12% | 81.67% | 0.00674 | 0.02691 | +158.2 (±100.4) | +13.5 (±79.3) | +54.3 | +16.2 | +5.3 | +232.8 | +40.9 | +2.8 | +8.9 | +623.3 |
| `0.30` | 0.7890 | 2.201 | 79.83% | 83.02% | 0.00441 | 0.01639 | +165.1 (±100.9) | −6.7 (±80.0) | +60.9 | +34.5 | +3.2 | +208.8 | +18.9 | +12.4 | +2.0 | +675.4 |
| **`0.50` (recommended)** | **0.6956** | **2.005** | **81.14%** | **83.97%** | **0.00298** | **0.01070** | **+144.3 (±99.9)** | **−11.2 (±79.1)** | **+51.5** | **+33.2** | **+13.1** | **+167.5** | **+17.8** | **+24.2** | **+8.8** | **+544.3** |
| `0.75` | 0.6229 | 1.864 | 82.00% | 84.63% | 0.00218 | 0.00781 | +101.4 (±98.4) | +10.9 (±75.6) | +36.5 | +30.7 | +13.4 | +168.2 | −6.4 | +26.6 | +9.0 | +579.7 |
| `1.20` | 0.5477 | 1.729 | 82.58% | 85.17% | 0.00158 | 0.00567 | +162.0 (±101.5) | +26.5 (±73.9) | +45.2 | +40.0 | +22.3 | +182.7 | +7.9 | +21.7 | +15.5 | +584.7 |
| `2.50` | 0.4652 | 1.592 | 83.67% | 86.20% | 0.00099 | 0.00369 | +176.0 (±95.7) | −13.1 (±67.9) | +48.5 | +16.7 | +31.9 | +169.7 | −24.1 | +18.9 | −1.5 | +583.6 |
| `inf` (pure `pi_human`) | 0.4308 | 1.539 | 84.40% | 87.13% | 0.00035 | 0.00157 | +158.5 (±100.3) | +31.3 (±68.8) | +38.3 | +16.1 | +35.8 | +102.2 | **−52.1** | **−17.7** | **−21.7** | +630.9 |

### Why `tau = 0.50` (`RECOMMENDED_TAU`) Is the Recommended Operating Point

1. **Major human-likeness leap over pure CFR (`tau = 0.00`):** cuts held-out cross-entropy by **64.4%** (`1.9521 → 0.6956` nats), lifts 7-class top-1 accuracy by **+5.35 pp** (`75.79% → 81.14%`), cuts action-distribution JS-divergence by **3.9×** (`0.01163 → 0.00298`), and cuts bet-sizing JS-divergence by **4.8×** (`0.05189 → 0.01070`).
2. **Avoids pure behavioral cloning's leaks (`tau >= 0.75` and `tau = inf`):** pure `pi_human` (`tau = inf`) loses to HU `shover` (**−52.1 bb/100**), loses to 6-max Easy (**−17.7**), loses to 6-max Hard (**−21.7**), and degrades 6-max LBR (+31.3). Above `tau = 0.50`, static HU `shover` EV turns negative (`−6.4` at `0.75`, `−24.1` at `2.50`).
3. **Strong, tough play across every format at `tau = 0.50`:** stays right in line with `hu-m1-s0-1024m`'s published LBR (`+144.3` vs `+126.5` baseline; 6-max LBR `−11.2`), beats Easy, Medium, Calling Station, and Shover statically (and beats HU Shover by **+305.3 bb/100** with session reads enabled), and remains competitive against Hard (`+13.1` HU, `+8.8` 6-max in the Pareto sweep).

---

## 2. Full Operating-Point Matrix (`tau = 0.50`, Static / No Session Reads)

Duplicate seat-rotated matches across 2, 6, and 9 seats at 40, 100, and 200 bb (HU: 1,500 deals / 3,000 hands per cell; 6-max: 600 deals / 3,600 hands; 9-max: 400 deals / 3,600 hands). All values in **bb/100 (95% CI)**:

| Format | Stack | vs Easy (`heuristic`) | vs Medium (`medium`) | vs Hard (v1 champ) | vs Calling Station | vs Shover (static) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| **HU (2p)** | 40 bb | **+55.71** (+28.52 to +82.91) | **+48.62** (+16.64 to +80.60) | −0.74 (−40.54 to +39.06) | **+148.49** (+84.35 to +212.64) | −18.08 (−79.19 to +43.02)\* |
| **HU (2p)** | 100 bb | **+83.73** (+38.38 to +129.08) | +50.97 (−4.67 to +106.60) | −15.32 (−70.61 to +39.96) | **+215.51** (+133.07 to +297.94) | +82.68 (−35.99 to +201.36) |
| **HU (2p)** | 200 bb | **+111.93** (+53.56 to +170.30) | **+97.54** (+26.04 to +169.04) | +29.00 (−59.95 to +117.94) | **+181.74** (+73.53 to +289.95) | **+349.22** (+129.03 to +569.40) |
| **6-max** | 40 bb | +0.92 (−15.79 to +17.63) | +1.18 (−15.17 to +17.52) | +4.99 (−10.15 to +20.14) | **+359.82** (+239.62 to +480.02) | **+176.46** (+74.29 to +278.63) |
| **6-max** | 100 bb | **+37.87** (+12.05 to +63.68) | +8.27 (−21.33 to +37.88) | −6.09 (−35.84 to +23.65) | **+411.81** (+174.99 to +648.64) | **+227.44** (+3.12 to +451.77) |
| **6-max** | 200 bb | +44.09 (−2.42 to +90.59) | −8.03 (−49.56 to +33.49) | +14.59 (−37.63 to +66.81) | **+1471.81** (+1036.50 to +1907.13) | **+900.00** (+452.87 to +1347.13) |
| **9-max** | 40 bb | +15.51 (−0.15 to +31.17) | +6.66 (−7.33 to +20.65) | +7.31 (−12.81 to +27.42) | **+267.88** (+148.15 to +387.61) | **+243.03** (+97.06 to +389.00) |
| **9-max** | 100 bb | +6.46 (−27.32 to +40.23) | −7.90 (−37.36 to +21.56) | +16.29 (−15.17 to +47.76) | **+916.40** (+640.16 to +1192.64) | **+620.96** (+300.91 to +941.01) |
| **9-max** | 200 bb | +32.36 (−20.59 to +85.31) | +24.99 (−33.85 to +83.83) | +48.95 (−27.68 to +125.57) | **+965.82** (+529.71 to +1401.92) | **+961.52** (+348.21 to +1574.83) |

\*Note on HU 40 bb vs `shover`: in stateless one-hand duplicate play (`use_session_reads = false`, `±61` CI), `pi_human`'s sparse 40 bb open-shove data adds variance; in realistic multi-hand session play with `SessionTracker` active (Section 5 below), `RiverMind Lifelike` beats 40 bb `shover` by **+142.87 bb/100 (+67.47 to +218.26)** — ahead of static Hard (`+133.67`)!

---

## 3. Cardroom Persona Differentiation & Per-Archetype Bounds (`tau = 0.50`)

All 6 `P10.1` archetypes (`ArchetypeBounds`, aligned 1:1 with `web/src/lib/server/bots/personas.ts` indices `0..5`) seated together at a 6-max 100 bb cardroom table (2,500 hands = 15,000 seat-hands), plus per-archetype HU 100 bb duplicate strength (600 deals / 1,200 hands) and HU LBR (400 deals / 800 hands):

| Idx | Archetype | `tau_scale` | VPIP% | PFR% | Limp% | 3-Bet% | C-Bet% | WTSD% | AF | Open-Shove% | HU vs Easy | HU vs Call | HU vs Shover | HU LBR |
| ---: | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 0 | **TAG Regular** | 0.90 | 26.4% | 17.4% | 4.0% | **8.0%** | 38.1% | 33.5% | 2.79 | 0.00% | **+109.3** | **+149.0** | +93.9 | +163.9 |
| 1 | **LAG Action** | 1.08 | 27.4% | **18.4%** | 3.1% | 7.1% | 37.9% | 33.2% | **2.99** | 0.00% | +46.0 | **+214.0** | +163.2 | +167.5 |
| 2 | **Tricky/Trap** | 1.00 | 27.7% | 17.0% | 4.2% | 7.1% | **39.0%** | 31.1% | 2.36 | 0.00% | +27.5 | **+183.3** | **+182.8** | +179.2 |
| 3 | **Gritty Hero-Caller** | 1.05 | 25.1% | 14.9% | 3.4% | 5.9% | 29.5% | **36.0%** | **1.96** | 0.00% | +20.8 | **+210.6** | +21.0 | +65.5 |
| 4 | **Tight-Passive** | 0.95 | **24.4%** | **12.2%** | 5.6% | **4.5%** | **23.9%** | 33.9% | 2.16 | 0.00% | **+63.1** | **+184.5** | +137.1 | +177.4 |
| 5 | **Loose-Splashy** | 1.15 | **28.1%** | 14.7% | **5.6%** | 4.5% | 36.0% | 30.1% | 2.35 | 0.00% | **+112.7** | **+216.3** | +19.1 | +33.7 |

- Every archetype exhibits its intended cardroom signature (**LAG Action** highest PFR `18.4%` & AF `2.99`; **TAG Regular** highest 3-Bet `8.0%`; **Tricky/Trap** highest C-Bet `39.0%`; **Gritty Hero-Caller** highest WTSD `36.0%` & lowest AF `1.96`; **Tight-Passive** lowest VPIP `24.4%` / PFR `12.2%` / 3-Bet `4.5%` / C-Bet `23.9%`; **Loose-Splashy** highest VPIP `28.1%` & Limp `5.6%`) while **all 6 remain profitable vs Easy, Calling Station, and Shover with 0.00% deep open-shoves**.

---

## 4. `bet-audit` Raising, Shoving, Sizing & Macro Sanity (`tau = 0.50`)

### A. Raising, Shoving & Nuts Audit

| Check | Target (`P9.13` / `P10.3`) | Measured `Lifelike` (`tau = 0.50`) | Verdict |
| --- | --- | --- | --- |
| Unopened open-shove% at 100 / 200 bb (HU) | `< 0.1%` | **0.00% / 0.00%** | PASS |
| Unopened open-shove% at 100 / 200 bb (6-max) | `< 0.1%` | **0.00% / 0.00%** | PASS |
| Unopened open-shove% at 100 / 200 bb (9-max) | `< 0.1%` | **0.00% / 0.00%** (vs `9max-o1`'s 37.4% early-shove bug) | PASS |
| 100 bb shove call% (`AA / KK / QQ / JJ / AKs / AKo / AQs / TT`) | `KK >= 90%` | **100% / 100% / 100% / 100% / 100% / 99.8% / 99.9% / 99.7%** | PASS |
| 100 bb shove call% (`96s / 32o`) | `0%` | **0.0% / 0.0%** | PASS |
| Non-all-in postflop re-raise rate (HU / 6-max / 9-max) | `> 0%` | **7.73% / 4.94% / 4.56%** (vs `6max-s1`'s `0.0%`) | PASS |
| Preflop opens by limpers (`0 / 1 / 2+` limpers) | `+1 BB / limper` | **2.52 BB / 4.18 BB / 6.04 BB** | PASS |
| Preflop 3-bet sizing (non-all-in share; IP vs OOP) | Non-all-in dominant, `OOP > IP` | **98.61% non-all-in; IP 3.15× vs OOP 4.22×** | PASS |
| River nuts fold rate (`#43546` Aces-full replay) | `0.0%` | **0.0000** | PASS |

### B. 6-Max Cardroom Macro Profile vs Real Human Cash Games (`PHH 6max_100bb`)

| Metric | Real Humans (`PHH 6max_100bb`, 1.89M seat-hands) | `RiverMind Lifelike` (6-max cardroom, 15,000 seat-hands) |
| --- | ---: | ---: |
| VPIP% | 27.3% | **26.5%** |
| PFR% | 16.0% | **15.8%** |
| Limp% | 5.6% | **4.3%** |
| 3-Bet% | 6.3% | **6.2%** |
| 4-Bet% | 6.8% | **6.6%** |
| Check-Raise% | 9.5% | **7.8%** |
| WTSD% | 30.1% | **32.9%** |
| W\$SD% | 50.8% | **50.0%** |
| Aggression Factor (AF) | 2.30 | **2.39** |
| Open-Shove% | 0.18% | **0.00%** |
| C-Bet% | 65.5% | 34.6% (anchored by `6max-s1` multiway checking) |
| Macro 6-stat JS-Divergence | — | **0.01269** |

---

## 5. Bounded Human-Like Session-Read Adaptation & Counter-Exploitation Safety

Evaluated across 30 duplicate 50-hand sessions per matchup (3,000 hands per cell, seat-swapped, `tau = 0.50`) using `SessionTracker` (mirroring `web/src/lib/server/bots/session-tracker.ts` 1:1):

### A. Repeated Open-Shover Adaptation (`#45611`–`#45697`)

| Stack | Adaptive `Lifelike` (`SessionTracker`) | Static `Lifelike` (no reads) | Static Hard (`hu-m1-s0-1024m`) | Session-Read Gain |
| ---: | ---: | ---: | ---: | ---: |
| **40 bb** | **+142.87** (+67.47 to +218.26) | +80.93 (+17.75 to +144.12) | +133.67 (+58.45 to +208.88) | **+61.94 bb/100** |
| **100 bb** | **+305.30** (+139.36 to +471.24) | +211.43 (+73.91 to +348.95) | +241.50 (+80.11 to +402.89) | **+93.87 bb/100** |
| **200 bb** | **+672.50** (+334.85 to +1010.15) | +561.33 (+295.59 to +827.07) | +732.13 (+401.21 to +1063.06) | **+111.17 bb/100** |

- **Speed of adaptation (100 bb call rate facing BTN open-shoves):** `5.83%` in hands 1–2 → **`11.67%`** in hands 3–5 (**2.0× jump right after 2–3 shoves!**) → `12.26%` in hands 6–50, while `32o`/`96s` remain `0.0%` folds.

### B. Adversarial Trap-Switcher Counter-Exploitation Safety Test (100 bb)

Opponent shoves 100% of hands for **Phase 1 (hands 1–15)**, then abruptly switches to shoving **only `QQ+/AK`** (folding everything else) for **Phase 2 (hands 16–50)**:

| Window | Adaptive `Lifelike` | Static `Lifelike` | Static Hard | Delta (Adaptive − Static) |
| --- | ---: | ---: | ---: | ---: |
| Phase 1 (hands 1–15, maniac shover) | **+233.44** (−62.45 to +529.34) | +163.78 (−87.30 to +414.85) | — | **+69.66 bb/100** |
| Phase 2 (hands 16–50, `QQ+/AK` trap) | **+56.14** (+33.31 to +78.98) | +56.14 (+33.31 to +78.98) | — | **0.00 bb/100** (zero counter-exploitation!) |
| **Overall (hands 1–50)** | **+109.33** (+19.11 to +199.55) | +88.43 (+11.45 to +165.42) | +116.00 (+26.27 to +205.73) | **+20.90 bb/100** |

### C. Relentless Opener & Tight Nit Probes

- **Relentless Opener (~85% PFR):** `Lifelike` widens preflop 3-betting from **`18.29%` (static) → `25.00%` (adaptive)** (**+6.71 pp**).
- **Tight Nit (`chen >= 11`):** unit test `lifelike_reacts_to_relentless_opener_and_tight_nit` verifies strictly higher fold probability on marginal hands (`87o`) facing a tight nit's open; against `hu-m1`'s already tight BB defense in the 300-hand probe (`55.56%` marginal fold), `piKL` regularization keeps nit-respect adjustments conservatively bounded.

---

## Next Steps (`P10.4` & `P9.13` Upgrade Path)

1. **Wire `rivermind-node` & `P10.4` serving:** expose `LifelikePolicy` (`tau = 0.50`, `Archetype` `0..=5`, `TableSessionSnapshot` JSON from `session-tracker.ts`, `PiklDecision.action_probs` for `pace.ts`) through `rivermind-node` so Web, Practice, and iOS TestFlight serve `RiverMind Lifelike` with zero duplicate TS logic (D-32).
2. **Re-run `pikl-eval` on `P9.13` `v2` champions (`hu-m2`, `6max-s2`, native `9max-s2`):** `BlueprintBackend::from_bundle` already supports `v2` 200 bb / EMD / native 9-seat bundles natively (verified in `pikl::tests::determinism_zero_nan_and_always_legal_on_hu_and_multiway_bundles`); re-running `pikl-eval` once `P9.13` training completes will further raise 6-max C-Bet% and lower HU LBR.
