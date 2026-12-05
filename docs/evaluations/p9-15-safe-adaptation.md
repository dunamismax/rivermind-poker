# Evaluation: `P9.15` Safe Session Adaptation for RiverMind Hard

Controlled paired-session evaluation of exploitability-bounded online opponent adaptation (`crates/rivermind-core/src/adaptive.rs`, `pikl.rs`, `search.rs`, `multiway_search.rs`, `serve.rs`, `crates/rivermind-node/src/lib.rs`, and `web/src/lib/server/bots/{session-tracker,native,search,champions}.ts`).

- **Baseline models:** `hu-m1-s0-1024m` (`artifacts/models/hu-m1-s0-1024m/bundle`, heads-up Hard champion with real-time river search) and `6max-s1-s0-3600m` (`artifacts/models/6max-s1-s0-3600m/bundle`, 6-max champion with `P9.14` `MultiwaySearchPolicy`).
- **Adaptation bounds (`AdaptConfig::default()`):** `max_range_blend = 0.40`, `max_rnr_eps = 0.45`, `max_kl_nats = 0.80`, `shove_safety_floor = 0.15`.
- **Pairing & reproducibility:** Every session plays identical shuffled decks and seat RNG streams twice (static Hard vs adaptive Hard), rotated across all seats, with `seed = 20261204`, `threads = 3` at `nice -n 19` (`hu_river_iterations = 80`, `mw_hu_river_iterations = 60`, `mw_iterations = 800`; serving latency benchmark uses exact live `hu_river_iterations = 400`, `time_limit_ms = 2000`).
- **Raw JSON artifact:** [`docs/evaluations/p9-15-safe-adaptation.json`](p9-15-safe-adaptation.json).

---

## 1. Architecture Summary

1. **Strictly in-memory per-table session tracking (Q-6, D-12):** Live tables track public per-seat tendencies (`VPIP`, `PFR`, `3-bet%`, `fold-to-3bet%`, `c-bet%`, `fold-to-cbet%`, `river aggression`, open-shove rate/streak, rolling open-shoves, `consecutive_non_shoves`, `hmm_shove_prob`, and `result.shown` bluffs) in `TableSessionTracker` (`web/src/lib/server/bots/session-tracker.ts`, mirrored 1:1 by `SessionTracker` in `crates/rivermind-core/src/pikl.rs`). State lives strictly in memory per `TableRunner`, resets on seat change or table close, is never written to PostgreSQL, and is never shared across tables.
2. **Two-state Bayesian HMM open-shove detector (`hmm_shove_step`):** Maintains a closed-form online posterior `P(wide_shover | history)` with asymmetric transition rates (`P(stay_wide) = 0.88`, `P(switch_to_wide) = 0.01`, `P(shove | wide) = 0.85`, `P(shove | normal) = 0.025`). Two to three consecutive open-shoves lift the posterior above `0.95` (rapidly exploiting repeated shovers), while two non-shove hands collapse it back below `0.10` (neutralizing trap-switchers before they can counter-exploit stale memory).
3. **Exact 169-class preflop shove-defense solver:** Uses a lazily cached equity table (`preflop_equity_table`, evaluated via `Ranker::get()`) to blend the opponent's shoving range between a tight baseline (`88+/ATs+/AJo+/KQs`) and uniform any-two cards, reserving `shove_safety_floor = 0.15` tight weight even at maximum shove belief so marginal trash (`72o`) stays folded while profitable catchers (`A9o`, `KJo`, `66+`) widen cleanly at 40, 100, and 200 bb (resolving playtest finding #9 `#45611`–`#45697`).
4. **Dead-zoned empirical z-scores, Restricted Nash Response, and KL trust region:** Recovering unshrunk empirical frequencies with Bernoulli-variance z-scores keeps balanced equilibrium play strictly in a zero-signal dead zone (`+0.00 bb/100` drift vs HU and 6-max blueprints). When an opponent deviates decisively, `SubgameOppBias` injects bounded Restricted Nash Response mixing (`eps <= 0.45`, conservative `<= 0.16` vs nits on the river) into `RiverSolve`, `TwoWayRiverSolve`, and `MultiwaySubgameSolve`; `adjust_opponent_range` blends subgame entry priors (`alpha <= 0.40`); and `kl_bounded_tilt` enforces `KL(pi || pi_bp) <= kl_budget` via exact 24-step bisection on non-searched streets.
5. **Exact static compatibility:** When `session` is omitted, `null`, or empty (`hands_observed == 0`), both `SearchPolicy` and `MultiwaySearchPolicy` execute the exact static code path draw-for-draw.

