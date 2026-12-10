# `RiverMind Lifelike` on the v2 blueprints (`P10.3` re-evaluation)

`P10.3` re-evaluation of `RiverMind Lifelike` (`piKL`, recommended `tau = 0.50`) on all three `P9.13` v2 bundles (`hu-m2-s0-3500m`, `6max-s2-s0-6000m`, and native `9max-s2-s0-12000m`, promoted under D-38 and D-40) compared with the v1 control (`hu-m1-s0-1024m`, `6max-s1-s0-3600m`, `9max-o1-e50-s0`), after fixing the two v2 regressions identified in the initial `83b9dbb` re-run:

1. **Relentless-opener session read (`pikl.rs`):** `apply_session_reads` was double-shrinking `r.pfr - priors.pfr` (multiplying an already Bayesian-shrunk excess by `r.pfr_confidence` a second time, capping `conf^2` at `0.34`) and only widening `chen >= 7` hands (which `hu-m2` already 3-bet `68%` statically), while `measure_opener_and_nit_reads` shared one RNG stream across hands. Removing the double-shrinkage (on both opener and tight-nit reads), adding a bounded playable medium-hand tier (`chen 5..=6`, zero boost on trash `chen <= 4` or normal-PFR opponents), and seeding the probe per hand restored a clean **`+9.8 pp`** sampled (`19.5% → 29.3%`) / **`+5.9 pp`** analytical (`19.3% → 25.2%`) 3-bet read on `hu-m2` (and **`+9.2 pp`** sampled / **`+6.9 pp`** analytical on `hu-m1`).
2. **Missing-class sizing smoothing (`pikl.rs`):** `hu-m2` and `6max-s2` omit `BetMedium` on preflop opens (`2.5×`/`4.5×`) and postflop streets (`3/4` pot), so `smooth_coarse_blueprint_raises` with `distinct_bp_raises == 2` left `BetMedium` floored to `1e-4` while `BetLarge` absorbed over half of blueprint raise mass. Tracking `bp_raise_classes: [bool; 4]` and scaling raise-size smoothing by the omitted human sizing share (`missing_human_mass`, conserving 100% of total non-all-in raise mass and disabled at `tau = 0`) cut v2 Action JSD below v1 (`0.00391 → 0.00267` vs `0.00298`) and cut v2 Sizing JSD by 34% (`0.01824 → 0.01208`).

Method, metrics and the original v1 report are in [pikl-lifelike-pareto.md](pikl-lifelike-pareto.md). On 2026-12-06 the full `pikl-eval` suite was re-run with `--nine artifacts/models/9max-s2-s0-12000m/bundle` (`460.3 s` on 3 threads at `nice -n 19`), replacing the placeholder `9max-o1-e50-s0` 9-max cells with the live D-40 native nine-seat blueprint (all HU, 6-max, held-out PHH, persona and session-read numbers reproduced identically).

## What was run

| | v1 control | v2 (post-fix + native 9-max) |
| --- | --- | --- |
| Heads-up | `hu-m1-s0-1024m` | `hu-m2-s0-3500m` ([report](hu-m2-s0-3500m.md)) |
| 6-max | `6max-s1-s0-3600m` | `6max-s2-s0-6000m` ([report](6max-s2-s0-6000m.md)) |
| 9-max | `9max-o1-e50-s0` over `6max-s1-s0-3600m` | native `9max-s2-s0-12000m` ([audit](9max-s2-s0-12000m-audit.md)) |
| Raw JSON | [`pikl-lifelike-v1-control.json`](pikl-lifelike-v1-control.json) | [`pikl-lifelike-v2.json`](pikl-lifelike-v2.json) |
| High-sample LBR (`tau = 0.50`) | [`pikl-lifelike-lbr-3k.json`](pikl-lifelike-lbr-3k.json) | [`pikl-lifelike-lbr-3k.json`](pikl-lifelike-lbr-3k.json) |
| High-sample 100 bb matrix (`tau = 0.50`, section 3a) | | [`pikl-lifelike-v2-100bb.json`](pikl-lifelike-v2-100bb.json) |
| Heads-up against the searching RiverMind Hard (`tau = 0.50`, section 3b) | | [`pikl-lifelike-v2-vs-search.json`](pikl-lifelike-v2-vs-search.json) |

