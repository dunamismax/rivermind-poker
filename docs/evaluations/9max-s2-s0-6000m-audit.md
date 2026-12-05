# Betting audit and gate: native `9max-s2-s0-6000m` vs `9max-o1-e50-s0` (`P9.13`)

The native nine-seat blueprint `9max-s2-s0` (abstraction `9max-s2`, 50/100/200 bb, `c200-emd` card tables, 742M slots, no early table) finished training at 6,000,000,000 iterations on 2026-12-05 (31,019 s). Its last checkpoint was verified (`blueprint info --verify`), exported to `artifacts/models/9max-s2-s0-6000m/bundle` (`strategy.u8` 743 MB, `trees.json` 104 MB; `blueprint tree --abstraction 9max-s2 --against` identical, 3 trees), and put to the promotion gate against the nine-seat champion `9max-o1-e50-s0` (the six-seat `6max-s1-s0-3600m` with a trained early table).

**Result: failed at the gate** (recorded by `blueprint promote`, 2026-12-05). It beats RiverMind Easy and the calling station and passes the LBR rule with a wide margin, but it **loses head to head** to the champion. The champion stays `9max-o1-e50-s0`.

## The gate (20,000 duplicate deals a matchup, seed 0, nine seats)

| Check (100 bb) | Checkpoint | Served bundle | Outcome |
| --- | --- | --- | --- |
| RiverMind Easy (`heuristic`) | `+51.58` (`+40.40 to +62.77`) | `+52.02` (`+40.84 to +63.21`) | passed |
| Calling station | `+258.73` (`+207.93 to +309.52`) | `+259.63` (`+208.84 to +310.43`) | passed |
| **Champion `9max-o1-e50-s0`** | **`−9.76` (`−16.99 to −2.53`)** | **`−9.47` (`−16.70 to −2.24`)** | **failed** |
| LBR-from-HU (100,000 deals, served) | | **`+45.35` (`+43.28 to +47.41`)** vs the champion's `+56.53` (`+54.31 to +58.76`) | passed |

Other matchups (served): `heuristic_v1@100` `+13.44`, `shover@40/100/200` `+95.77`/`+275.69`/`+479.31`, Easy at 40/200 bb `+21.61`/`+78.91`, calling station at 40/200 bb `+85.97`/`+402.79`. Reports: [checkpoint](9max-s2-s0-6000m.md), [served](9max-s2-s0-6000m-served.md), [LBR](9max-s2-s0-6000m-lbr.md). The evaluations took 225 s and 235 s, and the LBR 483 s, at 3 threads each, `nice -n 19`. They ran from `crates/` at `4d67ce7`; the reports say `dirty` because another session's uncommitted `web/` files were in the shared checkout.

**Where it loses.** Against eight copies of the champion, by position (served): UTG `+44.17`, UTG+1 `+22.64`, UTG+2 `+4.93`, lojack `+22.28`, hijack `−6.72`, cutoff `+1.81`, button `+0.33`, small blind `−71.67`, **big blind `−102.96`**. The early seats, where the champion's early table plays, are where the native blueprint wins; the blinds are where it loses. The champion's early table open-shoves often at 100 bb (`2.3%` of UTG hands, `JJ` 58%, `AQo` 47%), and the native blueprint's blinds answer those shoves badly: statically its big blind calls a 100 bb UTG shove with `KK` only 64% (UTG+1: 89%), and at 200 bb only 7–59% from most seats. In its own self-play UTG shoves `0.03%` of hands, so the nodes facing an early shove are rarely reached and are under-trained. Multiway search (`P9.14`) solves pre-flop all-in responses directly, which is the natural fix to measure next.

## `bet-audit` thresholds at nine seats

`bet-audit` now reads a native nine-seat bundle (`--nine <bundle>` without an `early.u8`), prints every seat's open-shove calls for a multiway bundle (`static`, sections 3b and 4), and adds UTG open-shoves, opens by limpers, river folds with the top bucket and the `96s`/`32o` counts to `measure` (`--seats 9`).