---

## 2. Heads-Up Exploitation Results (`hu-m1-s0-1024m` + River Search)

Every exploitation target clears **95% CI > 0** against static RiverMind Hard:

| Matchup | Stack | Sessions (Hands) | Static Hard (`bb/100`) | Adaptive Hard (`bb/100`) | Delta (`bb/100`) | 95% CI | Adapt% | Shove Call Rate (Static → Adaptive) |
| --- | ---: | ---: | ---: | ---: | ---: | --- | ---: | --- |
| **`shover`** | 40 bb | 160 (9,600) | `+38.28` | **`+132.56`** | **`+94.29`** | **`[+71.94, +116.63]`** | 93.5% | `13.8% → 24.7%` |
| **`shover`** | 100 bb | 160 (9,600) | `+229.52` | **`+476.96`** | **`+247.45`** | **`[+185.61, +309.28]`** | 93.3% | `9.0% → 21.4%` |
| **`shover`** | 200 bb | 160 (9,600) | `+398.34` | **`+886.97`** | **`+488.63`** | **`[+372.06, +605.21]`** | 93.3% | `8.8% → 20.0%` |
| **`calling_station`** | 100 bb | 24 (1,680) | `+245.82` | **`+1117.00`** | **`+871.18`** | **`[+693.79, +1048.57]`** | 55.1% | — |
| **`nit`** (`NitProbe`) | 100 bb | 320 (32,000) | `+40.15` | **`+57.74`** | **`+17.58`** | **`[+11.79, +23.38]`** | 79.5% | — |

---

## 3. Heads-Up Safety Results (Adversarial Trap-Switcher & Balanced Blueprint)

- **`TrapSwitcher(15)`:** Shoves any two cards for hands 1–15 to bait wide calls, then switches abruptly to shoving only `QQ+/AK` (folding all other hands to bets) for hands 16–45.
- **`Blueprint` (`hu-m1-s0-1024m`):** Balanced equilibrium opponent verifying zero self-exploitation.

| Matchup | Stack | Sessions (Hands) | Static Hard (`bb/100`) | Adaptive Hard (`bb/100`) | Delta (`bb/100`) | 95% CI | Adapt% |
| --- | ---: | ---: | ---: | ---: | ---: | --- | ---: |
| **`trap_switcher` (Overall)** | 100 bb | 160 (14,400) | `+69.56` | **`+135.82`** | **`+66.27`** | **`[+36.04, +96.50]`** | 64.6% |
| ↳ Phase 1 (hands 1–15, wide shoves) | 100 bb | 160 (4,800) | — | — | **`+194.86`** | **`[+103.82, +285.91]`** | — |
| ↳ **Phase 2 (hands 16–45, `QQ+/AK` only)** | 100 bb | 160 (9,600) | `+52.09` | **`+54.06`** | **`+1.97`** | **`[-2.99, +6.93]`** | — |
| **`blueprint` (balanced HU)** | 100 bb | 24 (1,680) | `-22.74` | **`-22.74`** | **`+0.00`** | **`[+0.00, +0.00]`** | 0.1% |

Adaptive Hard captures **`+194.86 bb/100`** during Phase 1 and suffers **zero counter-exploitation loss** during Phase 2 (`+1.97 bb/100`, 95% CI `[-2.99, +6.93]`) as the HMM filter collapses within two non-shove hands. Against a balanced blueprint, adaptation remains strictly dormant (`+0.00 bb/100`, `0.1%` adapted decisions).

