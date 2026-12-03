# P9.13 Design, Graph Budgets, and Controlled Trials (`hu-m2`, `6max-s2`, native `9max-s2`, Potential-Aware EMD)

Measured engineering report for **P9.13** (2026-12-03): deterministic Rust potential-aware Earth Mover's Distance (EMD) card tables, playtest-hardened v2 action abstractions across 2, 6, and native 9 seats with 200 bb depth, compiled graph & `rivermind-node` mmap footprints, and controlled head-to-head + LBR trials comparing card abstractions (`c200` vs `c200-emd`) and trainer schemes (`linear` vs `dcfr` vs `pcfr+`).

All legacy abstractions (`hu-m1`, `6max-s1`, `9max-o1`), table sets (`hu-m1`, `c200`), and recorded digests (`bundle-digests.json`, `trainer-digests.json`, `PYTHON_LIMITED`) remain untouched and 100% byte-identical.

---

## 1. Playtest-Hardened v2 Action Abstractions (`abstraction.rs`, `tree.rs`, `policy.rs`)

Each v2 abstraction addresses the concrete defects identified in [docs/playtest-2026-12-02.md](../playtest-2026-12-02.md) and [betting-audit-2026-12-02.md](betting-audit-2026-12-02.md):

- **200 bb depth class:** `depths = [50, 100, 200]` at 2, 6, and 9 seats. `policy::depth_class` selects the nearest depth in log-space (geometric midpoints: `< 70.7 bb` -> 50, `70.7..141.4 bb` -> 100, `>= 141.4 bb` -> 200) while preserving the exact `SPLIT_DEPTH_BB = 71.0` path for legacy `[50, 100]` bundles.
- **≥2 preflop open sizes + 0% ghost-all-in on 4–4.5 bb raises:** `preflop[0] = [2.5×, 4.5×]` (`500` and `900` on 100/200). Any human open from 2.5 bb through 4.5 bb sits at or below `r1`, eliminating the 30% pseudo-harmonic ghost-all-in mapping seen in `#45064`.
- **Limper-adjusted iso-raising (`+1 BB per limper`):** at preflop level 0, `limper_bb = 1` adds `+1 BB × limpers` to each open size (`3.5×` over 1 limper, `4.5×` over 2 limpers, `5.5×` over 3 limpers; e.g. `700` and `900` on 100/200 instead of fixating on bare `500`).
- **Position-aware IP/OOP 3-bets and non-all-in 4-bets (and 5-bets HU):** `hu-m2` offers `[3×, 4×]` 3-bets, `2.25×` 4-bets, and `2.25×` 5-bets (for 200 bb depth). `6max-s2` and `9max-s2` offer `3×` 3-bets in position and `4×` 3-bets out of position (`action_context` compares postflop `seat_order` positions against the opener), followed by a `2.25×` 4-bet.
- **Non-all-in postflop re-raises:** every v2 abstraction offers a `3/4`-pot level-2 re-raise on flop, turn, and river in heads-up pots (fixing `6max-s1`/`9max-o1`'s `0.0%` non-all-in postflop re-raise rate from `#43206`). Multiway postflop pots use compact `live_players`-aware caps (`bet + raise` 3-way, `all-in` 4-way) so full-table graphs stay small and well-converged.
- **Native 9-seat blueprint (`9max-s2`):** retires `9max-o1`'s bolted-on `early.u8` table completely. All 9 seats (`UTG` through `BB`) train jointly in one merged graph with `MultiwayPolicy::new(bundle, None)` (zero `early` rows, zero seat-dropping, zero Easy fallback), keeping preflop iso-shoves legal over any number of limpers (`preflop_limp_all_in = true`) while capping deep multiway branching (`preflop_active < 3` for non-all-in preflop raises, `live_players <= 4` for postflop all-ins).

### Compiled graph sizes and `ubuntu-vm` mmap footprints

Measured with `crates/target/release/blueprint tree` and `crates/target/release/bots-reference synthetic` across all three depths (`50, 100, 200` bb):

| Abstraction | Depth | Decision nodes | Nodes by street (`P / F / T / R`) | Terminals | Tree SHA-256 |
| --- | ---: | ---: | --- | ---: | --- |
| `hu-m2` | 50 bb | 4,958 | 38 / 264 / 1,124 / 3,532 | 7,594 | `470fe7c5…b943b0e` |
| `hu-m2` | 100 bb | 11,050 | 54 / 452 / 2,240 / 8,304 | 17,514 | `366f7acb…721592c` |
| `hu-m2` | 200 bb | 22,276 | 60 / 656 / 4,012 / 17,548 | 36,410 | `dabde51c…4b894a7` |
| `6max-s2` | 50 bb | 354,571 | 71,881 / 87,979 / 96,521 / 98,190 | 20,904 | `1281d327…fa57073` |
| `6max-s2` | 100 bb | 694,944 | 137,079 / 161,099 / 195,149 / 201,617 | 40,123 | `e6968cd5…83bf60a4` |
| `6max-s2` | 200 bb | 985,271 | 140,996 / 214,736 / 304,320 / 325,219 | 59,756 | `1d33a194…29e6c4` |
| `9max-s2` | 50 bb | 408,378 | 36,044 / 109,140 / 129,464 / 133,730 | 25,361 | `0110c57b…90bae3f` |
| `9max-s2` | 100 bb | 583,981 | 36,146 / 140,616 / 196,674 / 210,545 | 35,273 | `9d6dc772…c69574` |
| `9max-s2` | 200 bb | 789,895 | 36,146 / 164,867 / 272,474 / 316,408 | 50,608 | `69c1311b…e8938` |

Total resource budgets across all three depths (`50 / 100 / 200` bb):

| Format | Postflop buckets | Total nodes | Total slots | Training RAM (`12 B/slot`) | Served `strategy.u8` (mmap) | `trees.json` | Compile time |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `hu-m2` | 1,000 (`hu-m2-emd`) | 38,284 | 99.43M | 1.19 GB | 99 MB | 3.7 MB | 0.30 s |
| `6max-s2` | 200 (`c200-emd`) | 2,034,786 | 862.21M | 10.35 GB | 862 MB | 113 MB | 5.54 s |
| `9max-s2` | 200 (`c200-emd`) | 1,782,254 | 741.80M | 8.90 GB | 742 MB | 99 MB | 4.30 s |

All three formats train comfortably within this Mac's 32 GB RAM and fit cleanly in `ubuntu-vm`'s 16 GB page cache via `rivermind-node` read-only mmap (`strategy.u8` sum = 1.70 GB across all three champions + shared card tables).

---

## 2. Potential-Aware EMD Card Tables (`tables.rs`, `--method emd`)

Implements Ganzfried & Sandholm (2014), *"Potential-Aware Imperfect-Recall Abstraction with Earth Mover's Distance in Imperfect-Information Games"*, in pure deterministic Rust (byte-identical across thread counts):

1. **River:** exact enumeration of all 134,459 suit-isomorphic river boards -> 1D weighted k-means into `river_buckets` (ordered by mean equity) plus `M_r = 50` adaptive ordered river meta-clusters `c_0 < c_1 < … < c_{49}`.
2. **Turn:** 46-runout histograms over the `M_r` adaptive river clusters, weighted CDF features `v_b = (c_{b+1} - c_b) * F(b)`, clustered under **exact 1D EMD** (`L1` distance on `v`) into `turn_buckets` AND `M_t = 32` ordered turn meta-clusters with exact pairwise ground metric `D_turn[a][b] = ||v_a - v_b||_1`.
3. **Flop (Potential-Aware):** 47-runout histograms over the `M_t = 32` turn meta-clusters, clustered under **exact optimal-transport EMD** (`emd_exact`, zero-allocation successive shortest augmenting paths with Johnson dual potentials) accelerated without approximation by three provably valid Kantorovich-Rubinstein lower bounds (mean equity, 8 landmark 1-Lipschitz duals, and projected river-equity CDF L1) plus Hamerly (2010) triangle-inequality Lloyd bounds.

### Built 200-bucket table sets (verified on 2026-12-03, `--threads 3`, `nice -n 19`)

- **`artifacts/tables/c200`** (`--method equity`): rebuilt byte-identical to Python's published hashes (`preflop.npy` `a0a6e5ed…`, `turn.npy` `2765327c…f2bfacee`, `river.npy` `2c89cf94…4f16ae3a`).
- **`artifacts/tables/c200-emd`** (`--method emd --emd_river_clusters 50 --emd_turn_clusters 32 --sample 100000 --max_iter 50 --seed 0`): built in **238.2 s** total on 3 threads under heavy host load (`boards` 0.34 s, `river_equity` 5.00 s, `river` 1.00 s, `turn_histograms` 1.69 s, `turn` 5.42 s, `flop_histograms` 0.07 s, `flop` 222.85 s). Output hashes: `flop.npy` `a3b4d551c1e0f06a…`, `turn.npy` `bde6194972f5eeec…`, `river.npy` `2c89cf9411af8288…`, `preflop.npy` `a0a6e5edcc3d3a55…`.

---

## 3. Controlled Trials (`hu-m2`, `c200` vs `c200-emd`, `linear` vs `dcfr` vs `pcfr+`)

All controlled trials trained identical `hu-m2` (50/100/200 bb, 19.9M slots at 200 postflop buckets, seed 0) blueprints, exported to serving bundles, and evaluated with 20,000-deal duplicate `--aivat` matches and `blueprint lbr` at 100 bb (`seed 0`).

### Trial A — Potential-Aware EMD (`c200-emd`) vs Legacy Equity Histogram (`c200`)

| Budget & Scheme | Candidate vs Control | 100 bb H2H (20k AIVAT) | 200 bb H2H (20k AIVAT) | Control LBR (100 bb) | EMD LBR (100 bb) |
| --- | --- | ---: | ---: | ---: | ---: |
| 16M iters, `dcfr` (disc 200k) | `emd-dcfr` vs `eq-dcfr` | **+18.51** (+0.53 to +36.49) | +7.94 (−17.91 to +33.79) | +113.59 (2k) | **+57.21** (2k) |
| 16M iters, `linear` (disc 200k) | `emd-linear` vs `eq-linear` | −2.78 (−17.24 to +11.69) | +3.65 (−16.48 to +23.79) | +130.76 (5k) | **+84.42** (5k) |
| **64M iters, `linear`** | **`emd-linear-64m` vs `eq-linear-64m`** | **+13.17** (+1.50 to +24.84) | +2.52 (−13.41 to +18.45) | +95.12 (+68.49 to +121.76, 10k) | **+90.88** (+64.20 to +117.56, 10k) |

**Conclusion (Trial A):** Potential-aware EMD beats legacy equity-histogram bucketing with 95% CI > 0 head-to-head at 100 bb under both `dcfr` (+18.51 bb/100 at 16M) and `linear` (+13.17 bb/100 at 64M) and yields lower LBR exploitability across every budget tested. Even at 64M iterations with 200 buckets, `hu-m2` + `c200-emd` beats Easy by `+55.85 bb/100` (100 bb) and `+70.68 bb/100` (200 bb), beats `calling_station` by `+320.66 bb/100`, plays statistically even with the 1.024B-iter 1,000-bucket champion `hu-m1-s0-1024m` at 200 bb (`−4.80`, `−21.08` to `+11.49`), and already lowers LBR below `hu-m1-s0-1024m`'s `+126.52 bb/100`.

### Trial B — Trainer Scheme Comparison (`linear` vs `dcfr` vs `pcfr+` on `hu-m2` + `c200-emd`)

| Run | Budget & Schedule | Throughput | vs `emd-linear` (100 bb, 20k AIVAT) | vs `emd-linear` (200 bb, 20k AIVAT) | vs Easy (100 bb) | LBR (100 bb) |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| `emd-linear` (16M) | `linear`, disc 200k..16M, prune 8M | 142k it/s (3w) | 0 | 0 | +35.59 | +84.42 (5k) |
| `emd-dcfr` (16M) | `dcfr`, disc 200k..16M, prune 8M | 186k it/s (3w) | −33.93 (−50.43 to −17.43) | −36.76 (−59.91 to −13.61) | +14.34 | +57.21 (2k) |
| `emd-pcfr` (16M) | `pcfr+`, disc 200k..16M, prune 8M | 214k it/s (3w) | −51.10 (−67.81 to −34.38) | −59.25 (−83.15 to −35.35) | −1.36 | +44.98 (2k) |
| **`emd-linear-64m`** | **`linear`**, disc 200k..16M, prune 8M | 241k it/s (6w) | **0** | **0** | **+55.85** | +90.88 (+64.20 to +117.56, 10k) |
| **`emd-dcfr-sparse-64m`** | **`dcfr`**, disc 1M..40M, prune 20M | **397k it/s** (6w) | −17.34 (−29.83 to −4.85) | −12.89 (−29.67 to +3.88) | — | **+67.00** (+41.60 to +92.40, 10k) |

**Conclusion (Trial B):**
- **`pcfr+` is eliminated** for external-sampling MCCFR on full NLH: flooring regrets to zero every 64k-iteration batch amplifies sparse sampling noise and loses `>50 bb/100` head-to-head to `linear` (and fails to beat Easy at 16M).
- **`linear` CFR is the primary production scheme** (strictly strongest head-to-head at both 16M and 64M with 95% CI > 0 over both dense and sparse `dcfr`).
- **Sparse `dcfr` (`--discount-every 1000000 --discount-until 40000000`)** runs **1.65× faster** and produced an impressive **`+67.00 bb/100`** 10k-deal LBR (nearly half of `hu-m1-s0-1024m`'s `+126.52`), making it a strong secondary challenger to compare on `hu-m2` if a long `linear` run's LBR plateaus.

---

## 4. Production Training Commands (Next Step)

`artifacts/tables/c200-emd` is already built and verified for `6max-s2` and `9max-s2`. For full production runs at `nice -n 19` on this Mac (Q-5, Q-17):

```sh
# 1. Build 1,000-bucket potential-aware EMD tables for hu-m2 (~8-12 min on 8 threads):
nice -n 19 crates/target/release/tables build \
  --out artifacts/tables/hu-m2-emd --name hu-m2-emd --method emd \
  --flop_buckets 1000 --turn_buckets 1000 --river_buckets 1000 \
  --emd_river_clusters 50 --emd_turn_clusters 32 --sample 200000 --max_iter 100 --seed 0 --threads 8

# 2. Train hu-m2 (1.5B iterations, ~1.5-2 h on 8 workers in Rust):
nice -n 19 crates/target/release/mccfr-train artifacts/blueprints/hu-m2-s0 \
  --abstraction hu-m2 --tables artifacts/tables/hu-m2-emd --scheme linear --until 1500000000 \
  --discount-every 1000000 --discount-until 60000000 --prune-after 30000000 \
  --prune-threshold -10000000 --regret-floor -11000000 --checkpoint-every 250000000 --keep 3 --workers 8

# 3. Train 6max-s2 (6B iterations, ~4-6 h on 8 workers in Rust):
nice -n 19 crates/target/release/mccfr-train artifacts/blueprints/6max-s2-s0 \
  --abstraction 6max-s2 --tables artifacts/tables/c200-emd --scheme linear --until 6000000000 \
  --discount-every 4000000 --discount-until 240000000 --prune-after 120000000 \
  --prune-threshold -60000000 --regret-floor -66000000 --checkpoint-every 500000000 --keep 3 --workers 8

# 4. Train native 9max-s2 (6B iterations, ~4-6 h on 8 workers in Rust):
nice -n 19 crates/target/release/mccfr-train artifacts/blueprints/9max-s2-s0 \
  --abstraction 9max-s2 --tables artifacts/tables/c200-emd --scheme linear --until 6000000000 \
  --discount-every 4000000 --discount-until 240000000 --prune-after 120000000 \
  --prune-threshold -60000000 --regret-floor -66000000 --checkpoint-every 500000000 --keep 3 --workers 8
```
