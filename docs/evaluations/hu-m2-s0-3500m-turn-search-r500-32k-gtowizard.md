# `hu-m2-s0-3500m` with PBS-net turn search against the GTO Wizard Benchmark (`P9.6`, `P17.3`)

The live heads-up champion `hu-m2-s0-3500m` (`3,500,032,000` iterations of linear MCCFR on `hu-m2-emd` 1,000-bucket potential-aware EMD tables with 50/100/200 bb depths) running real-time turn and river search (`--turn --value-net`, 100 discounted-CFR turn iterations on `search-turn` with 3 rivers/iteration and `carry both`, leaf values from the 31,970-sample 500-iteration river PBS value network `hu-m2-net-r500-32k-256x4-wd2e4.json`, SHA-256 `8819df19…4ca29f`, `231,488` parameters, plus 400 CFR+ river iterations on `search-river`) played against GTO Wizard AI through the [GTO Wizard Benchmark](https://researcher.gtowizard.com/docs) (Solinas et al., 2026) at 200 big blinds. As the benchmark's terms require, the hands are public on its leaderboard under "RiverMind" ("RiverMind Poker"); its data is used for evaluation only and never trains, tunes or calibrates a model.

## Result

| | Hands | bb/100 | 95% interval |
| --- | ---: | ---: | --- |
| **AIVAT** | 4,000 | **−12.28** | **−18.79 to −5.77** |
| Result | 4,000 | +56.51 | +0.22 to +112.81 |
| On the button | 1,995 | +113.05 | +31.53 to +194.56 |
| In the big blind | 2,005 | +0.26 | −77.36 to +77.88 |

**Measured jump over both `v1.0.0` and live `hu-m2` river search:** Over 4,000 hands at 200 bb, PBS-net turn search cuts live `hu-m2-s0-3500m` river search's AIVAT loss nearly in half (**`−23.93 → −12.28 bb/100`**, **`+11.65 bb/100`**, [river search report](hu-m2-s0-3500m-search-gtowizard.md)) and beats the `v1.0.0` `hu-m1-s0-1024m` blueprint baseline (**`−22.50 → −12.28 bb/100`**, **`+10.22 bb/100`**, [report](hu-m1-s0-1024m-gtowizard.md)) as well as `hu-m1` river search (**`−18.81 → −12.28 bb/100`**, **`+6.53 bb/100`**, [report](hu-m1-s0-1024m-search-gtowizard.md)). Raw un-duplicated winnings are positive (`+56.51 bb/100`, `+0.22 to +112.81`), though AIVAT (`−12.28 bb/100`) is the authoritative low-variance strength measure (D-7).

## Policy counts at 200 big blinds

Out of 10,093 total decisions, 1,863 were solved by turn search (18.5%) and 1,339 by river search (13.3%, 100% range-carried from the turn solve). The remaining 6,891 pre-turn decisions played `hu-m2`'s native 200 big blind blueprint:

| Count | Decisions | Share of blueprint decisions | `hu-m2-s0-3500m` river search (4k) | `hu-m1` river search (4k) |
| --- | ---: | ---: | ---: | ---: |
| Turn decisions solved (`turn_searched`) | 1,863 | 18.5% of all decisions | — | — |
| River decisions solved (`searched` / `carried`) | 1,339 / 1,339 | 13.3% of all decisions | 13.6% | 13.0% |
| A bet or raise below the tree's smallest size (`below_smallest`) | 1,821 | 26.4% | 20.7% | 20.9% |
| A real action with no abstract match (`off_tree`) | 1,227 | 17.8% | 15.0% | 18.6% |
| Re-entered at a street's start (`reentries`) | 17 | 0.25% | 0.09% | 0.24% |
| Trained data for the decision (`trained`) | 6,891 | 100.0% | 100.0% | 100.0% |

## Reproduce

```sh
crates/target/release/benchmark gtowizard artifacts/models/hu-m2-s0-3500m/bundle \
  --turn --value-net artifacts/pbs/hu-m2-net-r500-32k-256x4-wd2e4.json \
  --run artifacts/benchmarks/gtowizard-hu-m2-s0-3500m-turn-search-r500-32k --hands 4000 --seed 0 --threads 2
crates/target/release/benchmark summary artifacts/benchmarks/gtowizard-hu-m2-s0-3500m-turn-search-r500-32k
```

Raw summary: [hu-m2-s0-3500m-turn-search-r500-32k-gtowizard.json](hu-m2-s0-3500m-turn-search-r500-32k-gtowizard.json); hand-by-hand records stay in `artifacts/benchmarks/`.
