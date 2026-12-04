# `RiverMind Lifelike` on the v2 blueprints (`P10.3` re-evaluation)

`P10.3`'s remaining step: run `pikl-eval` (`RiverMind Lifelike`, `piKL`, recommended `tau = 0.50`) on the `P9.13` v2 bundles and compare with v1. Method, metrics and the v1 report are in [pikl-lifelike-pareto.md](pikl-lifelike-pareto.md).

**Measured only, nothing promoted or served.** The v2 bundles here are trained and evaluated but **not promoted**: whether to override their inconclusive 100 bb head-to-head gate is with the owner (`P9.13`). The live site still serves `Lifelike` over the v1 champions. Native `9max-s2` is still training, so every 9-max cell below is the v1 nine-seat model (`9max-o1-e50-s0`) in both columns. Re-run this once native `9max-s2` is exported, and again on whatever is promoted.

## What was run

| | v1 control | v2 |
| --- | --- | --- |
| Heads-up | `hu-m1-s0-1024m` (champion) | `hu-m2-s0-3500m` ([report](hu-m2-s0-3500m.md)) |
| 6-max | `6max-s1-s0-3600m` (champion) | `6max-s2-s0-6000m` ([report](6max-s2-s0-6000m.md)) |
| 9-max | `9max-o1-e50-s0` over `6max-s1-s0-3600m` | the same |
| Raw JSON | [`pikl-lifelike-v1-control.json`](pikl-lifelike-v1-control.json) | [`pikl-lifelike-v2.json`](pikl-lifelike-v2.json) |

- **One binary for both columns.** `pikl-eval` at `83b9dbb`, whose `--nine` now plays a legacy nine-seat model over the six-seat bundle its manifest names when `--six` is a v2 bundle (or takes a native nine-seat bundle). Same prior, held-out PHH split (`N = 19,619`, 5 unseen pros), seed `20261203`, sizes as the v1 report (`--pareto-deals 1000 --lbr-deals-hu 600 --lbr-deals-six 300 --matrix-hu 1500 --matrix-six 600 --matrix-nine 400`), `--threads 3` at `nice -n 19` beside the native `9max-s2` training run (517 s and 1,097 s).
- **Why a control and not the published v1 table.** RiverMind Easy and Medium were rebuilt after the v1 report (`P10.2`, `55c2bce`), so its vs-Easy and vs-Medium cells no longer describe today's opponents. The control re-runs v1 with today's binary: it reproduces the published human-likeness, LBR, vs-Hard, vs-Calling, vs-Shover, `bet-audit`, cardroom and session-read numbers exactly, except the vs-Easy and vs-Medium cells and three personas' heads-up vs-Calling cells (Gritty Hero-Caller `210.6 → 204.4`, Tight-Passive `184.5 → 182.7`, Loose-Splashy `216.3 → 222.0`, presumably from the `pikl.rs` changes since, `d62b895`). The v2 column is compared with the control.
- **"vs Hard" means each column's own blueprint**: `hu-m1`/`6max-s1` for v1, `hu-m2`/`6max-s2` for v2. Those cells are not a head-to-head between v1 and v2.

Reproduce (from the repository root):

```sh
nice -n 19 crates/target/release/pikl-eval \
  --prior artifacts/human-data/prior-v1/pi-human-v1.json --phh artifacts/human-data/phh-github/data \
  --hu artifacts/models/hu-m2-s0-3500m/bundle --six artifacts/models/6max-s2-s0-6000m/bundle \
  --nine artifacts/models/9max-o1-e50-s0/bundle \
  --threads 3 --pareto-deals 1000 --lbr-deals-hu 600 --lbr-deals-six 300 \
  --matrix-hu 1500 --matrix-six 600 --matrix-nine 400 --out artifacts/pikl-eval-v2/summary.json
# the control: --hu artifacts/models/hu-m1-s0-1024m/bundle --six artifacts/models/6max-s1-s0-3600m/bundle
```

## 1. Human-likeness at the operating point and at the blueprint

Held-out PHH (exact class probabilities, no sampling noise):

