# `hu-m2-s0-3500m` with river search against the GTO Wizard Benchmark (P9.13)

The rebuilt `hu-m2` heads-up bundle, `hu-m2-s0-3500m` (3,500,032,000 iterations of linear MCCFR on 1,000-bucket potential-aware EMD tables `hu-m2-emd` with 50/100/200 bb depths), with real-time river search (`--search`, 400 iterations of CFR+ on `search-river`) played against GTO Wizard AI through the [GTO Wizard Benchmark](https://researcher.gtowizard.com/docs) (Solinas et al., 2026) at 200 big blinds. As the benchmark's terms require, the hands are public on its leaderboard under "RiverMind" ("RiverMind Poker"); its data is used for evaluation only and never trains, tunes or calibrates a model.

## Result

| | Hands | bb/100 | 95% interval |
| --- | ---: | ---: | --- |
| **AIVAT** | 4,000 | **−23.93** | **−33.40 to −14.47** |
| Result | 4,000 | −38.90 | −86.19 to +8.38 |
| On the button | 1,987 | −22.68 | −87.03 to +41.67 |
| In the big blind | 2,013 | −54.91 | −124.16 to +14.34 |

Compared with `hu-m1-s0-1024m` as a blueprint alone ([report](hu-m1-s0-1024m-gtowizard.md): **−22.50**, −29.30 to −15.70 over 6,000 hands), `hu-m1-s0-1024m` with river search ([report](hu-m1-s0-1024m-search-gtowizard.md): **−18.81**, −25.65 to −11.97 over 4,000 hands), and `hu-m2-s0-1500m` with river search ([report](hu-m2-s0-1500m-search-gtowizard.md): **−10.22**, −16.54 to −3.91 over 4,000 hands), this 4,000-hand run is statistically worse than `hu-m2-s0-1500m` (`−23.93`, `−33.40 to −14.47`, overlapping `hu-m1` river search's interval) despite `hu-m2-s0-3500m`'s stronger 200 bb H2H vs `hu-m1-s0-1024m` (`+16.37` vs `+12.84`) and lower blueprint LBR (`+107.11` vs `+111.76`).

## Policy counts at 200 big blinds

River search ran on 1,375 of 10,091 total decisions (13.6%). The remaining 8,716 pre-river decisions played `hu-m2`'s native 200 big blind tree:

| Count | Decisions | Share of blueprint decisions | `hu-m2-s0-1500m` search (4k) | `hu-m1` river search (4k) |
| --- | ---: | ---: | ---: | ---: |
| River decisions solved (`searched`) | 1,375 | 13.6% of all decisions | 13.7% | 13.0% |
| A bet or raise below the tree's smallest size (`below_smallest`) | 1,803 | 20.7% | 20.5% | 20.9% |
| A real action with no abstract match (`off_tree`) | 1,310 | 15.0% | 15.0% | 18.6% |
| Re-entered at a street's start (`reentries`) | 8 | 0.09% | 0.07% | 0.24% |
| Trained data for the decision (`trained`) | 8,716 | 100.0% | 100.0% | 100.0% |

## Reproduce

```sh
crates/target/release/benchmark gtowizard artifacts/models/hu-m2-s0-3500m/bundle \
  --search --run artifacts/benchmarks/gtowizard-hu-m2-s0-3500m-search --hands 4000 --threads 4
crates/target/release/benchmark summary artifacts/benchmarks/gtowizard-hu-m2-s0-3500m-search
```

Raw summary: [hu-m2-s0-3500m-search-gtowizard.json](hu-m2-s0-3500m-search-gtowizard.json); hand-by-hand records stay in `artifacts/benchmarks/`.
