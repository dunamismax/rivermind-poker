# Betting, raising, and shove-calling audit (P9.11, 2026-12-02)

Measured investigation of how RiverMind's bots raise, re-raise, shove, and call shoves across formats (2, 6, and 9 seats), levels (Easy, Medium, Hard, and heads-up river search), and stack depths (40, 100, 200, and 300 big blinds), in response to the [2026-12-02 playtest](../playtest-2026-12-02.md).

## Method and reproducibility

All measurements come from the Rust core's [`bet-audit`](../../crates/rivermind-core/src/bin/bet-audit.rs) binary against the promoted champion bundles in `artifacts/models/`:

- **2-seat Hard:** `hu-m1-s0-1024m` (LBR +126.52 bb/100; river search LBR +91.61 bb/100)
- **6-seat Hard:** `6max-s1-s0-3600m` (LBR +77.14 bb/100)
- **9-seat Hard:** `9max-o1-e50-s0` on `6max-s1-s0-3600m` (LBR +56.53 bb/100, waived under D-30)
- **Easy:** `Heuristic` (`crates/rivermind-core/src/simple.rs`)
- **Medium:** `Mixed` (50% Hard / 50% Easy per hand)

Commands (from `crates/`):

```sh
target/release/bet-audit static
target/release/bet-audit q8
target/release/bet-audit measure --deals 2000 --search-deals 200 --seed 0
```

Each `measure` cell plays 2,000 deals at `seed = 0` (200 deals for heads-up river search). In `self` every seat plays the tested level; in `vs easy` / `vs calling` one seat plays the tested level against `k - 1` simple bots; in `vs shover` `k - 1` seats play the tested level against one `shover` (all-in whenever a bet or raise is legal, so it open-shoves every hand first in and re-shoves over any raise).

---

## 1. Raising, re-raising, and shoving

### Self-play (2,000 deals/cell, seed 0)