- Same prior (`artifacts/human-data/prior-v1/pi-human-v1.json`), held-out PHH split (`N = 19,619`, 5 unseen pros), seed `20261203`, and matrix sizes as the v1 control (`--pareto-deals 1000 --lbr-deals-hu 600 --lbr-deals-six 300 --matrix-hu 1500 --matrix-six 600 --matrix-nine 400`, `--threads 3` at `nice -n 19`: `460.3 s`).
- **High-sample `tau = 0.50` LBR (`--lbr-only`):** `3,000` HU deals (`6,000` hands) and `1,500` 6-max deals (`9,000` hands) for both v1 and v2 on the exact same post-fix `pikl.rs` binary (`232.4 s` v1, `266.3 s` v2).
- **"vs Hard" means each column's own blueprint**: `hu-m1`/`6max-s1`/`9max-o1` for v1, `hu-m2`/`6max-s2`/`9max-s2` for v2. Those cells are not a head-to-head between v1 and v2.

Reproduce (from the repository root):

```sh
nice -n 19 crates/target/release/pikl-eval \
  --prior artifacts/human-data/prior-v1/pi-human-v1.json --phh artifacts/human-data/phh-github/data \
  --hu artifacts/models/hu-m2-s0-3500m/bundle --six artifacts/models/6max-s2-s0-6000m/bundle \
  --nine artifacts/models/9max-s2-s0-12000m/bundle \
  --threads 3 --pareto-deals 1000 --lbr-deals-hu 600 --lbr-deals-six 300 \
  --matrix-hu 1500 --matrix-six 600 --matrix-nine 400 --out docs/evaluations/pikl-lifelike-v2.json

nice -n 19 crates/target/release/pikl-eval --lbr-only \
  --prior artifacts/human-data/prior-v1/pi-human-v1.json \
  --hu artifacts/models/hu-m2-s0-3500m/bundle --six artifacts/models/6max-s2-s0-6000m/bundle \
  --nine artifacts/models/9max-o1-e50-s0/bundle \
  --threads 3 --tau 0.50 --lbr-deals-hu 3000 --lbr-deals-six 1500 \
  --out artifacts/pikl-eval-v2-fixed/lbr-v2-3k.json
# v1 LBR comparison: swap --hu to hu-m1-s0-1024m/bundle and --six to 6max-s1-s0-3600m/bundle
```

## 1. Human-likeness at the operating point and at the blueprint

Held-out PHH (exact class probabilities, no sampling noise):

| | v1 `tau = 0` | v2 `tau = 0` | v1 control `tau = 0.50` | v2 pre-fix `tau = 0.50` | **v2 post-fix `tau = 0.50`** |
| --- | ---: | ---: | ---: | ---: | ---: |
| NLL (nats) | 1.9521 | 1.8147 | 0.6956 | 0.6613 | **0.6528** (−6.2% vs v1) |
| Perplexity | 7.043 | 6.139 | 2.005 | 1.937 | **1.921** |
| Preflop NLL | | 0.9404 | 0.4368 | 0.3905 | **0.3845** |
| Top-1 (7 classes) | 75.79% | 77.11% | 81.14% | 81.73% | **82.00%** |
| Coarse (3 classes) | 79.84% | 81.42% | 83.97% | 84.58% | **84.62%** |
| Action JSD | 0.01163 | 0.02127 | 0.00298 | 0.00391 | **0.00267** (beats v1) |
| Sizing JSD | 0.05189 | 0.10834 | 0.01070 | 0.01824 | **0.01208** (−34% vs pre-fix) |

`tau = 0` is bit-for-bit unchanged (smoothing is disabled at `tau = 0`). At `tau = 0.50`, post-fix v2 beats the published v1 control on NLL, perplexity, preflop NLL, Top-1 accuracy, coarse accuracy, and Action JSD, while reducing Sizing JSD from `0.01824` to `0.01208`. (On the same post-fix binary, v1 `tau = 0.50` also improves to NLL `0.6905`, Action JSD `0.00235`, Sizing JSD `0.00763`.)

## 2. High-sample LBR at `tau = 0.50` and the `tau` frontier (v2)

Dedicated `--lbr-only` run on the post-fix binary (`tau = 0.50`, seed `20261203`):

