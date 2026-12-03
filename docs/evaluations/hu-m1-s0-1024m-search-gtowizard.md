# `hu-m1-s0-1024m` with river search against the GTO Wizard Benchmark (P9.12)

The heads-up champion's served bundle, `hu-m1-s0-1024m`, with real-time river search (`--search`, 400 iterations of CFR+ on `search-river`, promoted as heads-up RiverMind Hard) played against GTO Wizard AI through the [GTO Wizard Benchmark](https://researcher.gtowizard.com/docs) (Solinas et al., 2026) at 200 big blinds. As the benchmark's terms require, the hands are public on its leaderboard under "RiverMind" ("RiverMind Poker"); its data is used for evaluation only and never trains, tunes or calibrates a model.

## Result

| | Hands | bb/100 | 95% interval |
| --- | --- | --- | --- |
| **AIVAT** | 4,000 | **−18.81** | **−25.65 to −11.97** |
| Result | 4,000 | +4.20 | −39.71 to +48.10 |
| On the button | 1,989 | +24.94 | −32.59 to +82.47 |
| In the big blind | 2,011 | −16.32 | −82.58 to +49.93 |

Compared with `hu-m1-s0-1024m` as a blueprint alone ([report](hu-m1-s0-1024m-gtowizard.md): **−22.50**, −29.30 to −15.70 over 6,000 hands) and with Maxmargin river search ([report](hu-m1-s0-1024m-search-maxmargin-gtowizard.md): **−26.50**, −34.56 to −18.44 over 4,000 hands), river search improves the AIVAT point estimate by +3.69 bb/100 over the blueprint and +7.69 bb/100 over Maxmargin, though intervals still overlap.

## What 200 big blinds still cost

River search ran on 1,295 of 9,980 total decisions (13.0%). The remaining 8,685 pre-river decisions still played `hu-m1`'s 100 big blind tree at 200 big blinds:

| Count | Decisions | Share of blueprint decisions |
| --- | --- | --- |
| River decisions solved (`searched`) | 1,295 | 13.0% of all decisions |
| A bet or raise below the tree's smallest size (`below_smallest`) | 1,816 | 20.9% |
| A real action with no abstract match (`off_tree`) | 1,619 | 18.6% |
| Re-entered at a street's start (`reentries`) | 21 | 0.2% |
| Trained data for the decision (`trained`) | 8,685 | 100% |

Closing the remaining gap against GTO Wizard AI at 200 big blinds requires `P9.13`'s 200 big blind depth class and finer preflop/flop/turn sizing (`hu-m2`).

## Reproduce

```sh
crates/target/release/benchmark gtowizard artifacts/models/hu-m1-s0-1024m/bundle \
  --search --run artifacts/benchmarks/gtowizard-hu-m1-s0-1024m-search --hands 4000 --threads 4
crates/target/release/benchmark summary artifacts/benchmarks/gtowizard-hu-m1-s0-1024m-search
```

Raw summary: [hu-m1-s0-1024m-search-gtowizard.json](hu-m1-s0-1024m-search-gtowizard.json); hand-by-hand records stay in `artifacts/benchmarks/`.