| Cell | Pre open | Pre open-shove | Pre limp | 3-bet (non-AI / AI) | 4-bet (non-AI / AI) | 5-bet AI | Post bet (size / AI) | Post raise (size / AI) | Post re-raise (size / AI) | Shoves (tree-only / strat-`a` / early) | Avg shove |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 2p Easy 40 bb | 11.2% | 0.0% | 0.0% | 2.2% / 0.0% | 0.0% / 20.0% | — | 25.0% / 0.0% | 0.0% / 0.0% | — / — | 1 (—) | 40 bb |
| 2p Easy 100 bb | 11.2% | 0.0% | 0.0% | 2.2% / 0.0% | 0.0% / 20.0% | — | 25.0% / 0.0% | 0.0% / 0.0% | — / — | 1 (—) | 100 bb |
| 2p Medium 40 bb | 28.6% | 0.2% | 18.8% | 10.1% / 0.7% | 7.0% / 7.0% | 0.0% | 38.3% / 1.6% | 6.8% / 1.8% | 7.1% / 3.6% | 62 | 29 bb |
| 2p Medium 100 bb | 30.6% | 0.0% | 17.0% | 10.0% / 0.0% | 2.7% / 2.7% | 0.0% | 39.1% / 0.5% | 4.7% / 1.6% | 7.9% / 7.9% | 26 | 79 bb |
| 2p Medium 200 bb | 30.6% | 0.0% | 17.0% | 10.0% / 0.0% | 2.7% / 2.7% | 0.0% | 39.1% / 0.5% | 4.7% / 1.6% | 7.9% / 7.9% | 26 | 179 bb |
| 2p Hard 40 bb | 42.3% | 1.0% | 31.8% | 13.9% / 0.9% | 5.8% / 11.6% | 40.0% | 36.4% / 1.8% | 7.4% / 2.5% | 4.8% / 4.0% | 187 (78 / 109 / 0) | 32 bb |
| 2p Hard 100 bb | 48.8% | 0.0% | 28.5% | 14.9% / 0.0% | 6.9% / 0.0% | 28.6% | 35.9% / 0.5% | 7.9% / 1.2% | 4.4% / 5.9% | 58 (33 / 25 / 0) | 82 bb |
| 2p Hard 200 bb | 48.8% | 0.0% | 28.5% | 14.9% / 0.0% | 6.9% / 0.0% | 28.6% | 35.9% / 0.5% | 7.9% / 1.2% | 4.4% / 5.9% | 58 (13 / 45 / 0) | 182 bb |
| 2p Search 100 bb (200d) | 47.3% | 0.0% | 28.3% | 18.9% / 0.0% | 0.0% / 0.0% | — | 33.8% / 0.9% | 6.0% / 1.3% | 0.0% / 0.0% | 6 (2 / 4 / 0) | 80 bb |
| 6p Easy 100 bb | 9.7% | 0.0% | 0.0% | 2.2% / 0.0% | 0.0% / 5.9% | — | 51.4% / 2.3% | 15.4% / 4.4% | 26.3% / 42.1% | 23 (—) | 84 bb |
| 6p Medium 100 bb | 13.6% | 0.1% | 6.9% | 4.7% / 0.1% | 5.0% / 1.3% | 4.5% | 33.3% / 0.8% | 5.8% / 1.2% | 4.2% / 6.9% | 57 | 82 bb |
| 6p Hard 40 bb | 13.7% | 0.5% | 14.6% | 6.4% / 0.5% | 5.8% / 5.0% | 35.7% | 26.8% / 1.7% | 5.1% / 2.8% | **0.0%** / 9.3% | 243 (120 / 123 / 0) | 34 bb |
| 6p Hard 100 bb | 15.8% | 0.2% | 12.9% | 6.7% / 0.1% | 7.4% / 1.0% | 10.6% | 27.4% / 0.7% | 5.3% / 1.6% | **0.0%** / 5.8% | 113 (45 / 68 / 0) | 88 bb |
| 6p Hard 200 bb | 15.8% | 0.2% | 12.9% | 6.7% / 0.1% | 7.4% / 1.0% | 10.6% | 27.4% / 0.7% | 5.3% / 1.6% | **0.0%** / 5.8% | 113 (25 / 88 / 0) | 188 bb |
| 9p Easy 100 bb | 7.7% | 0.0% | 0.0% | 1.7% / 0.0% | 0.0% / 7.3% | — | 55.8% / 1.8% | 12.7% / 3.2% | 31.0% / 44.8% | 39 (—) | 88 bb |
| 9p Medium 100 bb | 9.9% | 0.2% | 6.0% | 4.1% / 0.2% | 2.1% / 3.5% | 27.8% | 33.0% / 0.9% | 7.0% / 2.2% | 3.8% / 12.3% | 132 (early: 24) | 88 bb |
| 9p Hard 40 bb | 9.2% | 0.9% | 12.5% | 5.5% / 1.2% | 4.5% / 5.5% | 20.9% | 26.5% / 1.9% | 3.9% / 3.4% | **0.0%** / 17.0% | 393 (129 / 264 / **87**) | 36 bb |
| 9p Hard 100 bb | 10.3% | **0.8%** | 11.6% | 6.2% / **0.7%** | 3.7% / **2.1%** | 18.6% | 26.9% / 0.8% | 6.2% / 2.1% | **0.0%** / 8.4% | 257 (58 / 199 / **96**) | 95 bb |
| 9p Hard 200 bb | 10.3% | **0.8%** | 11.6% | 6.2% / **0.7%** | 3.7% / **2.1%** | 18.6% | 26.9% / 0.8% | 6.2% / 2.1% | **0.0%** / 8.4% | 257 (40 / 217 / **96**) | **195 bb** |
| 9p Hard 300 bb | 10.3% | **0.8%** | 11.6% | 6.2% / **0.7%** | 3.7% / **2.1%** | 18.6% | 26.9% / 0.8% | 6.2% / 2.1% | **0.0%** / 8.4% | 257 (26 / 231 / **96**) | **295 bb** |

### Against simple bots (100 bb, 2,000 deals/cell)

