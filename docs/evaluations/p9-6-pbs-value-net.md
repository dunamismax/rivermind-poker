# Evaluation: `P9.6` learned public-belief-state value network (foundation)

The first, small-scale build of `P9.6`: a public-belief-state (PBS) value network learned in pure Rust from depth-limited subgame solves, and wired into heads-up turn search as an optional leaf evaluator in place of the blueprint's continuation leaves. It is offline only, behind a flag: nothing served changes. The data and models here come from the `hu-m2-s0-1500m` blueprint, because the `P9.13` v2 champions are still training. The full gate (duplicate, LBR, Slumbot, GTO Wizard Benchmark, live latency) waits for them.

- **Code:** [`crates/rivermind-core/src/pbs.rs`](../../crates/rivermind-core/src/pbs.rs) (features, network, training, river values), [`src/bin/pbs-value.rs`](../../crates/rivermind-core/src/bin/pbs-value.rs) (`generate`, `train`, `eval`), `TurnSolve::new_with_value_net` in [`turn.rs`](../../crates/rivermind-core/src/turn.rs), `RiverSolve::hand_values` and `SearchPolicy::value_net` in [`search.rs`](../../crates/rivermind-core/src/search.rs), and `search-match --value-net`.
- **Raw results:** [`p9-6-pbs-value-net.json`](p9-6-pbs-value-net.json) holds the sample manifests, every network's training record, every `pbs-value eval` report and the three `search-match` reports.
- **Host:** this Mac, at `nice -n 19` with 3 threads, beside the `6max-s2-s0` training run and the `hu-m2-s0-3500m` LBR (load average 15 to 700 over the session). Latency figures from this machine are upper bounds and are not the `ubuntu-vm` serving budget.

## 1. Method

**What the network values.** A turn search (`turn.rs`) stops where the turn's betting closes with chips behind. The leaf's value is the river's value for every hand, which depends on the public state (board, pot, chips behind) and on both players' ranges: a public belief state (Brown et al., 2020, ReBeL; Schmid et al., 2023, Student of Games). Until now each leaf played out the blueprint's river and three biased copies of it (Brown, Sandholm and Amos, 2018). The network instead predicts the river *as river search would solve it*: CFR+ over all 1,081 hands with `SEARCH_RIVER`'s sizes.

**Representation.** On the full board, each hand's showdown percentile among the 1,081 hands (ties share the midpoint) places it on [0, 1]. Each role's range becomes its mass on 32 strength bins, with each hand split linearly between the two nearest bin centres and the result normalized to mean one. Four scalars follow: `ln(1 + spr)`, `1 / (1 + spr)`, flush possible, and board paired, for 68 inputs. The outputs are each role's expected value per bin in pots (64 outputs). A hand's value is read back through the same linear split and multiplied by the opponent weight it does not block, which gives the counterfactual value the solver adds. One constant shift per PBS then makes the two roles' values zero-sum against the given ranges (DeepStack's correction).

**Targets (`pbs-value generate`).** The blueprint plays itself from Python's decks (`deck_for(seed, i)`), with stacks cycling through 50, 100 and 200 bb. At every river start with chips behind, the generator takes the big blind's mapping of the hand (`BlueprintPolicy::probe`) and the ranges `blueprint_ranges` gives (floor 0.002). It then solves the river with `RiverSolve` for 200 CFR+ iterations and keeps `RiverSolve::hand_values`, each hand's best-response value against the other's solved strategy (at an equilibrium, the value of every hand the range holds). `--perturb 1` adds a copy of each sample whose two ranges are reweighted per strength octile by log-normal factors (σ = 1, plus σ/4 per hand). That covers beliefs a turn solve can reach and the blueprint does not. Each target bin is the range-weighted mean of its hands' values, with 2% of the weight spread evenly so that a bin the range barely holds still gets a value. Samples are written in deal order, so a file depends only on its settings.

**Network (`pbs-value train`).** A ReLU multilayer perceptron trained by Adam (lr 1e-3 falling linearly to 5%, batch 64, Huber δ = 1 in pots) in `f32` on one thread. A run is a deterministic function of its data, its settings and its seed (`a_network_learns_and_round_trips`). The network is stored as JSON whose weights read back to the bit.

**In the solver.** `TurnSolve::new_with_value_net` builds no continuations. Each pass of the discounted-CFR turn solve sends every reached leaf's two current reaches (the PBS the strategy leaves) through the network on that iteration's sampled river cards (3 by default), as ReBeL queries its value network at the current policy's PBS. Net leaves run on one thread. A best response at a net leaf uses its range at the turn's start in place of its own reach, so `exploitability()` is approximate on net leaves. `SearchPolicy::value_net` (`search-match --value-net`) turns it on for one bot. `TurnSolve::new`, `serve.rs` and the Node addon never turn it on, and with it off every solve is the bit it was: every pinned turn and river test passes unchanged.

