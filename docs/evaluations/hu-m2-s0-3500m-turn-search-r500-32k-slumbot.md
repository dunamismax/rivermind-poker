# `hu-m2-s0-3500m` with PBS-net turn search against Slumbot (`P9.6`, `P17.3`)

The live heads-up champion `hu-m2-s0-3500m` (`3,500,032,000` iterations of linear MCCFR on `hu-m2-emd` 1,000-bucket potential-aware EMD tables with 50/100/200 bb depths) running real-time turn and river search (`--turn --value-net`, 100 discounted-CFR turn iterations on `search-turn` with 3 rivers/iteration and `carry both`, leaf values from the 31,970-sample 500-iteration river PBS value network `hu-m2-net-r500-32k-256x4-wd2e4.json`, SHA-256 `8819df19…4ca29f`, `231,488` parameters, plus 400 CFR+ river iterations on `search-river`) played anonymously against [Slumbot](https://slumbot.com) over its public API without logging in, at 200 big blinds.

## Result

| | Hands | bb/100 | 95% interval |
| --- | ---: | ---: | --- |
| **Result** | 4,000 | **+12.11** | **−41.47 to +65.68** |
| Result less Slumbot's baseline | 4,000 | +0.04 | −54.21 to +54.28 |
| On the button | 2,000 | +32.62 | −39.48 to +104.73 |
| In the big blind | 2,000 | −8.41 | −87.67 to +70.85 |

Honest reading (D-7): inconclusive within 4,000 hands due to 200 bb un-duplicated raw variance, while posting RiverMind's highest Slumbot plain point estimate (`+12.11 bb/100`) and improving both plain (`−12.37 → +12.11`) and `less_baseline` (`−25.75 → +0.04`) relative to live `hu-m2-s0-3500m` river search ([report](hu-m2-s0-3500m-search-slumbot.md)), as well as `v1.0.0` `hu-m1-s0-1024m` (`−10.35`, [report](hu-m1-s0-1024m-slumbot.md)).

## Policy counts

Over 10,631 total decisions (1,928 turn searches, 18.1%; 1,373 carried river searches, 12.9%; 7,330 pre-turn blueprint decisions on `hu-m2`'s native 200 bb tree):

| Count | Decisions | Share of blueprint decisions | `hu-m2-s0-3500m` river search (5k) | `hu-m1` river search (10k) |
| --- | ---: | ---: | ---: | ---: |
| Turn decisions solved (`turn_searched`) | 1,928 | 18.1% of all decisions | — | — |
| River decisions solved (`searched` / `carried`) | 1,373 / 1,373 | 12.9% of all decisions | 12.9% | 13.2% |
| Below smallest (`below_smallest`) | 2,331 | 31.8% | 24.7% | 22.0% |
| Off-tree (`off_tree`) | 842 | 11.5% | 9.1% | 12.9% |
| Re-entries (`reentries`) | 7 | 0.10% | 0.05% | 0.21% |
| Trained data (`trained`) | 7,330 | 100.0% | 100.0% | 100.0% |

## Reproduce

```sh
crates/target/release/benchmark slumbot artifacts/models/hu-m2-s0-3500m/bundle \
  --turn --value-net artifacts/pbs/hu-m2-net-r500-32k-256x4-wd2e4.json \
  --run artifacts/benchmarks/slumbot-hu-m2-s0-3500m-turn-search-r500-32k --hands 4000 --seed 0 --threads 1
crates/target/release/benchmark summary artifacts/benchmarks/slumbot-hu-m2-s0-3500m-turn-search-r500-32k
```

Raw summary: [hu-m2-s0-3500m-turn-search-r500-32k-slumbot.json](hu-m2-s0-3500m-turn-search-r500-32k-slumbot.json).
