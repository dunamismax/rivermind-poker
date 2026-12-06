# Betting audit and gate: native `9max-s2-s0-12000m` vs `9max-o1-e50-s0` (`P9.13`, D-39)

Under D-39 the native nine-seat blueprint `9max-s2-s0` (abstraction `9max-s2`, 50/100/200 bb, `c200-emd` card tables, no early table) trained on from its failed 6B gate ([the 6B audit](9max-s2-s0-6000m-audit.md)) to 12,000,000,000 iterations, finishing on 2026-12-05 at 23:50 (60,889 s since the start, `--workers 5`, `nice -n 19`, beside other sessions' runs). Its last checkpoint was verified (`blueprint info --verify`: `verified: true`), exported to `artifacts/models/9max-s2-s0-12000m/bundle` (`blueprint tree --abstraction 9max-s2 --against`: identical, 3 trees), and put to the same gate as at 6B: the same opponents, deals, seed and LBR, run from `crates/` at `d89e86c`.

**Result: inconclusive at the gate** (recorded by `blueprint promote`, 2026-12-06, which exited 1 and changed no champion). It beats RiverMind Easy and the calling station and passes the LBR rule, and it closed most of the 6B gap with the champion, but it does not beat the champion head to head. Under D-39 there is no override: the champion stays `9max-o1-e50-s0` until the owner decides.

## The gate (20,000 duplicate deals a matchup, seed 0, nine seats)

| Check (100 bb) | Checkpoint | Served bundle | 6B served | Outcome |
| --- | --- | --- | --- | --- |
| RiverMind Easy (`heuristic`) | `+57.70` (`+47.23 to +68.18`) | `+58.20` (`+47.73 to +68.67`) | `+52.02` | passed |
| Calling station | `+262.04` (`+211.80 to +312.28`) | `+262.77` (`+212.51 to +313.02`) | `+259.63` | passed |
| **Champion `9max-o1-e50-s0`** | **`−3.13` (`−10.22 to +3.96`)** | **`−2.92` (`−9.99 to +4.16`)** | `−9.47` (`−16.70 to −2.24`) | **inconclusive** |
| LBR-from-HU (100,000 deals, served) | | **`+47.37` (`+45.26 to +49.47`)** vs the champion's `+56.53` (`+54.31 to +58.76`) | `+45.35` (`+43.28 to +47.41`) | passed |

Other matchups (served): `heuristic_v1@100` `+14.34`, `shover@40/100/200` `+95.17`/`+263.03`/`+453.32`, Easy at 40/200 bb `+25.00`/`+76.43`, calling station at 40/200 bb `+78.11`/`+376.16`. Reports: [checkpoint](9max-s2-s0-12000m.md), [served](9max-s2-s0-12000m-served.md), [LBR](9max-s2-s0-12000m-lbr.md). The two evaluations took about 135 s each and the LBR 436 s, at 3 threads, `nice -n 19`.

**What 6B → 12B bought.** Head to head, `+6.55` bb/100 (served, `−9.47` → `−2.92`): from a significant loss to a draw. Against Easy, `+6.18`. The LBR did not move (`+45.35` → `+47.37`, intervals overlapping): both stay about 9 bb/100 less exploitable than the champion's `+56.53`.

**Where it still loses.** Against eight copies of the champion, by position (served): UTG `+52.05`, UTG+1 `+24.24`, UTG+2 `+4.58`, lojack `+23.96`, hijack `+5.27`, cutoff `+5.77`, button `+27.23`, small blind `−68.62`, **big blind `−100.72`**: at 6B UTG `+44.17`, button `+0.33`, small blind `−71.67`, big blind `−102.96`. The blinds lose as much as before; the gains came from every other seat. The champion's early table open-shoves about `2.3%` of UTG hands at 100 bb, and the native blueprint's big blind still answers those shoves badly: statically it calls a 100 bb UTG shove with `KK` 41% (6B: 64%) and a UTG+1 shove 71% (6B: 89%), and at 200 bb its big blind calls `KK` only 5–37% against shoves from UTG to the hijack. In self-play UTG shoves `0.017%` of hands at 100 bb, so those nodes stay rarely reached and under-trained however long it trains.

## `bet-audit` thresholds at nine seats

| Threshold (`P9.13`) | `9max-o1-e50-s0` (champion) | `9max-s2-s0-6000m` | `9max-s2-s0-12000m` | Status at 12B |
| --- | --- | --- | --- | --- |
| `<0.1%` 100 bb UTG open-shoves | `2.3%` static; `48/2000` live | `0.033%` static; `0/2000` live | **`0.017%` static (`0.005%` at 200 bb); `1/2000` live** | pass |
| `>=90%` `KK` call vs 100 bb open-shove | `84% (36/43)` live | `100% (33/33)` live; static `64%` UTG→BB | **`100% (33/33)` live**; static `41%` UTG→BB, `71%` UTG+1→BB | pass live, **partial static** |
| `>0%` non-all-in postflop re-raises | `0.0%` | `3.6%` / `5.1%` | **`5.4%` at 100 bb, `8.5%` at 200 bb** | pass |
| Limper-adjusted iso-raises `>` bare 2.5× | `2.50 / 2.50 / 2.50 bb` | `3.04 / 3.50 / 4.50 bb` | **`2.87 / 3.50 / 4.50 bb`** (0 / 1 / 2+ limpers, 100 bb) | pass |
| Non-all-in 3-bets dominate nuclear 3-bets (100+ bb) | `6.2%` vs `0.7%` | `3.8%` vs `0.4%`, `3.8%` vs `0.3%` | **`4.5%` vs `0.3%` at 100 bb, `4.7%` vs `0.1%` at 200 bb** | pass |
| `0%` top-bucket river folds (live) | `0/6` | `0/2`, `0/5` | **`0/3`, `0/1`** (small samples) | pass |
| Zero `32o`/`96s` 100+ bb open-shove calls | `96s 4% (1/26)`, `32o 0/63` | `96s 9% (2/22)`, `5% (1/22)`; `32o 0/54`, `0/52` | **`96s 5% (1/21)` at 100 bb, `0/20` at 200 bb; `32o 2% (1/58)`, `2% (1/55)`** | **fail** |

Live cells are 2,000 deals each, seed 0. Against the unequal `150 bb vs 35 bb shover` the blueprint alone scores `−10.2` (6B `+0.2`, champion `+1.9`), calling `4.9%` of open-shoves. Full output: `artifacts/logs/9max-s2-s0-12000m-bet-audit-static.txt` and `-measure.txt`.

## Serving parity

`pnpm bots:parity -- --multiway-bundle ../artifacts/models/9max-s2-s0-12000m/bundle --multiway-decisions 20000` passed (`parity: ok`): 20,007 nine-seat decisions over 4,198 hands with `largest_difference: 0`, so Rust and TypeScript play the bundle identically (`artifacts/logs/9max-s2-s0-12000m-parity.log`).

## Reproduce

```sh
crates/target/release/blueprint info artifacts/blueprints/9max-s2-s0 --verify
crates/target/release/blueprint export artifacts/blueprints/9max-s2-s0/checkpoints/012000000000 --out artifacts/models/9max-s2-s0-12000m/bundle
crates/target/release/blueprint tree --abstraction 9max-s2 --against artifacts/models/9max-s2-s0-12000m/bundle
# the checkpoint the same way, with artifacts/blueprints/9max-s2-s0/checkpoints/012000000000 and --name 9max-s2-s0-12000m
nice -n 19 crates/target/release/blueprint evaluate artifacts/models/9max-s2-s0-12000m/bundle --name 9max-s2-s0-12000m-served \
  --out docs/evaluations --deals 20000 --seed 0 --threads 3 --against heuristic@100 --against heuristic_v1@100 \
  --against calling_station@100 --against shover@100 --against shover@40 --against shover@200 \
  --against nine:artifacts/models/9max-o1-e50-s0/bundle@100 --against heuristic@40 --against heuristic@200 \
  --against calling_station@40 --against calling_station@200
nice -n 19 crates/target/release/blueprint lbr artifacts/models/9max-s2-s0-12000m/bundle --name 9max-s2-s0-12000m-lbr \
  --out docs/evaluations --deals 100000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1 --threads 3
crates/target/release/blueprint promote docs/evaluations/9max-s2-s0-12000m.json --served docs/evaluations/9max-s2-s0-12000m-served.json \
  --lbr docs/evaluations/9max-s2-s0-12000m-lbr.json
cd crates
target/release/bet-audit static --hu ../artifacts/models/hu-m2-s0-3500m/bundle --six ../artifacts/models/6max-s2-s0-6000m/bundle \
  --nine ../artifacts/models/9max-s2-s0-12000m/bundle
target/release/bet-audit measure --seats 9 --deals 2000 --seed 0 --search-deals 0 --hu ../artifacts/models/hu-m2-s0-3500m/bundle \
  --six ../artifacts/models/6max-s2-s0-6000m/bundle --nine ../artifacts/models/9max-s2-s0-12000m/bundle
cd ../web && pnpm bots:parity -- --multiway-bundle ../artifacts/models/9max-s2-s0-12000m/bundle --multiway-decisions 20000
```
