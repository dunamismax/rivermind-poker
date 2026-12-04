# `hu-m2-s0-3500m` with river search against Slumbot (P9.13)

The rebuilt `hu-m2` heads-up bundle, `hu-m2-s0-3500m` (3,500,032,000 iterations of linear MCCFR on 1,000-bucket potential-aware EMD tables `hu-m2-emd` with 50/100/200 bb depths), with real-time river search (`--search`, 400 iterations of CFR+ on `search-river`) played against [Slumbot](https://slumbot.com) over its public API without logging in, at 200 big blinds.

## Result

| | Hands | bb/100 | 95% interval |
| --- | ---: | ---: | --- |
| **Result** | 5,000 | **−12.37** | **−57.58 to +32.85** |
| Result less Slumbot's baseline | 5,000 | −25.75 | −66.04 to +14.54 |
| On the button | 2,500 | −29.32 | −92.78 to +34.14 |
| In the big blind | 2,500 | +4.59 | −59.83 to +69.01 |

Inconclusive over 5,000 hands (wide 200 bb raw variance); Slumbot's variance-reduced `less_baseline` estimator is **−25.75 bb/100** (−66.04 to +14.54), compared with `hu-m2-s0-1500m` river search's +27.73 (−19.04 to +74.50 over 5,000 hands, [report](hu-m2-s0-1500m-search-slumbot.md)) and `hu-m1-s0-1024m` river search's −12.71 (−43.46 to +18.04 over 10,000 hands, [report](hu-m1-s0-1024m-search-slumbot.md)).

## Policy counts

Over 13,180 decisions (1,700 river searches, 12.9% of all decisions; 11,480 pre-river blueprint decisions on `hu-m2`'s native 200 bb tree):

| Count | Decisions | Share of blueprint decisions | `hu-m2-s0-1500m` search (5k) | `hu-m1` river search (10k) |
| --- | ---: | ---: | ---: | ---: |
| River decisions solved (`searched`) | 1,700 | 12.9% of all decisions | 12.6% | 13.2% |
| Below smallest (`below_smallest`) | 2,839 | 24.7% | 25.7% | 22.0% |
| Off-tree (`off_tree`) | 1,048 | 9.1% | 8.9% | 12.9% |
| Re-entries (`reentries`) | 6 | 0.05% | 0.05% | 0.21% |
| Trained data (`trained`) | 11,480 | 100.0% | 100.0% | 100.0% |

## Reproduce

```sh
crates/target/release/benchmark slumbot artifacts/models/hu-m2-s0-3500m/bundle \
  --search --run artifacts/benchmarks/slumbot-hu-m2-s0-3500m-search --hands 5000 --threads 1
crates/target/release/benchmark summary artifacts/benchmarks/slumbot-hu-m2-s0-3500m-search
```

Raw summary: [hu-m2-s0-3500m-search-slumbot.json](hu-m2-s0-3500m-search-slumbot.json).
