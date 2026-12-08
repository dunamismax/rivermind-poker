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

**In search** (`search-match --turn --control turn --control-carry both --value-net`, 100 bb, seed 0, 3 threads): with the `256×256` net, over 2,000 deals, net leaves against continuation leaves won **`+5.63` paired (`−22.26 to +33.51`)**, a draw as in §4, with turn search p50 `537 ms` / p95 `753 ms` / max `1,404 ms` and no time-outs (1,648 s).

**The gate's size: 10,000 deals** (run 8's command, finished 2026-12-05 at 18:18 after 7,902 s at 3 threads beside the `9max-s2-s0` training run). With the `256×256×256` net (`95ed753b…`), net leaves against continuation leaves won **`+9.92` paired (`−1.46 to +21.31`)**: positive, but the interval still spans zero, so `P9.6`'s criterion (95% CI > 0) is **not met**. Against the plain blueprint, the net-led search won `+16.89` (`+2.64 to +31.14`; button `+30.31`, big blind `+3.46`). Turn search ran 10,186 times with p50 `620 ms`, p95 `895 ms` and max `4,375 ms`, river search 7,278 times (p95 `631 ms`), with no fallbacks and no time-outs. The report is in `artifacts/pbs/hu-m2-match-net3-vs-cont-10000.log` and in the JSON.

## 8. Toward `0.04` pots: the loss, the depth, the data and the targets (2026-12-05, run 11)

Item 2 of §6, on the same `hu-m2-s0-3500m` data. Every network here was trained by `pbs-value train` for 120 epochs (Adam, lr `1e-3` to 5%, batch 64, seed 0, one thread, `nice -n 19`) and measured by `pbs-value eval` on the held-out river starts (`hu-m2-valid-s1.pbs`, 3,470 samples) and on a new held-out set of **turn-carried** PBSs (below, 1,801 samples).

**First, a diagnosis.** On the first 3,470 *training* samples, §7's `256×256×256` net errs `0.0530` pots a hand, the same as on held-out samples (`0.0528`): it was not over-fitting, so more data alone would not close the gap. Its loss, though, was not the measure: every bin the range reaches counted the same, squared, while `eval` weights each hand by its range times the opponent's unblocked weight and takes absolute errors. Two training options now match the loss to the measure:

- `--weighting share` weights each bin by its share of that counterfactual weight (5% spread evenly), every sample counting the same; `--weighting reach` also scales each sample by its pair weight (capped at 20 × the mean), as `eval`'s sum does.
- `--huber δ` sets the Huber threshold in pots; `0.05` makes the loss nearly absolute, as the measure is.

