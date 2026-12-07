# Evaluation: `P9.14` Multiway Real-Time Depth-Limited Search (6-Max & 9-Max)

Controlled evaluation of Pluribus-style multiway real-time depth-limited subgame solving (`crates/rivermind-core/src/multiway_search.rs`, Brown & Sandholm 2019) wired through `duplicate.rs`, `lbr.rs`, `registry.rs`, `serve.rs` (`ServedMultiwaySearch`) and `crates/rivermind-node` (`multiwaySearchOpen`, `multiwaySearchDescribe`, `multiwaySearchNewHand`, `multiwaySearchAct`).

- **Baseline models:** `6max-s1-s0-3600m` (`artifacts/models/6max-s1-s0-3600m/bundle`, 6-max champion) and `9max-o1-e50-s0` (`artifacts/models/9max-o1-e50-s0/bundle`, 9-max champion). Both v1 (`6max-s1`, `9max-o1`) and v2 (`6max-s2`, native `9max-s2`) serving bundles are supported and verified by unit and `ServedMultiwaySearch` parity tests.
- **Settings (`multiway-search`, default):** `hu_river_iterations = 150`, `multiway_iterations = 1600`, `preflop_shove_iterations = 2000`, `turn = false`, `flop = false`, `preflop_unequal = true`, `floor = 0.002`, `unequal_stack_threshold = 0.25`, `continuation_biases = 4` (`Blueprint`, `Fold ×5`, `Call ×5`, `Raise ×5`), `time_limit = None` for offline evaluation (`timeLimitMs = 1500` for serving benchmark).
- **Seed & concurrency:** `seed = 20261204`, `threads = 3` at `nice -n 19` (measured alongside concurrent 9-worker `mccfr-train` runs on the same host).
- **Raw JSON artifact:** [`docs/evaluations/p9-14-multiway-search.json`](p9-14-multiway-search.json).

---

## 1. Architecture Summary