| | v1 `tau = 0` (blueprint) | v2 `tau = 0` | v1 `tau = 0.50` | **v2 `tau = 0.50`** |
| --- | ---: | ---: | ---: | ---: |
| NLL (nats) | 1.9521 | 1.8147 | 0.6956 | **0.6613** (−4.9%) |
| Perplexity | 7.043 | 6.139 | 2.005 | **1.937** |
| Preflop NLL | | | 0.4368 | **0.3905** |
| Top-1 (7 classes) | 75.79% | 77.11% | 81.14% | **81.73%** |
| Coarse (3 classes) | 79.84% | 81.42% | 83.97% | **84.58%** |
| Action JSD | 0.01163 | 0.02127 | 0.00298 | 0.00391 (worse) |
| Sizing JSD | 0.05189 | 0.10834 | 0.01070 | 0.01824 (worse) |

The v2 blueprints predict human actions better (lower NLL at every `tau` from 0 to 2.5), but spread their bets over more sizes than humans use, so the aggregate action and sizing distributions sit further from PHH's. `piKL` closes most of that gap (sizing JSD `0.10834 → 0.01824`) but not all of it.

## 2. The `tau` frontier (v2)

| `tau` | NLL | Top-1 | Sizing JSD | HU LBR (600 deals) | 6M LBR (300 deals) | HU vs Easy | HU vs Med | HU vs Hard (v2) | HU vs Shover | 6M vs Easy | 6M vs Hard (v2) | 6M vs Shover |
| ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| `0.00` | 1.8147 | 77.11% | 0.10834 | +61.9 | −25.1 | +89.2 | +40.7 | +49.4 | +50.0 | +71.0 | −4.5 | +232.3 |
| `0.15` | 0.8454 | 79.31% | 0.05235 | −18.5 | −27.1 | +86.0 | +53.6 | +62.4 | +42.5 | +83.2 | +1.2 | +397.2 |
| `0.30` | 0.7425 | 80.60% | 0.03016 | +49.7 | +17.6 | +70.7 | +51.6 | +63.0 | +31.6 | +82.6 | −5.4 | +455.9 |
| **`0.50`** | **0.6613** | **81.73%** | **0.01824** | **+53.2** | **+33.6** | **+49.7** | **+42.9** | **+39.7** | **+14.7** | **+93.1** | **−3.4** | **+364.5** |
| `0.75` | 0.5982 | 82.23% | 0.01214 | +31.8 | +9.8 | +63.7 | +52.6 | +15.4 | +4.2 | +87.4 | −9.5 | +423.8 |
| `1.20` | 0.5324 | 82.72% | 0.00781 | −6.4 | −28.6 | +95.8 | +52.5 | +10.5 | +19.4 | +88.7 | −8.3 | +458.8 |
| `2.50` | 0.4595 | 83.69% | 0.00434 | +77.3 | −19.2 | +82.1 | +60.8 | +1.1 | −7.3 | +87.5 | +8.0 | +480.8 |
| `inf` | 0.4308 | 84.40% | 0.00157 | +158.5 | +31.3 | +24.9 | +34.7 | +25.6 | −52.1 | +52.5 | +6.0 | +630.9 |

- **`tau = 0.50` stays the operating point.** Static heads-up Shover EV falls to `+4.2` at `0.75` and turns negative at `2.50` and `inf`, as on v1, and `0.50` keeps most of the human-likeness gain.
- **LBR at these sizes cannot rank `tau` values or bundles.** At `tau = 0.50` heads-up LBR is `+53.2` (`−47.5 to +153.8`) on v2 against `+144.3` (`+44.4 to +244.2`) on v1, and 6-max LBR `+33.6` (`−39.9 to +107.1`) against `−11.2` (`−90.4 to +67.9`). The heads-up point estimate falls by 91 bb/100 with overlapping intervals; a few thousand LBR deals are needed before any claim.
- Against its own blueprint, heads-up Lifelike scores `+39.7` on v2 (`+13.1` on v1); 6-max scores `−3.4` (`+8.8`). These are 1,000- and 500-deal cells with intervals of about ±50 and ±30.

## 3. Operating-point matrix (`tau = 0.50`, static, bb/100)

Heads-up 1,500 deals (3,000 hands) and 6-max 600 deals (3,600 hands) per cell; full 95% intervals are in the JSON. Each cell reads **v1 control → v2**.

