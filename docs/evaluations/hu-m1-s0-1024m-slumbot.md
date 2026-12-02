# `hu-m1-s0-1024m` against Slumbot (P9.2)

The heads-up champion's served bundle, `hu-m1-s0-1024m`, played as the site plays it (the blueprint alone, no search) against [Slumbot](https://slumbot.com), the 2018 Annual Computer Poker Competition's heads-up winner, over its public API. This is P9.2's first outside baseline; every later heads-up step is measured against it. It is not a promotion.

## Result

| | Hands | bb/100 | 95% interval |
| --- | --- | --- | --- |
| **Result** | 20,000 | **−10.35** | **−36.09 to +15.39** |
| Result less Slumbot's baseline | 20,000 | +18.37 | −4.91 to +41.65 |
| On the button | 9,999 | +13.58 | −24.78 to +51.95 |
| In the big blind | 10,001 | −34.28 | −68.61 to +0.05 |

**Inconclusive.** Over 20,000 hands the champion's result against Slumbot is within about 26 big blinds a hundred hands of zero either way. Published agents beat Slumbot by roughly +4 to +19 bb/100 ([docs/bots.md](../bots.md#stronger-bots-phase-9)); this run can say only that the champion is not far ahead of it or far behind it.

**Slumbot's baseline.** Slumbot returns a `baseline_winnings` with every finished hand. Its definition is not in the API's answers. Read as Slumbot's own result in the champion's seat with the same cards, which is what a baseline for variance reduction would be, its expectation is zero by symmetry, and subtracting it removes card luck. Over these hands it averaged −28.72 bb/100 (−56.41 to −1.04): just outside zero, so either the cards ran slightly against the champion or the baseline is not zero-mean. It correlates 0.62 with the result, and the adjusted interval is narrower by about a tenth. The plain result is the one to rely on; the adjusted one is shown because it points the other way.

## What 200 big blinds cost

Slumbot plays 200 big blinds a hand with blinds of 50 and 100 (stacks reset every hand). `hu-m1`'s trees are built for 50 and 100 big blinds, so at 200 the bot plays the 100 tree, whose all-in is then an overbet of twice the size it trained on ([docs/bots.md](../bots.md#the-first-format-hu-m1)), and sizes that fall between its abstract ones are mapped to them. Over the 18,707 hands whose records kept the policy's counts (49,816 decisions):

| Count | Decisions | Share |
| --- | --- | --- |
| A bet or raise below the tree's smallest size (`below_smallest`) | 9,357 | 18.8% |
| A real action with no abstract match (`off_tree`) | 5,549 | 11.1% |
| Re-entered at a street's start (`reentries`) | 94 | 0.2% |
| Trained data for the decision (`trained`) | 49,816 | 100% |

Against RiverMind Easy at 100 big blinds the same champion meets a bet below its smallest size in 19 of 21,435 decisions, though off-tree actions are as common there (15.6%; [report](hu-m1-s0-1024m-served.md)). Slumbot's small bets fall below the tree nearly a fifth of the time, and each one is played as the nearest abstract size, the translation leak that search (P5.8) and a deeper tree with more sizes (P9.4) are meant to close.

## Method

- **The client.** `crates/rivermind-benchmark` (`benchmark slumbot`), at `1d23e44`. At each of the champion's decisions it rebuilds the hand Slumbot describes in the Rust engine (the champion's cards and the board where the engine deals them, Slumbot's cards from those unseen) and replays Slumbot's betting string through it, so the engine checks every action; the policy then decides from the engine's seat view, as at the site's tables. The decision's draws come from a generator seeded by the run's seed (0) and the hand's number. The first 1,293 hands were played by the same client before it kept the policy's counts.
- **The service.** `https://slumbot.com/slumbot/api` (`new_hand`, `act`), without logging in, so the run is on no leaderboard; one hand at a time. Slumbot alternates the seats, starting the client in the big blind.
- **The interval.** Each hand's result in big blinds; the mean and a normal 95% interval over hands (1.96 standard errors). Slumbot's records, summed, matched its own session totals.
- **The bundle.** `artifacts/models/hu-m1-s0-1024m/bundle`, identity `64e80f54…f849194` (`bundle_identity`, the SHA-256s of its files).

## Reproduce

The hands differ on every run (Slumbot deals), so a rerun is a new sample, not a repeat. From the repository root, after `cargo build --release` in `crates/`:

```sh
crates/target/release/benchmark slumbot artifacts/models/hu-m1-s0-1024m/bundle \
  --run artifacts/benchmarks/slumbot-hu-m1-s0-1024m --hands 20000
crates/target/release/benchmark summary artifacts/benchmarks/slumbot-hu-m1-s0-1024m
```

About 50 minutes at 6.8 hands a second. Raw results: [hu-m1-s0-1024m-slumbot.json](hu-m1-s0-1024m-slumbot.json); the hand-by-hand records stay in `artifacts/benchmarks/`.