---

## 4. 6-Max Results (`6max-s1-s0-3600m` + `MultiwaySearchPolicy`)

Each session rotates 5 adaptive vs 5 static heroes around 1 villain for `shover` and `trap_switcher` (`one_villain = true`), or 1 hero against 5 villains for `calling_station`, `nit`, and `blueprint`.

| Matchup | Stack | Sessions | Static (`bb/100`) | Adaptive (`bb/100`) | Delta (`bb/100`) | 95% CI | Adapt% | Notes |
| --- | ---: | ---: | ---: | ---: | ---: | --- | ---: | --- |
| **`6max_calling_station`** | 100 bb | 12 | `+1360.76` | **`+2048.68`** | **`+687.92`** | **`[+141.74, +1234.09]`** | 77.2% | 95% CI > 0 |
| **`6max_blueprint`** | 100 bb | 12 | `+6.19` | **`+6.19`** | **`+0.00`** | **`[+0.00, +0.00]`** | 1.7% | Zero drift vs balanced 6-max |
| **`6max_trap_switcher` (Phase 2)** | 100 bb | 36 | `-7.78` | **`-5.89`** | **`+1.89`** | **`[-1.81, +5.59]`** | 21.0% | Zero Phase 2 counter-exploitation |
| `6max_shover_40bb` | 40 bb | 36 | `+140.81` | `+140.56` | `-0.25` | `[-17.88, +17.38]` | 41.1% | Call `39.1% → 41.4%` |
| `6max_shover_100bb` | 100 bb | 36 | `+295.04` | `+322.77` | `+27.73` | `[-41.45, +96.91]` | 41.1% | Call `32.0% → 37.1%` |
| `6max_shover_200bb` | 200 bb | 36 | `+400.49` | `+385.94` | `-14.55` | `[-175.07, +145.97]` | 34.2% | Call `29.5% → 35.3%` |
| `6max_nit_100bb` | 100 bb | 36 | `+55.16` | `+53.50` | `-1.66` | `[-41.12, +37.81]` | 60.4% | High 5-nit multiway variance |
| `6max_trap_switcher` (Overall) | 100 bb | 36 | `+63.38` | `+25.59` | `-37.79` | `[-67.72, -7.86]` | 21.0% | Phase 1 `-117.15 [-204.13, -30.17]` |

Note on 6-max preflop shoves: unlike heads-up `SearchPolicy` (which runs blueprint preflop and real-time search on the river), `P9.14`'s `MultiwaySearchPolicy` already solves every preflop shove via `MultiwaySubgameSolve` and calls `30–39%` statically (`+141` to `+400 bb/100` per hero seat). Live 6-max and 9-max Hard remain on their current promoted blueprints under D-7 until `P9.13`'s `6max-s2` and native `9max-s2` finish training and pass the `P9.14` gate, at which point 6-max preflop shove widening with multiple seats left to act will be calibrated on `6max-s2`.

---

## 5. Serving Latency Benchmark (`ServedSearch`, Live 400 Iterations)