| Cell | bb/100 | Pre open / AI / limp | 3-bet / AI | 4-bet / AI | Post bet / AI | Post raise / AI | Post re-raise / AI | Shoves (onlyA / stratA / early) | Diagnostics (`off`/`low`/`re`/`lost`/`untr`) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| 2p Hard vs Easy | +84.8 | 51.7% / 0.0% / 41.9% | 14.3% / 0.0% | 9.1% / 0.0% | 45.4% / 0.5% | 5.2% / 1.5% | 0.0% / 33.3% | 10 (7 / 3 / 0) | 314 / 0 / 2 / 0 / 0 |
| 2p Hard vs Calling | +229.5 | 44.9% / 0.1% / 19.8% | — | — | 40.2% / 0.7% | — | — | 40 (7 / 33 / 0) | 0 / 0 / 0 / 0 / 0 |
| 6p Hard vs Easy | +20.1 | 21.5% / 0.1% / 16.3% | 6.7% / 0.0% | 4.0% / 0.0% | 28.8% / 0.8% | 6.2% / 2.5% | 0.0% / 7.1% | 12 (8 / 4 / 0) | 184 / 115 / 10 / 0 / 1 |
| 6p Hard vs Calling | +616.4 | 14.4% / **6.5%** / 8.0% | — | — | 22.7% / **27.5%** | — | — | 462 (64 / **398** / 0) | 0 / 0 / 0 / 0 / **199** |
| 9p Hard vs Easy | +15.8 | 15.2% / 0.7% / 13.1% | 7.7% / 0.0% | 2.8% / 2.8% | 37.6% / 0.6% | 5.4% / 1.6% | 0.0% / 20.0% | 17 (4 / 13 / 10) | 141 / 103 / 1 / 0 / 0 |
| 9p Hard vs Calling | +782.7 | 9.2% / 3.1% / 5.0% | — | — | 6.8% / 1.8% | — | — | 89 (27 / 62 / **52**) | 0 / 0 / 0 / **2578** / 0 |

### Where the "one raise then nuclear" shoves come from

1. **The trees (`abstraction.rs`).**
   - In `6max-s1` (used by 6-seat and 9-seat Hard), postflop `level 0` is `[3/4 pot]` and `level 1` is `[1× pot]`, while **`level 2` (re-raise / 3-bet) is empty — all-in only**. That makes **100% of postflop re-raises all-in** (`rr: 0.0%` vs `rrshv: 5.8%` at 6-max, `8.4%` at 9-max at 100 bb; `9.3%` and `17.0%` at 40 bb). Preflop has one size per level (`2.5×`, `3×`, `2.25×`) and all-in only from the 5-bet (and earlier at 40–50 bb when `ALL_IN_BEHIND` prunes the 4-bet). Tree-forced all-ins account for **56.9%** of 2-seat Hard shoves at 100 bb (33/58), **39.8%** of 6-seat Hard shoves (45/113), and **22.6%** of 9-seat Hard shoves (58/257).
   - **Ghost-all-in mapping on normal 4–4.5 bb raises:** Because `6max-s1` has only a single `2.5×` preflop open size before `100 bb` all-in, a human raise to 4.0–4.5 bb sits between `2.5×` (`a ≈ 0.43–0.75`) and `100 bb` (`b ≈ 28–49.5`), so pseudo-harmonic mapping maps a routine 4–4.5 bb raise straight to **100 bb all-in (`a`) ~30% of the time** (observed live in `#45064`), capping every later raise. `hu-m1` has `[2.5×, 4×]`, so 4 bb maps 100% to `r1` with 0% ghost all-in.
   - **Easy (`Heuristic`)** has **0.0% non-all-in 4-bets** at every format and depth (`simple.rs` line 261: on `raises >= 2`, `score >= 14` always shoves `max_to`).