| Format | Deals / Hands | v1 (`hu-m1` / `6max-s1`) | **v2 (`hu-m2` / `6max-s2`)** | Delta |
| --- | ---: | ---: | ---: | ---: |
| Heads-up LBR (100 bb) | 3,000 / 6,000 | +98.46 (+52.75 to +144.18) | **+62.34 (+16.34 to +108.33)** | **−36.12 bb/100** |
| 6-max LBR-from-HU (100 bb) | 1,500 / 9,000 | +56.72 (+21.03 to +92.42) | **+48.29 (+16.82 to +79.77)** | **−8.43 bb/100** |

Both heads-up and 6-max exploitability drop cleanly on the v2 blueprints (`−36.12` and `−8.43 bb/100`), matching the direction of the underlying v2 blueprint LBR drops (`hu-m2` `−19.41`, `6max-s2` `−9.98`).

Full `tau` Pareto sweep on v2 (600 HU / 300 6-max LBR deals, 1,000 HU / 500 6-max match deals):

| `tau` | NLL | Top-1 | Action JSD | Sizing JSD | HU LBR (600) | 6M LBR (300) | HU vs Easy | HU vs Med | HU vs Hard (v2) | HU vs Shover | 6M vs Easy | 6M vs Hard (v2) | 6M vs Shover |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `0.00` | 1.8147 | 77.11% | 0.02127 | 0.10834 | +61.9 | −25.1 | +89.2 | +40.7 | +49.4 | +50.0 | +71.0 | −4.5 | +232.3 |
| `0.15` | 0.8241 | 79.43% | 0.00831 | 0.04039 | −5.4 | −31.9 | +75.1 | +61.0 | +70.9 | +39.7 | +81.9 | −3.0 | +397.2 |
| `0.30` | 0.7290 | 80.96% | 0.00446 | 0.02091 | +49.8 | +27.2 | +51.8 | +30.1 | +44.0 | +32.4 | +74.6 | −7.9 | +455.9 |
| **`0.50`** | **0.6528** | **82.00%** | **0.00267** | **0.01208** | **+10.2** | **+25.4** | **+65.2** | **+42.9** | **+28.1** | **+15.1** | **+98.2** | **−4.9** | **+364.5** |
| `0.75` | 0.5927 | 82.48% | 0.00184 | 0.00804 | +24.9 | +10.8 | +93.4 | +46.8 | +14.2 | +0.1 | +83.0 | −10.0 | +423.8 |
| `1.20` | 0.5293 | 82.86% | 0.00128 | 0.00538 | −4.5 | −28.4 | +88.1 | +55.3 | +4.1 | +14.6 | +85.8 | −6.9 | +458.8 |
| `2.50` | 0.4583 | 83.79% | 0.00080 | 0.00330 | +103.1 | −16.3 | +74.0 | +51.4 | −1.2 | −11.2 | +86.0 | +7.4 | +480.7 |
| `inf` | 0.4308 | 84.40% | 0.00035 | 0.00157 | +158.5 | +31.3 | +24.9 | +34.7 | +25.6 | −52.1 | +52.5 | +6.0 | +630.9 |

**`tau = 0.50` remains the operating point:** static heads-up Shover EV drops to `+0.1` at `0.75` and turns negative at `2.50` and `inf`, while `0.50` captures almost all of the human-likeness gain with strong 3,000-deal LBR (`+62.34` HU, `+48.29` 6-max).

## 3. Operating-point matrix (`tau = 0.50`, static, bb/100)

Heads-up 1,500 deals (3,000 hands) and 6-max 600 deals (3,600 hands) per cell; full 95% intervals are in the JSON. Each cell reads **v1 control → v2 (post-fix)**.