| Format | Stack | vs Easy | vs Medium | vs Hard (own blueprint) | vs Calling Station | vs Shover |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| HU | 40 bb | +46.8 → +41.2 | +31.8 → +22.2 | −0.7 → −5.9 | +148.5 → +139.2 | −18.1 → −24.8 |
| HU | 100 bb | +63.5 → **+96.3** (`+5.6 to +187.1`) | +66.0 → +42.7 | −15.3 → −10.4 | +215.5 → +168.4 | +82.7 → +99.9 |
| HU | 200 bb | +93.5 → +2.1 (`−96.8 to +101.0`) | +78.1 → +62.5 | +29.0 → −9.3 | +181.7 → +135.0 | +349.2 → +190.2 |
| 6-max | 40 bb | +64.3 → +36.9 | +17.4 → +20.1 | +5.0 → +1.3 | +359.8 → +345.2 | +176.5 → +222.8 |
| 6-max | 100 bb | +85.2 → +81.2 | +37.0 → +4.8 | −6.1 → +12.1 | +411.8 → +491.9 | +227.4 → +284.4 |
| 6-max | 200 bb | +143.0 → +116.4 | +48.8 → +30.4 | +14.6 → +24.9 | +1471.8 → +1199.5 | +900.0 → +1286.1 |
| 9-max | all | unchanged (v1 nine-seat model in both) | | | | |

On v2, Lifelike still beats Easy, Calling Station and Shover at 100 and 200 bb, and plays its own blueprint to a draw at every depth (every interval holds 0). No cell moves by more than its 95% interval; the heads-up 200 bb Easy cell (`+93.5 → +2.1`) is the largest drop and is the one to re-measure with more deals once v2 is promoted.

## 4. `bet-audit` and the 6-max cardroom table (`tau = 0.50`)

| Check | Target | v1 control | v2 |
| --- | --- | --- | --- |
| Open-shove% HU / 6-max / 9-max at 100 and 200 bb | `< 0.1%` | 0.00% everywhere | 0.00% everywhere |
| 100 bb shove calls `KK` / `32o` / `96s` | `≥ 90%` / `0%` / `0%` | 100% / 0% / 0% | 100% / 0% / 0% |
| 100 bb shove calls `AA / QQ / JJ / TT / AKs / AKo` | | 100 / 100 / 100 / 99.7 / 100 / 99.8% | 100 / 100 / 100 / 99.7 / 98.5 / 99.8% |
| 100 bb shove calls `AQs` | | 99.9% | **9.7%** |
| Non-all-in postflop re-raises HU / 6-max / 9-max | `> 0%` | 7.7 / 4.9 / 4.6% | 7.0 / 4.7 / 4.6% |
| Opens by 0 / 1 / 2+ limpers | `+1 BB` a limper | 2.52 / 4.18 / 6.04 BB | 2.55 / 4.38 / 6.78 BB |
| 3-bets IP / OOP, non-all-in share | non-all-in dominant, OOP > IP | 3.15× / 4.22×, 98.6% | 3.10× / 4.24×, 99.5% |
| Aces-full river fold (`#43546`) | 0 | 0.0000 | 0.0000 |

Every check passes on both. The one notable change is `AQs` facing a 100 bb open-shove, which the v2 heads-up blueprint mostly folds (`9.7%` calls).

6-max cardroom table (six personas, 2,500 hands, 15,000 seat-hands) against real 100 bb 6-max cash games (`PHH`, 1.89M seat-hands):

| Stat | Humans | v1 control | v2 |
| --- | ---: | ---: | ---: |
| VPIP | 27.3% | 26.5% | 25.2% |
| PFR | 16.0% | 15.8% | **16.0%** |
| Limp | 5.6% | 4.3% | 3.5% |
| 3-Bet | 6.3% | 6.2% | 7.0% |
| 4-Bet | 6.8% | 6.6% | 6.2% |
| C-Bet | 65.5% | 34.6% | **39.9%** |
| Check-raise | 9.5% | 7.8% | 6.2% |
| WTSD | 30.1% | 32.9% | **31.7%** |
| W$SD | 50.8% | 50.0% | 49.9% |
| AF | 2.30 | 2.39 | 2.42 |
| Macro 6-stat JSD | | 0.01269 | **0.00801** (−37%) |