2. **The trained strategy (`9max-o1-e50-s0` early table and `6max-s1` multi-limp nodes).**
   - At 100 bb self-play, the strategy voluntarily picks `"a"` even when a smaller bet/raise exists for **43.1%** of 2-seat Hard shoves (25/58), **60.2%** of 6-seat Hard shoves (68/113), and **77.4%** of 9-seat Hard shoves (199/257).
   - **`9max-o1-e50-s0`'s early table alone generates 37.4% (96/257) of all 9-seat Hard shoves at 100+ bb**: at 100 bb UTG (`row 33`) it open-shoves **2.3%** of all hands (including `JJ` 58% and `AQo` 47%) while **limping `AA` 100% and `KK` 100%** (never raising them); UTG+1 facing a limp shoves **7.4%**; UTG+2 facing two limps shoves **12.3%** (`AA` 54%, `97s` 37%). This happens because `nine-train` trained early seats against fixed `6max-s1-s0-3600m`, which over-folds to open shoves (BB folds 99.35% to a 100 bb UTG shove).
   - Against passive multiway callers (`6p Hard vs Calling`), `6max-s1` open-shoves **6.5%** preflop and shoves **27.5%** of postflop bets (`398/462` voluntarily choosing `"a"`), plus hits 199 `untrained_node` fallbacks.
3. **Deeper stacks (>100 bb) played on the 100 bb tree.**
   - `depth_class` has only `[50, 100]`, so 200 bb and 300 bb tables execute the **exact same 100 bb decision sequence** (identical shove counts: 58 at 2p, 113 at 6p, 257 at 9p) — turning every `"a"` token into an **182–295 bb overbet shove** (and 320–373 bb live in `#44603`, `#45064`, `#45079`).

---

## 2. Calling and folding to shoves (`shover` probe and static strategies)

### Static open-shove call frequencies

- **Easy (`Heuristic`):** calls a single preflop shove (`raises == 1`, `call_share > 0.15`) iff `chen_score >= 12` = **`AA, KK, QQ, JJ, AKs` (28/1,326 = 2.11%)**. Never calls `TT`, `99–22`, `AKo`, or `AQs`.
- **Heads-up Hard (`hu-m1-s0-1024m`, LBR +126.52; river search LBR +91.61):**
  - 50 bb BB vs BTN open-shove (`node 5471`): **15.04%** (`AA–77: 100%`, `AKo/AQo/KQs: 100%`, `AKs: 59%`, `96s: 100%`, `32o: 0%`).
  - 100 bb BB vs BTN open-shove (`node 11707`): **10.61%** (`AA–99: 100%`, `AKs/AKo/AQs: 100%`, `AQo: 90%`, `77: 5%`, `96s: 11%`).
- **Six-max Hard (`6max-s1-s0-3600m`, LBR +77.14):**
  - 50 bb: UTG shove -> HJ **4.66%** (`AA–TT/AK/AQs: 100%`); UTG shove -> BB **2.52%** (`AA–QQ/AKo: 100%`, `JJ: 2%`, `AKs: 17%`); BTN shove -> BB **8.57%** (`AA–99/AK/AQs: 100%`).
  - 100 bb: UTG shove -> HJ (`node 654566`) **2.27%** (`AA: 100%`, **`KK: 45%`**, `QQ: 33%`, `AKs: 31%`, `AKo: 17%`); **UTG shove -> BB (`node 654570`) 0.65%** (`AA: 100%`, **`KK: 17%`**, `QQ: 7%`, `JJ: 2%`, `AK: 1%`); BTN shove -> BB **5.69%**.
  - **Under-trained multi-limp-then-shove nodes:** 3 limps + SB shove -> BB calls **25.40%** at 50 bb (`node 174591`, `96s: 80%`) and **21.72%** at 100 bb (`node 309308`, **`96s: 46%`, `32o: 35%`**, while `JJ: 2%`).
- **Nine-seat Hard (`9max-o1-e50-s0`, LBR +56.53):** early seat facing a UTG open-shove (`pos 1, ctx "a"`) calls **14.4%** at 50 bb and **13.9%** at 100 bb (`AA/KK/JJ/AQo: 96–100%`).

### Against `shover` (2,000 deals/cell, seed 0; 1 `shover` vs `k - 1` bots)