1. **Public multiway belief tracking (`compute_multiway_beliefs`):** replays all public actions prior to the subgame root through `MultiwayPolicy::probe` (leaving blueprint tokens, statistics and caller RNG untouched so timed-out search plays the blueprint draw-for-draw) and `EarlyTable` for legacy `9max-o1` early seats, flooring updates at `floor` (widened smoothly when an opponent open-shoves far below the blueprint's symmetric depth class).
2. **Exact 2-way postflop river solver (`TwoWayRiverSolve`):** when a 3-to-9-seat pot narrows to two live players on the river (the most common postflop configuration and the exact regime probed by LBR-from-HU), solves all 1,081 hands exactly via CFR+ using `search::Board::{fold, showdown}` with exact dead-money zero-sum shift (`start_pot / 2 + added`), exact off-tree action embedding, and full `SearchModel` export for `lbr.rs`.
3. **Pluribus multiway Monte Carlo Linear CFR (`MultiwaySubgameSolve`):** solves 3-to-9-way postflop subgames and preflop unequal-stack / all-in shove decisions directly on real `HandState` chips with exact side pots (`pots::build_pots`), sparse action pruning, a dedicated exact hero-hand slot (zero card-abstraction aliasing for hero), and `k = 4` Pluribus biased blueprint continuation rollouts (`Blueprint`, `Fold`, `Call`, `Raise`) at depth-limited street boundaries.
4. **Opt-in depth-limited turn & flop modes (`TwoWayTurnSolve`, `multiway-turn-search`, `multiway-flop-search`):** strictly zero-sum 2-way depth-limited turn solving with precomputed `CachedRiverSubtree` and `k = 4` opponent continuation biases, plus multiway flop depth-limited solving. Ready to re-benchmark once `P9.13` `6max-s2` and native `9max-s2` blueprints complete training.

---

## 2. Unequal-Stack Matchup: `150 bb vs 35 bb Shover` (400 Deals Each)

Directly measures the 2026-12-02 playtest defect (`#45658` / `bet-audit` Part C) where a 35 bb short stack open-shoving at a 150 bb table mapped onto a 100 bb `"a"` token whenever deep stacks remained behind. Each deal rotates the 35 bb `Shover` through every seat (`2,400` hands at 6-max; `3,600` hands at 9-max). Reported `bb/100` is the mean profit per 150 bb hero seat against the shover.

| Format | Policy | bb/100 (per hero seat) | 95% CI | Call/Iso Rate vs Shove | Shove Calls / Spots | Delta vs Blueprint |
| --- | --- | --- | --- | --- | --- | --- |
| **6-max** (`6max-s1-s0-3600m`) | Blueprint alone | `−0.94` | `−15.48 to +13.61` | `4.76%` | `357 / 7,500` | — |
| **6-max** (`6max-s1-s0-3600m`) | **`multiway-search`** | **`+73.22`** | **`+44.71 to +101.73`** | **`39.12%`** | `3,119 / 7,973` | **`+74.16 bb/100`** |
| **9-max** (`9max-o1-e50-s0`) | Blueprint alone | `+11.45` | `+0.33 to +22.56` | `7.61%` | `1,294 / 17,008` | — |
| **9-max** (`9max-o1-e50-s0`) | **`multiway-search`** | **`+80.67`** | **`+62.98 to +98.36`** | **`34.89%`** | `6,187 / 17,735` | **`+69.22 bb/100`** |

Both 6-max and 9-max show decisive, non-overlapping 95% CI improvements (**`+74.16`** and **`+69.22 bb/100`** per hero seat — equivalent to **`+370.8`** and **`+553.8 bb/100`** combined table gain against the 35 bb shover), while unit tests verify `KK` calls/iso-shoves `>95%` facing a 35 bb shove with four 150 bb stacks behind and `32o` folds `>95%`, and `AdAc` calls `>99%` facing a river shove on `Qd 8c 8d As Kd` (`#43546`) while `6h5h` folds `>95%`.

---

## 3. LBR-from-HU Exploitability (500 Deals Each, 100 bb)

Paired LBR-from-HU (`crates/rivermind-core/src/lbr.rs`, identical deals and seeds `20261224` / `20261225`, `3,000` hands at 6-max and `4,500` hands at 9-max).

| Format | Policy | Paired LBR bb/100 | 95% CI | Plain LBR bb/100 | River Raises / All-ins by LBR | Delta vs Blueprint |
| --- | --- | --- | --- | --- | --- | --- |
| **6-max** (`6max-s1-s0-3600m`) | Blueprint alone | `+84.89` | `+36.37 to +133.41` | `+58.00` | `74 / 29` (`23` folds) | — |
| **6-max** (`6max-s1-s0-3600m`) | **`multiway-search`** | **`+72.93`** | `+24.10 to +121.77` | **`+52.79`** | `55 / 23` (`48` folds) | **`−11.96 bb/100`** |
| **9-max** (`9max-o1-e50-s0`) | Blueprint alone | `+55.84` | `+27.72 to +83.96` | `+75.46` | `66 / 40` (`26` folds) | — |
| **9-max** (`9max-o1-e50-s0`) | **`multiway-search`** | **`+39.11`** | `+4.52 to +73.70` | **`+8.36`** | `47 / 28` (`52` folds) | **`−16.73 bb/100`** |

Multiway search lowers LBR-from-HU at both formats (`−11.96 bb/100` at 6-max and `−16.73 bb/100` at 9-max) and forces LBR to fold twice as often on the river (`23 → 48` at 6-max, `26 → 52` at 9-max) while cutting LBR's river raises and shoves.

### Turn-Search Ablation (`multiway-turn-search`, 40–100 Deals)

A controlled 100-deal / 40-deal-LBR ablation of `turn = true` (`TwoWayTurnSolve`, `hu_turn_iterations = 36`, `hu_turn_rivers = 2`) on `6max-s1-s0-3600m` measured higher LBR (`+262.07`, `+60.95 to +463.19` vs blueprint `+93.68` on 40 deals) and 4.3× slower searched latency (`p95 = 773.9 ms` vs `182.3 ms`), mirroring the `P9.12` heads-up finding that low-sample turn search over a coarse v1 river blueprint adds noise. Consequently, `turn = false` is the default for `multiway-search`, while `multiway-turn-search` and `multiway-flop-search` remain wired for evaluation on `P9.13`'s finer `6max-s2` and native `9max-s2` blueprints.

---

## 4. Duplicate Match vs Blueprint Alone (2,000 Deals Each, 100 bb Equal Stacks)

Candidate sits in 1 seat against `K − 1` copies of the blueprint, rotated through all seats (`12,000` hands at 6-max; `18,000` hands at 9-max).

| Format | Matchup | Deals (Hands) | bb/100 | 95% CI | Searched Decisions | Breakdown (`hu_river / mw_river / preflop`) |
| --- | --- | --- | --- | --- | --- | --- |
| **6-max** | `multiway-search` vs `6max-s1-s0-3600m` | `2,000` (`12,000`) | `−1.48` | `−15.81 to +12.86` | `1,723 / 18,542` (`9.3%`) | `1,389 / 245 / 89` |
| **9-max** | `multiway-search` vs `9max-o1-e50-s0` | `2,000` (`18,000`) | **`+10.99`** | `−14.62 to +36.60` | `2,633 / 24,526` (`10.7%`) | `1,303 / 372 / 958` |

At equal 100 bb stacks, `multiway-search` acts on ~9–11% of decisions (rivers and preflop all-ins), leading `9max-o1-e50-s0` by `+10.99 bb/100` (countering early-table open-shoves) and scoring flat (`−1.48 ± 14.3`) against the 3.6B-iteration `6max-s1-s0-3600m` blueprint within 2,000 deals. Under D-7, live 6-max and 9-max Hard remain on their current promoted champions until `P9.13`'s `6max-s2` and native `9max-s2` finish training and pass a full multi-thousand-deal promotion gate (`blueprint evaluate --level multiway-search` + `blueprint lbr --level multiway-search` + `blueprint level`).

---

## 5. Serving Latency, Timeouts & Memory (`ServedMultiwaySearch`)

Measured directly through `ServedMultiwaySearch::act_json` (exact JSON round-trip used by `rivermind-node`'s async worker-thread `multiwaySearchAct`, 150 hands per format mixing 100 bb equal stacks and 150 bb vs 35 bb unequal stacks, hard `timeLimitMs = 1500`, under 9-worker background training load):

| Format | Decisions (`Searched`) | All `p50` | All `p95` | Searched `p50` | Searched `p95` | Searched `p99` | Max | Timeouts (`1.5 s` limit) |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **6-max** | `1,458` (`167`) | `0.04 ms` | `77.74 ms` | `68.16 ms` | **`182.31 ms`** | `198.42 ms` | `212.23 ms` | **`0.0%`** (`0 / 167`) |
| **9-max** | `2,069` (`368`) | `0.04 ms` | `72.19 ms` | `7.43 ms` | **`168.87 ms`** | `179.38 ms` | `447.96 ms` | **`0.0%`** (`0 / 368`) |

- **Latency margin:** `p95 <= 182.3 ms` (**>10× inside** `ubuntu-vm`'s `<= 2.0 s` serving budget), `max <= 448.0 ms`, and `0.0%` timeout rate.
- **Event-loop safety:** `rivermind-node`'s `multiwaySearchAct` executes on a dedicated Rust worker thread via `napi_create_threadsafe_function` with `catch_unwind` panic isolation (zero Node event-loop blocking).
- **Memory:** `ServedMultiwaySearch` reuses process-wide copy-on-write memory-mapped bundles via `shared_any_bundle` (zero duplicate bundle copies); each active subgame solve uses ~100–300 KB of transient working memory (`TwoWayRiverSolve` ~200 KB; `MultiwaySubgameSolve` ~100 KB). (The standalone eval CLI peaked at 2.81 GiB RSS only because `multiway-search-eval` opened three separate handles to the 950 MB `6max-s1` bundle across `main`, `Models`, and `ServedMultiwaySearch` in one process.)

---

## 6. Reproduce

```sh
cd crates && cargo build --release --bin multiway-search-eval
cd .. && nice -n 19 crates/target/release/multiway-search-eval \
  --deals 2000 --lbr-deals 500 --shover-deals 400 --bench-hands 150 \
  --threads 3 --seed 20261204 \
  --out docs/evaluations/p9-14-multiway-search.json
```

Once `P9.13` finishes training `6max-s2` and native `9max-s2`, run the full promotion gate with:

```sh
nice -n 19 crates/target/release/blueprint evaluate artifacts/models/<6max-s2>/bundle \
  --level multiway-search --name <6max-s2>-mw-search --deals 10000 --threads 3 \
  --against bundle:artifacts/models/<6max-s2>/bundle@100 --against heuristic@100 --against calling_station@100
nice -n 19 crates/target/release/blueprint lbr artifacts/models/<6max-s2>/bundle \
  --level multiway-search --name <6max-s2>-mw-search-lbr --deals 5000 --threads 3
```

---

## 7. Preview on the unpromoted v2 `6max-s2-s0-6000m` (2026-12-04)

**A preview, not the gate.** `6max-s2-s0-6000m` (`artifacts/models/6max-s2-s0-6000m/bundle`, [its report](6max-s2-s0-6000m.md)) is trained and exported but not promoted: its promotion waits on the owner's decision about the inconclusive 100 bb head-to-head (`P9.13`). This run repeats sections 2 to 5 at 6-max, with the same sizes, seed (`20261204`) and settings (`multiway-search`, `turn = false`), on the v2 bundle, through `multiway-search-eval --six-only` (`83b9dbb`; the report records `7a7aabe`, whose `crates/` are the same). It ran at `threads = 3`, `nice -n 19`, beside the 5-worker native `9max-s2` training run. Nine-seat cells wait for native `9max-s2`. Raw JSON: [`p9-14-multiway-search-6max-s2-preview.json`](p9-14-multiway-search-6max-s2-preview.json).

| Measure (6-max) | v1 `6max-s1-s0-3600m` (sections 2–5) | v2 `6max-s2-s0-6000m` (preview) |
| --- | --- | --- |
| 100 bb duplicate, `multiway-search` vs its blueprint (2,000 deals, 12,000 hands) | `−1.48` (`−15.81 to +12.86`) | `+3.04` (`−13.48 to +19.56`); searched `1,319 / 17,230` decisions (`1,094` HU river, `171` multiway river, `54` preflop) |
| 150 bb vs 35 bb shover, blueprint alone (400 deals) | `−0.94` (`−15.48 to +13.61`), call `4.76%` | `−12.34` (`−26.38 to +1.69`), call `4.38%` |
| 150 bb vs 35 bb shover, `multiway-search` | `+73.22` (`+44.71 to +101.73`), call `39.12%` | **`+81.74` (`+53.80 to +109.69`), call `42.07%`** |
| Shover gain from search | `+74.16` | **`+94.08`** |
| LBR-from-HU, blueprint (500 deals, 3,000 hands; paired / plain) | `+84.89` / `+58.00` | `+69.54` (`+25.62 to +113.45`) / `+43.00` |
| LBR-from-HU, `multiway-search` (paired / plain) | `+72.93` / `+52.79` | `+63.16` (`+15.14 to +111.19`) / `+32.08` |
| LBR change from search (paired) | `−11.96` | `−6.38` |
| LBR's river folds / raises / all-ins against search | `48` / `55` / `23` | `27` / `36` / `22` (`45` ranges emptied) |
| Served search latency (`ServedMultiwaySearch`, 150 hands, `1.5 s` limit): searched p50 / p95 / p99 / max | `68.2` / `182.3` / `198.4` / `212.2 ms` | `138.5` / `403.5` / `572.0` / `715.6 ms` |
| Timeouts | `0 / 167` | `0 / 165` |

**Reading it.**

- Search does what it did on v1, a little more strongly: against the 35 bb shover it turns the v2 blueprint's `−12.34` into `+81.74` (`+94.08`, intervals far apart), and it lowers LBR-from-HU again (`−6.38` paired, `−10.92` plain), now from the v2 blueprint's lower starting point (`+69.54` against v1's `+84.89` on these 500 deals; the 100,000-deal figures are `+67.16` and `+77.14`).
- Against its own blueprint at equal 100 bb stacks, search is flat (`+3.04 ± 16.5`), as on v1. The raised gate asks for `95% CI > 0` there; 2,000 deals cannot show a gain this small, so the gate's 10,000-deal run decides it.
- Searched decisions take about twice as long on v2 (`p95 403.5 ms`, `max 715.6 ms`), likely from the larger v2 graphs (862M slots, with more raise sizes and a 200 bb class) and a busier machine (the 9-max trainer at 5 workers). That is still inside `ubuntu-vm`'s `p95 ≤ 2.0 s` budget with no timeouts, but it should be measured again on `ubuntu-vm` itself with several tables at once before `P9.14` goes live.

Reproduce:

```sh
nice -n 19 crates/target/release/multiway-search-eval --six artifacts/models/6max-s2-s0-6000m/bundle --six-only \
  --deals 2000 --lbr-deals 500 --shover-deals 400 --bench-hands 150 --threads 3 --seed 20261204 \
  --out docs/evaluations/p9-14-multiway-search-6max-s2-preview.json
```

---

## 8. The gate on the six-seat champion `6max-s2-s0-6000m` (2026-12-05, run 8)

`6max-s2-s0-6000m` is the six-seat champion since D-38, so its search level was put to the raised gate with `blueprint evaluate --level multiway-search` (10,000 duplicate deals a matchup, seed 0, 3 threads, `nice -n 19`, 467 s) and `blueprint lbr --level multiway-search` (5,000 deals, 984 s), then recorded with `blueprint level`. Settings are the evaluation's (no time limit): `multiway_iterations 1600`, `preflop_shove_iterations 2000`, `hu_river_iterations 150`, `preflop_unequal`, `turn = false`. Both ran from `crates/` at `4d67ce7` (the reports say `dirty` because another session's uncommitted `web/` files were in the shared checkout).

| Gate check (100 bb) | Blueprint alone ([served](6max-s2-s0-6000m-served.md), 20,000 deals) | `multiway-search` ([report](6max-s2-s0-6000m-mw-search.md), 10,000 deals) | Outcome |
| --- | --- | --- | --- |
| RiverMind Easy | `+73.96` (`+62.36 to +85.55`) | **`+106.97` (`+89.65 to +124.28`)** | passed |
| Calling station | `+644.89` (`+585.14 to +704.64`) | **`+754.25` (`+670.49 to +838.00`)** | passed |
| **Its own blueprint** | — | **`+2.21` (`−4.64 to +9.06`)** | **inconclusive** |
| LBR-from-HU | `+67.16` (`+63.99 to +70.33`, 100,000 deals) | `+58.95` (`+44.51 to +73.39`, 5,000 deals, [report](6max-s2-s0-6000m-mw-search-lbr.md)) | passed |

**Recorded inconclusive** (`docs/models.md`); `champions.json` is unchanged, so 3–6 seat Hard keeps playing the blueprint alone. Against its blueprint the search acted at `6,306` of `85,309` decisions (`5,191` heads-up rivers, `857` multiway rivers, `258` pre-flop all-ins); by position it won on the button (`+35.07`) and cutoff (`+32.61`) and lost in the blinds (`−37.48`, `−27.99`). As at 2,000 deals (section 7, `+3.04`), the edge over the blueprint at equal stacks is small: 10,000 deals bound it below about `+9`, and a gain of `+2` would need several hundred thousand deals to show without a variance-reduction method for multiway play (AIVAT is heads-up only here). Search's clear gains are elsewhere: `+33` against Easy and `+109` against the calling station over the blueprint alone, a lower LBR point estimate (`−8.2`), and the unequal-stack `150 bb vs 35 bb shover` (`−12.34 → +81.74`, section 7). The `ubuntu-vm` multi-table latency check waits on the owner's decision, since nothing searching is served until a level passes or is accepted.

**A larger, independent sample** (planned before it ran, the only re-run): 40,000 deals on seed 1, the same three matchups ([report](6max-s2-s0-6000m-mw-search-40k.md), 2,015 s), recorded with the same LBR report: Easy **`+108.95` (`+100.22 to +117.67`)**, calling station **`+776.37` (`+734.61 to +818.13`)**, its own blueprint **`+2.86` (`−0.66 to +6.37`)**, inconclusive again. Together the two samples put the gain over the blueprint at about `+2.7` bb/100, too small to show without multiway variance reduction; it rests with the owner (Q-24).

## 9. Search on the native nine-seat `9max-s2-s0-6000m` against the nine-seat champion (2026-12-05, run 8)

Native `9max-s2-s0-6000m` failed `P9.13`'s gate (`−9.47`, `−16.70 to −2.24`, against `9max-o1-e50-s0`, [audit](9max-s2-s0-6000m-audit.md)), losing in the blinds to the champion's early-table shoves. Multiway search solves pre-flop all-in responses, so it was measured on the same bundle as information for the owner's decision (`blueprint evaluate --level multiway-search`, 10,000 deals, seed 0, 5,556 s, [report](9max-s2-s0-6000m-mw-search.md)); it was not recorded, since `blueprint level` records a level only for the format's champion.

| 100 bb | `multiway-search` on `9max-s2-s0-6000m` |
| --- | --- |
| Champion `9max-o1-e50-s0` | **`−17.04` (`−28.60 to −5.48`)** |
| Its own blueprint | `+7.84` (`−0.41 to +16.09`) |
| RiverMind Easy | `+76.95` (`+60.32 to +93.59`) |
| Calling station | `+1,089.75` (`+1,005.86 to +1,173.63`) |

Search does not rescue the nine-seat blueprint against the champion: the point estimate is worse than the blueprint's own `−9.47` (on half the deals, so the two overlap). The leak is not only in the pre-flop shove responses that search re-solves.

---

## 10. Preflop shove belief fix, unbiased Linear MCCFR & native `9max-s2-s0-12000m` blind defence (2026-12-06, `P9.13` Rem (4) / `P9.14`)

Investigating `9max-s2-s0-12000m`'s blind defence (`bet-audit nine-defence`) exposed two root causes in `multiway_search.rs` that previously caused `multiway-search` to over-call deep shoves (`55` 94%, `A4o` 91%, `K9s` 95%, `96s` 16–29%, `32o` 3–5% facing a 100–200 bb UTG shove) and lose `−17.04 bb/100` against `9max-o1-e50-s0`:

1. **Flat additive floor drowning rare preflop shoves (`compute_multiway_beliefs`):** `9max-s2-s0-12000m` open-shoves UTG `0.017%` at 100 bb (`0.005%` at 200 bb). Flooring every hand by `p.max(0.002)` added `12×` more uniform noise than blueprint mass, turning a tight 100–200 bb open-shove into a ~95% uniform any-two-cards belief. Fixed by blending low-mass or depth-mismatched preflop all-in beliefs with a stack-depth- and position-aware smooth strength-ordered prior (`preflop_shove_prior`: ~2.1% at 200 bb UTG, ~3.8% at 100 bb UTG, ~6.1% SB vs BB, ~22% at 35 bb) and using a relative floor `(bp_mass * 0.02)` when the blueprint has real mass (`bp_mass >= 0.025`).
2. **Per-sample CFR+ Jensen bias & sparse 169-bucket behind-seats (`MultiwaySubgameSolve`):** flooring regrets at `0` after every ±100 bb Monte Carlo sample gave dominated hands (`32o`, `96s`) ~2–3% residual call mass, while 169 opponent preflop buckets gave each behind-seat `< 2` visits/bucket. Switched `MultiwaySubgameSolve` to unbiased Pluribus Linear MCCFR (unclamped cumulative regret + 25% linear-averaging burn-in) and 32 strength-ordered preflop opponent buckets (keeping hero in its exact unaliased slot).

### Static BB call% facing open-shove (`9max-s2-s0-12000m`, `bet-audit nine-defence`)

| Spot | Blueprint (`9max-s2-s0-12000m`) | Old `multiway-search` | **Fixed `multiway-search`** |
| --- | --- | --- | --- |
| UTG 100 bb → BB | `AA:100% KK:41% QQ:18% JJ:11% AKs:4% 55:2%` | `KK:99% 55:93% A4o:92% K9s:94% 96s:16% 32o:3%` | **`AA:100% KK:100% QQ:100% AKs:100% AKo:7% JJ/TT/55/A4o/K9s/96s/32o:0%`** |
| UTG+1 100 bb → BB | `AA:100% KK:71% QQ:17% JJ:15% AKs:6%` | `KK:99% 55:95% A4o:91% K9s:93% 96s:28% 32o:4%` | **`AA:100% KK:100% QQ:100% AKs:99% AKo:85% JJ/55/A4o/K9s/96s/32o:0%`** |
| SB 100 bb → BB | `AA..AKo:100% AQs:3% A4o:2% K9s:2%` | `55:94% A4o:92% K9s:91% 96s:29% 32o:5%` | **`AA..JJ/AK:100% TT:5% AQs:1% 55/A4o/K9s/96s/32o:0%`** |
| UTG 200 bb → BB | `AA:100% KK:22% QQ:16% JJ:14% 55:4%` | `KK:99% 55:94% A4o:91% K9s:95% 96s:17% 32o:3%` | **`AA:100% KK:100% QQ:37% JJ..32o:0%`** |
| UTG 35 bb → BB 150 bb | `AA/KK/AKs:100% QQ:18% JJ:17% AKo:18%` | `AA..K9s:91–99% 96s:22% 32o:3%` | **`AA..TT/AK/AQs:100% 55:68% A4o/K9s/96s/32o:0%`** |

### Live `bet-audit` shover probe (`2,000` deals, seed `0`, 9 seats)

| Matchup | Blueprint (`9max-s2-s0-12000m`) | **Fixed `multiway-search`** |
| --- | --- | --- |
| 40 bb vs `shover` | `+13.9` · `KK 30/31` · `96s 0/22`, `32o 1/52` · limp+shv junk `119` | **`+89.3`** · **`KK 31/31 (100%)`** · **`96s 0/21`, `32o 0/51`** · limp+shv junk `26` |
| 100 bb vs `shover` | `+71.4` · `KK 33/33` · `96s 1/21`, `32o 1/58` · pure/limp junk `27`/`81` | **`+89.1`** · **`KK 33/33 (100%)`** · **`96s 0/21`, `32o 0/56`** · pure/limp junk `5`/`0` |
| 200 bb vs `shover` | `+118.8` · `KK 17/26 (65%)` · `96s 0/20`, `32o 1/55` · pure/limp junk `16`/`63` | **`+135.6`** · **`KK 26/26 (100%)`** · **`96s 0/22`, `32o 0/54`** · pure/limp junk `1`/`0` |
| `150 bb vs 35 bb shover` | `−10.2` · `KK 22/32 (69%)` · `96s 1/20`, `32o 0/54` | **`+81.2` (`+91.4`)** · **`KK 23/23 (100%)`** · `96s 3/13`, `32o 0/22` |

### Duplicate evaluation, LBR-from-HU & serving latency on `9max-s2-s0-12000m`

- **5,000-deal duplicate evaluation** (`blueprint evaluate --level multiway-search`, seed `0`, 3 threads, `nice -n 19`, `1,539.3 s`, [`9max-s2-s0-12000m-mw-search.md`](9max-s2-s0-12000m-mw-search.md)):
  - **vs its own blueprint (`9max-s2-s0-12000m`):** **`+12.83 bb/100 (+3.12 to +22.55)`** (**95% CI > 0**; BB `−65.03`, SB `−23.80`, BTN `+36.76`, CO `+51.62`, LJ `+49.05`).
  - **vs old champion `9max-o1-e50-s0`:** **`+8.03 bb/100 (−3.29 to +19.35)`** (swung `+25.07` over old search's `−17.04` on 6B and `+10.95` over 12B blueprint's `−2.92`; SB improved `−68.62 → −39.41`, every non-BB seat positive).
  - **vs RiverMind Easy (`heuristic`):** **`+72.87 bb/100 (+51.13 to +94.62)`** (blueprint `+58.20`).
  - **vs Calling Station:** **`+1,296.69 bb/100 (+1,177.26 to +1,416.12)`** (blueprint `+262.77`).
- **2,000-deal shove-vs-non-shove diagnostic (`bet-audit nine-defence`, vs `9max-o1-e50-s0`):** fixed `multiway-search` cuts early-shove losses by more than half in both blinds (SB shove-hands `−22.08 → −11.21`, BB shove-hands `−28.56 → −10.13`), raising SB `−66.37 → −38.89` and BB `−136.51 → −122.04`. The remaining BB loss (`−111.91` across `1,874` non-shove hands vs `−107.95` for the blueprint) lies in non-shove preflop/flop/turn play, which river + preflop-all-in search does not touch.
- **`multiway-search-eval --nine-only` (`p9-14-multiway-search-9max-s2.json`, seed `20261204`, 3 threads):**
  - `150 bb vs 35 bb shover` (`400` deals): blueprint `−3.84 (−11.87 to +4.18)`, call `5.43%` → **`multiway-search` `+87.25 (+70.85 to +103.64)`**, call `21.01%` (**delta `+91.09 bb/100`**).
  - 9-max LBR-from-HU (`500` deals, 100 bb): blueprint `+52.11 (+23.63 to +80.59)` → **`multiway-search` `+38.80 (+8.45 to +69.14)`** (`−13.31 bb/100`).
  - `ServedMultiwaySearch` latency (`150` hands, `1,500 ms` limit): searched **`p50 = 31.92 ms`**, **`p95 = 85.27 ms`**, **`max = 152.19 ms`**, **`0.0%` timeouts**.

Reproduce:

```sh
nice -n 19 crates/target/release/multiway-search-eval --nine-only --nine artifacts/models/9max-s2-s0-12000m/bundle \
  --deals 2000 --lbr-deals 500 --shover-deals 400 --bench-hands 150 --threads 3 --seed 20261204 \
  --out docs/evaluations/p9-14-multiway-search-9max-s2.json
nice -n 19 crates/target/release/bet-audit nine-defence --nine artifacts/models/9max-s2-s0-12000m/bundle \
  --nine-old artifacts/models/9max-o1-e50-s0/bundle --deals 2000 --seed 0
nice -n 19 crates/target/release/blueprint evaluate artifacts/models/9max-s2-s0-12000m/bundle --level multiway-search \
  --name 9max-s2-s0-12000m-mw-search --out docs/evaluations --deals 5000 --seed 0 --threads 3 \
  --against nine:artifacts/models/9max-o1-e50-s0/bundle@100 --against bundle:artifacts/models/9max-s2-s0-12000m/bundle@100 \
  --against heuristic@100 --against calling_station@100
```

---

## 11. 9-Max `ServedMultiwaySearch` Multi-Table `WorkerPool` Latency & Fallback Stress Check (2026-12-07, Wave 7)

Following the zero-waiver 10,000-deal gate pass (`+12.76 bb/100`, `+5.78 to +19.74` vs blueprint; 5,000-deal LBR `+40.79` vs `+47.37`, [`9max-s2-s0-12000m-mw-search-10k.md`](9max-s2-s0-12000m-mw-search-10k.md) & [`9max-s2-s0-12000m-mw-search-lbr.md`](9max-s2-s0-12000m-mw-search-lbr.md)), we stress-tested `ServedMultiwaySearch` on `artifacts/models/9max-s2-s0-12000m/bundle` under 4 to 8 simultaneous 9-seat tables routed through a bounded FIFO `WorkerPool` (matching `rivermind-node`'s `P12.3` worker pool and `TasksMax=128` cap), with `timeLimitMs = 1500` and mixed equal-stack (`100 bb`) / unequal-stack (`150 bb vs 35 bb`) hands (`60` hands per table, seed `20261207`).

**Bug caught and fixed by the fallback stress test (`multiway.rs`):** `MultiwayPolicy::probe` previously invoked `self.hand_index(view)` (`remember(&mut self.hands, ...)`) *before* snapshotting `tokens` and `seen`. When `compute_multiway_beliefs` replayed earlier actions of an active hand (`step_view.actions.len() < seen.len()`), `remember()` treated the shorter prefix as a fresh hand and reset `self.hands[i]`, causing a timed-out multiway search to diverge from the blueprint's draw on subsequent fallback. Fixed `MultiwayPolicy::probe` to save and restore `self.hands` alongside `self.stats`, verified by both `rivermind-node::tests::multiway_search_worker_pool_concurrent_tables_and_blueprint_fallback` and the real-bundle check below.

### Concurrent multi-table latency (`ServedMultiwaySearch::act_json`, end-to-end incl. queue wait, `timeLimitMs = 1500`)

| Concurrent Tables | Bounded Workers (Observed) | Hands / Decisions (`Searched`) | All `p50` / `p95` | Searched `p50` | **Searched `p95`** | Searched `p99` | Searched `max` | Timeouts / Crashes |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| **4 tables** | `4` (`4`) | `240` / `3,107` (`333`) | `0.05` / `46.00 ms` | `37.73 ms` | **`161.43 ms`** | `266.85 ms` | `434.74 ms` | **`0.0%` (`0`) / `0`** |
| **8 tables** (2× oversubscribed) | `4` (`4`) | `480` / `6,336` (`662`) | `0.12` / `58.13 ms` | `39.89 ms` | **`123.72 ms`** | `163.60 ms` | `379.17 ms` | **`0.0%` (`0`) / `0`** |
| **8 tables** (`DEFAULT_MAX_WORKERS`) | `8` (`8`) | `480` / `6,336` (`662`) | `0.05` / `48.99 ms` | `45.91 ms` | **`164.78 ms`** | `316.42 ms` | `502.15 ms` | **`0.0%` (`0`) / `0`** |

- **Serving budget margin:** across 4 and 8 concurrent 9-max tables (even at 2× worker oversubscription), searched `p95` stays at **`123.7–164.8 ms`** (**>12× inside** the `2,000 ms` serving budget) with `max <= 502.2 ms`, **`0.0%` timeouts**, and **`0` crashes/errors**, while all 8 table handles share one memory-mapped `ServingBundle` via `shared_any_bundle`.
- **Tight time-limit draw-for-draw blueprint fallback (`60` hands, `808` decisions, `69` searched spots):**
  - `timeLimitMs = 0`: **`69 / 69`** searched spots timed out cleanly with **`0` action mismatches** and **`0` RNG-word mismatches** (`draw_for_draw_exact: true`) against a standalone `MultiwayPolicy` reference on the exact same decks and seeds.
  - `timeLimitMs = 1`: **`68 / 69` (`98.55%`)** timed out cleanly with **`0` errors** and searched `p50 = 1.15 ms` / `p95 = 43.27 ms` / `max = 196.47 ms`.
- **Direct `rivermind-node::WorkerPool` verification:** `RIVERMIND_TEST_NINE_BUNDLE=…/9max-s2-s0-12000m/bundle cargo test --release -p rivermind-node --lib nine_max_real_bundle_worker_pool_stress_when_configured` passed in `5.96 s` (8 concurrent 9-max tables on a 4-worker `WorkerPool`, `p95 <= 2.0 s` asserted, plus 10-hand exact draw-for-draw `timeLimitMs = 0` parity).
- **Raw JSON:** [`docs/evaluations/p9-14-multiway-search-9max-stress.json`](p9-14-multiway-search-9max-stress.json).

Reproduce:

```sh
crates/target/release/multiway-search-eval --stress-only \
  --nine artifacts/models/9max-s2-s0-12000m/bundle \
  --stress-tables 4,8 --stress-workers 4,8 \
  --bench-hands 60 --time-limit-ms 1500 --seed 20261207 \
  --out docs/evaluations/p9-14-multiway-search-9max-stress.json
cd crates && RIVERMIND_TEST_NINE_BUNDLE="$PWD/../artifacts/models/9max-s2-s0-12000m/bundle" \
  cargo test --release -p rivermind-node --lib nine_max_real_bundle_worker_pool_stress_when_configured -- --nocapture
```
