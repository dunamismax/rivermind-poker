# `hu-m1-s0-1024m` against the GTO Wizard Benchmark (P9.2)

The heads-up champion's served bundle, `hu-m1-s0-1024m`, played as the site plays it (the blueprint alone, no search) against GTO Wizard AI through the [GTO Wizard Benchmark](https://researcher.gtowizard.com/docs) (Solinas et al., 2026), whose game is heads-up no-limit at 200 big blinds and whose results are corrected for luck by AIVAT. This is P9.2's second outside baseline. It is not a promotion. As the benchmark's terms require, the hands are public on its leaderboard, as the agent "RiverMind" (organization "RiverMind Poker"); its data is used for evaluation only and trains, tunes or calibrates nothing.

## Result

| | Hands | bb/100 | 95% interval |
| --- | --- | --- | --- |
| **AIVAT** | 6,000 | **−22.50** | **−29.30 to −15.70** |
| Result | 6,000 | −46.16 | −92.59 to +0.27 |
| On the button | 2,978 | −47.70 | −112.98 to +17.59 |
| In the big blind | 3,022 | −44.65 | −110.68 to +21.39 |

**The champion loses to GTO Wizard AI by about 22 big blinds a hundred hands**, the luck-corrected rate, with an interval wholly below zero. AIVAT narrows the interval nearly sevenfold over the plain result. GTO Wizard's own figures for the account agree: −22.51 bb/100 AIVAT with a standard error of 3.47 over 6,001 hands (one hand more: the client's first trial hand, played before this run; [service results](hu-m1-s0-1024m-gtowizard.json)). Its chance correction was −2.99 bb/100 and its action correction −1.55.

For scale, the leaderboard on 2026-12-02 ranged from about +2 to −5 bb/100 AIVAT among the agents listed with tens of thousands of hands; GTO Wizard AI beat Slumbot by +19.4 ± 4.1. RiverMind's blueprint is far behind that field. This is the baseline P5.8's search and P9.4's finer, deeper abstractions are judged against.

## What 200 big blinds cost

`hu-m1`'s trees are built for 50 and 100 big blinds, so at 200 the bot plays the 100 tree and maps sizes that fall between its abstract ones ([docs/bots.md](../bots.md#the-first-format-hu-m1)). Over the 5,786 hands whose records kept the policy's counts (14,775 decisions):

| Count | Decisions | Share |
| --- | --- | --- |
| A bet or raise below the tree's smallest size (`below_smallest`) | 2,569 | 17.4% |
| A real action with no abstract match (`off_tree`) | 2,378 | 16.1% |
| Re-entered at a street's start (`reentries`) | 25 | 0.2% |
| Trained data for the decision (`trained`) | 14,775 | 100% |

GTO Wizard AI often bets less than the tree's smallest size, and each such bet is played as the nearest abstract size. Against RiverMind Easy at 100 big blinds the champion meets a bet below its smallest size in 19 of 21,435 decisions, though off-tree actions are as common there (15.6%; [report](hu-m1-s0-1024m-served.md)).

## Method

- **The client.** `crates/rivermind-benchmark` (`benchmark gtowizard`), at `1d23e44`. At each of the champion's decisions it rebuilds the hand GTO Wizard describes in the Rust engine (the champion's cards and the board where the engine deals them, GTO Wizard's cards from those unseen) and replays its `action_history` through it, so the engine checks every action; the policy then decides from the engine's seat view, as at the site's tables. Bets go back as whole chips within the service's `raise_range`. The decision's draws come from a generator seeded by the run's seed (0) and the hand's number. The first 214 hands were played by the same client before it kept the policy's counts.
- **The service.** `https://researcher.gtowizard.com` (`POST /hands`, `POST /hands/{id}/act`, `GET /hands/in-progress`, `GET /results`) with the owner's key, game `HUNL 200BB`, GTO Wizard version 2: blinds of 50 and 100 (sent big blind first) and stacks of 20,000, reset every hand. Four hands at a time (the service allows 20); it answered "service unavailable" often under load, and the client retried with backoff. Hands left open by a stopped run were finished by the next one. Two different hands came back with the same `hand_id` (10067737); both are kept, and the service's own count of 6,001 confirms none was counted twice.
- **The interval.** Each hand's AIVAT score and result in big blinds, as the service returns them; the mean and a normal 95% interval over hands (1.96 standard errors).
- **The bundle.** `artifacts/models/hu-m1-s0-1024m/bundle`, identity `64e80f54…f849194` (`bundle_identity`, the SHA-256s of its files).

## Reproduce

A rerun plays new hands, adds them to the public leaderboard and counts against the benchmark's 100,000 hands a month. From the repository root, after `cargo build --release` in `crates/`, with the key in `~/.config/rivermind-poker/gtowizard.env`:

```sh
crates/target/release/benchmark gtowizard artifacts/models/hu-m1-s0-1024m/bundle \
  --run artifacts/benchmarks/gtowizard-hu-m1-s0-1024m --hands 6000 --threads 4
crates/target/release/benchmark summary artifacts/benchmarks/gtowizard-hu-m1-s0-1024m
```

About 50 minutes at two hands a second when the service is not busy. Raw results: [hu-m1-s0-1024m-gtowizard.json](hu-m1-s0-1024m-gtowizard.json); the hand-by-hand records stay in `artifacts/benchmarks/`.
