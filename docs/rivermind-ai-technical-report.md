# RiverMind Poker AI: Open, Reproducible Technical Report (`P9.10`)

> **Governance & Scope (`P9.10`, D-1, D-7, D-32, Q-18):** This document is RiverMind Poker's open, reproducible internal repository technical report (`P9.10` Criterion 1). External release notes, blog posts, and public announcements remain behind the `P9.10` owner gate. Every strength claim in this report links directly to a committed evaluation artifact in [`docs/evaluations/`](evaluations/README.md) with reproducible CLI commands, seeds, and SHA-256 artifact hashes (`D-7`). All RiverMind Poker games are play-money only forever (`D-1`); all offline training, search, and evaluation tooling is pure Rust in `crates/` (`D-32`, zero Python); all local training runs on a single Apple silicon MacBook at `nice -n 19` (`Q-5`/`Q-17`); and all human-play priors train exclusively on openly licensed external hand histories (`Q-18`, CC-BY-4.0 PHH, zero site hands).

**Contents**

1. [Executive Summary & System Overview](#1-executive-summary--system-overview)
2. [Pure-Rust MCCFR Core, Determinism & Memory-Mapped Serving (`P9.3`–`P9.3c`, `P12.3`, `P17.1`)](#2-pure-rust-mccfr-core-determinism--memory-mapped-serving-p93p93c-p123-p171)
3. [Potential-Aware EMD Card Abstractions & Playtest-Hardened v2 Blueprints (`P9.11`, `P9.13`)](#3-potential-aware-emd-card-abstractions--playtest-hardened-v2-blueprints-p911-p913)
4. [Real-Time Depth-Limited Search: Heads-Up (`P9.12`) & Pluribus Multiway (`P9.14`)](#4-real-time-depth-limited-search-heads-up-p912--pluribus-multiway-p914)
5. [Learned Public-Belief-State (PBS) Value Networks & Multi-Street Search (`P9.6`, `P17.3`)](#5-learned-public-belief-state-pbs-value-networks--multi-street-search-p96-p173)
6. [Exploitability-Bounded Safe Session Adaptation (`P9.15`)](#6-exploitability-bounded-safe-session-adaptation-p915)
7. [Human-Like Poker AI (`RiverMind Lifelike`, `piKL`) & Calibrated Skill Ladder (`P10.1`–`P10.3`)](#7-human-like-poker-ai-rivermind-lifelike-pikl--calibrated-skill-ladder-p101p103)
8. [Tournament ICM & `<25 bb` Short-Stack AI (`P17.2`)](#8-tournament-icm--25-bb-short-stack-ai-p172)
9. [Exact Postflop Coaching Boundary (`feltprep-engine`, `P15.3`) & Unified `blueprint suite` Gate (`P17.3`)](#9-exact-postflop-coaching-boundary-feltprep-engine-p153--unified-blueprint-suite-gate-p173)
10. [Complete Outside Benchmarks & Exploitability Tables (D-7)](#10-complete-outside-benchmarks--exploitability-tables-d-7)
11. [Honest Limitations, Overrides & Open Work](#11-honest-limitations-overrides--open-work)
12. [Master Reproducibility Appendix](#12-master-reproducibility-appendix)

---

## 1. Executive Summary & System Overview

RiverMind Poker (`https://rivermindpoker.com`) serves full-ring (2–9 seat) no-limit Texas hold'em bots across four labelled tiers (**RiverMind Easy**, **RiverMind Medium**, **RiverMind Hard**, and **`RiverMind Lifelike`**) alongside an offline-trained, real-time-searching Rust core (`crates/rivermind-core`, `crates/rivermind-node`, `crates/rivermind-benchmark`). Every live bot is labelled `Bot` (`D-7`), never participates in E2E table voice (`D-15`), and is governed by an atomic, hash-verified model registry ([`docs/models.json`](models.json), [`docs/models.md`](models.md)) enforced by Rust tests.

### Current Promoted Champions & Active Search Levels

| Format | Promoted Champion | Iterations | Abstraction & Tables | Promotion Basis | Blueprint LBR (100 bb, bb/100) | Active / Passed Search Level | Search LBR (100 bb, bb/100) | Served Live |
| --- | --- | ---: | --- | --- | ---: | --- | ---: | --- |
| **Heads-up (2p)** | `hu-m2-s0-3500m` | 3,500,032,000 | `hu-m2` (`50/100/200 bb`), `hu-m2-emd` (1,000 bkts) | Owner override **D-38** (even 100 bb H2H `+1.09`; passes 200 bb H2H `+16.37`, LBR & `bet-audit`) | `+107.11` (`+88.00..+126.21`, 20k) | River CFR+ (`search`, AIVAT gate pass **D-38**: `+7.05` `[+1.78, +12.32]`) + `P9.15` safe adaptation | **`+69.01`** (`+50.66..+87.37`, 20k) | Blueprint + River Search + `P9.15` |
| **6-max (3–6p)** | `6max-s2-s0-6000m` | 6,000,000,000 | `6max-s2` (`50/100/200 bb`), `c200-emd` (200 bkts) | Owner override **D-38** (even 100 bb H2H `−2.58`; passes LBR `−9.98` & 7/7 `bet-audit`) | `+67.16` (`+63.99..+70.33`, 100k, LBR-from-HU) | `multiway-search` inconclusive (`+2.86` `[−0.66, +6.37]`, 40k); unserved under **D-39** | `+58.95` (`+44.51..+73.39`, 5k) | Blueprint alone (**D-39**) |
| **9-max (7–9p)** | `9max-s2-s0-12000m` | 12,000,000,000 | Native `9max-s2` (`50/100/200 bb`), `c200-emd` (200 bkts) | Owner override **D-40** (even 100 bb H2H `−2.92`; passes LBR `−9.16`; open BB shove defect) | `+47.37` (`+45.26..+49.47`, 100k, LBR-from-HU) | **`multiway-search` ZERO-WAIVER 10k GATE PASS** (`+12.76` `[+5.78, +19.74]` vs blueprint, `fade1d6`) | **`+40.79`** (`+31.39..+50.19`, 5k) | Blueprint live; 9-max `MultiwaySearchPolicy` hook queued |

For comparison, the `v1.0.0` champions shipped on 2026-12-03 were `hu-m1-s0-1024m` (`1.024B` iters, LBR `+126.52`, river search `+91.61`), `6max-s1-s0-3600m` (`3.6B` iters, LBR-from-HU `+77.14`), and `9max-o1-e50-s0` (`30M` early-table iters bolted onto `6max-s1-s0-3600m`, promoted under **D-30** with an LBR waiver at `+56.53` vs `+50.68`). All three `v1.0.0` models remain retained in `artifacts/models/` so every published report stays byte-reproducible.

---

## 2. Pure-Rust MCCFR Core, Determinism & Memory-Mapped Serving (`P9.3`–`P9.3c`, `P12.3`, `P17.1`)

### 2.1 Reference Engine & Complete Python Retirement (`P9.3`, `P9.3c`, D-32)

RiverMind originally developed its offline engine, card tables, MCCFR trainer, and evaluation suite in Python while serving live tables in TypeScript (`web/src/lib/server/engine/`). Under **D-32**, every offline component was ported to pure Rust (`crates/rivermind-core`, Rust edition `2024`, MSRV `1.99`) and verified byte-for-byte against Python's outputs before deleting Python in full (`eb79573` bots/bundle reader, `f4d917f` trainer/CLI, `d3122b9` engine — zero Python remains in the repository):

- **Rules & differential engine parity:** Hand-worked rule hands from [`docs/rules.md`](rules.md) live in [`crates/rivermind-core/rule-hands.toml`](../crates/rivermind-core/rule-hands.toml) (including 8 `[[run_it_twice_hand]]` fixtures added in `d7bb55f`). `engine-reference rules` exports `web/src/lib/server/engine/rules.json`, enforced by `cargo test` (`rules_json_is_current`). `engine-reference fuzz` generates deterministic differential hands via CPython-compatible Mersenne Twister (`pyrandom.rs`), and `pnpm engine:parity` verifies byte-identical JSON hand histories (`history::dumps`) and 300,000 evaluator hands between Rust and TypeScript.
- **Bit-exact PRNG and NumPy compatibility:** `nprandom.rs` reproduces NumPy's `SeedSequence` + `PCG64` (`Generator.choice` tail shuffle and Floyd's algorithm) and `pyrandom.rs` reproduces CPython's `random.Random`. `export.rs` reproduces NumPy's `reduceat` pairwise summation (`numpy_reduce_sum`), ensuring all 7 legacy promoted bundles re-export to identical SHA-256s (`4 s` HU, `27 s` 6-max). Pinned digests in [`crates/rivermind-core/src/bundle-digests.json`](../crates/rivermind-core/src/bundle-digests.json) and [`crates/rivermind-core/src/trainer-digests.json`](../crates/rivermind-core/src/trainer-digests.json) are continuously checked in CI via `bundle-parity`, `chunk-parity`, and `train-parity`.

### 2.2 Pure-Rust MCCFR Trainer & Regret-Minimization Schemes (`P9.3b`)

`mccfr.rs`, `train.rs`, and `mccfr-train` implement multi-threaded external-sampling MCCFR with deterministic batch merging (output `regrets.npy` and `strategy.npy` SHA-256s are invariant to `--workers` count and `--resume` checkpoints, handling `SIGTERM`/`Ctrl-C` cleanly at batch boundaries):

| Benchmark / Format | Legacy Python Trainer | Pure-Rust `mccfr-train` | Measured Speedup | Reference / Commit |
| --- | ---: | ---: | ---: | --- |
| `hu-m1` (10 threads, identical bytes) | `26,100 it/s` | **`395,000 it/s`** | **~15.1×** | `P9.3b`, [`docs/bots.md`](bots.md) |
| `6max-s1` (10 cores, resumed from `3600m`, same load) | `17,900 it/s` (`38.3k` quiet avg) | **`494,000 it/s`** | **~27.6×** (`12.9×` vs quiet avg) | `P9.3b`, [`docs/bots.md`](bots.md) |
| `hu-m2` (8 workers, 99.4M slots, 50/100/200 bb) | — | **`244.5k–318.6k it/s`** | — | `1.5B` in `4,709 s`; `3.5B` in `14,316 s` |
| `6max-s2` (8 workers, 862.2M slots, 50/100/200 bb) | — | **`160.0k it/s`** | — | `6.0B` in `37,490 s` |
| Native `9max-s2` (5 workers, 741.8M slots, concurrent load) | — | **`197.1k it/s`** | — | `12.0B` in `60,889 s` |

Three discounting/regret schemes (`--scheme linear|dcfr|pcfr+`) were implemented and tested first on exact 2- and 3-player Kuhn poker (`kuhn.rs`, `ed0c7aa`) and then on full no-limit hold'em (`hu-m2` + `c200-emd`, [`p9-13-design-and-trials.md`](evaluations/p9-13-design-and-trials.md)):

- **Kuhn poker (300,000 iters, 5 seeds):** `pcfr+` reached NashConv `0.0045`, `dcfr` `0.0086`, and `linear` `0.0119` (`0.01093` on Python's exact settings, matching Python's `0.011`; 3-player Kuhn fell to `0.013` at 1M and `0.0054` at 10M iters).
- **Full NLH (`hu-m2` + `c200-emd`, 16M & 64M controlled trials):** Results inverted sharply under high-variance external sampling! Flooring regrets at zero every 64k-iteration batch in `pcfr+` amplified sparse sampling noise and lost **`−51.10 bb/100`** (`−67.81 to −34.38`) head-to-head against `linear` at 16M (and lost to Easy `−1.36`), eliminating `pcfr+`. Dense `dcfr` lost `−33.93 bb/100` at 16M, and sparse `dcfr` (`--discount-every 1000000 --discount-until 40000000`) ran **1.65× faster** (`397k` vs `241k it/s`) with a striking **`+67.00 bb/100`** 10k-deal LBR (`+41.60 to +92.40`), yet still trailed `linear` by **`−17.34 bb/100`** (`−29.83 to −4.85`) head-to-head at 64M. **`linear` CFR** was therefore retained as the production blueprint trainer.

### 2.3 Copy-on-Write Memory Mapping & Bounded `WorkerPool` (`rivermind-node`, `P9.3a`, `P12.3`, `P17.1`)

Live serving runs inside Node.js (`rivermind-poker-web` on `ubuntu-vm`, 16 GB host RAM, `MemoryHigh=3G`, `MemoryMax=4G`, `TasksMax=128`) backed by a hand-written Node-API addon ([`crates/rivermind-node/src/lib.rs`](../crates/rivermind-node/src/lib.rs)):

- **Copy-on-write `MAP_PRIVATE` mapping (`P9.3a`, `bad27f5` / `be3f5eb`):** Every bundle file (`strategy.u8`, `trees.json`, card tables) is mapped read-only/copy-on-write via `memmap2` and verified against its manifest SHA-256 before use. Switching live serving to mapped bundles cut the live systemd cgroup on `ubuntu-vm` from **`2.39 GB` → `280 MiB`** and private RSS from **`1.38 GB` → `281 MB`**, letting the live server and a staging release candidate share one kernel page-cache copy during zero-downtime deploys.
- **Process-wide `Weak/Arc<ServingBundle>` & bounded `WorkerPool` (`P12.3`, `f8101fc`; `P17.1`, `dd1a934`):** All bot handles share bundles through `shared_any_bundle` (`Weak<ServingBundle>` cache) and dispatch off-event-loop decisions onto a fixed FIFO thread pool (`DEFAULT_MAX_WORKERS = 8`, `HARD_MAX_WORKERS = 16`, `DEFAULT_MAX_PENDING = 512`) with `catch_unwind` panic isolation. `ServedBot` (`serve.rs`) and `ServedCoach` (`coach.rs`) unify Easy, Medium, Hard (2/6/9-seat blueprint + search + adaptation + ICM), Lifelike, baselines, and coaching behind 23 N-API exports while preserving live `ubuntu-vm` footprint at `628.6 MiB` RSS (`Tasks 11/128` at `17b2fd2`).

---

## 3. Potential-Aware EMD Card Abstractions & Playtest-Hardened v2 Blueprints (`P9.11`, `P9.13`)

### 3.1 Playtest Audit Diagnosis (`P9.11`)

The structured 2026-12-02 playtest ([`docs/playtest-2026-12-02.md`](playtest-2026-12-02.md)) and automated `bet-audit` sweep ([`docs/evaluations/betting-audit-2026-12-02.md`](evaluations/betting-audit-2026-12-02.md)) traced every concrete full-table defect of the `v1.0.0` champions to specific abstraction and training bottlenecks:

1. **Zero non-all-in postflop re-raises at 6-max and 9-max (`0.0%`):** `6max-s1` had empty postflop level-2 sizes, forcing 100% of postflop 3-bets all-in ("one raise then nuclear", `#43206`).
2. **Bare `2.5×` preflop opens and ~30% ghost-all-in mapping:** With only one `2.5×` open and no `+1 BB/limper` adjustment, routine human raises of `4–4.5 bb` mapped via pseudo-harmonic interpolation straight to 100 bb all-in ~30% of the time (`#45064`).
3. **Missing 200 bb depth class:** Stacks `>= 71 bb` shared the 100 bb tree, turning every `"a"` token into a 182–373 bb overbet shove (`#44603`, `#45064`, `#45079`) and exposing `hu-m1-s0-1024m` to `17.4–18.8%` `below_smallest` translation leaks at 200 bb against Slumbot and GTO Wizard AI (`−22.50 bb/100` AIVAT).
4. **Bolted-on `9max-o1-e50-s0` early table:** Generated `37.4%` (`96/257`) of all 9-seat Hard shoves (`JJ` 58%, `AQo` 47% open-shoves while limping `AA`/`KK` 100%) beside under-trained multi-limp/river re-entry nodes (`96s`/`32o` 100+ bb calls; Aces-full river fold at `node 231280` in `#43546`).
5. **Folded-seat depth bug (`MultiwayPolicy::depth_index`, fixed in `P9.11`):** Previously included already-folded deep stacks in effective stack depth, mapping a 38 bb heads-up shove onto the 100 bb tree (`KK` called only 17% instead of 100%).

### 3.2 Potential-Aware Earth Mover's Distance Card Tables (`tables.rs`)

Implemented Ganzfried & Sandholm (2014) in pure deterministic Rust (`tables build --method emd`), byte-identical across thread counts ([`p9-13-design-and-trials.md`](evaluations/p9-13-design-and-trials.md)):

- **River:** Exact enumeration of all 134,459 suit-isomorphic river boards → 1D weighted k-means into `river_buckets` plus `M_r = 50` adaptive ordered river meta-clusters `c_0 < … < c_{49}`.
- **Turn:** 46-runout histograms over `M_r` river clusters, weighted CDF features `v_b = (c_{b+1} - c_b) · F(b)`, clustered under exact 1D EMD (`L1` on `v`) into `turn_buckets` and `M_t = 32` turn meta-clusters with pairwise ground metric `D_turn[a][b] = ||v_a - v_b||_1`.
- **Flop (Potential-Aware):** 47-runout histograms over `M_t = 32` turn meta-clusters, clustered under exact optimal-transport EMD (`emd_exact`, zero-allocation successive shortest augmenting paths with Johnson dual potentials) accelerated without approximation by three Kantorovich-Rubinstein lower bounds (mean equity, 8 landmark 1-Lipschitz duals, projected river-equity CDF `L1`) plus Hamerly (2010) triangle-inequality bounds.

**Table builds & SHA-256s:**
- `artifacts/tables/c200-emd` (200 postflop buckets, `238.2 s` on 3 threads): table set digest `c1975de06282f441aa48447f02d9ad893743d50252de7d11800d813ee5f3e73b` (`preflop.npy` `a0a6e5ed…`, `flop.npy` `a3b4d551…`, `turn.npy` `bde61949…`, `river.npy` `2c89cf94…`).
- `artifacts/tables/hu-m2-emd` (1,000 postflop buckets, `100.9 s` on 6 threads): table set digest `12ee502a5630f33acac990fde0be63cdc6288310f090baca35ccf48a64f37bff` (`preflop.npy` `a0a6e5ed…`, `flop.npy` `7de79411…`, `turn.npy` `b175f8fb…`, `river.npy` `756d746b…`).

**Controlled Trial A (`hu-m2`, `c200-emd` vs legacy equity-histogram `c200`, 20k AIVAT duplicate deals):**

| Budget & Scheme | 100 bb H2H (EMD − Equity, AIVAT) | 200 bb H2H (AIVAT) | Legacy `c200` LBR | Potential-Aware `c200-emd` LBR |
| --- | ---: | ---: | ---: | ---: |
| 16M iters, `dcfr` | **`+18.51`** (`+0.53 to +36.49`) | `+7.94` (`−17.91 to +33.79`) | `+113.59` (2k) | **`+57.21`** (2k) |
| 16M iters, `linear` | `−2.78` (`−17.24 to +11.69`) | `+3.65` (`−16.48 to +23.79`) | `+130.76` (5k) | **`+84.42`** (5k) |
| **64M iters, `linear`** | **`+13.17`** (`+1.50 to +24.84`) | `+2.52` (`−13.41 to +18.45`) | `+95.12` (`+68.49..+121.76`, 10k) | **`+90.88`** (`+64.20..+117.56`, 10k) |

Potential-aware EMD beat legacy equity bucketing with `95% CI > 0` under both `dcfr` and `linear` and reduced LBR across every budget.

### 3.3 Playtest-Hardened v2 Action Abstractions & Resource Budgets

All three v2 abstractions (`hu-m2`, `6max-s2`, native `9max-s2`) add a `200 bb` depth class (`[50, 100, 200]` with log-space geometric midpoints at `70.7 bb` and `141.4 bb`), `[2.5×, 4.5×]` preflop opens with `+1 BB/limper` iso-sizing, position-aware `3× IP / 4× OOP` 3-bets and `2.25×` 4-bets (plus `2.25×` 5-bets HU), and `3/4`-pot non-all-in postflop re-raises. Native `9max-s2` retires `early.u8` completely so all 9 seats train jointly in one merged graph.

| Format | Postflop Buckets | Nodes (`50 / 100 / 200 bb`) | Total Slots | Training RAM (`12 B/slot`) | Served `strategy.u8` (mmap) | `trees.json` | Tree SHA-256s (`50 / 100 / 200 bb`) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| **`hu-m2`** | 1,000 (`hu-m2-emd`) | `4,958 / 11,050 / 22,276` (`38,284`) | `99.43M` | `1.19 GB` | `99.4 MB` | `3.9 MB` | `470fe7c5…` / `366f7acb…` / `dabde51c…` |
| **`6max-s2`** | 200 (`c200-emd`) | `354,571 / 694,944 / 985,271` (`2.03M`) | `862.21M` | `10.35 GB` | `862 MB` | `119 MB` | `1281d327…` / `e6968cd5…` / `1d33a194…` |
| **Native `9max-s2`** | 200 (`c200-emd`) | `408,378 / 583,981 / 789,895` (`1.78M`) | `741.80M` | `8.90 GB` | `743 MB` | `99 MB` | `0110c57b…` / `9d6dc772…` / `69c1311b…` |

Total served `strategy.u8` across all three v2 champions is `1.70 GB`, fitting comfortably in `ubuntu-vm`'s 16 GB page cache.

### 3.4 Champion Registry, Hashes, Gate Results & Owner Overrides (D-30, D-38, D-39, D-40)

| Champion | Commit | `manifest.json` / `strategy.u8` SHA-256 | Served vs Easy (`100 bb`) | Served vs Calling (`100 bb`) | Served vs Incumbent (`100 bb`) | Served LBR (`100 bb`) | `bet-audit` | Registry Outcome & Reports |
| --- | --- | --- | ---: | ---: | ---: | ---: | --- | --- |
| `hu-m1-s0-1024m` *(v1.0.0)* | legacy | `31a782ea5d70fb72…` | `+58.79` (`+50.09..+67.48`) | `+224.92` (`+208.64..+241.20`) | `+21.14` vs `128m` | `+126.52` (`+120.41..+132.63`, 200k) | Fails 200 bb / `q8` 2-pair | Promoted ([ckpt](evaluations/hu-m1-s0-1024m.md), [served](evaluations/hu-m1-s0-1024m-served.md), [LBR](evaluations/hu-m1-s0-1024m-lbr.md)) |
| **`hu-m2-s0-3500m`** *(active)* | `e2592bf` | `36fe9980…` / `14e01724e48e2dbf…` | **`+77.10`** (`+67.11..+87.08`) | **`+224.75`** (`+214.43..+235.07`) | `+1.09` (`−5.30..+7.48`); **`@200 bb +16.37`** (`+6.37..+26.36`) | **`+107.11`** (`+88.00..+126.21`, 20k) | **7/7 PASS** (`0%` open-shove, `100%` `KK`, `0%` `96s`/`32o`, `100%` `q8`) | **D-38 override** ([ckpt](evaluations/hu-m2-s0-3500m.md), [served](evaluations/hu-m2-s0-3500m-served.md), [LBR](evaluations/hu-m2-s0-3500m-lbr.md)) |
| `6max-s1-s0-3600m` *(v1.0.0)* | legacy | `32fdd163adb8ca96…` | `+20.30` (`+15.02..+25.59`) | `+596.27` (`+540.14..+652.41`) | `+7.35` vs `1000m` | `+77.14` (`+73.92..+80.35`, 100k) | Fails `rr=0%`, limpers, `KK` 17% | Promoted ([ckpt](evaluations/6max-s1-s0-3600m.md), [served](evaluations/6max-s1-s0-3600m-served.md), [LBR](evaluations/6max-s1-s0-3600m-lbr.md)) |
| **`6max-s2-s0-6000m`** *(active)* | `6216eea` | `cd446de2…` / `1e9fe74af34c5f51…` | **`+73.96`** (`+62.36..+85.55`) | **`+644.89`** (`+585.14..+704.64`) | `−2.58` (`−7.64..+2.48`) | **`+67.16`** (`+63.99..+70.33`, 100k) | **7/7 PASS** (`0%` UTG shv, `100%` `KK`, `3.45%`/`4.32%` `rr`) | **D-38 override** ([ckpt](evaluations/6max-s2-s0-6000m.md), [served](evaluations/6max-s2-s0-6000m-served.md), [LBR](evaluations/6max-s2-s0-6000m-lbr.md), [audit](evaluations/6max-s2-s0-6000m-audit.md)) |
| `9max-o1-e50-s0` *(v1.0.0)* | legacy | `e78b1858eab56725…` (`early.u8`) | `+9.13` (`+4.61..+13.64`) | `+1219.28` (`+1174.99..+1263.57`) | `+0.22` (`−7.38..+7.81`) vs `9max-o1-s0` | `+56.53` (`+54.31..+58.76`, 100k) | Fails early shoves `37.4%`, `rr=0%` | **D-30 override + LBR waiver** ([served](evaluations/9max-o1-e50-s0-served.md), [LBR](evaluations/9max-o1-e50-s0-lbr.md)) |
| `9max-s2-s0-6000m` *(failed)* | `ec31aed` | — | `+52.02` (`+40.84..+63.21`) | `+259.63` (`+208.84..+310.43`) | `−9.47` (`−16.70..−2.24`) | `+45.35` (`+43.28..+47.41`, 100k) | 5/7 pass (BB `KK` 64%, `96s` 2/22) | **Failed**; resumed to 12B under **D-39** ([audit](evaluations/9max-s2-s0-6000m-audit.md)) |
| **`9max-s2-s0-12000m`** *(active)* | `ec31aed` | `d05170a4…` / `0c6fedb5c1b7f285…` | **`+58.20`** (`+47.73..+68.67`) | **`+262.77`** (`+212.51..+313.02`) | `−2.92` (`−9.99..+4.16`) | **`+47.37`** (`+45.26..+49.47`, 100k) | 5/7 pass; BB `KK` 41% static, `96s` 1/21, `32o` 1/58 | **D-40 override** (LBR waiver retired; [served](evaluations/9max-s2-s0-12000m-served.md), [LBR](evaluations/9max-s2-s0-12000m-lbr.md), [audit](evaluations/9max-s2-s0-12000m-audit.md)) |

*(Note: `hu-m1`/`6max-s1`/`9max-o1` gate rows used legacy `heuristic_v1`; v2 rows used the rebuilt coherent `P10.2` `heuristic`, with `heuristic_v1` also verified in each v2 report.)*

---

## 4. Real-Time Depth-Limited Search: Heads-Up (`P9.12`) & Pluribus Multiway (`P9.14`)

### 4.1 Heads-Up Real-Time River Search & Maxmargin Ablation (`search.rs`, `P9.12`)

At every heads-up river decision, `SearchPolicy` constructs the exact subgame from the real pot, stacks, board, and off-tree river actions (`search-river`: `1/3, 2/3, 1, 3/2` pot bets, `1/2, 1` pot raises, `1×` pot re-raise, all-in), derives entry ranges over all 1,081 hands from `BlueprintPolicy::last_path` (floor `0.002`), and runs 400 iterations of single-precision alternating CFR+ with linear averaging.

- **Bit-exact 8-lane terminal evaluation (`Board::showdown_lanes`, `fold_lanes`):** Groups 8 terminals per pass with identical `-0.0`-seeded floating-point reduction order (`the_passes_are_the_walk_to_the_bit`), cutting single-table `ubuntu-vm` river search latency from `991 ms` mean / `1,471 ms` p95 down to **`612 ms` mean / `931 ms` p95** (`0%` timeouts at `2.0 s` limit; `1–4` concurrent tables on `ubuntu-vm`: p95 `1,057–1,374 ms`, max event-loop tick gap `10.5 ms`, `121.2 MiB` RSS, `c06a4a8`).
- **Unsafe CFR+ vs Maxmargin safety gadget (`Safety::Maxmargin`, `c965dfb`):** Pure Maxmargin river search (Brown & Sandholm, 2017) without reach weighting was evaluated over 40,000 duplicate deals on `hu-m1-s0-1024m`: it scored **`−1.93 bb/100`** (`−8.78 to +4.92`; AIVAT `−5.72`, `−11.58 to +0.14`) vs blueprint, LBR `+91.93` (no gain over unsafe `+91.61`), GTOW AIVAT `−26.50` (vs unsafe `−18.81`), and Slumbot `−7.10` (vs unsafe `+0.65`). Over-defending OOP against an imperfect blueprint's range hurt both match EV and outside benchmarks, so unsafe CFR+ was promoted instead ([`hu-m1-s0-1024m-search-maxmargin.md`](evaluations/hu-m1-s0-1024m-search-maxmargin.md)).
- **Promoted heads-up river search gate results (50,000 duplicate deals = 100,000 hands/matchup, `--aivat`):**

| Model + River Search | vs Blueprint (Plain 95% CI) | vs Blueprint (AIVAT 95% CI) | vs Easy (AIVAT) | vs Calling (AIVAT) | 20k LBR (vs Blueprint) | Reports & Basis |
| --- | ---: | ---: | ---: | ---: | ---: | --- |
| `hu-m1-s0-1024m` + `search` | **`+7.03`** (`+0.81..+13.25`) | `+5.00` (`−0.36..+10.37`) | `+53.08` (`+48.65..+57.52`) | `+253.51` (`+242.66..+264.35`) | **`+91.61`** (vs `+126.52`, `−34.91`) | Passed plain (`c06a4a8`, [50k](evaluations/hu-m1-s0-1024m-search-50k.md), [LBR](evaluations/hu-m1-s0-1024m-search-lbr.md)) |
| **`hu-m2-s0-3500m` + `search`** *(live)* | `+6.09` (`−0.13..+12.30`) | **`+7.05`** (`+1.78..+12.32`) | **`+80.91`** (`+72.10..+89.73`) | **`+247.31`** (`+236.41..+258.20`) | **`+69.01`** (vs `+107.11`, `−38.10`) | Passed AIVAT under **D-38** (`54f70fd`, [50k](evaluations/hu-m2-s0-3500m-search-50k.md), [LBR](evaluations/hu-m2-s0-3500m-search-lbr.md)) |

### 4.2 Pluribus Multiway Real-Time Depth-Limited Search (`multiway_search.rs`, `P9.14`)

`MultiwaySearchPolicy` solves 3–9 seat subgames via two specialized engines ([`docs/evaluations/p9-14-multiway-search.md`](evaluations/p9-14-multiway-search.md)):

1. **`TwoWayRiverSolve`:** Whenever a multiway pot reaches the river heads-up (the dominant postflop regime and the exact regime probed by LBR-from-HU), solves all 1,081 hands via exact CFR+ (150 iters) with dead-money zero-sum shift (`start_pot / 2 + added`).
2. **`MultiwaySubgameSolve`:** Solves 3–9-way rivers (1,600 iters) and unequal-stack / preflop all-in spots (2,000 iters) directly on real `HandState` chips with exact side pots (`pots::build_pots`), hero's exact unaliased hand slot, 32 strength-ordered opponent preflop buckets, `k = 4` Pluribus biased continuation rollouts (`Blueprint`, `Fold ×5`, `Call ×5`, `Raise ×5`), and unbiased Linear MCCFR (25% burn-in).
3. **Belief-dilution fix (`f8101fc`):** Earlier flat `0.002` belief flooring diluted rare `0.017%` 100 bb UTG shoves by `12×` into an almost uniform any-two-cards range, causing `multiway-search` on `9max-s2-s0-6000m` to lose `−17.04 bb/100` to `9max-o1-e50-s0`. Replacing the flat floor on low-mass / depth-mismatched preflop all-ins with a stack- and position-aware `preflop_shove_prior` + relative floor (`bp_mass * 0.02`) and switching `MultiwaySubgameSolve` from CFR+ to unbiased Linear MCCFR closed every 9-max shove-calling defect:
   - Static BB `KK` call vs 100 bb UTG shove: **`41% → 100%`** (`QQ` `18% → 100%`, `AKs` `4% → 100%`; `96s`/`32o` **`0%`**).
   - Live `150 bb vs 35 bb shover` (9-max `bet-audit` 2k / `multiway-search-eval` 400): **`−10.2 → +81.2 bb/100`** (`−3.84 → +87.25` in 400-deal paired eval; `+91.09` gain).

**Multiway Gate Outcomes & 9-Max Zero-Waiver Pass:**

| Format & Bundle | Deals (Hands) | vs Blueprint (100 bb) | vs Easy (100 bb) | vs Calling (100 bb) | LBR-from-HU (5k vs Blueprint 100k) | `150 vs 35 bb` Shover (400d) | Gate Verdict |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| `6max-s2-s0-6000m` (`seed 0`) | 10,000 (60k) | `+2.21` (`−4.64..+9.06`) | `+106.97` (`+89.65..+124.28`) | `+754.25` (`+670.49..+838.00`) | `+58.95` (`+44.51..+73.39`) vs `+67.16` | `−12.34 → +81.74` (`+94.08`) | Inconclusive ([10k](evaluations/6max-s2-s0-6000m-mw-search.md), [LBR](evaluations/6max-s2-s0-6000m-mw-search-lbr.md)) |
| `6max-s2-s0-6000m` (`seed 1`) | 40,000 (240k) | `+2.86` (`−0.66..+6.37`) | `+108.95` (`+100.22..+117.67`) | `+776.37` (`+734.61..+818.13`) | *(same LBR)* | *(above)* | Inconclusive; unserved (**D-39**, [40k](evaluations/6max-s2-s0-6000m-mw-search-40k.md)) |
| **`9max-s2-s0-12000m`** (`seed 0`) | **10,000 (90k)** | **`+12.76`** (`+5.78..+19.74`) | **`+81.45`** (`+66.08..+96.82`) | **`+1,283.62`** (`+1,198.85..+1,368.38`) | **`+40.79`** (`+31.39..+50.19`) vs `+47.37` (`−6.58`) | **`−3.84 → +87.25`** (`+91.09`) | **ZERO-WAIVER PASS** (`fade1d6`, [10k](evaluations/9max-s2-s0-12000m-mw-search-10k.md), [LBR](evaluations/9max-s2-s0-12000m-mw-search-lbr.md)) |

**Concurrent `WorkerPool` Stress & Exact Fallback (`1b0738f`, [`p9-14-multiway-search.md` §11](evaluations/p9-14-multiway-search.md#11-9-max-servedmultiwaysearch-multi-table-workerpool-latency--fallback-stress-check-2026-12-07-wave-7)):**
Testing 4 and 8 concurrent 9-max `ServedMultiwaySearch` tables through the bounded `WorkerPool` (`timeLimitMs = 1500`) surfaced and fixed a `MultiwayPolicy::probe` state-mutation bug (`self.hands` reset when replaying shorter prefixes). Post-fix measurements:
- **4 tables / 4 workers:** searched `p50 = 37.73 ms`, **`p95 = 161.43 ms`**, `max = 434.74 ms`, `0.0%` timeouts (`0/333`), `0` crashes.
- **8 tables / 4 workers (2× oversubscribed):** searched `p50 = 39.89 ms`, **`p95 = 123.72 ms`**, `max = 379.17 ms`, `0.0%` timeouts (`0/662`), `0` crashes.
- **8 tables / 8 workers:** searched `p50 = 45.91 ms`, **`p95 = 164.78 ms`**, `max = 502.15 ms`, `0.0%` timeouts (`0/662`), `0` crashes.
- **Exact fallback (`timeLimitMs = 0`):** `69/69` searched spots fell back to `MultiwayPolicy` with **`0` action mismatches and `0` RNG-word mismatches** (`draw_for_draw_exact: true`).

---

## 5. Learned Public-Belief-State (PBS) Value Networks & Multi-Street Search (`P9.6`, `P17.3`)

Tabular continuation leaves in heads-up turn search (`turn.rs`, `k = 4` biased blueprint river trees) failed to beat river search alone on `hu-m1-s0-1024m` (`−2.76 bb/100`, `−11.66 to +6.14` over 20k paired deals, [`hu-m1-s0-1024m-turn-carry-vs-river.md`](evaluations/hu-m1-s0-1024m-turn-carry-vs-river.md)) and ran too slowly on `ubuntu-vm` (`p95 = 1.78 s` on 3 threads even after lane optimization). `P9.6` replaces tabular leaves with compact pure-Rust public-belief-state (PBS) value networks (ReBeL / Student of Games style; [`pbs.rs`](../crates/rivermind-core/src/pbs.rs), [`pbs-value.rs`](../crates/rivermind-core/src/bin/pbs-value.rs), [`docs/evaluations/p9-6-pbs-value-net.md`](evaluations/p9-6-pbs-value-net.md)).

### 5.1 Architecture, Target Convergence & Flop PBS v2

1. **River PBS v1 (`rivermind-pbs-river-value-1`, `68 -> MLP -> 64`):** Maps each player's 1,081-hand river belief onto 32 linear-interpolated showdown-percentile bins plus 4 scalars (`ln(1+spr)`, `1/(1+spr)`, flush possible, board paired), predicting per-bin counterfactual EVs in pots with DeepStack's zero-sum shift. Matching the training loss to the counterfactual evaluation metric (`--weighting share --huber 0.05`) proved worth more than an 8.75× increase in 200-iteration data (`0.0582 → 0.0481` pots on `256×2`).
2. **Target-noise discovery & 500-iteration scaling:** On 200-iteration river targets, `256×4` (`75,902` samples) plateaued at `0.0432` pots MAE and `+3.16 bb/100` (`−3.15 to +9.47`) pooled over 30,000 paired deals vs continuation leaves — because 200-iteration solves themselves shift by **`0.033` pots/hand** relative to 1,000-iteration ground truth. Scaling pure **500-iteration** river targets to **`15,354` samples** (`s10 + s11`) broke the `< 0.04 pots` barrier: **`hu-m2-net-r500-15k-256x4-wd.json`** (`231,488` params, SHA-256 `8ba38775e8948dbe4cbd87499bd8ac7823767437a42cae3399262d1be4dff2e6`) achieved **`0.0340` per-hand MAE** (`0.0397` sample mean, `0.0131` game-value MAE, **`0.29 ms`/query**) on 500-iteration held-out truth — **−17.3%** lower error than the 75,902-sample 200-iter net (`0.0411`) using **5× fewer samples**.
3. **Draw- & potential-aware Flop PBS v2 (`rivermind-pbs-flop-value-2`, `62e6cee`):** Wave 6 exposed a `0.1304`-pot static-bin floor on flop PBSs because 32 1D equity bins collapse made hands and high-equity flush/straight draws together. Flop PBS v2 replaces those bins with `4` discrete draw/made-hand strata × `16` within-stratum strength bins (`64` bins/role, `128` outputs) plus `18` board-texture and range-potential scalars (`146` inputs), paired with suit-stratified rank-balanced turn sampling. This cut the flop target-bin floor by **−24.3%** (`0.1304 → 0.0987`) on `s31` and **−39.4%** (`0.1304 → 0.0791`, `−29.8%` vs v1's `0.1127`) on 8-turn stratified `s32`, while `hu-m2-flop-v2-128x2-s30s33.json` (`51.8k` params, SHA-256 `a050f2f47ee5765c…`) cut held-out per-hand MAE **−18.1%** (`0.1980 → 0.1621` pots, `0.0620` game-value MAE) over Wave 6.

### 5.2 River & Flop Value-Net Accuracy Summary (`hu-m2-s0-3500m`)

| Street & Model | Training Targets | Params | Held-Out Per-Hand MAE (pots) | Game-Value MAE (pots) | Representation Floor | Query Latency |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| River check-down baseline | — | — | `0.1525` (`it500`) | `0.0650` | — | — |
| River §8 `256×4` (`f038791a…`) | 75,902 (200-iter) | 231,488 | `0.0411` (`it500`) / `0.0345` (`turn21`) | `0.0102` / `0.0147` | `0.0109` | `0.90 ms` |
| River §10 `256×4-wd` (`8ba38775…`) | 15,354 (500-iter) | 231,488 | `0.0340` (`it500`) / `0.0376` (`turn21`) | `0.0131` / `0.0170` | `0.0109` | `0.29 ms` |
| **River §12 `256×4-wd2e4` (`8819df19…`, gate)** | **31,970 (500-iter)** | **231,488** | **`0.0311`** (`it500`) / `0.0360` (`turn21`) | **`0.0108`** / `0.0158` | `0.0109` | **`0.29 ms`** |
| **River §12 `384×4-wd1e4` (`cf8edfd0…`)** | **31,970 (500-iter)** | **494,656** | **`0.0298`** (`it500`) / **`0.0357`** (`turn21`) | `0.0116` / **`0.0157`** | `0.0109` | `0.39 ms` |
| Flop check-down baseline (`s32` 8-turn) | — | — | `0.2091` | `0.0920` | — | — |
| Flop v1 `128×2` (`38332419…`, Wave 6) | 390 (`s30`) | 33,600 | `0.1980` (`s32`) / `0.2169` (`s31`) | `0.0684` / `0.0690` | `0.1127` / `0.1304` | `4.74 ms` |
| Flop v2 `128×2` (`a050f2f4…`, Wave 7) | 1,388 (`s30+s33`) | 51,840 | `0.1621` (`s32`) / `0.1816` (`s31`) | `0.0620` / `0.0642` | `0.0791` / `0.0987` | `3.31 ms` |
| **Flop v2 `192×2` (`ecc2867d…`, Wave 10)** | **11,948 (`s30+s33+s34+s35`)** | **89,984** | **`0.1434`** (`s32`, `0.1343` samp) | **`0.0577`** | **`0.0791`** / **`0.0987`** | **`3.37 ms`** (cached sub-ms) |

### 5.3 Zero-Waiver 10k Promotion Gate (`turn-search --value-net`) & Dual-Net `flop-search` (`hu-m2-s0-3500m`, Wave 10)

Evaluating `hu-m2-net-r500-32k-256x4-wd2e4.json` (`8819df19…`, selected over `search-turn-wide` and `384×4` by controlled latency/EV ablation in [`p9-6-pbs-value-net.md` §12.3](evaluations/p9-6-pbs-value-net.md#123-turn-sizing--net-width-ablation-hu-m2-s0-3500m-100-bb-seed-0-8-threads)) inside heads-up `turn-search` on `hu-m2-s0-3500m` (`100 bb`, `seed 0`, `8` threads, `nice -n 19`, [`p9-6-pbs-value-net.md` §12](evaluations/p9-6-pbs-value-net.md)):

| Evaluation | Deals / Hands | Plain bb/100 (95% CI) | AIVAT / Paired bb/100 (95% CI) | Latency & Key Finding |
| --- | ---: | ---: | ---: | --- |
| **`blueprint evaluate` vs Easy / Calling / BP** (Wave 10) | **10,000 deals** | **`+83.25` / `+220.58` / `+15.25` (`+1.27..+29.22`)** | AIVAT `+89.16` / `+223.87` / `+8.73` (`−2.81..+20.28`) | **ZERO-WAIVER PLAIN GATE PASS** (`95% CI > 0` on all 3 checks; [`hu-m2-s0-3500m-turn-search-r500-32k-10k.md`](evaluations/hu-m2-s0-3500m-turn-search-r500-32k-10k.md)) |
| **`blueprint lbr --level turn-search --value-net`** (Wave 10) | **10,000 deals** | **`+21.13`** (`−4.79..+47.05`) | BTN `+23.98`, BB `+18.28` | **Non-overlapping `−47.88 bb/100` (−69.4%) below live river-search LBR (`+69.01`)** & **`−85.98` (−80.3%) below BP (`+107.11`)** ([`hu-m2-s0-3500m-turn-search-r500-32k-lbr-10k.md`](evaluations/hu-m2-s0-3500m-turn-search-r500-32k-lbr-10k.md)) |
| **`search-match --turn --control river --value-net`** (Wave 10) | **10,000 deals** | vs BP **`+15.25`** (`+1.27..+29.22`) | Paired vs river: `+2.33` (`−10.47..+15.12`) | `10,179` turns: **`p50 = 1,002.3 ms`, `p95 = 1,277.6 ms`, `max = 1,958.2 ms`**; `7,194` carried rivers (`p95 = 871.3 ms`); `0` fallbacks / `0` timeouts |
| **`GTO Wizard Benchmark` (200 bb)** (Wave 10) | **4,000 hands** | `+56.51` (`+0.22..+112.81`) | **AIVAT `−12.28`** (`−18.79..−5.77`) | **`+11.65 bb/100` AIVAT jump over live `hu-m2` river search (`−23.93`)** & `+10.22` over `v1.0.0` `hu-m1` ([report](evaluations/hu-m2-s0-3500m-turn-search-r500-32k-gtowizard.md)) |
| **`Slumbot` (200 bb, anonymous)** (Wave 10) | **4,000 hands** | **`+12.11`** (`−41.47..+65.68`) | Less-baseline `+0.04` (`−54.21..+54.28`) | Highest Slumbot plain point estimate (vs live river search `−12.37`; [report](evaluations/hu-m2-s0-3500m-turn-search-r500-32k-slumbot.md)) |
| `flop-search` dual-net (`12k` + `32k`) vs cont `flop-search` | 400 deals | **`+80.64`** (`+8.25..+153.03`) | **AIVAT `+82.96`** (`+26.12..+139.81`) | Beats continuation `flop-search` (`95% CI > 0`) at ~10× speedup (`flop p95 = 312.0 ms`, `0` timeouts) |
| `flop-search` dual-net (`12k` + `32k`) vs BP / river | 2,000 deals | vs BP `−10.00` (`−43.16..+23.15`) | Paired vs river: `−21.37` (`−57.61..+14.87`) | `2,972` flops (`p50 = 229.5 ms`, **`p95 = 303.4 ms`**, `0` timeouts); remains offline R&D until flop MAE nears `<= 0.08` pots |

*Honest status (D-7):* `turn-search --value-net` on `hu-m2-net-r500-32k-256x4-wd2e4.json` **passes every check of the raised `blueprint level` gate on default plain 95% intervals with zero waivers** (verified on scratch copies: `"outcome": "passed"`), cuts 10k-deal LBR to `+21.13` (non-overlapping −69.4% below live river search), halves 200 bb GTO Wizard AIVAT loss (`−23.93 → −12.28`), and stays well within budget (`p95 = 1,277.6 ms`, `max = 1,958.2 ms`, 0 timeouts). Live serving awaits wiring `value_net` into `serve.rs`/`rivermind-node`, verifying `ubuntu-vm` `p95 <= 2.0 s`, and running `blueprint level` on the real registry; `flop-search` remains offline R&D (`−10.00` vs blueprint at 2k deals despite beating continuation leaves by `+82.96` AIVAT).

---

## 6. Exploitability-Bounded Safe Session Adaptation (`P9.15`)

Live heads-up RiverMind Hard augments real-time river search with exploitability-bounded online adaptation ([`crates/rivermind-core/src/adaptive.rs`](../crates/rivermind-core/src/adaptive.rs), [`docs/evaluations/p9-15-safe-adaptation.md`](evaluations/p9-15-safe-adaptation.md)):

- **Privacy & memory boundary (Q-6, D-12):** Per-seat public statistics (`VPIP`, `PFR`, `3-bet%`, `fold-to-3bet%`, `c-bet%`, `fold-to-cbet%`, `river aggression`, open-shove streak/rate, `consecutive_non_shoves`, `hmm_shove_prob`, shown bluffs) live strictly in memory per `TableRunner` (`TableSessionTracker`), reset on seat change or table close, and are never persisted to PostgreSQL or shared across tables.
- **Two-state Bayesian HMM shove detector (`hmm_shove_step`):** Asymmetric transitions (`P(stay_wide) = 0.88`, `P(switch_to_wide) = 0.01`, `P(shove | wide) = 0.85`, `P(shove | normal) = 0.025`) drive posterior `P(wide_shover | history) > 0.95` within 2–3 consecutive open-shoves and collapse it `< 0.10` within 2 non-shoves, neutralizing bait-and-switch trap players.
- **Bounded response mechanisms (`AdaptConfig::default()`):** Exact 169-class shove defense (`shove_safety_floor = 0.15` tight weight retained even at peak shove belief), dead-zoned Bernoulli z-scores keeping balanced play strictly untouched, Restricted Nash Response subgame bias (`max_rnr_eps = 0.45`, conservative `<= 0.16` vs nits on the river), range prior blending (`max_range_blend = 0.40`), and 24-step exact KL trust region (`max_kl_nats = 0.80`) on non-searched streets.

### Paired-Session Exploitation & Safety Results (D-38 `hu-m2-s0-3500m` + Search vs `hu-m1-s0-1024m`)

| Probe (100 bb unless noted) | `hu-m1` + Search Gain (`95% CI`) | **`hu-m2` + Search Static → Adaptive** | **`hu-m2` Gain (`95% CI`)** | `6max-s2` Gain (`95% CI`) |
| --- | ---: | ---: | ---: | ---: |
| `shover` (40 bb, 160 sess) | `+94.29` (`+71.94..+116.63`) | `+54.19 → +148.86` | **`+94.67`** (`+70.30..+119.04`) | `+7.57` (`−10.56..+25.70`) |
| `shover` (100 bb, 160 sess) | `+247.45` (`+185.61..+309.28`) | `+136.71 → +445.22` | **`+308.52`** (`+242.40..+374.64`) | `+37.01` (`−14.45..+88.47`) |
| `shover` (200 bb, 160 sess) | `+488.63` (`+372.06..+605.21`) | `+216.43 → +751.32` | **`+534.90`** (`+413.17..+656.62`) | `+63.37` (`−17.09..+143.83`) |
| `calling_station` (24 sess) | `+871.18` (`+693.79..+1,048.57`) | `+314.89 → +1,145.33` | **`+830.44`** (`+642.62..+1,018.27`) | `+600.14` (`−66.19..+1,266.47`) |
| `nit` (`NitProbe`, 320 sess) | `+17.58` (`+11.79..+23.38`) | `+38.05 → +58.02` | **`+19.97`** (`+13.77..+26.17`) | `+0.94` (`−26.34..+28.21`) |
| `trap_switcher` (overall, 160 sess) | `+66.27` (`+36.04..+96.50`) | `+64.96 → +135.47` | **`+70.51`** (`+39.24..+101.78`) | `−7.56` (`−26.77..+11.66`) |
| ↳ **Phase 2 (`QQ+/AK` trap)** | **`+1.97`** (`−2.99..+6.93`) | `+53.84 → +53.92` | **`+0.08`** (`−3.96..+4.13`) | `−1.89` (`−10.18..+6.40`) |
| **Balanced blueprint** | **`+0.00`** (`+0.00..+0.00`) | exact match | **`+0.00` drift** | **`+0.00` drift** |

Serving latency (`ServedSearch`, live 400 iters, `2 s` limit): `p50 = 259 ms`, `p95 = 334 ms`, `max = 385 ms`, `0` timeouts on `hu-m2-s0-3500m` (`p95 = 816.7 ms` vs static `1,039.9 ms` on `hu-m1` under 9-worker load).

---

## 7. Human-Like Poker AI (`RiverMind Lifelike`, `piKL`) & Calibrated Skill Ladder (`P10.1`–`P10.3`)

### 7.1 CC-BY-4.0 PHH Corpus & Behavioral Prior `pi_human` (`P10.1`)

Under **Q-18** and **D-35**, `phh.rs` and `human_prior.rs` ingest **981,172 openly licensed NLH hands** (`4,907,657` seat-hands: `971,160` HandHQ cash hands across `36,441` anonymized players from Zenodo `doi:10.5281/zenodo.13997158`, MD5 `0918a30f97bda0129897b7e0f1ec895a`, plus `10,012` full-information human pro hands from `uoftcprg/phh-dataset` strictly excluding `"Pluribus"`, [`licenses/PHH-dataset.txt`](../licenses/PHH-dataset.txt), [`docs/evaluations/phh-human-prior.md`](evaluations/phh-human-prior.md)):

- **Zero leakage:** Players are deterministically split 80/20 via `SHA-256("rivermind-p10-split-v1:" || player_id) mod 100 < 20` (5 unseen pros held out: `N = 19,619` full-info decisions). Showdown-revealed HandHQ hole cards (`sm`) are scrubbed before pool training to prevent showdown selection bias.
- **Compact privacy-preserving artifact:** `artifacts/human-data/prior-v1/pi-human-v1.json` (`131 KB`, SHA-256 `f544a0cd18b2cc1c080c6718b345201f6da313397d7fd3ee705b7e790f78d938`) stores only the `96 -> 64 -> 7` MLP weights, 6 archetype residual shifts (clustered from 11,987 players with `>= 50` hands: *TAG Regular*, *LAG Action*, *Tricky/Trap*, *Gritty Hero-Caller*, *Tight-Passive*, *Loose-Splashy*), and aggregate centroids.
- **Held-out validation (`N = 19,619` unseen pro decisions):** `pi_human` achieves **`0.4248` nats NLL** (`84.63%` 7-class top-1, Action JSD `0.00032`, Sizing JSD `0.00156`), cutting cross-entropy by **61.1%** relative to `6max-s1-s0-3600m` (`1.0930` nats, `75.65%` top-1) and cutting action/sizing JSD by **33.7× / 31.4×**. On 40,000 unseen HandHQ decisions across 2–9 seats, archetype conditioning improves NLL from `0.8335 → 0.8100` nats and cuts Action JSD **2.5×** (`0.00051 → 0.00020`).

### 7.2 `RiverMind Lifelike` (`piKL`, `tau = 0.50`) Across All Three v2 Champions (`P10.3`)

`pikl.rs` implements both the closed-form KL-regularized barycenter $\pi^*(a \mid s) \propto \pi_{\text{bp}}(a \mid s)^{\frac{1}{1+\tau}} \pi_{\text{human}}(a \mid s, \alpha)^{\frac{\tau}{1+\tau}} \exp(\Delta Q / (1 + 0.35\tau))$ and iterative **piKL-Hedge** (Jacob et al., ICML 2022, verified to `kl_nash_conv < 5e-3`), paired with 6 persistent cardroom personas (`ArchetypeBounds 0..=5`), Shannon-entropy natural pacing (`pace.ts`), and bounded session reads ([`pikl-lifelike-pareto.md`](evaluations/pikl-lifelike-pareto.md), [`pikl-lifelike-v2.md`](evaluations/pikl-lifelike-v2.md)):

| Metric (`tau = 0.50`, unless noted) | v1 Blueprint (`tau = 0`) | v1 Lifelike (`hu-m1`/`6max-s1`/`9max-o1`) | **v2 Lifelike (`hu-m2`/`6max-s2`/`9max-s2`)** | Real Humans (`PHH 6max_100bb`) |
| --- | ---: | ---: | ---: | ---: |
| Held-out PHH NLL (nats, `N = 19,619`) | `1.9521` | `0.6956` | **`0.6528`** (`−6.2%` vs v1) | — |
| Held-out Top-1 (7-cls) / Coarse (3-cls) | `75.79%` / `79.84%` | `81.14%` / `83.97%` | **`82.00%` / `84.62%`** | — |
| Action JSD / Sizing JSD (held-out) | `0.01163` / `0.05189` | `0.00298` / `0.01070` | **`0.00267` / `0.01208`** | — |
| High-sample HU LBR (3,000 deals) | — | `+98.46` (`+52.75..+144.18`) | **`+62.34`** (`+16.34..+108.33`, `−36.12`) | — |
| High-sample 6-max LBR (1,500 deals) | — | `+56.72` (`+21.03..+92.42`) | **`+48.29`** (`+16.82..+79.77`, `−8.43`) | — |
| 6-max Cardroom Macro 6-Stat JSD | — | `0.01269` | **`0.00726`** (`−43%` vs v1) | `0.00000` |
| 6-max VPIP / PFR / 3-Bet / C-Bet / WTSD / AF | — | `26.5 / 15.8 / 6.2 / 34.6 / 32.9% / 2.39` | **`25.2 / 16.1 / 7.0 / 40.6 / 30.9% / 2.42`** | `27.3 / 16.0 / 6.3 / 65.5 / 30.1% / 2.30` |
| `bet-audit` open-shoves / `KK` call / `32o,96s` / `q8` | — | `0.00%` / `100%` / `0%` / `0.0000` | **`0.00%` / `100%` / `0%` / `0.0000`** | `<0.2%` |
| Session read: 100 bb Shover gain / Trap Phase 2 | — | `+93.9` / `0.00` loss | **`+154.0`** (`+330.2` adapt) / **`0.00` loss** (`+65.7` vs `+61.0`) | — |
| Session read: Relentless-opener 3-bet shift | — | `+6.7 pp` sampled (`+6.9 pp` anal.) | **`+9.8 pp` sampled** (`19.5→29.3%`) / **`+5.9 pp` anal.** | — |

On native `9max-s2-s0-12000m` (`f8101fc`), Lifelike wins **`+83.0` / `+117.0 bb/100`** vs Easy (`100/200 bb`), **`+53.5` / `+130.9`** vs Medium, and **`+474.3` / `+909.0`** vs Shover while keeping `0.00%` open-shoves and `6.7%` non-all-in postflop re-raises. (Honest caveat: against eight passive Calling Stations limping 9-way, `pi_human` suppresses `9max-s2`'s iso-shoves, trimming 9-max Calling Station win rates to `+11.1 / +31.8 / +21.2 bb/100` vs `9max-o1`'s `+267.9 / +916.4 / +965.8`.)

### 7.3 Coherent Easy & Medium Skill Ladder (`P10.2`)

Retiring the legacy 50/50 Hard/Easy coin-flip (`MixedPolicy`) and frozen `heuristic_v1` (which folded 97.9% to shoves and lost `−66.0` / `−39.0 bb/100` to `shover`), `P10.2` rebuilt Easy (`Heuristic`) as a calibrated stochastic recreational player and Medium (`CoherentMedium`, `MEDIUM_BP_WEIGHT = 0.44`) over each format's champion blueprint ([`docs/evaluations/easy-medium-v2.md`](evaluations/easy-medium-v2.md)):

- **18/18 anti-shover wins (`95% CI > 0`):** Easy wins `+104.21` to `+598.80 bb/100` and Medium wins `+168.81` to `+714.89 bb/100` across `40/100/200 bb` and `2/6/9` seats.
- **Strict `Hard > Medium > Easy` ladder on all three v2 champions (100 bb, every `95% CI > 0`):**
  - **Heads-up (`hu-m2-s0-3500m`, 12k hands):** Hard vs Med **`+68.54`** (`+43.65..+93.43`), Med vs Easy **`+81.89`** (`+57.97..+105.81`), Hard vs Easy **`+88.22`** (`+58.81..+117.62`).
  - **6-max (`6max-s2-s0-6000m`, 24k hands):** Hard vs Med **`+33.79`** (`+15.35..+52.23`), Med vs Easy **`+78.74`** (`+50.13..+107.35`), Hard vs Easy **`+89.27`** (`+62.58..+115.96`).
  - **9-max (`9max-s2-s0-12000m`, 36k hands):** Hard vs Med **`+50.20`** (`+33.10..+67.31`), Med vs Easy **`+45.61`** (`+20.69..+70.52`), Hard vs Easy **`+46.30`** (`+23.04..+69.56`).

---

## 8. Tournament ICM & `<25 bb` Short-Stack AI (`P17.2`)

Cash-game blueprints trained at `50/100/200 bb` without antes misplay `<25 bb` ante-pot push/fold math and tournament bubble survival risk. [`crates/rivermind-core/src/icm.rs`](../crates/rivermind-core/src/icm.rs) (`671bdaf`, wired live into `TableRunner` & `Mtts` via `ServedBot`'s optional `TournamentContext` in `f9b07ee`) adds:

- **Exact Malmuth-Harville ICM (`icm_equity_exact`):** Subset DP over up to `<= 10` alive seats with automatic Plackett-Luce exponential-race Monte Carlo fallback for larger MTT fields.
- **Card-removal push/fold Nash equilibrium (`solve_push_fold_equilibrium`):** Multi-seat (`2..=9`) ante-aware Nash equilibrium over all 169 canonical hands using exact `unblocked_combos` and `icm_equity_after_hand` payoffs (`<= 15.5 bb` push/fold, `15.5–25 bb` shallow open + shove + resteal, postflop bubble risk-premium filtering for bubble factor `BF > 1.06`). Omitting `TournamentContext` executes the byte-identical cash-game path.

### Paired Tournament Benchmarks (`671bdaf`, [`docs/evaluations/p17-2-icm-short-stack.md`](evaluations/p17-2-icm-short-stack.md))

| Scenario (`1,000` paired deals/spot, `seed = 20261207`) | Tier | Seats | ICM-EV Δ (`pp/100`) | 95% CI | `t`-stat | Chip-EV Δ (`bb/100`) | `p95` Latency | Verdict |
| --- | --- | ---: | ---: | --- | ---: | ---: | ---: | :---: |
| HU 10 bb + 12.5% Ante | Hard | 2 | **`+81.065`** | `+54.460 to +107.670` | `+5.97` | `+54.04` | `5.15 ms` | PASS |
| HU 15 bb + 12.5% Ante | Hard | 2 | **`+61.200`** | `+37.287 to +85.113` | `+5.02` | `+61.20` | `9.97 ms` | PASS |
| HU 25 bb + 12.5% Ante | Hard | 2 | `+5.427` | `−12.798 to +23.652` | `+0.58` | `+9.05` | `5.43 ms` | Positive (CI spans 0) |
| 4p SNG Stone Bubble (3 paid, 15 bb + ante) | Hard | 4 | **`+31.466`** | `+20.588 to +42.344` | `+5.67` | `+39.62` | `15.04 ms` | PASS |
| 6-Max SNG Bubble (2 paid, 10 bb + 20% ante) | Hard | 6 | **`+100.427`** | `+86.520 to +114.333` | `+14.15` | `+69.00` | `20.12 ms` | PASS |
| 6-Max SNG Bubble (3 paid, 15 bb + 12.5% ante) | Hard | 6 | **`+30.848`** | `+21.722 to +39.975` | `+6.62` | `+39.80` | `18.57 ms` | PASS |
| 9-Max MTT Final Table Bubble (4 paid, 15 bb + ante) | Hard | 9 | **`+31.780`** | `+26.263 to +37.298` | `+11.29` | `+52.84` | `28.61 ms` | PASS |
| 4p SNG Stone Bubble (Medium Tier) | Medium | 4 | `+4.210` | `−11.445 to +19.865` | `+0.53` | `+1.00` | `13.48 ms` | Positive (CI spans 0) |
| 4p SNG Stone Bubble (Lifelike Tier) | Lifelike | 4 | **`+16.124`** | `+5.927 to +26.320` | `+3.10` | `+21.53` | `13.08 ms` | PASS |

- **Full Bubble-to-Finish 4-Player SNG Tournament ROI (`500` paired asymmetric SNGs = `2,000` seat entries, 1 ICM Hard vs 3 Cash Hard):** ICM Hard achieved **`+36.98%` ROI** (`83.05%` ITM) against Cash Hard's `+0.80%` ROI (`75.95%` ITM) — a paired gain of **`+36.18%` ROI (`+32.18% to +40.18%`, `t = +17.72`)** and **`+7.10 pp` ITM**.

---

## 9. Exact Postflop Coaching Boundary (`feltprep-engine`, `P15.3`) & Unified `blueprint suite` Gate (`P17.3`)

### 9.1 Unidirectional MIT → GPL-3.0-or-Later Coaching Boundary (`coach_solver.rs`, `P15.3`)

RiverMind Poker (`GPL-3.0-or-later`) integrates the owner's MIT-licensed exact postflop solver crate [`feltprep-engine`](https://github.com/dunamismax/feltprep) (pinned in [`crates/Cargo.toml`](../crates/Cargo.toml) at commit `1773ef6afc0a93603e6e6d0ad8ecfeb61070863d`, rooted at `ucsandman/postflop` `5fc7ee3d…`; full notice in [`licenses/FeltPrep-MIT.txt`](../licenses/FeltPrep-MIT.txt)). License flow is strictly unidirectional (`MIT → GPL-3.0-or-later`): no GPL RiverMind code flows back into FeltPrep.

[`crates/rivermind-core/src/coach_solver.rs`](../crates/rivermind-core/src/coach_solver.rs) (`84cfb17`) wraps `feltprep-engine` strictly for **post-hand Replay, Practice Strategy Trainer, 10-drill SM-2 mastery, Leak Finder, and PHH/PokerStars hand import** — never live competitive tables — under hard resource ceilings: `MAX_COACH_ITERATIONS = 1,000`, `DEFAULT_COACH_TIME_LIMIT_MS = 2,500` (`MAX = 15,000`), automatic `i16` compression above `32 MiB`, `MAX_SOLVER_BYTES = 128 MiB`, and `MAX_SOLVER_NODES = 250,000`. It returns exact per-action EV (chips and bb), EV-loss in bb, solver frequencies, range-vs-range equity, hero combo classification, optional ICM-adjusted postflop EV, and a 13×13 range heatmap.

### 9.2 Unified `blueprint suite` Pre-Promotion Regression Gate (`suite.rs`, `P17.3`)

[`crates/rivermind-core/src/suite.rs`](../crates/rivermind-core/src/suite.rs) (`dd1a934`) consolidates RiverMind's 16 standalone evaluation binaries behind a single deterministic, auditable CLI (`blueprint suite --profile quick|full`) running all 7 canonical checks (`bet-audit`, `duplicate`, `lbr`, `pikl`, `easy-medium`, `adaptive`, `multiway-icm`) and emitting structured JSON (`rivermind-regression-suite` format `1`) + Markdown reports for every future model promotion.

---

## 10. Complete Outside Benchmarks & Exploitability Tables (D-7)

All outside benchmarks run via [`crates/rivermind-benchmark`](../crates/rivermind-benchmark) (`P9.2`), rebuilding every remote hand inside `rivermind-core`'s engine so every server action is validated against [`docs/rules.md`](rules.md). Slumbot runs anonymously (no public leaderboard submission); GTO Wizard Benchmark runs under `"RiverMind"` (`"RiverMind Poker"`) strictly for evaluation (its data never trains, tunes, or calibrates any model).

### 10.1 GTO Wizard Benchmark — HUNL 200 bb (AIVAT)

| Candidate | Hands | **AIVAT (bb/100)** | **AIVAT 95% CI** | Plain (bb/100) | `below_smallest` / `off_tree` | Report |
| --- | ---: | ---: | --- | ---: | ---: | --- |
| `hu-m1-s0-1024m` (blueprint) | 6,000 | `−22.50` | `−29.30 to −15.70` | `−46.16` | `17.4%` / `16.1%` | [`hu-m1-s0-1024m-gtowizard.md`](evaluations/hu-m1-s0-1024m-gtowizard.md) |
| `hu-m1-s0-1024m` + Maxmargin river search | 4,000 | `−26.50` | `−34.56 to −18.44` | `−20.56` | `21.4%` / `18.3%` | [`hu-m1-s0-1024m-search-maxmargin-gtowizard.md`](evaluations/hu-m1-s0-1024m-search-maxmargin-gtowizard.md) |
| `hu-m1-s0-1024m` + river search (`P9.12`) | 4,000 | `−18.81` | `−25.65 to −11.97` | `+4.20` | `20.9%` / `18.6%` | [`hu-m1-s0-1024m-search-gtowizard.md`](evaluations/hu-m1-s0-1024m-search-gtowizard.md) |
| **`hu-m2-s0-1500m` + river search** | 4,000 | **`−10.22`** | **`−16.54 to −3.91`** | `−37.45` | `20.5%` / `15.0%` | [`hu-m2-s0-1500m-search-gtowizard.md`](evaluations/hu-m2-s0-1500m-search-gtowizard.md) |
| `hu-m2-s0-3500m` + river search *(live)* | 4,000 | **`−23.93`** | `−33.40 to −14.47` | `−38.90` | `20.7%` / `15.0%` | [`hu-m2-s0-3500m-search-gtowizard.md`](evaluations/hu-m2-s0-3500m-search-gtowizard.md) |
| **`hu-m2-s0-3500m` + PBS-net turn search *(Wave 10 gate PASS)*** | **4,000** | **`−12.28`** | **`−18.79 to −5.77`** | **`+56.51`** | `26.4%` / `17.8%` | [`hu-m2-s0-3500m-turn-search-r500-32k-gtowizard.md`](evaluations/hu-m2-s0-3500m-turn-search-r500-32k-gtowizard.md) |

*Honest reading (D-7):* Adding PBS-net turn search (`RNET_32K`) on `hu-m2-s0-3500m` cuts the 200 bb AIVAT loss nearly in half relative to live river search (`−23.93 → −12.28 bb/100`, `+11.65 bb/100` jump) and delivers a `+10.22 bb/100` jump over `v1.0.0` `hu-m1-s0-1024m` (`−22.50`). Closing the remaining pre-turn gap (where `26.4%` of pre-turn opponent bets fall below `hu-m2`'s smallest flop/preflop sizing) awaits lower-error flop PBS value nets.

### 10.2 Slumbot — HUNL 200 bb

| Candidate | Hands | Plain (bb/100) | Plain 95% CI | Less Slumbot Baseline | Less-Baseline 95% CI | Report |
| --- | ---: | ---: | --- | ---: | --- | --- |
| `hu-m1-s0-1024m` (blueprint) | 20,000 | `−10.35` | `−36.09 to +15.39` | `+18.37` | `−4.91 to +41.65` | [`hu-m1-s0-1024m-slumbot.md`](evaluations/hu-m1-s0-1024m-slumbot.md) |
| `hu-m1-s0-1024m` + Maxmargin river search | 10,000 | `−7.10` | `−46.75 to +32.55` | `+6.68` | `−27.13 to +40.49` | [`hu-m1-s0-1024m-search-maxmargin-slumbot.md`](evaluations/hu-m1-s0-1024m-search-maxmargin-slumbot.md) |
| `hu-m1-s0-1024m` + river search (`P9.12`) | 10,000 | **`+0.65`** | `−31.41 to +32.72` | `−12.71` | `−43.46 to +18.04` | [`hu-m1-s0-1024m-search-slumbot.md`](evaluations/hu-m1-s0-1024m-search-slumbot.md) |
| `hu-m2-s0-1500m` + river search | 5,000 | `−11.91` | `−58.86 to +35.04` | `+27.73` | `−19.04 to +74.50` | [`hu-m2-s0-1500m-search-slumbot.md`](evaluations/hu-m2-s0-1500m-search-slumbot.md) |
| `hu-m2-s0-3500m` + river search *(live)* | 5,000 | `−12.37` | `−57.58 to +32.85` | `−25.75` | `−66.04 to +14.54` | [`hu-m2-s0-3500m-search-slumbot.md`](evaluations/hu-m2-s0-3500m-search-slumbot.md) |
| **`hu-m2-s0-3500m` + PBS-net turn search *(Wave 10)*** | **4,000** | **`+12.11`** | `−41.47 to +65.68` | **`+0.04`** | `−54.21 to +54.28` | [`hu-m2-s0-3500m-turn-search-r500-32k-slumbot.md`](evaluations/hu-m2-s0-3500m-turn-search-r500-32k-slumbot.md) |

All Slumbot runs are statistically inconclusive within 5k–20k hands due to 200 bb un-duplicated raw variance.

### 10.3 Local Best Response (LBR & LBR-from-HU, 100 bb, `1/2`, `1`, all-in)

| Format | Model & Level | Deals (Hands) | LBR (bb/100) | 95% CI | Report |
| --- | --- | ---: | ---: | --- | --- |
| Heads-up | `hu-m1-s0-1024m` blueprint | 200,000 (400k) | `+126.52` | `+120.41 to +132.63` | [`hu-m1-s0-1024m-lbr.md`](evaluations/hu-m1-s0-1024m-lbr.md) |
| Heads-up | `hu-m1-s0-1024m` + river search | 20,000 (40k) | `+91.61` | `+73.06 to +110.16` | [`hu-m1-s0-1024m-search-lbr.md`](evaluations/hu-m1-s0-1024m-search-lbr.md) |
| Heads-up | `hu-m1-s0-1024m` + Maxmargin river search | 20,000 (40k) | `+91.93` | `+72.98 to +110.89` | [`hu-m1-s0-1024m-search-maxmargin-lbr.md`](evaluations/hu-m1-s0-1024m-search-maxmargin-lbr.md) |
| Heads-up | `hu-m2-s0-1500m` blueprint | 20,000 (40k) | `+111.76` | `+92.90 to +130.63` | [`hu-m2-s0-1500m-lbr.md`](evaluations/hu-m2-s0-1500m-lbr.md) |
| Heads-up | `hu-m2-s0-1500m` + river search | 20,000 (40k) | `+71.25` | `+53.01 to +89.49` | [`hu-m2-s0-1500m-search-lbr.md`](evaluations/hu-m2-s0-1500m-search-lbr.md) |
| Heads-up | `hu-m2-s0-3500m` blueprint | 20,000 (40k) | `+107.11` | `+88.00 to +126.21` | [`hu-m2-s0-3500m-lbr.md`](evaluations/hu-m2-s0-3500m-lbr.md) |
| Heads-up | **`hu-m2-s0-3500m` + river search *(live)*** | 20,000 (40k) | **`+69.01`** | `+50.66 to +87.37` | [`hu-m2-s0-3500m-search-lbr.md`](evaluations/hu-m2-s0-3500m-search-lbr.md) |
| Heads-up | `hu-m2-s0-3500m` + `turn-search --value-net` *(Wave 7 pilot)* | 1,000 (2k) | `+28.27` | `−49.96 to +106.49` | [`p9-6-pbs-value-net.md` §10](evaluations/p9-6-pbs-value-net.md) |
| Heads-up | `hu-m2-s0-3500m` + `turn-search --value-net` *(Wave 8, 15k net)* | 4,000 (8k) | `+35.86` | `−5.83 to +77.56` | [`p9-6-pbs-value-net.md` §11](evaluations/p9-6-pbs-value-net.md) |
| Heads-up | **`hu-m2-s0-3500m` + `turn-search --value-net` *(Wave 10, 32k net, gate PASS)*** | **10,000 (20k)** | **`+21.13`** | **`−4.79 to +47.05`** | [`hu-m2-s0-3500m-turn-search-r500-32k-lbr-10k.md`](evaluations/hu-m2-s0-3500m-turn-search-r500-32k-lbr-10k.md) |
| Heads-up | `RiverMind Lifelike` (`hu-m2`, `tau = 0.50`) | 3,000 (6k) | `+62.34` | `+16.34 to +108.33` | [`pikl-lifelike-v2.md`](evaluations/pikl-lifelike-v2.md) |
| 6-max | `6max-s1-s0-3600m` blueprint | 100,000 (600k) | `+77.14` | `+73.92 to +80.35` | [`6max-s1-s0-3600m-lbr.md`](evaluations/6max-s1-s0-3600m-lbr.md) |
| 6-max | **`6max-s2-s0-6000m` blueprint *(live)*** | 100,000 (600k) | **`+67.16`** | `+63.99 to +70.33` | [`6max-s2-s0-6000m-lbr.md`](evaluations/6max-s2-s0-6000m-lbr.md) |
| 6-max | `6max-s2-s0-6000m` + `multiway-search` *(unserved)* | 5,000 (30k) | `+58.95` | `+44.51 to +73.39` | [`6max-s2-s0-6000m-mw-search-lbr.md`](evaluations/6max-s2-s0-6000m-mw-search-lbr.md) |
| 6-max | `RiverMind Lifelike` (`6max-s2`, `tau = 0.50`) | 1,500 (9k) | `+48.29` | `+16.82 to +79.77` | [`pikl-lifelike-v2.md`](evaluations/pikl-lifelike-v2.md) |
| 9-max | `9max-o1-s0` blueprint | 100,000 (900k) | `+50.68` | `+48.46 to +52.90` | [`9max-o1-s0-lbr.md`](evaluations/9max-o1-s0-lbr.md) |
| 9-max | `9max-o1-e50-s0` blueprint *(D-30 LBR waived)* | 100,000 (900k) | `+56.53` | `+54.31 to +58.76` | [`9max-o1-e50-s0-lbr.md`](evaluations/9max-o1-e50-s0-lbr.md) |
| 9-max | `9max-s2-s0-12000m` blueprint *(live)* | 100,000 (900k) | `+47.37` | `+45.26 to +49.47` | [`9max-s2-s0-12000m-lbr.md`](evaluations/9max-s2-s0-12000m-lbr.md) |
| 9-max | **`9max-s2-s0-12000m` + `multiway-search` *(gate PASS)*** | 5,000 (45k) | **`+40.79`** | `+31.39 to +50.19` | [`9max-s2-s0-12000m-mw-search-lbr.md`](evaluations/9max-s2-s0-12000m-mw-search-lbr.md) |

### 10.4 Index of Published Evaluation Reports in `docs/evaluations/`

- **Registry & historical ledger:** [`docs/models.md`](models.md), [`docs/models.json`](models.json), [`docs/evaluations/README.md`](evaluations/README.md)
- **Playtest & v2 abstraction design:** [`betting-audit-2026-12-02.md`](evaluations/betting-audit-2026-12-02.md), [`p9-13-design-and-trials.md`](evaluations/p9-13-design-and-trials.md), [`6max-s2-s0-6000m-audit.md`](evaluations/6max-s2-s0-6000m-audit.md), [`9max-s2-s0-6000m-audit.md`](evaluations/9max-s2-s0-6000m-audit.md), [`9max-s2-s0-12000m-audit.md`](evaluations/9max-s2-s0-12000m-audit.md)
- **Heads-up blueprints & search:** [`hu-m1-s0-1024m-served.md`](evaluations/hu-m1-s0-1024m-served.md), [`hu-m1-s0-1024m-river-search.md`](evaluations/hu-m1-s0-1024m-river-search.md), [`hu-m1-s0-1024m-turn-search.md`](evaluations/hu-m1-s0-1024m-turn-search.md), [`hu-m1-s0-1024m-turn-carry-vs-river.md`](evaluations/hu-m1-s0-1024m-turn-carry-vs-river.md), [`hu-m1-s0-1024m-search-50k.md`](evaluations/hu-m1-s0-1024m-search-50k.md), [`hu-m1-s0-1024m-search-maxmargin.md`](evaluations/hu-m1-s0-1024m-search-maxmargin.md), [`hu-m2-s0-1500m-served.md`](evaluations/hu-m2-s0-1500m-served.md), [`hu-m2-s0-3500m-served.md`](evaluations/hu-m2-s0-3500m-served.md), [`hu-m2-s0-3500m-search-50k.md`](evaluations/hu-m2-s0-3500m-search-50k.md)
- **Multiway search (`P9.14`):** [`p9-14-multiway-search.md`](evaluations/p9-14-multiway-search.md), [`6max-s2-s0-6000m-mw-search.md`](evaluations/6max-s2-s0-6000m-mw-search.md), [`6max-s2-s0-6000m-mw-search-40k.md`](evaluations/6max-s2-s0-6000m-mw-search-40k.md), [`9max-s2-s0-12000m-mw-search.md`](evaluations/9max-s2-s0-12000m-mw-search.md), [`9max-s2-s0-12000m-mw-search-10k.md`](evaluations/9max-s2-s0-12000m-mw-search-10k.md), [`9max-s2-s0-12000m-mw-search-lbr.md`](evaluations/9max-s2-s0-12000m-mw-search-lbr.md)
- **PBS value networks (`P9.6`/`P17.3`):** [`p9-6-pbs-value-net.md`](evaluations/p9-6-pbs-value-net.md), [`p9-6-pbs-value-net.json`](evaluations/p9-6-pbs-value-net.json), [`hu-m2-s0-3500m-turn-search-r500-32k-10k.md`](evaluations/hu-m2-s0-3500m-turn-search-r500-32k-10k.md), [`hu-m2-s0-3500m-turn-search-r500-32k-lbr-10k.md`](evaluations/hu-m2-s0-3500m-turn-search-r500-32k-lbr-10k.md), [`hu-m2-s0-3500m-turn-search-r500-32k-gtowizard.md`](evaluations/hu-m2-s0-3500m-turn-search-r500-32k-gtowizard.md), [`hu-m2-s0-3500m-turn-search-r500-32k-slumbot.md`](evaluations/hu-m2-s0-3500m-turn-search-r500-32k-slumbot.md)
- **Safe session adaptation (`P9.15`):** [`p9-15-safe-adaptation.md`](evaluations/p9-15-safe-adaptation.md), [`p9-15-safe-adaptation.json`](evaluations/p9-15-safe-adaptation.json), [`p9-15-safe-adaptation-v2.json`](evaluations/p9-15-safe-adaptation-v2.json)
- **Human prior, `RiverMind Lifelike` & skill ladder (`P10.1`–`P10.3`):** [`phh-human-prior.md`](evaluations/phh-human-prior.md), [`pikl-lifelike-pareto.md`](evaluations/pikl-lifelike-pareto.md), [`pikl-lifelike-v2.md`](evaluations/pikl-lifelike-v2.md), [`easy-medium-v2.md`](evaluations/easy-medium-v2.md)
- **Tournament ICM (`P17.2`):** [`p17-2-icm-short-stack.md`](evaluations/p17-2-icm-short-stack.md), [`p17-2-icm-short-stack.json`](evaluations/p17-2-icm-short-stack.json)

---

## 11. Honest Limitations, Overrides & Open Work

Under **D-7**, RiverMind publishes its unsolved gaps beside its gains:

1. **Owner overrides on inconclusive 100 bb head-to-head (`D-38`, `D-40`):** All three v2 champions (`hu-m2-s0-3500m`, `6max-s2-s0-6000m`, `9max-s2-s0-12000m`) beat Easy, Calling Station, and the LBR rule with no waivers, and closed concrete playtest defects, but their 100 bb H2H matches against the `v1.0.0` champions spanned zero (`+1.09`, `−2.58`, `−2.92`). `hu-m2-s0-3500m`'s river search passed on AIVAT (`+7.05`, `+1.78 to +12.32`) rather than plain intervals (`+6.09`, `−0.13 to +12.30`) under **D-38**. Phase 9's zero-waiver H2H exit criterion remains open until multiway search and multi-street PBS search clear it.
2. **200 bb GTO Wizard Benchmark pre-turn gap:** Wave 10's PBS-net turn search cut `hu-m2-s0-3500m`'s 200 bb AIVAT loss nearly in half (`−23.93 → −12.28 bb/100`), beating `v1.0.0` `hu-m1-s0-1024m` (`−22.50`) by `+10.22 bb/100`, while pre-turn off-tree bets (`26.4%` `below_smallest`) remain un-searched until flop PBS accuracy improves.
3. **9-max non-shove BB deficit:** Live 9-max `MultiwaySearchPolicy` is now deployed on `ubuntu-vm` (`081e078`/`4018e9a`), fixing preflop shove defence (`KK` `41%→100%`, `96s`/`32o` `0%`); a non-shove BB gap (`−111.91 bb/100` vs `9max-o1-e50-s0`) remains on earlier streets.
4. **6-max `multiway-search` & multiway variance reduction:** 6-max `multiway-search` remained inconclusive against its blueprint even over 40,000 deals (`+2.86`, `−0.66 to +6.37`, unserved under **D-39**) because AIVAT is currently implemented for heads-up only (`aivat.rs`).
5. **PBS value-net serving & Flop PBS v2 gap (`P9.6`/`P17.3`):** `turn-search --value-net` (`RNET_32K`) passed the zero-waiver 10k promotion gate (`+15.25 [+1.27, +29.22]` plain vs blueprint, LBR `+21.13`, GTOW AIVAT `−12.28`, `p95 = 1,277.6 ms`) and awaits `serve.rs`/`rivermind-node` wiring, `ubuntu-vm` `p95 <= 2.0 s` check, and registry promotion (`blueprint level`). Scaled Flop PBS v2 (`11,948` samples, `0.1434` MAE) beats continuation `flop-search` by `+82.96` AIVAT at `p95 = 303.4 ms`, but still scores `−10.00` (`−43.16 to +23.15`) vs the blueprint over 2k deals and remains offline R&D.
6. **Remaining platform & playtest milestones:** `P17.1` retirement of duplicated TypeScript bot modules (`D-32(4)`) is complete and live (`38a9d53`); `P10.5` structured poker-player playtest iteration loop and `P9.10` Criterion 2 owner gate before any external publication remain open.

---

## 12. Master Reproducibility Appendix

**Toolchain:** Rust `1.99` (edition `2024`, [`crates/rust-toolchain.toml`](../crates/rust-toolchain.toml), pinned crates in [`crates/Cargo.lock`](../crates/Cargo.lock), `feltprep-engine` commit `1773ef6afc0a93603e6e6d0ad8ecfeb61070863d`). All offline commands run from the repository root after `cd crates && cargo build --release && cd ..`:

```sh
# 1. Core correctness, rule hands, parity & registry integrity
cd crates
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
target/release/engine-reference fuzz
target/release/chunk-parity && target/release/train-parity && target/release/train-parity --abstraction 6max-s1
cd ../web && pnpm engine:parity && pnpm bots:parity && cd ..

# 2. Verify all kept champion checkpoints & serving bundles against docs/models.json
crates/target/release/blueprint champions --verify artifacts/models

# 3. Potential-aware EMD card tables & v2 blueprint training (nice -n 19)
nice -n 19 crates/target/release/tables build --out artifacts/tables/hu-m2-emd --name hu-m2-emd --method emd \
  --flop_buckets 1000 --turn_buckets 1000 --river_buckets 1000 --emd_river_clusters 50 --emd_turn_clusters 32 \
  --sample 200000 --max_iter 100 --seed 0 --threads 8
nice -n 19 crates/target/release/tables build --out artifacts/tables/c200-emd --name c200-emd --method emd \
  --flop_buckets 200 --turn_buckets 200 --river_buckets 200 --emd_river_clusters 50 --emd_turn_clusters 32 \
  --sample 100000 --max_iter 50 --seed 0 --threads 3

# 4. Heads-up river search gate & outside benchmarks (P9.12, P9.2)
B_HU=artifacts/models/hu-m2-s0-3500m/bundle
nice -n 19 crates/target/release/blueprint evaluate $B_HU --name hu-m2-s0-3500m-search-50k --out docs/evaluations \
  --deals 50000 --seed 0 --against heuristic@100 --against calling_station@100 --against bundle:$B_HU@100 --level search --aivat
nice -n 19 crates/target/release/blueprint lbr $B_HU --name hu-m2-s0-3500m-search-lbr --out docs/evaluations \
  --deals 20000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1 --level search
crates/target/release/benchmark slumbot $B_HU --search --run artifacts/benchmarks/slumbot-hu-m2-s0-3500m-search --hands 5000 --threads 1
crates/target/release/benchmark gtowizard $B_HU --search --run artifacts/benchmarks/gtowizard-hu-m2-s0-3500m-search --hands 4000 --threads 4

# 5. Multiway search 9-max zero-waiver gate & WorkerPool stress (P9.14)
B_9M=artifacts/models/9max-s2-s0-12000m/bundle
nice -n 19 crates/target/release/blueprint evaluate $B_9M --name 9max-s2-s0-12000m-mw-search-10k --out docs/evaluations \
  --deals 10000 --seed 0 --against bundle:$B_9M@100 --against heuristic@100 --against calling_station@100 --level multiway-search
nice -n 19 crates/target/release/blueprint lbr $B_9M --name 9max-s2-s0-12000m-mw-search-lbr --out docs/evaluations \
  --deals 5000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1 --level multiway-search
crates/target/release/multiway-search-eval --stress-only --nine $B_9M --stress-tables 4,8 --stress-workers 4,8 \
  --bench-hands 60 --time-limit-ms 1500 --seed 20261207 --out docs/evaluations/p9-14-multiway-search-9max-stress.json

# 6. PBS value networks & zero-waiver 10k turn-search promotion gate (P9.6 / P17.3, Wave 10)
RNET=artifacts/pbs/hu-m2-net-r500-32k-256x4-wd2e4.json
FNET=artifacts/pbs/hu-m2-flop-v2-192x2-12k.json
crates/target/release/pbs-value eval $RNET artifacts/pbs/hu-m2-valid-s1-it500.pbs
crates/target/release/pbs-value eval $FNET artifacts/pbs/hu-m2-flop-valid-s32-strat.pbs
nice -n 19 crates/target/release/blueprint evaluate $B_HU --name hu-m2-s0-3500m-turn-search-r500-32k-10k --out docs/evaluations --deals 10000 --seed 0 --against heuristic@100 --against calling_station@100 --against bundle:$B_HU@100 --level turn-search --value-net $RNET --aivat --threads 8
nice -n 19 crates/target/release/blueprint lbr $B_HU --name hu-m2-s0-3500m-turn-search-r500-32k-lbr-10k --out docs/evaluations --deals 10000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1 --level turn-search --value-net $RNET --threads 8
nice -n 19 crates/target/release/search-match $B_HU --deals 10000 --seed 0 --threads 8 --turn --control river --value-net $RNET --out artifacts/pbs/hu-m2-match-r500-32k-vs-river-10000.json
nice -n 19 crates/target/release/benchmark gtowizard $B_HU --turn --value-net $RNET --run artifacts/benchmarks/gtowizard-hu-m2-s0-3500m-turn-search-r500-32k --hands 4000 --seed 0 --threads 2
nice -n 19 crates/target/release/benchmark slumbot $B_HU --turn --value-net $RNET --run artifacts/benchmarks/slumbot-hu-m2-s0-3500m-turn-search-r500-32k --hands 4000 --seed 0 --threads 1
nice -n 19 crates/target/release/search-match $B_HU --deals 2000 --seed 0 --threads 8 --flop --value-net $RNET --flop-value-net $FNET --control river --out artifacts/pbs/hu-m2-flop-v2-12k-match-vs-river-2000.json

# 7. Safe session adaptation (P9.15), Lifelike piKL (P10.3), Easy/Medium (P10.2), ICM (P17.2) & Unified Suite (P17.3)
B_6M=artifacts/models/6max-s2-s0-6000m/bundle
nice -n 19 crates/target/release/adaptive-eval --hu-bundle $B_HU --six-bundle $B_6M \
  --hu-sessions 160 --hu-river-sessions 24 --hu-iters 80 --mw-sessions 36 --mw-river-sessions 12 \
  --mw-hu-river-iters 60 --mw-iters 800 --bench-hands 40 --threads 4 --seed 20261204 \
  --out docs/evaluations/p9-15-safe-adaptation-v2.json
nice -n 19 crates/target/release/pikl-eval --prior artifacts/human-data/prior-v1/pi-human-v1.json \
  --phh artifacts/human-data/phh-github/data --hu $B_HU --six $B_6M --nine $B_9M --threads 3 \
  --pareto-deals 1000 --lbr-deals-hu 600 --lbr-deals-six 300 --matrix-hu 1500 --matrix-six 600 --matrix-nine 400 \
  --out docs/evaluations/pikl-lifelike-v2.json
nice -n 19 crates/target/release/easy-medium-eval --hu $B_HU --six $B_6M --nine $B_9M \
  --deals-hu 6000 --deals-six 4000 --deals-nine 4000 --seed 20261204 --threads 3 \
  --out docs/evaluations/easy-medium-v2-nine-s2.json
nice -n 19 crates/target/release/icm-eval --hu $B_HU --six $B_6M --nine $B_9M \
  --deals 1000 --tournaments 500 --seed 20261207 --threads 3 \
  --out-json docs/evaluations/p17-2-icm-short-stack.json --out-md docs/evaluations/p17-2-icm-short-stack.md
crates/target/release/blueprint suite --profile quick --hu $B_HU --six $B_6M --nine $B_9M \
  --prior artifacts/human-data/prior-v1/pi-human-v1.json --out artifacts/suite
```
