# `hu-m1-s0-1024m` with river search against Slumbot (P9.12)

The heads-up champion's served bundle, `hu-m1-s0-1024m`, with real-time river search (`--search`, 400 iterations of CFR+ on `search-river`, promoted as heads-up RiverMind Hard) played against [Slumbot](https://slumbot.com) over its public API without logging in, at 200 big blinds.

## Result

| | Hands | bb/100 | 95% interval |
| --- | --- | --- | --- |
| **Result** | 10,000 | **+0.65** | **−31.41 to +32.72** |
| Result less Slumbot's baseline | 10,000 | −12.71 | −43.46 to +18.04 |
| On the button | 5,000 | +2.38 | −40.58 to +45.33 |
| In the big blind | 5,000 | −1.07 | −48.70 to +46.55 |

Inconclusive over 10,000 hands (wide 200 bb variance), with a point estimate ahead of both the blueprint alone ([report](hu-m1-s0-1024m-slumbot.md): −10.35, −36.09 to +15.39 over 20,000 hands) and Maxmargin river search ([report](hu-m1-s0-1024m-search-maxmargin-slumbot.md): −7.10, −46.75 to +32.55 over 10,000 hands).

## Policy counts

Over 26,830 decisions (3,542 river searches, 13.2% of all decisions; 23,288 pre-river blueprint decisions on `hu-m1`'s 100 bb tree at 200 bb stacks):

| Count | Decisions | Share of blueprint decisions |
| --- | --- | --- |
| River decisions solved (`searched`) | 3,542 | 13.2% of all decisions |
| Below smallest (`below_smallest`) | 5,118 | 22.0% |
| Off-tree (`off_tree`) | 3,005 | 12.9% |
| Re-entries (`reentries`) | 48 | 0.2% |
| Trained data (`trained`) | 23,288 | 100% |

## Reproduce

```sh
crates/target/release/benchmark slumbot artifacts/models/hu-m1-s0-1024m/bundle \
  --search --run artifacts/benchmarks/slumbot-hu-m1-s0-1024m-search --hands 10000 --threads 1
crates/target/release/benchmark summary artifacts/benchmarks/slumbot-hu-m1-s0-1024m-search
```

Raw summary: [hu-m1-s0-1024m-search-slumbot.json](hu-m1-s0-1024m-search-slumbot.json).
