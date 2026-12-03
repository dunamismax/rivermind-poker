# `hu-m1-s0-1024m` with Maxmargin river search against Slumbot (P9.12)

The heads-up champion's served bundle, `hu-m1-s0-1024m`, with Maxmargin river search (`--search --safety maxmargin`, 400 iterations on `search-river`) played against [Slumbot](https://slumbot.com) over its public API without logging in, at 200 big blinds. This variant was not promoted (`hu-m1-s0-1024m-search-maxmargin` was inconclusive at −1.93 bb/100 against the blueprint alone).

## Result

| | Hands | bb/100 | 95% interval |
| --- | --- | --- | --- |
| **Result** | 10,000 | **−7.10** | **−46.75 to +32.55** |
| Result less Slumbot's baseline | 10,000 | +6.68 | −27.13 to +40.49 |
| On the button | 5,000 | +15.93 | −42.13 to +73.99 |
| In the big blind | 5,000 | −30.13 | −84.14 to +23.89 |

Over 26,659 decisions: 3,374 river searches (12.7%), 23,285 pre-river blueprint decisions (100% trained; 5,099 `below_smallest`, 21.9%; 3,029 `off_tree`, 13.0%; 60 `reentries`).

## Reproduce

```sh
crates/target/release/benchmark slumbot artifacts/models/hu-m1-s0-1024m/bundle \
  --search --safety maxmargin --run artifacts/benchmarks/slumbot-hu-m1-s0-1024m-search-maxmargin --hands 10000 --threads 1
crates/target/release/benchmark summary artifacts/benchmarks/slumbot-hu-m1-s0-1024m-search-maxmargin
```

Raw summary: [hu-m1-s0-1024m-search-maxmargin-slumbot.json](hu-m1-s0-1024m-search-maxmargin-slumbot.json).