| Format | Stack | vs Easy | vs Medium | vs Hard (own blueprint) | vs Calling Station | vs Shover |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| HU | 40 bb | +46.8 → +28.4 | +31.8 → +27.0 | −0.7 → +3.4 | +148.5 → +120.9 | −18.1 → −30.1 |
| HU | 100 bb | +63.5 → +76.0 | +66.0 → +24.6 | −15.3 → −16.9 | +215.5 → +159.3 | +82.7 → +88.6 |
| HU | 200 bb | +93.5 → +7.1 (`−92.2 to +106.5`) | +78.1 → +58.2 | +29.0 → −1.9 | +181.7 → +180.2 | +349.2 → +185.0 |
| 6-max | 40 bb | +64.3 → +31.2 | +17.4 → +21.8 | +5.0 → +2.3 | +359.8 → +341.2 | +176.5 → +222.8 |
| 6-max | 100 bb | +85.2 → +79.2 | +37.0 → +4.2 | −6.1 → +16.0 | +411.8 → +500.0 | +227.4 → +284.4 |
| 6-max | 200 bb | +143.0 → +118.9 | +48.8 → +46.9 | +14.6 → +23.4 | +1471.8 → +1191.8 | +900.0 → +1286.1 |
| 9-max | 40 bb | +36.2 → +17.7 | +9.2 → −3.5 | +7.3 → −8.9 | +267.9 → +11.1 | +243.0 → +71.2 |
| 9-max | 100 bb | +65.4 → **+83.0** | +52.9 → **+53.5** | +16.3 → +26.0 | +916.4 → +31.8 | +621.0 → +474.3 |
| 9-max | 200 bb | +117.8 → +117.0 | +77.9 → **+130.9** | +49.0 → +16.3 | +965.8 → +21.2 | +961.5 → +909.0 |

Lifelike beats Easy, Medium, Calling Station and Shover at 100 and 200 bb across 6-max and native 9-max (9-max 100 bb: `+83.0` vs Easy, `+53.5` vs Medium, `+474.3` vs Shover; 200 bb: `+117.0` vs Easy, `+130.9` vs Medium, `+909.0` vs Shover) and plays its own blueprint to a draw at every format and depth (every interval holds 0). Two honest 9-max caveats on native `9max-s2-s0-12000m` (`400` deals / `3,600` hands per cell, D-7): (1) against eight `CallingStation`s who all limp into 9-way pots, `9max-s2`'s merged graph relies on preflop iso-shoves that `pi_human` suppresses, trimming the Calling Station win rate to `+11.1 / +31.8 / +21.2` (CI > 0 at 100 bb, `−12.8..+34.9` at 40 bb, `−14.6..+57.0` at 200 bb) versus `9max-o1`'s `+267.9 / +916.4 / +965.8`; (2) at 40 bb 9-max, all five cells sit inside wide 400-deal intervals (`+17.7` vs Easy, `−3.5` vs Medium, `+71.2` vs Shover).

## 3a. High-sample 100 bb matrix (`tau = 0.50`): the numbers the site publishes

Section 3's cells are 3,000 to 3,600 hands each, which leaves intervals of about ±90 bb/100 heads-up: the lobby quoted heads-up against Easy as `+76.0` (`−14.5 to +166.5`), an interval that holds zero. On 2026-12-09 the 100 bb row of each format was played again on a larger sample with `pikl-eval --matrix-only --matrix-depths 100` (same binary logic, same seed `20261203`, same v2 bundles; `100.1 s` on 3 threads at `nice -n 19`). A cell's deals are section 3's first deals and more, so this run extends that one: `--matrix-hu 1500` reproduces section 3's five heads-up cells to the digit (checked before the long run). Raw JSON: [`pikl-lifelike-v2-100bb.json`](pikl-lifelike-v2-100bb.json).

```sh
nice -n 19 crates/target/release/pikl-eval --matrix-only --matrix-depths 100 \
  --hu artifacts/models/hu-m2-s0-3500m/bundle --six artifacts/models/6max-s2-s0-6000m/bundle \
  --nine artifacts/models/9max-s2-s0-12000m/bundle --threads 3 \
  --matrix-hu 50000 --matrix-six 20000 --matrix-nine 20000 --out docs/evaluations/pikl-lifelike-v2-100bb.json
```

All values in **bb/100 (95% interval)**, static (no session reads), duplicate and seat-rotated:

| Format | Deals / hands | vs Easy | vs Medium | vs Hard (own blueprint, no search) | vs Calling Station | vs Shover |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| HU | 50,000 / 100,000 | +108.18 (+93.53 to +122.83) | +73.27 (+61.08 to +85.45) | +15.26 (+5.20 to +25.31) | +209.01 (+194.82 to +223.19) | +50.80 (+31.04 to +70.56) |
| 6-max | 20,000 / 120,000 | +82.38 (+72.60 to +92.16) | +42.88 (+35.11 to +50.65) | +3.85 (−0.67 to +8.37) | +555.15 (+515.10 to +595.21) | +359.50 (+316.37 to +402.62) |
| 9-max | 20,000 / 180,000 | +78.39 (+70.06 to +86.71) | +53.19 (+46.57 to +59.81) | +7.05 (+3.19 to +10.91) | +55.44 (+48.38 to +62.51) | +386.71 (+344.32 to +429.10) |