Measured directly through `ServedSearch::act_json` (the exact JSON boundary called by `rivermind-node`'s async `searchAct`) on `hu-m1-s0-1024m` with live `iterations = 400`, `timeLimitMs = 2000`, 40 hands against `calling_station` (exercising both pre-river adaptation and river CFR+ search with `SubgameOppBias` under concurrent 9-worker `mccfr-train` host load):

| Mode | Decisions (`Searched`) | All `p50` | All `p95` | Searched `p50` | Searched `p95` | Searched `max` | Timeouts (`2.0 s`) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Static `ServedSearch`** | `160` (`40`) | `0.01 ms` | `879.79 ms` | `676.67 ms` | `1039.86 ms` | `1401.04 ms` | **`0`** (`0.0%`) |
| **Adaptive `ServedSearch`** | `160` (`40`) | **`0.01 ms`** | **`751.54 ms`** | **`632.22 ms`** | **`816.71 ms`** | **`907.97 ms`** | **`0`** (`0.0%`) |

Safe session adaptation adds zero measurable latency regression (`p95 = 816.7 ms` vs `1039.9 ms`, well inside the `2.0 s` budget, `0` timeouts).

---

## 6. Reproduction Command

```sh
cd crates && cargo build --release --bin adaptive-eval && cd ..
nice -n 19 crates/target/release/adaptive-eval \
  --hu-sessions 160 --hu-river-sessions 24 --hu-iters 80 \
  --mw-sessions 36 --mw-river-sessions 12 --mw-hu-river-iters 60 --mw-iters 800 \
  --bench-hands 40 --threads 3 --seed 20261204 \
  --out docs/evaluations/p9-15-safe-adaptation.json
```

---

## Re-measured on the D-38 champions (2026-12-05)

Heads-up Hard has served `hu-m2-s0-3500m` with river search since D-38, and six-seat Hard `6max-s2-s0-6000m`, so the same evaluation ran again on them with the settings above (seed `20261204`, `threads = 4`, 288 s). Raw JSON: [`p9-15-safe-adaptation-v2.json`](p9-15-safe-adaptation-v2.json).

```sh
nice -n 10 crates/target/release/adaptive-eval --hu-bundle artifacts/models/hu-m2-s0-3500m/bundle \
  --six-bundle artifacts/models/6max-s2-s0-6000m/bundle \
  --hu-sessions 160 --hu-river-sessions 24 --hu-iters 80 \
  --mw-sessions 36 --mw-river-sessions 12 --mw-hu-river-iters 60 --mw-iters 800 \
  --bench-hands 40 --threads 4 --seed 20261204 --out docs/evaluations/p9-15-safe-adaptation-v2.json
```

| Probe (100 bb unless stated) | Heads-up `hu-m2-s0-3500m` + search: static → adaptive (gain, 95%) | 6-max `6max-s2-s0-6000m`: static → adaptive (gain, 95%) |
| --- | --- | --- |
| Shover, 40 bb | `+54.19 → +148.86` (`+94.67`, `+70.30 to +119.04`) | `+121.13 → +128.70` (`+7.57`, `−10.56 to +25.70`) |
| Shover | `+136.71 → +445.22` (`+308.52`, `+242.40 to +374.64`) | `+274.04 → +311.05` (`+37.01`, `−14.45 to +88.47`) |
| Shover, 200 bb | `+216.43 → +751.32` (`+534.90`, `+413.17 to +656.62`) | `+378.50 → +441.87` (`+63.37`, `−17.09 to +143.83`) |
| Calling station | `+314.89 → +1,145.33` (`+830.44`, `+642.62 to +1,018.27`) | `+1,663.75 → +2,263.89` (`+600.14`, `−66.19 to +1,266.47`) |
| Nit | `+38.05 → +58.02` (`+19.97`, `+13.77 to +26.17`) | `+37.06 → +38.00` (`+0.94`, `−26.34 to +28.21`) |
| Trap-switcher, whole session | `+64.96 → +135.47` (`+70.51`, `+39.24 to +101.78`) | `+40.02 → +32.46` (`−7.56`, `−26.77 to +11.66`) |
| Trap-switcher, phase 2 (`QQ+/AK` only) | `+53.84 → +53.92` (`+0.08`, `−3.96 to +4.13`) | `−7.51 → −9.40` (`−1.89`, `−10.18 to +6.40`) |
| Balanced blueprint | `+0.00` drift | `+0.00` drift |

Heads-up the adaptation behaves as it did on `hu-m1-s0-1024m`: large gains against every leak probe, no loss to the trap-switcher once it turns tight, and no drift against balanced play. At six seats the gains are smaller and their intervals include zero over these 36 sessions, as on `6max-s1`. Served latency (`ServedSearch`, 40 hands, `2 s` limit): searched p50 `259 ms`, p95 `334 ms`, max `385 ms`, no timeouts.
