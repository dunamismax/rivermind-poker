# PHH Human Corpus Macro Profiles & Behavioral Prior (`pi_human`) Evaluation (`P10.1`)

Published evaluation for **P10.1** (Phase 10, D-35): pure-Rust ingestion of the openly licensed University of Toronto **Poker Hand Histories (PHH)** dataset, deterministic human macro reference profiles across 2–9 seats and 40–200 bb, real-player style archetype clustering, and held-out validation of the compact behavioral prior `pi_human(a | s)` against pure CFR blueprints (`6max-s1-s0-3600m`) and `RiverMind Easy` (`Heuristic`).

## Provenance & Data Policy (Q-18, D-7, D-32)

- **Zero site hand histories used (Q-18):** All training and evaluation data comes strictly from openly licensed public datasets; no RiverMind Poker player hands or GTO Wizard benchmark hands were touched.
- **Source corpus (CC-BY-4.0 / MIT, see [`licenses/PHH-dataset.txt`](../../licenses/PHH-dataset.txt)):**
  - Zenodo archive `doi:10.5281/zenodo.13997158` (`poker-hand-histories.zip`, MD5 `0918a30f97bda0129897b7e0f1ec895a`, CC-BY-4.0): 21,605,687 online NLH cash-game hands from HandHQ (25NL–1000NL across Absolute Poker, Full Tilt Poker, iPoker, Ongame, PokerStars, and PartyPoker). This run ingested a deterministic site/stake-stratified sample of 1,210 `.phhs` files (**971,160 replayed NLH hands** across **36,441 unique anonymized players**).
  - `uoftcprg/phh-dataset` full-information NLH hands: all **10,000** Pluribus-vs-pro 6-max hands (strictly excluding `"Pluribus"` itself so only the 13 human professionals remain) plus **11** NLH hands from the 2023 WSOP Event #43 final table (**10,012 replayed hands**, **76,284 dealt-card human decisions** across **21 players**).
- **Pure Rust offline pipeline (D-32):** Implemented in `crates/rivermind-core/src/phh.rs`, `crates/rivermind-core/src/human_prior.rs`, and `crates/rivermind-core/src/bin/human-prior.rs` using `toml` (zero Python).
- **Compact, privacy-preserving artifact:** `artifacts/human-data/prior-v1/pi-human-v1.json` (131 KB, SHA-256 `f544a0cd18b2cc1c080c6718b345201f6da313397d7fd3ee705b7e790f78d938`) stores only learned MLP/residual weights (`96 -> 64 -> 7`), per-archetype shifts, and aggregate cluster centroids — never individual hands or player IDs.

## Reproduction

```sh
cd crates && cargo build --release --bin human-prior && cd ..
nice -n 19 crates/target/release/human-prior train \
  --full-info artifacts/human-data/phh-github/data \
  --macro-pool artifacts/human-data/handhq-sample/data/handhq \
  --out artifacts/human-data/prior-v1 \
  --max-pool-hands 2000000 \
  --max-pool-examples 150000 \
  --max-pool-test 40000 \
  --min-player-hands 50 \
  --epochs 28 \
  --arch-epochs 14 \
  --threads 3 \
  --six-bundle artifacts/models/6max-s1-s0-3600m/bundle
```

Deterministic split rule: players are partitioned 80% train / 20% held-out test via `SHA-256("rivermind-p10-split-v1:" || player_id) mod 100 < 20`, ensuring strictly **disjoint players and hands** between training and evaluation. On the full-info split, the 5 held-out players are `Budd`, `James Obst`, `Kristopher Tong`, `MrPink`, and `MrWhite` (`19,619` decisions). To avoid showdown selection bias, HandHQ hole cards revealed at showdown (`sm`) are scrubbed before public-pool training; full-information card-conditioned decisions (`has_cards = 1`) come exclusively from unbiased dealt-card hands (`CardSource::Dealt`).

---

## 1. Human Macro Reference Profiles (981,172 Replayed NLH Hands / 4,907,657 Seat-Hands)