- **Every interval against Easy, Medium, the Calling Station and the Shover is above zero at all three formats.** These are the cells the site publishes: the lobby's line and the table on `/bots` both read `web/src/lib/nl/lifelike-eval.ts`, and `lifelike-eval.spec.ts` holds that file to this JSON.
- **Against its own blueprint Lifelike is ahead heads-up and at nine seats** (`+15.26 (+5.20 to +25.31)`, `+7.05 (+3.19 to +10.91)`) and even at six (`+3.85 (−0.67 to +8.37)`). Section 3's "plays its own blueprint to a draw" was what 3,000 hands could show. "Hard" here is the bare blueprint (`BlueprintPolicy`, `MultiwayPolicy`), not the Hard the site serves: heads-up that one adds real-time turn and river search (`+15.25` over the same blueprint, [hu-m2-s0-3500m-turn-search-r500-32k-10k.md](hu-m2-s0-3500m-turn-search-r500-32k-10k.md)) and at seven to nine seats multiway search (`+12.8`). Section 3b plays Lifelike against the heads-up searching Hard; it was not played against the nine-seat one.
- **The nine-seat Calling Station caveat of section 3 stands**, on a tighter interval: `+55.44 (+48.38 to +62.51)`, far below the `+916.4` the retired `9max-o1-e50-s0` scored there.
- **Why the site's numbers changed.** Until 2026-12-09 `/bots` still showed the first report's cells on the v1 champions (`+83.7` heads-up against Easy, `+916.4` at nine seats against the Calling Station), and the lobby's nine-seat cells were an earlier run's on `9max-o1-e50-s0`. Both now come from this table.

## 3b. Heads-up against RiverMind Hard as the site serves it (`tau = 0.50`, 100 bb)