| Threshold (`P9.13`) | `9max-o1-e50-s0` (champion) | `9max-s2-s0-6000m` | Status |
| --- | --- | --- | --- |
| `<0.1%` 100 bb UTG open-shoves | `2.3%` static (early table, d=100 pos 0); `48/2000` live | **`0.033%` static (`0.012%` at 200 bb); `0/2000` live** | pass |
| `>=90%` `KK` call vs 100 bb open-shove | `84% (36/43)` live | **`100% (33/33)` live**; static `100%` in 14 of 16 spots, but `64%` UTG→BB and `89%` UTG+1→BB | pass live, **partial static** |
| `>0%` non-all-in postflop re-raises | `0.0%` at 100 bb | **`3.6%` at 100 bb, `5.1%` at 200 bb** | pass |
| Limper-adjusted iso-raises `>` bare 2.5× | `2.50 / 2.50 / 2.50 bb` (0 / 1 / 2+ limpers) | **`3.04 / 3.50 / 4.50 bb`** | pass |
| Non-all-in 3-bets dominate nuclear 3-bets (100+ bb) | `6.2%` vs `0.7%` | **`3.8%` vs `0.4%` at 100 bb, `3.8%` vs `0.3%` at 200 bb** | pass |
| `0%` top-bucket river folds (live) | `0/6` | **`0/2`, `0/5`** (small samples) | pass |
| Zero `32o`/`96s` 100+ bb open-shove calls | `96s 4% (1/26)`, `32o 0/63` | **`96s 9% (2/22)` at 100 bb, `5% (1/22)` at 200 bb**; `32o 0/54`, `0/52`; static `0%` at 100 bb, `96s 19%` UTG→UTG+1 at 200 bb | **fail** |

Live cells are 2,000 deals each, seed 0 (self-play, one Hard against eight Easy or calling stations, eight Hard against one `shover`). Against the unequal `150 bb vs 35 bb shover` the blueprint alone scores `+0.2` (champion `+1.9`), calling `5.3%` of open-shoves: the case `P9.14`'s search is for.

## Serving parity

`pnpm bots:parity -- --multiway-bundle ../artifacts/models/9max-s2-s0-6000m/bundle --multiway-decisions 20000` passed (exit 0): Rust and TypeScript play the native nine-seat bundle identically, Hard and Medium. The script now skips its old-style nine-seat step (an early table on a six-seat bundle) when the multiway bundle is itself nine-seat.

## Reproduce

```sh
crates/target/release/blueprint info artifacts/blueprints/9max-s2-s0 --verify
crates/target/release/blueprint export artifacts/blueprints/9max-s2-s0/checkpoints/006000000000 --out artifacts/models/9max-s2-s0-6000m/bundle
crates/target/release/blueprint tree --abstraction 9max-s2 --against artifacts/models/9max-s2-s0-6000m/bundle
# evaluate the checkpoint the same way, with --name 9max-s2-s0-6000m
nice -n 19 crates/target/release/blueprint evaluate artifacts/models/9max-s2-s0-6000m/bundle --name 9max-s2-s0-6000m-served \
  --out docs/evaluations --deals 20000 --seed 0 --threads 3 --against heuristic@100 --against heuristic_v1@100 \
  --against calling_station@100 --against shover@100 --against shover@40 --against shover@200 \
  --against nine:artifacts/models/9max-o1-e50-s0/bundle@100 --against heuristic@40 --against heuristic@200 \
  --against calling_station@40 --against calling_station@200
nice -n 19 crates/target/release/blueprint lbr artifacts/models/9max-s2-s0-6000m/bundle --name 9max-s2-s0-6000m-lbr \
  --out docs/evaluations --deals 100000 --seed 0 --stack 100 --samples 1000 --size 1/2 --size 1 --threads 3
crates/target/release/blueprint promote docs/evaluations/9max-s2-s0-6000m.json --served docs/evaluations/9max-s2-s0-6000m-served.json \
  --lbr docs/evaluations/9max-s2-s0-6000m-lbr.json
cd crates
target/release/bet-audit static --hu ../artifacts/models/hu-m2-s0-3500m/bundle --six ../artifacts/models/6max-s2-s0-6000m/bundle \
  --nine ../artifacts/models/9max-s2-s0-6000m/bundle
target/release/bet-audit measure --seats 9 --deals 2000 --seed 0 --search-deals 0 --hu ../artifacts/models/hu-m2-s0-3500m/bundle \
  --six ../artifacts/models/6max-s2-s0-6000m/bundle --nine ../artifacts/models/9max-s2-s0-6000m/bundle
# the champion: --six ../artifacts/models/6max-s1-s0-3600m/bundle --nine ../artifacts/models/9max-o1-e50-s0/bundle
```