| Slice | Seat-Hands | VPIP% | PFR% | Limp% | 3-Bet% | 4-Bet% | C-Bet% | XR% | WTSD% | W\$SD% | AF | Open-Shove% |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **overall** | 4,907,657 | 27.7% | 15.9% | 6.0% | 6.1% | 6.6% | 65.6% | 9.4% | 29.3% | 49.8% | 2.31 | 0.15% |
| **hu** | 355,514 | 52.2% | 35.9% | 4.8% | 14.8% | 7.9% | 63.8% | 12.4% | 30.6% | 49.0% | 2.49 | 0.18% |
| `hu_40bb` | 114,330 | 51.4% | 32.2% | 7.8% | 13.6% | 9.4% | 62.7% | 11.5% | 31.7% | 49.5% | 2.60 | 0.53% |
| `hu_100bb` | 173,918 | 52.5% | 37.4% | 3.5% | 15.1% | 7.4% | 64.5% | 12.9% | 29.9% | 48.2% | 2.44 | 0.01% |
| `hu_200bb` | 67,266 | 52.8% | 38.2% | 3.1% | 15.6% | 7.5% | 63.9% | 12.8% | 30.3% | 50.2% | 2.39 | 0.00% |
| **6max** | 3,487,826 | 27.3% | 16.0% | 5.3% | 6.1% | 6.7% | 65.5% | 9.6% | 29.5% | 50.4% | 2.32 | 0.15% |
| `6max_40bb` | 182,963 | 30.4% | 16.5% | 7.6% | 7.0% | 9.4% | 66.0% | 10.9% | 35.2% | 46.5% | 2.23 | 0.58% |
| `6max_100bb` | 1,891,784 | 27.3% | 16.0% | 5.6% | 6.3% | 6.8% | 65.5% | 9.5% | 30.1% | 50.8% | 2.30 | 0.18% |
| `6max_200bb` | 1,413,079 | 26.9% | 16.0% | 4.7% | 5.9% | 6.3% | 65.6% | 9.6% | 27.7% | 50.5% | 2.35 | 0.07% |
| **9max** | 1,064,317 | 20.8% | 8.9% | 8.4% | 3.3% | 5.2% | 67.9% | 6.8% | 27.7% | 48.5% | 2.18 | 0.13% |
| `9max_40bb` | 18,235 | 21.5% | 8.8% | 9.6% | 4.0% | 6.2% | 74.1% | 5.8% | 33.6% | 48.6% | 2.00 | 0.36% |
| `9max_100bb` | 680,140 | 20.5% | 9.1% | 8.1% | 3.5% | 5.5% | 68.6% | 7.1% | 28.7% | 48.4% | 2.17 | 0.16% |
| `9max_200bb` | 365,942 | 21.5% | 8.7% | 8.9% | 3.0% | 4.7% | 66.6% | 6.4% | 25.5% | 48.6% | 2.21 | 0.06% |

### Human Sizing Habits (Direct Evidence for `P9.13`, `P10.2`, `P10.3`)

| Slice | Open (0 limpers) | Iso-Raise (1 limper) | Iso-Raise (2+ limpers) | 3-Bet Mult (IP) | 3-Bet Mult (OOP) |
| --- | ---: | ---: | ---: | ---: | ---: |
| **overall** | 3.06× BB | 4.11× BB | 4.97× BB | 3.25× | 3.41× |
| **hu** | 2.90× BB | 2.89× BB | — | 2.61× | 3.20× |
| **6max** | 3.10× BB | 4.13× BB (+1.03 BB) | 4.98× BB (+1.88 BB) | 3.26× | 3.49× |
| **9max** | 3.11× BB | 4.06× BB (+0.95 BB) | 4.97× BB (+1.86 BB) | 3.21× | 3.28× |

- **6-max preflop open distribution:** `<=2.25bb` 14.1%, `2.25–2.75bb` 5.5%, `2.75–3.25bb` **40.4%**, `3.25–3.75bb` **17.2%**, `3.75–4.5bb` **16.5%**, `4.5–6.0bb` 4.8%, `>6.0bb` 0.5%, `all-in` 1.1%.
- **6-max preflop 3-bet multiplier distribution:** `<=2.5x` 10.4%, `2.5–3.25x` **20.9%**, `3.25–4.0x` **42.5%**, `4.0–5.0x` 9.7%, `>5.0x` 2.8%, `all-in` 13.8%.
- **Postflop bet/raise pot-fraction histograms (`<=0.35x`, `0.35–0.55x`, `0.55–0.75x`, `0.75–1.05x`, `1.05–1.50x`, `>1.50x`, `all-in`):**
  - **HU:** 8.8% / 20.2% / 31.2% / 29.5% / 4.9% / 2.4% / 3.1%
  - **6-max:** 11.0% / 20.6% / 31.7% / 24.9% / 4.4% / 1.9% / 5.6%
  - **9-max:** 16.5% / 24.8% / 24.5% / 22.6% / 4.1% / 1.8% / 5.7%

These numbers confirm the 2026-12-02/03 playtest findings quantitatively: real human cash-game players add **~1.0 BB per limper** when isolating, size OOP 3-bets larger than IP 3-bets, open-shove **<0.2%** of hands at 100+ bb, and concentrate postflop bets between **0.35× and 1.05× pot**.

---

## 2. Human Style Archetypes (Clustered from 11,987 Training-Split Players, `>= 50` Hands Each)