| Cell | LBR (bb/100) | Bot bb/100 vs `shover` | Open-shove call rate | AA | KK | QQ | JJ | TT | 66–99 | 22–55 | AK | AQ–AJ | Other s / o |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 2p Easy 40 bb | — | **−66.0** | 2.0% | 100% | 100% | 100% | 100% | 0% | 0% | 0% | 30% | 0% | 0% / 0% |
| 2p Easy 100 bb | — | **−39.0** | 2.0% | 100% | 100% | 100% | 100% | 0% | 0% | 0% | 30% | 0% | 0% / 0% |
| 2p Easy 200 bb | — | +6.0 | 2.0% | 100% | 100% | 100% | 100% | 0% | 0% | 0% | 30% | 0% | 0% / 0% |
| 2p Medium 40 bb | — | **−8.1** | 9.2% | 100% | 100% | 100% | 100% | 75% | 71% | 17% | 70% | 53% | 10% / 1% |
| 2p Medium 100 bb | — | +71.3 | 5.4% | 100% | 100% | 100% | 100% | 71% | 52% | 0% | 60% | 29% | 3% / 1% |
| 2p Hard 40 bb | — | **−6.3** | 12.4% | 100% | 100% | 100% | 100% | 100% | 100% | 33% | 75% | 95% | 12% / 1% |
| 2p Hard 100 bb | +126.52 | +95.0 | 8.2% | 100% | 100% | 100% | 100% | 100% | 69% | 4% | 100% | 78% | 4% / 2% |
| 2p Hard 200 bb | — | +320.0 | 8.2% | 100% | 100% | 100% | 100% | 100% | 69% | 4% | 100% | 78% | 4% / 2% |
| 6p Easy 100 bb | — | +77.0 | 2.1% | 100% | 100% | 100% | 100% | 0% | 0% | 0% | 32% | 0% | 0% / 0% |
| 6p Medium 100 bb | — | +68.1 | 2.5% | 100% | 96% | 58% | 70% | 21% | 4% | 1% | 41% | 0% | 1% / 0% |
| 6p Hard 40 bb | — | +23.8 | 5.5% | 94% | 100% | 93% | 56% | 43% | 15% | 3% | 82% | 17% | 4% / 0% |
| 6p Hard 100 bb | +77.14 | +61.7 | 3.0% | 100% | **79%** | **43%** | **50%** | 31% | 8% | 4% | **26%** | 4% | 2% / 0% |
| 6p Hard 200 bb | — | +166.2 | 3.0% | 100% | 79% | 43% | 50% | 31% | 8% | 4% | 26% | 4% | 2% / 0% |
| 9p Easy 100 bb | — | +61.7 | 1.8% | 100% | 100% | 100% | 100% | 0% | 0% | 0% | 16% | 0% | 0% / 0% |
| 9p Medium 100 bb | — | +61.3 | 3.5% | 100% | 89% | 71% | 71% | 20% | 5% | 2% | 15% | 5% | 2% / 1% |
| 9p Hard 40 bb | — | +32.2 | 9.1% | 100% | 97% | 95% | 90% | 56% | 18% | 14% | 90% | 16% | 7% / 3% |
| 9p Hard 100 bb | +56.53 | +64.3 | 6.2% | 100% | **84%** | **42%** | **52%** | 21% | 16% | 8% | **24%** | 12% | **5% / 3%** |
| 9p Hard 200 bb | — | +155.2 | 6.2% | 100% | 84% | 42% | 52% | 21% | 16% | 8% | 24% | 12% | 5% / 3% |
| 6p Hard 150 bb vs 35 bb `shover` (before fix) | — | **−7.8** | 2.9% | 100% | 85% | 41% | 52% | 31% | 11% | 3% | 25% | 2% | 2% / 0% |
| 6p Hard 150 bb vs 35 bb `shover` (after `depth_index` fix) | — | **−5.9** | 3.2% | 100% | 88% | **56%** | 52% | 31% | 12% | 4% | 29% | 4% | 2% / 0% |
| 9p Hard 150 bb vs 35 bb `shover` (before fix) | — | **+0.5** | 6.5% | 100% | 79% | 60% | 52% | 36% | 16% | 8% | 25% | 12% | 5% / 2% |
| 9p Hard 150 bb vs 35 bb `shover` (after `depth_index` fix) | — | **+1.9** | 6.6% | 100% | 79% | 60% | 52% | 38% | 16% | 8% | **31%** | 12% | 6% / 2% |

Two things stand out:

1. **Easy and Medium lose to a blind shover heads-up** (Easy −66.0 bb/100 at 40 bb and −39.0 at 100 bb; Medium −8.1 at 40 bb) because Easy folds 97.9% of hands to any open shove.
2. **Unequal-stack short-shove bug fixed in `MultiwayPolicy::depth_index`:** `depth_index` previously computed `max(other starting stacks)` across *all* dealt-in seats including already-folded seats (unlike `RealTable::spr()`, which already excluded folded seats). When deep stacks folded and a 164 bb BB faced a 38 bb shove heads-up (`#45658`), BB used the 100 bb tree (folding `KK` 82.7%) instead of the 50 bb tree (calling `KK` 100%). Excluding `!view.folded[s]` keeps every equal-stack published evaluation byte-identical while improving 150 bb Hard against a 35 bb shover by +1.9 bb/100 per seat at 6-max (+9.5 bb/100 against the shover) and +1.4 bb/100 per seat at 9-max (+11.2 bb/100 against the shover). Earlier seats facing a short-stack shove with deep stacks still behind remain in the 100 bb tree where `map_raise` maps `record.all_in` directly to 100 bb `"a"`; multiway search (P9.5) and better-converged multiway open-shove responses (P9.4) own that remaining gap.

---

## 3. The Q8 / Q-8-8-A-K hand under heads-up search (`bet-audit q8`)

Board `Qd 8c 8d As Kd`, Villain (BB) holding `Qs8h`, 100/200, 100 bb stacks.

- **Scenario A (exact `#43546` postflop line played heads-up):** BTN limps, BB checks; flop BB checks, BTN bets 450, BB check-raises 2,400, BTN calls; turn `As` BB leads 9,850, BTN calls; river `Kd` BB shoves remaining 7,550 into 32,450.
- **Scenario B (playtester's described line):** BTN opens 500, BB calls; flop check / bet 750 / check-raise 2,250 / call; turn `As` check / bet 3,500 / check-raise 8,500 / call; river `Kd` BB shoves 8,750 into 31,250.

| BTN holding | Scenario A: `hu-m1` blueprint | Scenario A: HU river search | Scenario A: HU turn+river search | Scenario B: `hu-m1` blueprint | Scenario B: HU river search | Scenario B: HU turn+river search |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `AdAc` (Aces full — actual `#43546` hand) | c:100% | **c:100%** | **c:100%** | c:100% | **c:100%** | **c:100%** |
| `Td9d` (flush) | c:100% | c:100% | c:100% | c:100% | c:100% | c:100% |
| `JcTc` (broadway straight) | c:92% | c:100% | c:100% | c:100% | c:100% | c:100% |
| `8s7s` (trip eights) | c:36% | c:29% | c:77% | c:38% | c:100% | c:100% |
| `AcKc` (two pair A-K) | **c:39%** | **f:100%** | **f:100%** | **c:65%** | **f:100%** | **f:100%** |
| `AhQc` (two pair A-Q) | c:2% | **f:100%** | **f:100%** | **c:26%** | **f:100%** | **f:100%** |
| `Ah5c` (two pair A-8) | **c:20%** | **f:100%** | **f:100%** | **c:13%** | **f:100%** | **f:100%** |
| `JhJc` (two pair J-8) | **c:31%** | **f:100%** | **f:100%** | c:3% | **f:100%** | **f:100%** |
| `QhTc` / `KhTc` (two pair Q-8 / K-8) | c:9% / 6% | **f:100%** | **f:100%** | c:2% / 4% | **f:100%** | **f:100%** |
| `Ah5s` / `Kh9s` (one pair on board) | c:20% / 15% | **f:100%** | **f:100%** | c:13% / 7% | **f:100%** | **f:100%** |
| `7s6s` (air) | f:100% | f:100% | f:100% | f:99% | f:100% | f:100% |

Heads-up real-time search (both river-only and turn+river) solves both failures cleanly: it never folds Aces full of eights (`c:100%`, unlike `9max-o1-e50-s0`'s under-trained river re-entry `node 231280` where bucket 199 had `(128, 128)`), and it folds **100% of every two-pair hand** against heavy check-raise aggression and a river shove on the paired board (where `hu-m1` blueprint called up to 65% with `AcKc` and 26–31% with `AhQc` / `JhJc`).