## 2. Data

| Set | Seed | Deals | River PBSs solved | Samples (×2 with perturbed copy) | Wall time (3 threads) | SHA-256 |
| --- | --- | --- | --- | --- | --- | --- |
| Train | 0 | 16,000 | 4,337 | 8,674 | 1,354 s | `6a0bf9ee…849425b` |
| Held out | 1 | 3,000 | 830 | 1,660 | 131 s | `244b03b6…d2b90eda` |

A 200-iteration river solve and its targets took about 0.14 to 0.26 s of wall time per sample, depending on load. About 27% of deals reach a river start with chips behind. The two files total 180 MB, are kept in `artifacts/pbs/` and are not committed.

## 3. Value accuracy on held-out PBSs

The measure is the mean absolute error of each hand's value in pots, weighted by how often the pair of hands is dealt from the two ranges (range × unblocked opponent weight), over 1,660 held-out samples (seed 1, deals never trained on). **Check-down** is the naive leaf: the river checked through to showdown. **Target bins** is the error of the true values after binning, the floor any network with this representation can reach.

| Network (hidden) | Parameters | Epochs | Train / held-out loss | Per-hand MAE (pots) | Game-value MAE (pots) | Query (ms) |
| --- | --- | --- | --- | --- | --- | --- |
| Check-down baseline | — | — | — | 0.164 | 0.067 | — |
| 64 × 64 | 12,736 | 60 | 0.0262 / 0.0284 | 0.120 | 0.042 | 0.31 |
| 128 × 128 | 33,600 | 60 | 0.0175 / 0.0239 | 0.100 | 0.034 | 0.33 |
| 128 × 128 × 128 | 50,112 | 120 | 0.0066 / 0.0201 | 0.079 | 0.028 | 0.31 |
| **256 × 256** | **99,904** | **120** | **0.0063 / 0.0216** | **0.077** | **0.028** | **0.34** |
| Target-bin floor | — | — | — | 0.011 | — | — |

By stack-to-pot ratio at the river's start, the 256 × 256 network's per-hand error is 0.079 (SPR < 1, 84 samples), 0.076 (SPR 1 to 3, 166 samples) and 0.077 (SPR ≥ 3, 1,410 samples), against check-down's 0.135, 0.157 and 0.164. The network halves check-down's per-hand error and cuts its game-value error by 59%. It still sits about seven times above the representation's floor, and the larger networks' gap between training and held-out loss shows the limit is data, not capacity: 4,337 solved rivers. A query (features, network and per-hand read-back for 1,081 hands) takes about 0.3 ms.

## 4. In search: net leaves against continuation leaves

`search-match` on `hu-m2-s0-1500m` at 100 bb, seed 0, 3 threads, with turn search on (100 discounted-CFR iterations, 3 rivers an iteration, `search-turn` sizes, `carry both`). The candidate's turn leaves come from `net-256x256.json`. The control is the same turn search with continuation leaves (`--control turn --control-carry both`), so the paired result is what the network adds over continuations on the same decks and draws. Hands without a turn search cancel exactly.

| Deals | Paired (net − continuations), bb/100 | 95% interval | Turn searches | River searches | Fallbacks / time-outs |
| --- | --- | --- | --- | --- | --- |
| 400 | +38.35 | −13.86 to +90.56 | 366 | 266 | 0 / 0 |
| **2,000** | **+9.76** | **−16.39 to +35.90** | **1,934** | **1,339** | **0 / 0** |

The 2,000 deals include the 400. **No significant difference yet.** On 2,000 deals the network-led turn search plays the continuations to a statistical draw (the interval spans 0). With this data and network, the learned leaf is at least as strong as the blueprint-continuation leaf it replaces, but the `P9.6` criterion (95% CI > 0) is not met.

**Latency (this Mac, upper bounds).** The net-leaf turn search took mean 545 ms, p50 523 ms and p95 764 ms over its 1,934 searches, measured while the load average was 30 to 55. Continuation-leaf turn search on the same bundle and settings (`search-match --turn`, 200 deals, 167 searches) took mean 1,653 ms, p50 1,514 ms and p95 3,826 ms, measured at a lighter load average of about 16. Net leaves skip building the four continuations' river trees and their bucket-by-bucket terminal sums, so the turn search runs about 3× faster even on the busier machine. That margin is room for more turn iterations, more rivers an iteration, or a flop search, within `ubuntu-vm`'s `p95 ≤ 2.0 s`.

## 5. Reproduce