| Archetype | Players | Pool Share | VPIP% | PFR% | Limp% | 3-Bet% | C-Bet% | WTSD% | AF |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **TAG Regular** | 1,575 | 13.1% | 23.6% | 14.2% | 5.3% | 5.2% | 72.3% | 23.0% | 5.06 |
| **LAG Action** | 1,222 | 10.2% | 53.0% | 35.9% | 6.0% | 15.7% | 63.0% | 31.1% | 2.76 |
| **Tricky/Trap** | 2,559 | 21.3% | 26.0% | 15.6% | 4.7% | 5.3% | 81.8% | 28.1% | 2.42 |
| **Gritty Hero-Caller** | 2,033 | 17.0% | 28.2% | 14.9% | 6.1% | 5.8% | 49.9% | 41.5% | 1.69 |
| **Tight-Passive** | 2,652 | 22.1% | 21.1% | 8.8% | 7.4% | 2.4% | 52.3% | 23.2% | 1.79 |
| **Loose-Splashy** | 1,946 | 16.2% | 47.3% | 9.1% | 26.9% | 2.9% | 60.9% | 30.0% | 1.89 |

### Archetype-Conditioned Predicted Action Mix on Identical Held-Out Spots (5,000 Full-Info Decisions)

| Archetype | Fold | Check/Call | Bet Small | Bet Med | Bet Large | Overbet | All-In | Total Agg |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **Tight-Passive** | 55.2% | 28.5% | 8.5% | 3.2% | 3.5% | 0.7% | 0.4% | 16.3% |
| **Gritty Hero-Caller** | 53.5% | 26.7% | 10.8% | 4.4% | 3.4% | 0.8% | 0.4% | 19.8% |
| **TAG Regular** | 53.5% | 24.5% | 12.4% | 4.4% | 3.7% | 1.1% | 0.5% | 22.0% |
| **Tricky/Trap** | 52.3% | 25.9% | 12.9% | 3.9% | 3.1% | 1.4% | 0.5% | 21.8% |
| **LAG Action** | 49.7% | 26.4% | 13.9% | 4.7% | 3.7% | 1.1% | 0.5% | 23.9% |
| **Loose-Splashy** | 48.4% | 29.6% | 14.3% | 3.4% | 2.8% | 1.1% | 0.4% | 22.1% |

---

## 3. Held-Out Validation (Strictly Disjoint Players & Hands)

### A. Held-Out Full-Information Human Decisions (`N = 19,619`, 5 Unseen Pros)

| Model | Mean NLL (nats) | Perplexity | Top-1 Acc (7-cls) | Coarse 3-Cls Acc | Preflop NLL | Action JSD | Sizing JSD |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **`pi_human` (base)** | **0.4248** | **1.529** | **84.63%** | **87.38%** | **0.2457** | **0.00032** | **0.00156** |
| **`pi_human` (archetype)** | 0.4261 | 1.531 | 84.58% | 86.82% | 0.2527 | 0.00080 | 0.00323 |
| `cfr_blueprint` (`6max-s1-s0-3600m`) | 1.0930 | 2.983 | 75.65% | 79.86% | 0.7679 | 0.01078 | 0.04891 |
| `rivermind_easy` (`Heuristic`) | 1.8716 | 6.499 | 67.87% | 71.85% | 1.3044 | 0.01806 | 0.05965 |
| `uniform_legal` | 1.9044 | 6.715 | 0.61% | 20.60% | 1.9427 | 0.19753 | 0.10759 |

- `pi_human` cuts held-out cross-entropy by **61.1%** relative to the `v1.0.0` 6-max CFR blueprint (`0.4248` vs `1.0930` nats), improves 7-class top-1 accuracy by **+8.98 percentage points** (`84.63%` vs `75.65%`), reduces overall action-distribution JS-divergence by **33.7×** (`0.00032` vs `0.01078`), and reduces bet-sizing JS-divergence by **31.4×** (`0.00156` vs `0.04891`).
- Note: on the homogeneous elite 6-max pro test set, the base prior slightly edges the archetype-conditioned prior (all 5 unseen Pluribus/WSOP pros sit near the elite TAG/LAG boundary), whereas on the diverse online cash-game player pool below, archetype conditioning yields a clear gain.

### B. Held-Out HandHQ Online Human Decisions (`N = 40,000`, Unseen Anonymized Players across HU / 6-max / 9-max)

| Model | Mean NLL (nats) | Perplexity | Top-1 Acc (7-cls) | Coarse 3-Cls Acc | Preflop NLL | Action JSD | Sizing JSD |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| **`pi_human` (archetype, public)** | **0.8100** | **2.248** | **72.66%** | **73.96%** | **0.7461** | **0.00020** | 0.00054 |
| `pi_human` (base, public) | 0.8335 | 2.301 | 72.26% | 73.58% | 0.7760 | 0.00051 | **0.00053** |
| `uniform_legal` (public) | 1.9025 | 6.703 | 1.12% | 18.91% | 1.9326 | 0.20301 | 0.09806 |

- On unseen diverse online cash-game players across 2–9 seats, archetype conditioning improves held-out log-likelihood by **0.0235 nats** (`0.8100` vs `0.8335`), raises top-1 accuracy (`72.66%` vs `72.26%`), and cuts macro action JS-divergence by **2.5×** (`0.00020` vs `0.00051`).