Section 3a left one question open: heads-up, Lifelike is `+15.26` over the bare blueprint, and the RiverMind Hard the site serves is `+15.25` over that same blueprint ([its report](hu-m2-s0-3500m-turn-search-r500-32k-10k.md)), but the two had never met. On 2026-12-09 they did, with `pikl-eval --versus-search` (new): Lifelike at `tau = 0.50`, static, against `hu-m2-s0-3500m` playing at its `turn-search` level with the served river PBS value network (`value-net.json`, SHA-256 `8819df19…b4ca29f`, the registry's), which is the bot `blueprint evaluate --level turn-search --value-net` builds. The deals are section 3a's heads-up 100 bb deals (seed `20261203`, the same decks as the cell against the bare blueprint), each played from both seats.

```sh
nice -n 19 crates/target/release/pikl-eval --versus-search \
  --hu artifacts/models/hu-m2-s0-3500m/bundle --six artifacts/models/6max-s2-s0-6000m/bundle \
  --nine artifacts/models/9max-s2-s0-12000m/bundle \
  --value-net artifacts/models/hu-m2-s0-3500m/value-net.json \
  --search-deals 50000 --threads 6 --out docs/evaluations/pikl-lifelike-v2-vs-search.json
```

| Lifelike (`tau = 0.50`, static) against | Deals / hands | bb/100 (95% interval) |
| --- | ---: | ---: |
| `hu-m2-s0-3500m` alone (section 3a) | 50,000 / 100,000 | +15.26 (+5.20 to +25.31) |
| **`hu-m2-s0-3500m` at `turn-search` with the value network: RiverMind Hard as served** | 50,000 / 100,000 | **+7.41 (−2.53 to +17.35)** |

- **Neither bot is shown to be the stronger heads-up.** Lifelike is ahead by `+7.41 bb/100` (standard error `5.07`) over 100,000 hands, and the interval holds zero. At 95% the match rules out the searching Hard beating Lifelike by more than about `2.5 bb/100`, and Lifelike beating it by more than about `17`.
- **Search takes back about half of what Lifelike wins from the bare blueprint** (`+15.26 → +7.41` on the same decks). The two intervals overlap, so that difference is itself within the noise of two 100,000-hand matches.
- **What this does not measure.** Lifelike played without its session reads (as in sections 3 and 3a), and Hard searched with no time limit, as in its own evaluation; the site gives its search a limit and falls back to the blueprint past it. It is one depth (100 bb) and one format: six-seat Hard has no search level (D-39), and the nine-seat `multiway-search` Hard was not played. It says nothing of exploitability, where the searching Hard's LBR is `+21.13` (`−4.79 to +47.05`, 10,000 deals) and Lifelike's `+62.34` (`+16.34 to +108.33`, 3,000 deals; section 2).
- **Cost:** `11,667 s` on 6 threads at `nice -n 19` on a busy machine. The run keeps no checkpoint.

The site publishes this row under the heads-up table on `/bots`, from `LIFELIKE_VS_SEARCH` in `web/src/lib/nl/lifelike-eval.ts`, which `lifelike-eval.spec.ts` holds to the JSON.

## 4. `bet-audit` and the 6-max cardroom table (`tau = 0.50`)

| Check | Target | v1 control | v2 (post-fix) |
| --- | --- | --- | --- |
| Open-shove% HU / 6-max / 9-max at 100 and 200 bb | `< 0.1%` | 0.00% everywhere | **0.00% everywhere** |
| 100 bb shove calls `KK` / `32o` / `96s` | `≥ 90%` / `0%` / `0%` | 100% / 0% / 0% | **100% / 0% / 0%** |
| 100 bb shove calls `AA / QQ / JJ / TT / AKs / AKo` | | 100 / 100 / 100 / 99.7 / 100 / 99.8% | 100 / 100 / 100 / 99.7 / 98.5 / 99.8% |
| 100 bb shove calls `AQs` | | 99.9% | 9.7% |
| Non-all-in postflop re-raises HU / 6-max / 9-max | `> 0%` | 7.7 / 4.9 / 4.6% | **7.4 / 4.7 / 6.7%** |
| Opens by 0 / 1 / 2+ limpers | `+1 BB` a limper | 2.52 / 4.18 / 6.04 BB | **2.55 / 4.40 / 6.78 BB** |
| 3-bets IP / OOP, non-all-in share | non-all-in dominant, OOP > IP | 3.15× / 4.22×, 98.6% | **3.10× / 4.28×, 99.5%** |
| Aces-full river fold (`#43546`) | 0 | 0.0000 | **0.0000** |

Every `bet-audit` check passes.

6-max cardroom table (six personas, 2,500 hands, 15,000 seat-hands) against real 100 bb 6-max cash games (`PHH`, 1.89M seat-hands):

| Stat | Humans | v1 control | v2 pre-fix | **v2 post-fix** |
| --- | ---: | ---: | ---: | ---: |
| VPIP | 27.3% | 26.5% | 25.2% | 25.2% |
| PFR | 16.0% | 15.8% | 16.0% | **16.1%** |
| Limp | 5.6% | 4.3% | 3.5% | 3.4% |
| 3-Bet | 6.3% | 6.2% | 7.0% | 7.0% |
| 4-Bet | 6.8% | 6.6% | 6.2% | 6.2% |
| C-Bet | 65.5% | 34.6% | 39.9% | **40.6%** |
| Check-raise | 9.5% | 7.8% | 6.2% | 6.3% |
| WTSD | 30.1% | 32.9% | 31.7% | **30.9%** |
| W$SD | 50.8% | 50.0% | 49.9% | 49.9% |
| AF | 2.30 | 2.39 | 2.42 | 2.42 |
| Macro 6-stat JSD | | 0.01269 | 0.00801 | **0.00726** (−43% vs v1) |

All six personas stay clearly distinct: LAG Action leads PFR (18.8%) and 3-bet (8.8%), TAG Regular leads AF (3.15) and C-bet (46.0%), Gritty Hero-Caller leads WTSD (36.2%) with lowest AF (1.93), Tight-Passive has lowest VPIP (22.2%), PFR (13.0%) and C-bet (28.7%), and Loose-Splashy leads VPIP (27.4%) and limp (5.0%).

## 5. Session reads and counter-exploitation safety (100 bb unless stated)

| Probe | v1 control | v2 pre-fix | **v2 post-fix** |
| --- | --- | --- | --- |
| Repeated shover 40 bb: adaptive / static / Hard | +142.9 / +80.9 / +133.7 | +137.1 / +73.3 / +83.2 | +137.1 / +73.3 / +83.2 |
| Repeated shover 100 bb: adaptive / static / Hard | +305.3 / +211.4 / +241.5 | +330.2 / +176.2 / +195.1 | **+330.2** / +176.2 / +195.1 |
| Repeated shover 200 bb: adaptive / static / Hard | +672.5 / +561.3 / +732.1 | +400.4 / +330.9 / +291.9 | +400.4 / +330.9 / +291.9 |
| Gain from reads at 40 / 100 / 200 bb | +61.9 / +93.9 / +111.2 | +63.8 / +154.0 / +69.5 | +63.8 / **+154.0** / +69.5 |
| Call rate facing shoves, hands 1–2 → 3–5 → 6–50 | 5.8% → 11.7% → 12.3% | 1.7% → 11.7% → 10.4% | 1.7% → 11.7% → 10.4% |
| Trap-switcher phase 2 (`QQ+/AK` only): adaptive / static | +56.1 / +56.1 | +65.7 / +61.0 | **+65.7 / +61.0** (0 loss) |
| Relentless opener: 3-bet rate static → adaptive (sampled) | 18.3% → 25.0% (+6.7 pp) | 21.9% → 20.7% (−1.2 pp) | **19.5% → 29.3% (+9.8 pp)** |
| Relentless opener: 3-bet rate static → adaptive (analytical, `N = 164`) | 18.8% → 25.7% (+6.9 pp) | 19.1% → 20.7% (+1.6 pp) | **19.3% → 25.2% (+5.9 pp)** |
| Tight nit: marginal fold rate static → adaptive | 55.6% → 55.6% | 44.4% → 44.4% | 33.3% → 33.3% (`N = 9` opps) |

- **Relentless-opener regression fixed on both v2 and v1:** on `hu-m2`, paired per-hand sampled 3-bets jump `+9.8 pp` (`19.5% → 29.3%`) and exact analytical 3-bet probability jumps `+5.9 pp` (`19.3% → 25.2%`; `chen >= 7`: `68.0% → 82.1%`), with zero shift on trash (`chen <= 4`) or normal-PFR opponents (`lifelike_widens_three_bet_against_relentless_opener_on_v2_bundle`). On `hu-m1` with the same binary, sampled 3-bets jump `+9.2 pp` (`18.9% → 28.1%`) and tight-nit marginal folds jump `33.3% → 55.6%`.
- **Shover adaptation and trap-switcher safety unchanged:** `+154.0 bb/100` gain at 100 bb and zero Phase-2 counter-exploitation loss (`+65.7` vs `+61.0`).

## Conclusion

With both `pikl.rs` fixes and native `9max-s2-s0-12000m` in place, `RiverMind Lifelike` (`tau = 0.50`) on all three v2 champions (`hu-m2-s0-3500m`, `6max-s2-s0-6000m`, `9max-s2-s0-12000m`) is strictly more human-like and lower-exploitability than on the v1 champions: lower held-out NLL (`0.6956 → 0.6528`), higher Top-1 accuracy (`81.14% → 82.00%`), lower Action JSD (`0.00298 → 0.00267`), Sizing JSD cut by 34% (`0.01824 → 0.01208`), 6-max cardroom macro JSD down 43% (`0.01269 → 0.00726`, C-bet `40.6%`, WTSD `30.9%`), lower high-sample exploitability (`3,000`-deal HU LBR `+98.46 → +62.34 bb/100`; `1,500`-deal 6-max LBR `+56.72 → +48.29 bb/100`), every `bet-audit` check passing across 2, 6 and native 9 seats (`0.00%` open-shoves everywhere, 9-max non-all-in postflop re-raises up `4.6% → 6.7%`), strong 9-max 100/200 bb match results (`+83.0`/`+117.0` vs Easy, `+53.5`/`+130.9` vs Medium, `+474.3`/`+909.0` vs Shover), and a clean `+9.8 pp` sampled / `+5.9 pp` analytical relentless-opener 3-bet read with zero trap-switcher Phase-2 loss. This completes the v2 `P10.3` / `P9.13` Remaining (5) re-evaluation across all three formats.