As the v1 report expected, the v2 6-max blueprint raises the table's C-bet rate (`34.6% → 39.9%`, still well short of humans' 65.5%) and brings the macro profile closer to humans overall.

Personas on v2 (`tau = 0.50`) stay distinct: LAG Action has the highest PFR (18.8%) and 3-bet (8.9%), Gritty Hero-Caller the highest WTSD (37.3%) and lowest AF (1.96), Tight-Passive the lowest VPIP (22.2%), PFR (12.7%) and C-bet (28.4%), Loose-Splashy the highest VPIP (27.3%) and limp (5.1%). Two signatures moved: TAG Regular now has the highest AF (3.20) and Tricky/Trap no longer the highest C-bet (44.2% against TAG's 44.6%). All six still beat Easy, Calling Station and Shover heads-up with 0.00% open-shoves.

## 5. Session reads and counter-exploitation safety (100 bb unless stated)

| Probe | v1 control | v2 |
| --- | --- | --- |
| Repeated shover 40 bb: adaptive / static / Hard | +142.9 / +80.9 / +133.7 | +137.1 / +73.3 / +83.2 |
| Repeated shover 100 bb: adaptive / static / Hard | +305.3 / +211.4 / +241.5 | **+330.2** / +176.2 / +195.1 |
| Repeated shover 200 bb: adaptive / static / Hard | +672.5 / +561.3 / +732.1 | +400.4 / +330.9 / +291.9 |
| Gain from reads at 40 / 100 / 200 bb | +61.9 / +93.9 / +111.2 | +63.8 / **+154.0** / +69.5 |
| Call rate facing shoves, hands 1–2 → 3–5 → 6–50 | 5.8% → 11.7% → 12.3% | 1.7% → 11.7% → 10.4% |
| Trap-switcher phase 2 (`QQ+/AK` only): adaptive / static | +56.1 / +56.1 | +65.7 / +61.0 |
| Trap-switcher overall: adaptive / static / Hard | +109.3 / +88.4 / +116.0 | +52.2 (`−31.0 to +135.4`) / +81.0 / +55.1 |
| Relentless opener: 3-bet rate static → adaptive | 18.3% → 25.0% (+6.7 pp) | **21.9% → 20.7% (−1.2 pp)** |
| Tight nit: marginal fold rate static → adaptive | 55.6% → 55.6% | 44.4% → 44.4% |

- **Shover reads still work and still cost nothing when the shover turns tight:** adaptive gains `+154.0` at 100 bb, and against the trap-switcher's tight phase adaptive matches or beats static (`+65.7` against `+61.0`), so there is no counter-exploitation loss. The overall trap-switcher figure is lower than static (`+52.2` against `+81.0`) because of phase 1 (`+20.8` against `+127.9`, intervals of about ±270 over 450 deals); it is noise-dominated, not a measured loss.
- **Regression to fix: the relentless-opener read no longer widens 3-bets on `hu-m2`.** On v1 it lifted the 3-bet rate by 6.7 points; on v2 it lowers it by 1.2. The v2 blueprint already 3-bets this opener more often statically (21.9%), and the read's bounded adjustment does not move it further. This should be looked at in `pikl.rs`'s session-read shift before `Lifelike` is served over `hu-m2`.

## Conclusion

On the v2 bundles that exist, `RiverMind Lifelike` at `tau = 0.50` is at least as human-like by likelihood (NLL `0.6956 → 0.6613`, top-1 `81.73%`, 6-max macro JSD down 37%, C-bet up to 39.9%), passes every `bet-audit` check, and keeps its strength against Easy, Calling Station and Shover, with no cell moving by more than its interval. Against that: sizing and action JSD are worse (`0.0107 → 0.0182`, `0.0030 → 0.0039`) because the v2 blueprints use more sizes, and the relentless-opener read regressed. Nothing here changes what is served. Next: re-run on native `9max-s2` once it is exported (this binary takes it as `--nine`), raise LBR to a few thousand deals for the operating point alone, and fix the relentless-opener read before `Lifelike` moves onto any promoted v2 champion.