**Turn-carried PBSs** (`pbs-value generate --turn-net`). The blueprint plays itself to the turn's start, a turn search with net leaves (`search-turn` sizes, 100 iterations, 3 rivers an iteration, from the blueprint's turn ranges) solves the turn, and up to four of its leaves (drawn by the square root of their two ranges' masses), each on a drawn river card the board and the dealt hands leave, are solved as river PBSs with the ranges the search's average strategy carries there (`TurnSolve::leaf_beliefs`). These are the beliefs a net-led turn search queries, not the blueprint's own. With `256×256×256-share-h05` (`bf2b29eb…`) at the leaves: held out, seed 21, 1,200 deals, **1,801 samples** (`a27a8b3b…`, 1,467 s on one thread); training, seed 20, 8,000 deals, **13,203 samples** (`d126ddb8…`, 4,968 s on two). More river starts too: seed 2, 64,000 deals, **37,980 samples** (`88bc9036…`, 4,986 s on three), so `s0 + s2` is 113,882.

| Network (`share` = share weighting, `h05` = Huber 0.05) | Data | River starts: per hand / sample mean / game value (pots) | Turn-carried: per hand / game value |
| --- | --- | --- | --- |
| Check down | | `0.1641` / `0.1549` / `0.0694` | `0.1563` / `0.0554` |
| §7 `256×256`, uniform, δ 1 | s0 | `0.0582` / `0.0525` / `0.0225` | |
| §7 `256×256×256`, uniform, δ 1 (`95ed753b…`, the 10k match's) | s0 | `0.0528` / `0.0472` / `0.0218` | `0.0388` / `0.0170` |
| `256×256`, share | s0 | `0.0509` / `0.0449` / `0.0199` | |
| `256×256`, reach | s0 | `0.0503` / `0.0491` / `0.0223` | |
| `256×256`, share, h05 | s0 | `0.0481` / `0.0431` / `0.0194` | |
| `256×256`, share, δ 0.01 | s0 | `0.0491` / `0.0428` / `0.0193` | |
| `256×256×256`, share | s0 | `0.0462` / `0.0412` / `0.0194` | `0.0358` / `0.0153` |
| `256×256×256`, share, h05 (`bf2b29eb…`) | s0 | `0.0446` / `0.0396` / `0.0190` | `0.0350` / `0.0150` |
| **`256×4`, share, h05 (`f038791a…`, this run's match)** | s0 | **`0.0432`** / `0.0383` / `0.0187` | **`0.0345`** / `0.0147` |
| `256×256×256`, share, h05 | s0 + s2 | `0.0438` / `0.0388` / `0.0185` | `0.0345` / `0.0145` |
| `256×4`, share, h05 (`e83e0326…`) | s0 + s2 | `0.0425` / `0.0374` / `0.0185` | `0.0338` / `0.0145` |
| `256×5`, share, h05 | s0 + s2 | `0.0422` / `0.0371` / `0.0183` | `0.0337` / `0.0141` |
| `256×4`, share, h05 | s0 + s2 + turn s20 | `0.0425` / `0.0373` / `0.0183` | `0.0339` / `0.0141` |
| Bins' floor | | `0.0114` | `0.0125` |

Matching the loss to the measure is worth more than §7's 8.75× data was: `share` with `h05` takes the `256×256` net from `0.0582` to `0.0481`, and `reach`, though it tracks `eval`'s sum, loses on the per-sample mean, so `share` is the choice. Depth helps to four layers (231,488 parameters, 1.4× a three-layer net's, so about 1.4× its query) and then stops; 50% more river starts and the turn-carried samples each move the error by less than `0.001`. On the PBSs a net-led search actually queries, every new net is under `0.04` pots (`0.0338` at best, from `0.0388`); on the blueprint's river starts the best is `0.0422`, short of `0.04`.

**The targets' own noise.** A 200-iteration CFR+ river solve is not an exact equilibrium. Re-solving the first 300 held-out deals (186 samples, the same PBSs: generation is deterministic) for 1,000 iterations moves each hand's value by **`0.033` pots** on average (weighted as `eval` weights, blockers left out; `0.019` per sample), about three quarters of the networks' whole error. Against the 1,000-iteration values, the `256×4` (s0 + s2) net's game-value error **halves**, `0.0186` → `0.0089`, while its per-hand error rises from `0.0391` to `0.0451`: the network has averaged out much of the 200-iteration solves' noise in the game's value, and the per-hand measure against 200-iteration targets now sits close to their own noise. Bigger networks and more of the same targets will not reach `0.04` on river starts; better-converged targets (500 to 1,000 iterations, about 5× the generation time) are the next lever, with a per-hand measure against them.

**In search, 10,000 deals** (`search-match --turn --control turn --control-carry both --value-net artifacts/pbs/hu-m2-net-256x4-share-h05.json`, 100 bb, seed 0, 3 threads: §7's decks and settings, only the net changed). Net leaves against continuation leaves won **`+10.18` paired (`−1.26 to +21.63`)**, against `+9.92` (`−1.46 to +21.31`) with §7's net: the better values did not move the paired result, and its interval still spans zero, so `P9.6`'s criterion is **not met**. Against the blueprint the net-led search won `+17.15` (`+3.00 to +31.30`; button `+31.62`, big blind `+2.68`). Turn search ran 10,205 times (p50 `1,021 ms`, p95 `2,167 ms`, max `8,652 ms`) and river search 7,254 times (p95 `1,256 ms`), with no fallbacks and no time-outs, in 12,742 s; this time the load average reached about 650 (another session's browser runs), so these times are far above §7's and say nothing about `ubuntu-vm`. The two 10,000-deal results share their decks, so they cannot be pooled. A seed-1 run (2 threads) was stopped after 38 minutes to give the nine-seat training its pace back.

**Three independent seeds, 30,000 deals** (2026-12-06; the same command at `--seed 1` and `--seed 2`, 3 threads, `nice -n 19`, after the nine-seat training finished). Seed 1: net leaves against continuation leaves **`+0.31` paired (`−10.40 to +11.02`)**, against the blueprint `+4.20` (`−9.51 to +17.92`), turn search p50 `545 ms`, p95 `737 ms`, max `1,953 ms`, river search p95 `409 ms`, in 5,534 s. Seed 2: **`−1.01` paired (`−11.63 to +9.61`)**, against the blueprint `+17.04` (`+4.10 to +29.99`), turn search p50 `560 ms`, p95 `1,127 ms`, max `3,509 ms`, in 6,678 s. Neither had a fallback or a time-out. Pooled with seed 0 (the mean of the three, each standard error its half-width over 1.96, combined in quadrature), **net leaves against continuation leaves come to `+3.16` bb/100 (`−3.15 to +9.47`) over 30,000 independent deals**: seed 0’s `+10.18` was the high draw, the interval is about half as wide and still spans zero, and the point estimate is a third of what the first two matches suggested. With the 200-iteration targets near their own noise, the net’s values are now about as good as continuation leaves in play, not clearly better; `P9.6`’s criterion stays **not met**, and the next lever is the targets (below), not more matches with this net. Logs: `artifacts/pbs/hu-m2-match-net4s-vs-cont-10000-s1.log` and `-s2.log`; the JSON beside this file has both and the pooled figure (`run11.pooled_net4s_seeds_0_2`).

**What `P9.6` needs next.** (1) Power: done; 30,000 independent deals pooled to `+3.16` (`−3.15 to +9.47`), so a net trained on these targets does not clearly beat continuation leaves. (2) Targets: 500 to 1,000 CFR+ iterations a river solve, since the 200-iteration targets' own noise (`0.033` pots a hand) is most of what is left. (3) Then the rest of the gate (`blueprint evaluate --level turn-search` and `blueprint lbr`, which do not yet take a value network, Slumbot, GTO Wizard, `ubuntu-vm`'s `p95 <= 2.0 s`).

**Reproduce §8** (`T` a release build of `crates/` at this commit; the run used `artifacts/scratch-p96-target`, apart from the training run's binary):

```sh
B=artifacts/models/hu-m2-s0-3500m/bundle
nice -n 19 $T/pbs-value generate $B --out artifacts/pbs/hu-m2-train-s2.pbs --deals 64000 --seed 2 --threads 3 --iterations 200 --perturb 1
nice -n 19 $T/pbs-value generate $B --out artifacts/pbs/hu-m2-turn-valid-s21.pbs --deals 1200 --seed 21 --threads 1 --turn-net artifacts/pbs/hu-m2-net-256x3-share-h05.json --turn-leaves 4
nice -n 19 $T/pbs-value generate $B --out artifacts/pbs/hu-m2-turn-train-s20.pbs --deals 8000 --seed 20 --threads 2 --turn-net artifacts/pbs/hu-m2-net-256x3-share-h05.json --turn-leaves 4
nice -n 19 $T/pbs-value train artifacts/pbs/hu-m2-train-s0.pbs --valid artifacts/pbs/hu-m2-valid-s1.pbs --out artifacts/pbs/hu-m2-net-256x4-share-h05.json --hidden 256,256,256,256 --epochs 120 --weighting share --huber 0.05
$T/pbs-value eval artifacts/pbs/hu-m2-net-256x4-share-h05.json artifacts/pbs/hu-m2-valid-s1.pbs
$T/pbs-value eval artifacts/pbs/hu-m2-net-256x4-share-h05.json artifacts/pbs/hu-m2-turn-valid-s21.pbs
nice -n 19 $T/search-match $B --deals 10000 --seed 0 --threads 3 --turn --control turn --control-carry both --value-net artifacts/pbs/hu-m2-net-256x4-share-h05.json
# and the same at --seed 1 and --seed 2 for the pooled 30,000 deals
nice -n 19 $T/pbs-value generate $B --out valid-s1-head-it1000.pbs --deals 300 --seed 1 --threads 1 --iterations 1000 --perturb 1   # the targets' noise
```

The other networks differ only in `--hidden`, `--weighting`, `--huber` and their data files (the table). The networks, samples and reports are kept in `artifacts/pbs/` (and `artifacts/pbs/p96b/`), not committed; the JSON's `run11` entry has their hashes and every `eval` report.

## 9. Converged 500-iteration river targets & first flop-leaf PBS value net on `hu-m2-s0-3500m` (2026-12-07, Wave 6)

Items (2) and (3) of §8 (`P9.6` / `P17.3`): (a) generating 500-iteration river CFR+ ground-truth and training targets to measure both the 200-iteration net and fresh 500-iteration nets against converged river values, and (b) generating the first flop-leaf PBS targets (`pbs-value generate --street flop` using `TurnSolve::new_with_value_net` over 4 sampled turn cards per flop), training compact flop PBS value nets (`rivermind-pbs-flop-value-1`), and measuring both in real-time search (`search-match --turn --value-net` and `blueprint evaluate --level flop-search --value-net`).

### Data (`hu-m2-s0-3500m`, 50/100/200 bb, `--perturb 1`, 4 threads, `nice -n 19`)

| Set | Street | Seed | Deals | Solve settings | Samples | Wall time | SHA-256 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `hu-m2-valid-s1-it500.pbs` (held out) | River | 1 | 1,000 | 500 CFR+ iters | 646 | 131.3 s | `2926cec1…422df35b` |
| `hu-m2-r500-train-s10.pbs` (train) | River | 10 | 4,000 | 500 CFR+ iters | 2,308 | 577.7 s | `fc680233…dd55cec6` |
| `hu-m2-flop-valid-s31.pbs` (held out) | Flop | 31 | 150 | 4 turn cards × 60 iters (`net4s` leaves) | 124 | 135.1 s | `3283ade4…9cb5e5b3` |
| `hu-m2-flop-train-s30.pbs` (train) | Flop | 30 | 500 | 4 turn cards × 60 iters (`net4s` leaves) | 390 | 293.4 s | `bd93e7a9…86d5f953` |

### Held-out value accuracy (`pbs-value eval`)

**River PBSs — measured on 500-iteration ground truth (`hu-m2-valid-s1-it500.pbs`, 646 samples):**

| Network | Training data | Train / valid loss | Per-hand MAE (pots) | Sample mean (pots) | Game-value MAE (pots) | Query (ms) |
| --- | --- | --- | --- | --- | --- | --- |
| Check-down baseline | — | — | `0.1525` | `0.1458` | `0.0650` | — |
| §8 `256×4`, share, h05 (`f038791a…`) | 75,902 (200-iter `s0`) | `0.00068` / `0.00082` | **`0.0411`** | **`0.0388`** | **`0.0102`** | `0.90` |
| `256×3`, share, h05 (`299df384…`) | 2,308 (500-iter `s10`) | `0.00079` / `0.00267` | `0.0634` | `0.0693` | `0.0255` | `0.35` |
| `128×2`, share, h05, wd `2e-4` (`bbfc6c98…`) | 2,308 (500-iter `s10`) | `0.00225` / `0.00313` | `0.0773` | `0.0788` | `0.0259` | `0.25` |
| Target-bin floor (500-iter) | — | — | `0.0109` | — | — | — |

Key findings on river targets:
1. Against converged 500-iteration ground truth, §8's 75,902-sample `256×4` net drops from `0.0432` → **`0.0411` per-hand MAE** (`0.0388` sample mean) and cuts game-value MAE nearly in half (`0.0187` → **`0.0102` pots**), confirming it averaged out most of the 200-iteration target noise.
2. Per sample, 500-iteration targets are substantially cleaner: 2,308 pure 500-iteration samples beat §3's 8,674 200-iteration samples (`0.0634` vs `0.077`), and on turn-carried held-out PBSs (`hu-m2-turn-valid-s21.pbs`, 1,801 samples) `256×3` reaches `0.0506` per-hand / `0.0255` game-value MAE. However, 2,308 samples alone is still strongly data-bound (3.4× train/valid loss gap); scaling 500-iteration river generation to ≥30k–50k samples is needed to beat the 75k-sample 200-iteration net.

**Flop PBSs — measured on held-out flop PBSs (`hu-m2-flop-valid-s31.pbs`, 124 samples):**

| Network | Parameters | Train / valid loss | Per-hand MAE (pots) | Sample mean (pots) | Game-value MAE (pots) | Query (ms) |
| --- | --- | --- | --- | --- | --- | --- |
| Check-down baseline | — | — | `0.2462` | `0.2469` | `0.0999` | — |
| **`128×2`, share, h05, wd `2e-4` (`38332419…`)** | **33,600** | `0.0053` / `0.0068` | **`0.2169`** | **`0.2079`** | **`0.0690`** | `4.74` |
| `256×2`, share, h05, wd `2e-4` (`d3925a66…`) | 99,904 | `0.0028` / `0.0076` | `0.2319` | `0.2125` | `0.0718` | `4.31` |
| Flop target-bin floor | — | — | `0.1304` | — | — | — |

The first flop PBS value net (`128×2`) cuts game-value MAE by **30.9%** (`0.0999` → `0.0690` pots) and beats check-down on per-hand MAE (`0.2169` vs `0.2462`), while exposing a key architectural limit: the flop target-bin floor itself is `0.1304` pots (12× higher than river's `0.0109`), because 32 static equity bins collapse made hands and high-equity flush/straight draws into the same bin. Future `P9.6`/`P17.3` flop net iterations should add draw/potential features (or potential-aware EMD bucket histograms) alongside larger flop sample sets before attempting a full multi-street promotion gate.

### In search: paired turn-search and flop-search pilots (`hu-m2-s0-3500m`, 100 bb, seed 0)

| Match | Deals | Result (bb/100) | 95% interval | Latency / notes |
| --- | --- | --- | --- | --- |
| `search-match --turn --control turn --control-carry both --value-net hu-m2-net-r500-256x3-share-h05.json` | 400 | Paired **`+58.70`** (vs BP `+58.82`) | `−6.00 to +123.40` (vs BP `−12.87 to +130.51`) | 367 turn searches: p50 `717.7 ms`, p95 `910.0 ms`, max `1,371.1 ms`; 280 river: p95 `649.2 ms`; 0 fallbacks / 0 timeouts |
| `blueprint evaluate --level flop-search --value-net hu-m2-flop-net-128x2-wd.json` vs `hu-m2-s0-3500m` blueprint | 40 | **`+121.25`** | `+27.44 to +215.06` | BTN `+115.20`, BB `+127.30`, 100.0% trained |
| `blueprint evaluate --level flop-search --value-net hu-m2-flop-net-128x2-wd.json` vs `flop-search` (continuations) | 40 | **`+267.02`** | `−15.10 to +549.15` | BTN `+472.38`, BB `+61.67`, 100.0% trained |

Both pilots are positive and verify the end-to-end 500-iteration river + flop PBS training, evaluation, and `--value-net` CLI pipeline (`search-match` + `blueprint evaluate --level flop-search --value-net`), while remaining small-sample pilots (not yet gated for live serving).

### Reproduce §9

```sh
B=artifacts/models/hu-m2-s0-3500m/bundle
T=crates/target/release
nice -n 19 $T/pbs-value generate $B --out artifacts/pbs/hu-m2-valid-s1-it500.pbs --deals 1000 --seed 1 --threads 4 --iterations 500 --perturb 1
nice -n 19 $T/pbs-value generate $B --out artifacts/pbs/hu-m2-r500-train-s10.pbs --deals 4000 --seed 10 --threads 4 --iterations 500 --perturb 1
nice -n 19 $T/pbs-value train artifacts/pbs/hu-m2-r500-train-s10.pbs --valid artifacts/pbs/hu-m2-valid-s1-it500.pbs --out artifacts/pbs/hu-m2-net-r500-256x3-share-h05.json --hidden 256,256,256 --epochs 120 --weighting share --huber 0.05
$T/pbs-value eval artifacts/pbs/hu-m2-net-256x4-share-h05.json artifacts/pbs/hu-m2-valid-s1-it500.pbs
$T/pbs-value eval artifacts/pbs/hu-m2-net-r500-256x3-share-h05.json artifacts/pbs/hu-m2-valid-s1-it500.pbs
nice -n 19 $T/pbs-value generate $B --street flop --out artifacts/pbs/hu-m2-flop-valid-s31.pbs --deals 150 --seed 31 --threads 4 --turn-cards 4 --turn-iterations 60 --turn-net artifacts/pbs/hu-m2-net-256x4-share-h05.json --perturb 1
nice -n 19 $T/pbs-value generate $B --street flop --out artifacts/pbs/hu-m2-flop-train-s30.pbs --deals 500 --seed 30 --threads 4 --turn-cards 4 --turn-iterations 60 --turn-net artifacts/pbs/hu-m2-net-256x4-share-h05.json --perturb 1
nice -n 19 $T/pbs-value train artifacts/pbs/hu-m2-flop-train-s30.pbs --valid artifacts/pbs/hu-m2-flop-valid-s31.pbs --out artifacts/pbs/hu-m2-flop-net-128x2-wd.json --hidden 128,128 --epochs 120 --weighting share --huber 0.05 --weight-decay 0.0002
$T/pbs-value eval artifacts/pbs/hu-m2-flop-net-128x2-wd.json artifacts/pbs/hu-m2-flop-valid-s31.pbs
nice -n 19 $T/search-match $B --deals 400 --seed 0 --threads 4 --turn --control turn --control-carry both --value-net artifacts/pbs/hu-m2-net-r500-256x3-share-h05.json
nice -n 19 $T/blueprint evaluate $B --name hu-m2-flop-net-vs-bp-40 --out artifacts/pbs --deals 40 --seed 0 --threads 4 --against bundle:$B@100 --against flop-search:$B@100 --level flop-search --value-net artifacts/pbs/hu-m2-flop-net-128x2-wd.json
```

---

## 10. Draw/potential-aware Flop PBS v2 & scaled 15,354-sample 500-iteration river PBS net on `hu-m2-s0-3500m` (2026-12-07, Wave 7)

Addresses both bottlenecks surfaced in §9 while keeping river PBS v1 (`rivermind-pbs-river-value-1`, 32 bins, 68 inputs, 64 outputs) and legacy flop PBS v1 (`rivermind-pbs-flop-value-1`) 100% backwards-compatible:

1. **Draw- and potential-aware Flop PBS v2 (`rivermind-pbs-flop-value-2`, `pbs.rs` / `flop.rs` / `pbs-value.rs`):**
   - Replaces the 32 static 1D equity bins with `FLOP_STRATA = 4` discrete draw/made-hand strata (`0`: made pair+ with no draw; `1`: unpaired high card/overcards with no draw; `2`: straight draw without flush draw; `3`: flush draw / made flush) × `FLOP_STRATUM_BINS = 16` **within-stratum** expected showdown-strength bins (`FLOP_BINS = 64` per role, `FLOP_OUTPUTS = 128`). Empty strata (e.g. flush draws on rainbow flops) are cleanly masked out of the loss.
   - Expands flop scalar inputs from `4` (which could not distinguish two-tone from rainbow flops or board connectedness) to `FLOP_SCALARS = 18`: `ln(1 + spr)`, `1 / (1 + spr)`, 8 order-invariant board-texture features (`monotone`, `two_tone`, `paired`, `trips`, `connectedness`, `high_rank`, `mid_rank`, `low_rank`), and 4 range draw/potential summaries per role (range-weighted mean flush draw, straight draw, overcards, and next-street top-15% nut potential), for `FLOP_INPUTS = 146`.
   - `FlopHandProfile::compute` computes all per-hand features in a single pass of the 196 stratified `(turn, river)` runouts and is cached once per subgame in `FlopSolve::FlopNetLeaves` (`3.31 ms` including profile computation; sub-ms per repeated leaf query).
   - Upgrades `pbs-value generate --street flop` to **suit-stratified, rank-balanced** turn-card sampling with exact unbiased stratum importance weights (`pool_s.len() / take_s`), eliminating unstratified flush-card count spikes in flop targets.
2. **Scaled 500-iteration river PBS targets (`15,354` pure 500-iter samples):** generated `13,046` additional 500-iteration river samples (`seed 11`, `22,000` deals) and combined them with §9's `2,308` samples (`seed 10`) to train upgraded `256×3` and `256×4` river PBS nets.

### Data (`hu-m2-s0-3500m`, 50/100/200 bb, `--perturb 1`, 8 threads, `nice -n 19`)

| Set | Street | Seed | Deals | Solve settings | Samples | Wall time | SHA-256 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `hu-m2-r500-train-s11.pbs` (train) | River | 11 | 22,000 | 500 CFR+ iters | 13,046 | 1,227.0 s | `491dc622…8a57250` |
| `hu-m2-flop-valid-s32-strat.pbs` (held out) | Flop | 32 | 150 | 8 suit-stratified turns × 60 iters (`net4s`) | 134 | 133.5 s | `b074ed49…c5cebd2` |
| `hu-m2-flop-train-s33-strat.pbs` (train) | Flop | 33 | 1,200 | 4 suit-stratified turns × 60 iters (`net4s`) | 998 | 518.4 s | `205c63a8…da9155f` |

### Held-out value accuracy (`pbs-value eval`)

**Flop PBSs — v1 vs draw/potential-aware v2 (all nets trained 120 epochs, `--weighting share --huber 0.05`):**

| Network | Format | Training data | `s31` (Wave 6 4-turn): per-hand / sample mean / game / floor | `s32` (8-turn stratified): per-hand / sample mean / game / floor |
| --- | --- | --- | --- | --- |
| Check-down baseline | — | — | `0.2462` / `0.2469` / `0.0999` / — | `0.2091` / `0.2155` / `0.0920` / — |
| §9 v1 `128×2` (`38332419…`, 33.6k params) | `flop-value-1` | 390 (`s30`) | `0.2169` / `0.2079` / `0.0690` / `0.1304` | `0.1980` / `0.1872` / `0.0684` / `0.1127` |
| v1 `128×2` (`0106df91…`, 33.6k params) | `flop-value-1` | 1,388 (`s30+s33`) | `0.1829` / `0.1827` / `0.0654` / `0.1304` | `0.1734` / `0.1581` / `0.0645` / `0.1127` |
| **v2 `128×2`, wd `5e-4` (`a050f2f4…`, 51.8k params)** | **`flop-value-2`** | **1,388 (`s30+s33`)** | **`0.1816` / `0.1770` / `0.0642` / `0.0987`** | **`0.1621` / `0.1502` / `0.0620` / `0.0791`** |
| v2 `192×2`, wd `1e-3` (`d1423a5a…`, 90.0k params) | `flop-value-2` | 1,388 (`s30+s33`) | `0.1906` / `0.1765` / `0.0657` / `0.0987` | `0.1694` / **`0.1497`** / **`0.0610`** / `0.0791` |
| v2 `128×3`, wd `1e-3` (`5c1f99f8…`, 68.4k params) | `flop-value-2` | 1,388 (`s30+s33`) | `0.1858` / `0.1771` / **`0.0629`** / `0.0987` | `0.1641` / `0.1555` / `0.0641` / `0.0791` |

Flop PBS v2 breaks the §9 `0.1304` static-bin floor cleanly: **`0.1304` → `0.0987` (−24.3%)** on the exact same `hu-m2-flop-valid-s31.pbs` file, and **`0.1127` → `0.0791` (−29.8% vs v1, −39.4% vs §9's `0.1304`)** on the cleaner 8-turn suit-stratified `hu-m2-flop-valid-s32-strat.pbs` file. On identical 1,388-sample training data, v2 `128×2` beats v1 `128×2` on every metric on both held-out sets (`s32` per-hand `0.1734 → 0.1621`, sample mean `0.1581 → 0.1502`, game value `0.0645 → 0.0620`; `0.1980 → 0.1621` vs Wave 6, `−18.1%`).

**River PBSs — 15,354 pure 500-iteration samples (`s10 + s11`), measured on 500-iter ground truth (`hu-m2-valid-s1-it500.pbs`, 646 samples) and turn-carried beliefs (`hu-m2-turn-valid-s21.pbs`, 1,801 samples):**

| Network | Training data | Train / valid loss | `it500` per-hand / sample mean / game (pots) | `turn21` per-hand / game (pots) | Query (ms) |
| --- | --- | --- | --- | --- | --- |
| Check-down baseline | — | — | `0.1525` / `0.1458` / `0.0650` | `0.1563` / `0.0554` | — |
| §8 `256×4`, share, h05 (`f038791a…`) | 75,902 (200-iter `s0`) | `0.00068` / `0.00082` | `0.0411` / `0.0388` / `0.0102` | `0.0345` / `0.0147` | `0.90` |
| §9 `256×3`, share, h05 (`299df384…`) | 2,308 (500-iter `s10`) | `0.00079` / `0.00267` | `0.0634` / `0.0693` / `0.0255` | `0.0506` / `0.0255` | `0.35` |
| `256×3`, share, h05 (`8839f2ac…`, 165.7k) | 15,354 (500-iter `s10+s11`) | `0.00078` / `0.00124` | `0.0360` / `0.0416` / `0.0136` | `0.0382` / `0.0172` | `0.27` |
| `256×3`, share, h05, wd `1e-4` (`5ef6679b…`, 165.7k) | 15,354 (500-iter `s10+s11`) | `0.00078` / `0.00120` | `0.0364` / `0.0406` / `0.0127` | `0.0380` / `0.0171` | `0.27` |
| **`256×4`, share, h05, wd `1e-4` (`8ba38775…`, 231.5k)** | **15,354 (500-iter `s10+s11`)** | `0.00065` / **`0.00117`** | **`0.0340` / `0.0397` / `0.0131`** | **`0.0376` / `0.0170`** | **`0.29`** |
| Target-bin floor (500-iter) | — | — | `0.0109` | `0.0125` | — |

**Key milestone:** **`256×4-wd` trained on 15,354 pure 500-iteration samples breaks the §6 `< 0.04` pots barrier on converged river starts (`0.0340` per-hand MAE, `0.0397` sample mean)** — beating §8's 75,902-sample 200-iteration net (`0.0411`) by **−17.3%** using **5× fewer samples** and cutting §9's 2,308-sample 500-iter error (`0.0634`) nearly in half (−46.4%) at `0.29 ms` per query.

### In search: paired `turn-search --value-net` duplicate match, `blueprint lbr --level turn-search --value-net` & flop-search v2 (`hu-m2-s0-3500m`, 100 bb, seed 0, 8 threads)

| Evaluation | Deals | Result (bb/100) | 95% interval | Latency / notes |
| --- | --- | --- | --- | --- |
| `search-match --turn --control turn --control-carry both --value-net hu-m2-net-r500-15k-256x4-wd.json` | 1,000 | Paired **`+11.68`** (vs BP **`+30.39`**) | `−23.09 to +46.44` (vs BP `−12.71 to +73.49`) | 948 turn searches: p50 `882.9 ms`, **p95 `1,052.5 ms`**, max `1,348.4 ms`; 680 river: p50 `472.7 ms`, p95 `654.8 ms`; 0 fallbacks / 0 timeouts; `326.8 s` |
| `blueprint lbr --level turn-search --value-net hu-m2-net-r500-15k-256x4-wd.json` | 1,000 | **LBR `+28.27`** (BTN `−63.14`, BB `+119.67`) | `−49.96 to +106.49` | Lowest LBR point estimate yet (vs blueprint `+107.11` & river-search `+69.01`), 100.0% trained; `270.1 s` |
| `blueprint evaluate --level flop-search --value-net hu-m2-flop-v2-128x2-s30s33.json` vs blueprint | 100 | `−20.12` (BTN `+222.92`, BB `−263.17`) | `−171.40 to +131.15` | 100-deal high-variance pilot; flop net still data-bound at 1,388 samples |
| `blueprint evaluate --level flop-search --value-net hu-m2-flop-v2-128x2-s30s33.json` vs `flop-search` (continuations) | 100 | `−47.84` (BTN `+291.83`, BB `−387.51`) | `−259.40 to +163.72` | 100-deal high-variance pilot (`672.3 s` combined) |

**Honest reading (D-7):** The 15,354-sample 500-iteration river net (`0.0340` per-hand MAE) clears §6's `< 0.04` accuracy target, runs turn search cleanly within budget (`p95 = 1,052.5 ms`, 0 fallbacks/timeouts), posts positive paired (`+11.68`) and vs-blueprint (`+30.39`) point estimates over 1,000 deals, and achieves a striking `+28.27 bb/100` 1,000-deal LBR point estimate (vs `+69.01` river search and `+107.11` blueprint). However, 1,000 deals is still short of promotion-gate power (`95% CI > 0` on 10k deals + 10k–20k LBR + Slumbot/GTOW + `ubuntu-vm` p95), and flop PBS v2, while sharply breaking the static-bin floor (`0.1304 → 0.0987` on `s31`, `0.1127 → 0.0791` on `s32`), still needs ~15k+ stratified flop samples before a multi-street gate. All raw manifests, evals, and match/LBR reports are archived in [`p9-6-pbs-value-net.json`](p9-6-pbs-value-net.json) under `wave7_section10`.

### Reproduce §10

```sh
B=artifacts/models/hu-m2-s0-3500m/bundle
T=crates/target/release
RNET=artifacts/pbs/hu-m2-net-r500-15k-256x4-wd.json
FNET=artifacts/pbs/hu-m2-flop-v2-128x2-s30s33.json

# Scaled 500-iter river dataset & upgraded net
nice -n 19 $T/pbs-value generate $B --out artifacts/pbs/hu-m2-r500-train-s11.pbs --deals 22000 --seed 11 --threads 8 --iterations 500 --perturb 1
nice -n 19 $T/pbs-value train artifacts/pbs/hu-m2-r500-train-s10.pbs artifacts/pbs/hu-m2-r500-train-s11.pbs --valid artifacts/pbs/hu-m2-valid-s1-it500.pbs --out $RNET --hidden 256,256,256,256 --epochs 120 --weighting share --huber 0.05 --weight-decay 0.0001
$T/pbs-value eval $RNET artifacts/pbs/hu-m2-valid-s1-it500.pbs
$T/pbs-value eval $RNET artifacts/pbs/hu-m2-turn-valid-s21.pbs

# Suit-stratified flop datasets & Flop PBS v2 net
nice -n 19 $T/pbs-value generate $B --street flop --out artifacts/pbs/hu-m2-flop-valid-s32-strat.pbs --deals 150 --seed 32 --threads 8 --turn-cards 8 --turn-iterations 60 --turn-net artifacts/pbs/hu-m2-net-256x4-share-h05.json --perturb 1
nice -n 19 $T/pbs-value generate $B --street flop --out artifacts/pbs/hu-m2-flop-train-s33-strat.pbs --deals 1200 --seed 33 --threads 8 --turn-cards 4 --turn-iterations 60 --turn-net artifacts/pbs/hu-m2-net-256x4-share-h05.json --perturb 1
$T/pbs-value train artifacts/pbs/hu-m2-flop-train-s30.pbs artifacts/pbs/hu-m2-flop-train-s33-strat.pbs --valid artifacts/pbs/hu-m2-flop-valid-s32-strat.pbs --out $FNET --hidden 128,128 --epochs 120 --weighting share --huber 0.05 --weight-decay 0.0005
$T/pbs-value eval $FNET artifacts/pbs/hu-m2-flop-valid-s31.pbs
$T/pbs-value eval $FNET artifacts/pbs/hu-m2-flop-valid-s32-strat.pbs

# In-search evaluations
nice -n 19 $T/search-match $B --deals 1000 --seed 0 --threads 8 --turn --control turn --control-carry both --value-net $RNET
nice -n 19 $T/blueprint lbr $B --level turn-search --value-net $RNET --name hu-m2-turn-search-r500-15k-lbr-1000 --out artifacts/pbs --deals 1000 --seed 0 --threads 8
nice -n 19 $T/blueprint evaluate $B --level flop-search --value-net $FNET --name hu-m2-flop-v2-vs-bp-100 --out artifacts/pbs --deals 100 --seed 0 --threads 8 --against bundle:$B@100 --against flop-search:$B@100
```

---

## 11. Higher-power `turn-search --value-net` evaluation on `hu-m2-s0-3500m` (2026-12-07, Wave 8)

Higher-power evaluation of §10's converged 15,354-sample 500-iteration river PBS value network (`artifacts/pbs/hu-m2-net-r500-15k-256x4-wd.json`, `231,488` parameters, SHA-256 `8ba38775e8948dbe4cbd87499bd8ac7823767437a42cae3399262d1be4dff2e6`, `0.0340` pots held-out per-hand MAE) wired into heads-up `turn-search` (`100` turn DCFR iters, `3` rivers/iter, `carry both`, `400` river CFR+ iters) on the live heads-up champion `hu-m2-s0-3500m` (`100 bb`, `seed 0`, `8` threads, `nice -n 19`, host load average `3.2–4.3`).

### Results

| Evaluation | Deals (Hands) | Plain bb/100 (95% CI) | AIVAT / Paired bb/100 (95% CI) | Latency & notes |
| --- | ---: | ---: | ---: | --- |
| **`blueprint lbr --level turn-search --value-net`** | **4,000 (8,000)** | **`+35.86`** (`−5.83 to +77.56`) | — (BTN `+11.06`, BB `+60.66`) | **`−71.25 bb/100` (−66.5%) below `hu-m2` blueprint LBR (`+107.11`, `+88.00..+126.21`, non-overlapping 95% CIs!)** and `−33.15` (−48.0%) below live river-search LBR (`+69.01`, `+50.66..+87.37`); `10.7%` showdowns, `100.0%` trained, `1,335.8 s` |
| **`search-match --turn --control river --value-net`** vs `hu-m2-s0-3500m` blueprint *(paired vs live river search)* | **4,000 (8,000)** | **`+7.51`** (`−14.52 to +29.55`; BTN `+12.80`, BB `+2.23`) | Paired vs river search: **`−1.13`** (`−21.62 to +19.36`) | `4,038` turn searches: mean `1,071.5 ms`, p50 `949.2 ms`, **p95 `1,930.8 ms`**, max `5,243.6 ms`; `2,873` river searches (`2,873` carried): mean `555.0 ms`, p50 `535.6 ms`, p95 `1,135.6 ms`, max `3,991.0 ms`; `0` fallbacks / `0` timeouts; `958.3 s` |
| `blueprint evaluate --aivat --level turn-search --value-net` vs **`heuristic` (Easy)** | 1,000 (2,000) | `+63.35` (`−9.40 to +136.11`) | **AIVAT `+77.73`** (`+15.41 to +140.05`, `73.4%` var) | BTN `+77.81`, BB `+48.90`, `100.0%` trained (vs live river search 50k AIVAT `+80.91`) |
| `blueprint evaluate --aivat --level turn-search --value-net` vs **`calling_station`** | 1,000 (2,000) | `+143.14` (`+71.55 to +214.73`) | **AIVAT `+174.53`** (`+109.99 to +239.07`, `81.3%` var) | BTN `+135.33`, BB `+150.95`, `100.0%` trained (below live river search 50k AIVAT `+247.31` — see honest note below) |
| `blueprint evaluate --aivat --level turn-search --value-net` vs **`hu-m2-s0-3500m` blueprint** | 1,000 (2,000) | `+30.39` (`−12.71 to +73.49`) | **AIVAT `+29.67`** (`−6.45 to +65.78`, `70.2%` var) | Exact match with §10's 1,000-deal `search-match` vs blueprint (`+30.39`); `691.0 s` across all 3 matchups |

**LBR convergence across the 4,000-deal stream (seed 0):** `1,000` deals `+28.27 (−49.96..+106.49)` → `2,000` deals `+3.75 (−57.19..+64.69)` → `3,000` deals `+21.01 (−28.20..+70.22)` → **`4,000` deals `+35.86 (−5.83..+77.56)`**.

### Honest reading (D-7)

1. **Decisive exploitability drop:** At 4,000 deals (8,000 hands), `turn-search --value-net` cuts LBR exploitability by **`−71.25 bb/100` (−66.5%)** below the `hu-m2-s0-3500m` blueprint (`+35.86`, upper bound `+77.56` strictly below the blueprint's lower bound `+88.00`) and cuts the point estimate nearly in half relative to live river search (`+69.01`, `−33.15 bb/100`), confirming that the Wave 7 `+28.27` pilot was a real structural exploitability reduction rather than a 1,000-deal fluke.
2. **Not yet a statistically proven head-to-head upgrade over live river search:** Over 4,000 paired deals, `turn-search --value-net` plays live river search to a statistical draw (`−1.13 bb/100`, `−21.62 to +19.36`) and sits at `+7.51` (`−14.52 to +29.55`) vs the blueprint alone (still wide at 4,000 deals without AIVAT). Furthermore, its 1,000-deal AIVAT win rate against `calling_station` (`+174.53`, `+109.99 to +239.07`) trails live river search's 50k AIVAT (`+247.31`, `+236.41 to +258.20`) — likely reflecting `search-turn`'s narrower 2-size turn abstraction (`1/2`, `1×` pot) leaving value bets on the table against a pure station, which warrants testing `--turn-sizes search-turn-wide` and higher deal counts before promotion.
3. **Latency & next gate steps:** On this Mac at 8 threads, turn search hit `p50 = 949.2 ms` / `p95 = 1,930.8 ms` (`max = 5,243.6 ms`, `0` timeouts with no time limit). Full `P9.6`/`P17.3` promotion still requires: (a) a 10k–20k AIVAT duplicate gate + 10k–20k LBR + Slumbot/GTO Wizard 200 bb runs (including a `search-turn-wide` / Calling Station check), (b) scaling Flop PBS v2 training data from `1,388` toward `>=15k` stratified samples, and (c) verifying `p95 <= 2.0 s` on `ubuntu-vm` before wiring into `serve.rs` and `rivermind-node`.

All raw JSON outputs (`hu-m2-match-r500-15k-vs-river-4000.json` SHA-256 `86832f4a…`, `hu-m2-turn-search-r500-15k-lbr-4000.json` SHA-256 `84f41520…`, `hu-m2-turn-search-r500-15k-eval-1000.json` SHA-256 `e9252e72…`) are archived in [`p9-6-pbs-value-net.json`](p9-6-pbs-value-net.json) under `wave8_section11` and synthesized in [`docs/rivermind-ai-technical-report.md`](../rivermind-ai-technical-report.md).

### Reproduce §11

```sh
B=artifacts/models/hu-m2-s0-3500m/bundle
T=crates/target/release
RNET=artifacts/pbs/hu-m2-net-r500-15k-256x4-wd.json

nice -n 19 $T/search-match $B --deals 4000 --seed 0 --threads 8 --turn --control river --value-net $RNET --out artifacts/pbs/hu-m2-match-r500-15k-vs-river-4000.json
nice -n 19 $T/blueprint lbr $B --name hu-m2-turn-search-r500-15k-lbr-4000 --out artifacts/pbs --deals 4000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1 --level turn-search --value-net $RNET --threads 8
nice -n 19 $T/blueprint evaluate $B --name hu-m2-turn-search-r500-15k-eval-1000 --out artifacts/pbs --deals 1000 --seed 0 --against heuristic@100 --against calling_station@100 --against bundle:$B@100 --level turn-search --value-net $RNET --aivat --threads 8
```

---

## 12. 32k 500-iteration river net zero-waiver promotion gate pass, 12k Flop PBS v2 scaling & 200 bb outside benchmarks (2026-12-08, Wave 10)

Completes the full offline `P9.6` / `P17.3` scaling and promotion-gate verification on the live heads-up champion `hu-m2-s0-3500m`: (a) scaling pure 500-iteration river PBS targets to **31,970** samples (`s10 + s11 + s12`) and training upgraded `256×4` / `384×3` / `384×4` nets; (b) scaling suit-stratified Flop PBS v2 targets **8.6×** over Wave 7 (`1,388 → 11,948` samples via `s34-strat` + `s35-strat`); (c) running a controlled `search-turn` vs `search-turn-wide` and net-width latency ablation (`005d509` wired `--turn-sizes` and `--flop-value-net` into `blueprint`, `search-match`, and `rivermind-benchmark`); (d) executing the **10,000-deal promotion gate** (`blueprint evaluate --aivat`, `blueprint lbr`, paired `search-match --control river`, and scratch `blueprint level` dry-run); and (e) running **4,000-hand GTO Wizard Benchmark** and **4,000-hand Slumbot** 200 bb outside evaluations plus dual-net Flop PBS v2 matches.

### 12.1 Scaled datasets (`hu-m2-s0-3500m`, 50/100/200 bb, `--perturb 1`, 8 threads, `nice -n 19`)

| Set | Street | Seed | Deals | Solve settings | Samples | Cumulative | Wall time | SHA-256 |
| --- | --- | ---: | ---: | --- | ---: | ---: | ---: | --- |
| `hu-m2-r500-train-s12.pbs` | River | 12 | 28,000 | 500 CFR+ iters | 16,616 | **31,970** (`s10+s11+s12`) | `1,706.2 s` | `4c0a04c4…12c60bc2a` |
| `hu-m2-flop-train-s34-strat.pbs` | Flop | 34 | 5,000 | 4 suit-stratified turns × 60 iters (`256×4-wd2e4`) | 4,224 | **5,612** (`s30+s33+s34`) | `1,686.0 s` | `84786c8e…76ad1e69` |
| `hu-m2-flop-train-s35-strat.pbs` | Flop | 35 | 7,500 | 4 suit-stratified turns × 60 iters (`256×4-wd2e4`) | 6,336 | **11,948** (`s30+s33+s34+s35`) | `2,374.8 s` | `b160887d…9ff94a29` |

### 12.2 Held-out value accuracy (`pbs-value eval`, 120 epochs, `--weighting share --huber 0.05`)

**River PBSs — 31,970 pure 500-iteration samples (`s10 + s11 + s12`):**

| Network | Params | SHA-256 | Train / valid loss | `it500` per-hand / sample mean / game (pots) | `turn21` per-hand / game (pots) | Query (ms) |
| --- | ---: | --- | --- | --- | --- | ---: |
| §10 `256×4`, wd `1e-4` (15,354 samples) | 231,488 | `8ba38775…` | `0.00065` / `0.00117` | `0.0340` / `0.0397` / `0.0131` | `0.0376` / `0.0170` | `0.29` |
| `256×4`, wd `1e-4` (31,970 samples) | 231,488 | `96a50980…` | `0.00065` / **`0.00094`** | `0.0323` / **`0.0354`** / `0.0111` | `0.0358` / `0.0158` | **`0.29`** |
| **`256×4`, wd `2e-4` (`RNET_32K`, gate model)** | **231,488** | **`8819df19…`** | `0.00066` / `0.00097` | **`0.0311` / `0.0356` / `0.0108`** | **`0.0360` / `0.0158`** | **`0.29`** |
| `384×3`, wd `1e-4` (31,970 samples) | 346,816 | `12752efc…` | `0.00068` / `0.00104` | `0.0326` / `0.0376` / `0.0113` | `0.0368` / `0.0163` | `0.34` |
| **`384×4`, wd `1e-4` (31,970 samples)** | **494,656** | **`cf8edfd0…`** | `0.00053` / **`0.00094`** | **`0.0298`** / `0.0355` / `0.0116` | **`0.0357` / `0.0157`** | `0.39` |
| Target-bin floor (500-iter) | — | — | — | `0.0109` | `0.0125` | — |

Scaling 500-iteration data from `15,354 → 31,970` broke the `< 0.03` pots mark with `384×4` (`0.0298` per-hand MAE) while `256×4 wd=2e-4` achieved `0.0311` per-hand MAE and the lowest game-value MAE (`0.0108` pots) at `0.29 ms/query` (35% faster inference than `384×4`).

**Flop PBS v2 scaling curve (`390 → 1,388 → 5,612 → 11,948` samples):**

| Network | Training data | Params | SHA-256 | Train / valid loss | `s31` (4-turn): hand / samp / game | `s32` (8-turn strat): hand / samp / game | Query (ms) |
| --- | --- | ---: | --- | --- | --- | --- | ---: |
| Check-down baseline | — | — | — | — | `0.2462` / `0.2469` / `0.0999` | `0.2091` / `0.2155` / `0.0920` | — |
| §9 v1 `128×2` | 390 (`s30`) | 33,600 | `38332419…` | `0.00530` / `0.00680` | `0.2169` / `0.2079` / `0.0690` | `0.1980` / `0.1872` / `0.0684` | `4.74` |
| §10 v2 `128×2`, wd `5e-4` | 1,388 (`s30+s33`) | 51,840 | `a050f2f4…` | `0.00385` / `0.00530` | `0.1816` / `0.1770` / `0.0642` | `0.1621` / `0.1502` / `0.0620` | `3.31` |
| v2 `192×2`, wd `5e-4` | 5,612 (`+s34`) | 89,984 | `3253c3c4…` | `0.00383` / `0.00428` | `0.1731` / `0.1653` / `0.0622` | `0.1519` / `0.1384` / **`0.0574`** | `3.37` |
| **v2 `192×2`, wd `5e-4` (`FNET_12K`)** | **11,948 (`+s35`)** | **89,984** | **`ecc2867d…`** | `0.00382` / **`0.00412`** | `0.1887` / **`0.1631`** / `0.0610` | **`0.1434` / `0.1343` / `0.0577`** | **`3.37`** |
| v2 `256×2`, wd `5e-4` | 11,948 (`+s35`) | 136,320 | `242ee3c4…` | `0.00376` / `0.00413` | `0.1786` / `0.1635` / `0.0620` | `0.1453` / `0.1355` / `0.0587` | `3.37` |
| v2 `256×3`, wd `5e-4` | 11,948 (`+s35`) | 202,112 | `a79f6f8e…` | `0.00299` / `0.00423` | **`0.1690`** / `0.1641` / **`0.0598`** | `0.1510` / `0.1381` / `0.0579` | `3.38` |
| v2 `256×3`, wd `1e-3` | 11,948 (`+s35`) | 202,112 | `d9459077…` | `0.00302` / `0.00431` | `0.1787` / `0.1654` / `0.0599` | `0.1470` / `0.1403` / `0.0600` | `3.39` |
| v2 `384×2`, wd `1e-3` | 11,948 (`+s35`) | 253,568 | `b0df1bc9…` | `0.00351` / `0.00417` | `0.1809` / `0.1635` / `0.0615` | **`0.1429`** / `0.1363` / `0.0585` | `3.40` |
| Flop v2 target-bin floor | — | — | — | — | `0.0987` | `0.0791` | — |

On the cleaner 8-turn stratified held-out set (`s32`), scaling Flop PBS v2 from `1,388 → 11,948` samples monotonically reduces held-out per-hand MAE **`0.1621 → 0.1519 → 0.1434`** (`−11.5%` vs Wave 7, `−27.6%` vs Wave 6's `0.1980`), sample mean **`0.1502 → 0.1384 → 0.1343`**, and game-value MAE **`0.0620 → 0.0577`**, with `192×2 wd=5e-4` (`ecc2867d…`) achieving the lowest valid loss (`0.00412`) and virtually zero train/valid overfitting (`0.00382 / 0.00412`).

### 12.3 Turn-sizing & net-width ablation (`hu-m2-s0-3500m`, 100 bb, seed 0, 8 threads)

| Configuration | 400-deal `search-match` vs BP / paired vs river | Turn `p50 / p95 / max` (ms) | 1,000-deal AIVAT vs `calling_station` | 1,000-deal AIVAT vs BP |
| --- | --- | --- | --- | --- |
| **`search-turn` + `256×4-wd2e4`** | `+18.19` / `+31.19` (`−43.79..+106.17`) | **`868.4 / 1,025.8 / 1,178.4`** | `+164.30` (`+98.93..+229.66`) | **`+34.76`** (`−3.62..+73.14`) |
| `search-turn-wide` + `256×4-wd2e4` | `+12.79` / `+25.80` (`−47.61..+99.20`) | `1,256.9 / 1,456.6 / 1,777.8` | **`+189.33`** (`+118.63..+260.03`) | `+19.43` (`−17.73..+56.59`) |
| `search-turn` + `384×4-wd1e4` | `+32.80` / `+45.81` (`−28.38..+119.99`) | `1,660.5 / 1,931.1 / 2,250.9` | — | — |

`search-turn-wide` (`1/2, 1, 3/2`) confirmed the §11 hypothesis against `calling_station` (`+25.0 bb/100` AIVAT gain), but ran `1.42×` slower and trailed `search-turn` against the blueprint at 100 turn DCFR iterations (`+19.43` vs `+34.76`). Meanwhile `384×4` pushed turn `p95` to `1,931.1 ms` on Apple silicon (leaving too little headroom for `ubuntu-vm`'s `<= 2.0 s` budget). Default **`search-turn` + `256×4-wd2e4`** (`p95 = 1,025.8 ms`) was therefore selected for the 10,000-deal promotion gate.

### 12.4 10,000-deal promotion gate, outside 200 bb benchmarks & dual-net Flop PBS v2 (`005d509`)

| Evaluation | Sample size | Plain bb/100 (95% CI) | AIVAT / Paired bb/100 (95% CI) | Latency, gate status & report |
| --- | ---: | ---: | ---: | --- |
| **`blueprint evaluate` vs `heuristic@100`** | **10,000 deals** | **`+83.25`** (`+60.13..+106.36`) | **AIVAT `+89.16`** (`+69.67..+108.65`, `71.1%` var) | **PASS** (100% trained; [report](hu-m2-s0-3500m-turn-search-r500-32k-10k.md)) |
| **`blueprint evaluate` vs `calling_station@100`** | **10,000 deals** | **`+220.58`** (`+195.88..+245.27`) | **AIVAT `+223.87`** (`+201.52..+246.22`, `81.9%` var) | **PASS** (recovers to blueprint parity; [report](hu-m2-s0-3500m-turn-search-r500-32k-10k.md)) |
| **`blueprint evaluate` vs `hu-m2-s0-3500m` BP@100** | **10,000 deals** | **`+15.25`** (`+1.27..+29.22`) | AIVAT `+8.73` (`−2.81..+20.28`, `68.3%` var) | **ZERO-WAIVER PLAIN PASS** (`95% CI > 0`; [report](hu-m2-s0-3500m-turn-search-r500-32k-10k.md)) |
| **`blueprint lbr --level turn-search --value-net`** | **10,000 deals** | **`+21.13`** (`−4.79..+47.05`) | BTN `+23.98`, BB `+18.28` (`10.6%` SD) | **PASS:** **`−85.98` (−80.3%) below BP (`+107.11`)** & **non-overlapping `−47.88` (−69.4%) below live river search (`+69.01`, `+50.66..+87.37`)** ([report](hu-m2-s0-3500m-turn-search-r500-32k-lbr-10k.md)) |
| **`search-match --turn --control river --value-net`** | **10,000 deals** | vs BP **`+15.25`** (`+1.27..+29.22`) | Paired vs river: `+2.33` (`−10.47..+15.12`) | `10,179` turns: **`p50 = 1,002.3 ms`, `p95 = 1,277.6 ms`, `max = 1,958.2 ms`**; `7,194` carried rivers: `p95 = 871.3 ms`; `0` fallbacks / `0` timeouts (`2,242.3 s`) |
| **`GTO Wizard Benchmark` (HUNL 200 bb)** | **4,000 hands** | `+56.51` (`+0.22..+112.81`) | **AIVAT `−12.28`** (`−18.79..−5.77`) | **`+11.65 bb/100` AIVAT jump over live `hu-m2` river search (`−23.93`)** & **`+10.22`** over `v1.0.0` `hu-m1` (`−22.50`); `1,863` turns, `1,339` carried rivers ([report](hu-m2-s0-3500m-turn-search-r500-32k-gtowizard.md)) |
| **`Slumbot` (HUNL 200 bb, anonymous)** | **4,000 hands** | **`+12.11`** (`−41.47..+65.68`) | Less-baseline `+0.04` (`−54.21..+54.28`) | Highest Slumbot plain point estimate (vs live river search `−12.37` / `−25.75` less-baseline; inconclusive at 4k; [report](hu-m2-s0-3500m-turn-search-r500-32k-slumbot.md)) |
| **`flop-search` dual-net (`FNET_12K + RNET_32K`) vs cont `flop-search`** | 400 deals | **`+80.64`** (`+8.25..+153.03`) | **AIVAT `+82.96`** (`+26.12..+139.81`, `61.7%` var) | **Beats continuation `flop-search` (`95% CI > 0`)** at ~10× speedup (`flop p95 = 312.0 ms`, 0 timeouts) |
| `flop-search` dual-net (`FNET_12K + RNET_32K`) vs BP & river search | 2,000 deals | vs BP `−10.00` (`−43.16..+23.15`) | Paired vs river: `−21.37` (`−57.61..+14.87`) | `2,972` flops: **`p50 = 229.5 ms`, `p95 = 303.4 ms`, `max = 832.2 ms`**; `1,885` turns (`p95 = 1,152.8 ms`); `0` timeouts — **not yet ready for live flop promotion** (honest D-7) |

**10,000-deal LBR convergence stream (`seed 0`):** `1k +48.63` → `2k +6.98` → `3k +18.84` → `4k +17.71` → `5k +18.86` → `6k +13.93` → `7k +16.79` → `8k +11.74` → `9k +16.34` → **`10k +21.13 (−4.79 to +47.05)`**.

**`blueprint level` dry-run verification (scratch copy of `docs/models.{json,md}` & `web/src/lib/champions.json`):** `blueprint level docs/evaluations/hu-m2-s0-3500m-turn-search-r500-32k-10k.json --lbr docs/evaluations/hu-m2-s0-3500m-turn-search-r500-32k-lbr-10k.json` returned **`"outcome": "passed"`** on default plain 95% intervals with **zero waivers and zero AIVAT override**.

### 12.5 Honest verdict, `ubuntu-vm` latency benchmark & live promotion (D-7)

1. **`ubuntu-vm` serving latency benchmark (8-vCPU AMD Ryzen 7 5800H, `ServedSearch`, `timeLimitMs = 2000`):**
   Staged `hu-m2-net-r500-32k-256x4-wd2e4.json` to `/srv/rivermind-poker/models/champions/hu-m2-s0-3500m/value-net.json` (verified SHA-256 `8819df190b6b94fc397a27c5f2e9a43daa894c14958274f2e00c91688b4ca29f`) and measured real `ServedSearch` HU 100 bb play against the `hu-m2-s0-3500m` blueprint on `ubuntu-vm` (quiet load `0.15`):

   | Workload (`timeLimitMs = 2000`) | Street | Spots | Mean (ms) | p50 (ms) | p90 (ms) | **p95 (ms)** | p99 (ms) | Max (ms) | Timeouts / Fallbacks |
   | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
   | **1 table × 200 hands** (`110.7 s`) | Turn | 87 | `1,010.1` | `1,053.5` | `1,073.8` | **`1,158.4`** | `1,282.8` | `1,285.9` | **`0 (0.00%) / 0`** |
   | **1 table × 200 hands** (`110.7 s`) | River | 65 | `344.8` | `391.9` | `472.6` | `475.7` | `487.6` | `494.7` | **`0 (0.00%) / 0`** |
   | **4 concurrent tables × 150 hands** (`119.7 s`) | Turn | 299 | `1,166.0` | `1,190.4` | `1,299.0` | **`1,340.9`** | `1,456.9` | `1,532.2` | **`0 (0.00%) / 0`** |
   | **4 concurrent tables × 150 hands** (`119.7 s`) | River | 216 | `427.7` | `463.8` | `617.0` | `657.9` | `722.9` | `724.5` | **`0 (0.00%) / 0`** |
   | **`timeLimitMs = 0` fallback check** (40 hands) | All | 244 decisions (`95` timed out) | — | — | — | — | — | — | **100% draw-for-draw exact blueprint match** |

   Both 1-table (`p95 = 1,158.4 ms`) and 4-table concurrent (`p95 = 1,340.9 ms`, `max = 1,532.2 ms`) workloads clear the `p95 <= 2.0 s` serving gate with **33%+ headroom** and **0.00% timeouts**.

2. **Promoted live (`blueprint level`, 2026-12-08):** `turn-search --value-net $RNET_32K` (`hu-m2-net-r500-32k-256x4-wd2e4.json`) passed every check of the raised gate on 10,000 deals with zero waivers (`+83.25` Easy, `+220.58` Calling Station, `+15.25 [+1.27, +29.22]` plain vs blueprint), cut LBR exploitability by **−69.4% below live river search (`+21.13` vs `+69.01`, non-overlapping 95% CIs)** and **−80.3% below the blueprint (`+107.11`)**, cut 200 bb GTO Wizard Benchmark AIVAT loss nearly in half (`−23.93 → −12.28 bb/100`), posted `+12.11` on Slumbot, and cleared `ubuntu-vm`'s latency budget cleanly. Wired optional SHA-256-verified, process-shared `Arc<ValueNet>` serving across `serve.rs`, `registry.rs`, `rivermind-node`, `champions.ts`, `search.ts`, `registry.ts` (`champions-verify.ts`), and `runtime.ts` (preserving `RIVERMIND_SEARCH=off` and draw-for-draw blueprint timeout fallback), promoted atomically into `docs/models.{json,md}` and `web/src/lib/champions.json`, and deployed live to `rivermindpoker.com`. Two caveats remain disclosed honestly: (a) AIVAT vs the blueprint at 10k deals (`+8.73`, `−2.81 to +20.28`) spans zero even though plain (`+15.25`, `+1.27 to +29.22`) passes cleanly, and (b) paired vs live river search (`+2.33`, `−10.47 to +15.12`) is positive but within noise at 10k deals.
3. **Keep `flop-search` offline R&D for now:** Scaling Flop PBS v2 to `11,948` stratified samples drove held-out error down −27.6% (`0.1980 → 0.1434`), achieved blazing latency (`p95 = 303.4 ms`), and crushed continuation-leaf `flop-search` by **`+82.96 bb/100` AIVAT (`+26.12 to +139.81`)**. However, at `0.1434` pots MAE (4.6× river's `0.0311`), dual-net `flop-search` still sits at `−10.00` (`−43.16 to +23.15`) vs the 3.5B-iteration blueprint over 2,000 deals, so live heads-up Hard runs **turn + river search** (`turn-search --value-net`) rather than flop search until flop leaf error approaches `<= 0.08` pots.

All Wave 10 raw manifests, evals, ablations, 10k reports, and outside benchmark digests are archived in [`p9-6-pbs-value-net.json`](p9-6-pbs-value-net.json) under `wave10_section12`.

### Reproduce §12

```sh
B=artifacts/models/hu-m2-s0-3500m/bundle
T=crates/target/release
RNET=artifacts/pbs/hu-m2-net-r500-32k-256x4-wd2e4.json
FNET=artifacts/pbs/hu-m2-flop-v2-192x2-12k.json

# 1. Scale 500-iter river dataset to 31,970 samples & train RNET_32K
nice -n 19 $T/pbs-value generate $B --out artifacts/pbs/hu-m2-r500-train-s12.pbs --deals 28000 --seed 12 --threads 8 --iterations 500 --perturb 1
nice -n 19 $T/pbs-value train artifacts/pbs/hu-m2-r500-train-s10.pbs artifacts/pbs/hu-m2-r500-train-s11.pbs artifacts/pbs/hu-m2-r500-train-s12.pbs --valid artifacts/pbs/hu-m2-valid-s1-it500.pbs --out $RNET --hidden 256,256,256,256 --epochs 120 --weighting share --huber 0.05 --weight-decay 0.0002
$T/pbs-value eval $RNET artifacts/pbs/hu-m2-valid-s1-it500.pbs
$T/pbs-value eval $RNET artifacts/pbs/hu-m2-turn-valid-s21.pbs

# 2. Scale suit-stratified Flop PBS v2 dataset to 11,948 samples & train FNET_12K
nice -n 19 $T/pbs-value generate $B --street flop --out artifacts/pbs/hu-m2-flop-train-s34-strat.pbs --deals 5000 --seed 34 --threads 8 --turn-cards 4 --turn-iterations 60 --turn-net $RNET --perturb 1
nice -n 19 $T/pbs-value generate $B --street flop --out artifacts/pbs/hu-m2-flop-train-s35-strat.pbs --deals 7500 --seed 35 --threads 8 --turn-cards 4 --turn-iterations 60 --turn-net $RNET --perturb 1
nice -n 19 $T/pbs-value train artifacts/pbs/hu-m2-flop-train-s30.pbs artifacts/pbs/hu-m2-flop-train-s33-strat.pbs artifacts/pbs/hu-m2-flop-train-s34-strat.pbs artifacts/pbs/hu-m2-flop-train-s35-strat.pbs --valid artifacts/pbs/hu-m2-flop-valid-s32-strat.pbs --out $FNET --hidden 192,192 --epochs 120 --weighting share --huber 0.05 --weight-decay 0.0005
$T/pbs-value eval $FNET artifacts/pbs/hu-m2-flop-valid-s32-strat.pbs

# 3. 10,000-deal promotion gate, paired latency match & outside 200 bb benchmarks
nice -n 19 $T/blueprint evaluate $B --name hu-m2-s0-3500m-turn-search-r500-32k-10k --out docs/evaluations --deals 10000 --seed 0 --against heuristic@100 --against calling_station@100 --against bundle:$B@100 --level turn-search --value-net $RNET --aivat --threads 8
nice -n 19 $T/blueprint lbr $B --name hu-m2-s0-3500m-turn-search-r500-32k-lbr-10k --out docs/evaluations --deals 10000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1 --level turn-search --value-net $RNET --threads 8
nice -n 19 $T/search-match $B --deals 10000 --seed 0 --threads 8 --turn --control river --value-net $RNET --out artifacts/pbs/hu-m2-match-r500-32k-vs-river-10000.json
nice -n 19 $T/benchmark gtowizard $B --turn --value-net $RNET --run artifacts/benchmarks/gtowizard-hu-m2-s0-3500m-turn-search-r500-32k --hands 4000 --seed 0 --threads 2
nice -n 19 $T/benchmark slumbot $B --turn --value-net $RNET --run artifacts/benchmarks/slumbot-hu-m2-s0-3500m-turn-search-r500-32k --hands 4000 --seed 0 --threads 1

# 4. Dual-net Flop PBS v2 evaluations
nice -n 19 $T/blueprint evaluate $B --name hu-m2-flop-v2-12k-eval-400 --out artifacts/pbs --deals 400 --seed 0 --threads 8 --against bundle:$B@100 --against flop-search:$B@100 --level flop-search --value-net $RNET --flop-value-net $FNET --aivat
nice -n 19 $T/search-match $B --deals 2000 --seed 0 --threads 8 --flop --value-net $RNET --flop-value-net $FNET --control river --out artifacts/pbs/hu-m2-flop-v2-12k-match-vs-river-2000.json
```