From the repository root (`T` is a release build of `crates/`; this run used a scratch target directory, so as not to rebuild the running trainer's binary):

```sh
B=artifacts/models/hu-m2-s0-1500m/bundle
nice -n 19 $T/pbs-value generate $B --out artifacts/pbs/train-s0.pbs --deals 16000 --seed 0 --threads 3 --iterations 200 --perturb 1
nice -n 19 $T/pbs-value generate $B --out artifacts/pbs/valid-s1.pbs --deals 3000 --seed 1 --threads 3 --iterations 200 --perturb 1
nice -n 19 $T/pbs-value train artifacts/pbs/train-s0.pbs --valid artifacts/pbs/valid-s1.pbs --out artifacts/pbs/net-256x256.json --hidden 256,256 --epochs 120
$T/pbs-value eval artifacts/pbs/net-256x256.json artifacts/pbs/valid-s1.pbs
nice -n 19 $T/search-match $B --deals 2000 --seed 0 --threads 3 --turn --control turn --control-carry both --value-net artifacts/pbs/net-256x256.json
nice -n 19 $T/search-match $B --deals 200 --seed 0 --threads 3 --turn
```

The sample files' hashes are in the table above and in the JSON. `net-256x256.json` has SHA-256 `84b2bd8f983502662c45614294d595fb384e4bad55d49c165e2a92465728e15a`. The reports record a `-dirty` commit because they were run from the working tree before this commit. The code they ran is this commit's, except for a byte-reading rewrite clippy asked for in `pbs::get_f32s`, which reads the same values. That rewrite was made after the samples were generated and before training, evaluation and the matches.

## 6. What is left for `P9.6`

1. **Retarget on the v2 champions.** Regenerate samples from the promoted `hu-m2` champion (`hu-m2-s0-3500m` or later) with 5 to 10 times the data (80,000 to 160,000 deals), since §3 shows the network is data-bound. Consider 400-iteration targets, ranges carried from turn solves (true leaf PBSs) as well as perturbed blueprint ones, and the turn-start PBS for a flop-leaf network.
2. **Close the gap to the bin floor.** Try wider input (per-hand blocker features, 64 bins) and a held-out per-hand error at or below 0.04 pots before the next match.
3. **The gate.** A 10k-deal `search-match` and `blueprint evaluate --level turn-search` with net leaves against continuation leaves (95% CI > 0), LBR against the turn-search champion, Slumbot and the GTO Wizard Benchmark, and the `ubuntu-vm` serving latency (`p95 ≤ 2.0 s`). Only then wire it into `serve.rs`, the Node addon and the registry (a `Web/`-side change, coordinated with Track A), and promote live.

## 7. Retarget on `hu-m2-s0-3500m` (2026-12-05, run 8)

Item 1 of §6, on the live heads-up champion. Same method and settings as §1–§4; only the bundle and the amount of data change.

**Data.** `pbs-value generate` on `artifacts/models/hu-m2-s0-3500m/bundle` at `ec31aed`, 3 threads, `nice -n 19`: 128,000 deals (seed 0) gave **75,902** training samples in 4,854 s (`hu-m2-train-s0.pbs`, 1.3 GB, SHA-256 `005aeeac…a9c000`), 8.75× §2's, and 6,000 deals (seed 1) gave 3,470 held-out samples (`hu-m2-valid-s1.pbs`, SHA-256 `4e677653…043001`). Both are kept in `artifacts/pbs/`.

**Value accuracy** (`pbs-value eval` on the held-out file; 120 epochs each, one thread):

| Network | Train / held-out loss | Per-hand error (pots) | Game-value error (pots) | Query |
| --- | --- | --- | --- | --- |
| Check down | | `0.164` | `0.069` | |
| §3's `256×256` on `hu-m2-s0-1500m` (8,674 samples) | `0.006` / `0.022` | `0.077` | | `0.34 ms` |
| `256×256` (`54e8837a…`, 392 s) | `0.0062` / `0.0111` | `0.058` | `0.022` | `0.36 ms` |
| `512×512` (`c191a91a…`) | `0.0048` / `0.0106` | `0.057` | `0.022` | `0.50 ms` |
| **`256×256×256`** | `0.0037` / **`0.0091`** | **`0.053`** | `0.022` | `0.59 ms` |
| Bins' floor | | `0.011` | | |

More data halved the held-out loss and narrowed the gap between training and held-out loss (it was data-bound, §3); a third layer helps more than doubling the width. The per-hand error is still above §6's `0.04` target, so the inputs (item 2) are the next lever.

**In search** (`search-match --turn --control turn --control-carry both --value-net`, 100 bb, seed 0, 3 threads): with the `256×256` net, over 2,000 deals, net leaves against continuation leaves won **`+5.63` paired (`−22.26 to +33.51`)**, a draw as in §4, with turn search p50 `537 ms` / p95 `753 ms` / max `1,404 ms` and no time-outs (1,648 s). The 10,000-deal paired match with the `256×256×256` net, the gate's size, was started by run 8 and is recorded in BUILD.md (**Now → Background run**).
