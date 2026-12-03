# `hu-m1-s0-1024m` with Maxmargin river search against the GTO Wizard Benchmark (P9.12)

The heads-up champion's served bundle, `hu-m1-s0-1024m`, with Maxmargin river search (`--search --safety maxmargin`, 400 iterations on `search-river`) played against GTO Wizard AI through the [GTO Wizard Benchmark](https://researcher.gtowizard.com/docs) at 200 big blinds. This variant was not promoted (`hu-m1-s0-1024m-search-maxmargin` was inconclusive at −1.93 bb/100 against the blueprint alone).

## Result

| | Hands | bb/100 | 95% interval |
| --- | --- | --- | --- |
| **AIVAT** | 4,000 | **−26.50** | **−34.56 to −18.44** |
| Result | 4,000 | −20.56 | −79.36 to +38.25 |
| On the button | 1,984 | −31.57 | −112.56 to +49.42 |
| In the big blind | 2,016 | −9.72 | −94.95 to +75.52 |

Over 10,268 decisions: 1,377 river searches (13.4%), 8,891 pre-river blueprint decisions (100% trained; 1,904 `below_smallest`, 21.4%; 1,628 `off_tree`, 18.3%; 33 `reentries`).

## Reproduce

```sh
crates/target/release/benchmark gtowizard artifacts/models/hu-m1-s0-1024m/bundle \
  --search --safety maxmargin --run artifacts/benchmarks/gtowizard-hu-m1-s0-1024m-search-maxmargin --hands 4000 --threads 4
crates/target/release/benchmark summary artifacts/benchmarks/gtowizard-hu-m1-s0-1024m-search-maxmargin
```

Raw summary: [hu-m1-s0-1024m-search-maxmargin-gtowizard.json](hu-m1-s0-1024m-search-maxmargin-gtowizard.json).
