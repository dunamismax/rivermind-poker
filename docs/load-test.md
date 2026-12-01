# Load test (P7.3)

What the site does under load, measured on the machine that serves it. How to run it is in [CONTRIBUTING.md](../CONTRIBUTING.md#deploy-rivermindpokercom) (“Load test”): [`deploy/load-test.sh`](../deploy/load-test.sh) starts a staging copy of a release beside the live site and [`web/scripts/load-test.ts`](../web/scripts/load-test.ts) loads it.

## 2026-12-01, release `6042193`

**Where.** ubuntu-vm (8 cores of an AMD Ryzen 7 5800H, 15 GB), with the live site serving beside it. The staging copy was the live unit on port 4490 with the live unit's memory limits (`MemoryHigh=3G`, `MemoryMax=4G`), the three live champions loaded (heads-up, six-seat and nine-seat), no voice, and a fresh PostgreSQL 18 database on the host cluster, so every table was saved after every change and every hand stored, as on the site. The load ran on the same host, inside `with-deploy-lock`, so no deploy ran beside it.

**The load, 423 seconds.**

- **Steady:** 100 guests at 20 tables, alternately six and nine seats, with RiverMind Hard, Medium and Easy as the bots in turn (five people and one or four bots at each). Each person thought 0.5 to 2 seconds, then checked, called up to ten big blinds or folded, and raised the minimum one time in eight. They played 210 hands; nobody busted.
- **The burst (P6A.5), from 60 s to 196 s:** 300 guests, 40 at a time, each made a session, started practice against RiverMind Easy, played two hands and closed the tab, while every tenth also made a shared heads-up table that another new guest sat at: 30 in all.
- Every guest had a session of its own from an address of its own, sent as `X-Forwarded-For`, which the site trusts only from loopback, as from Caddy. No limit was lifted. Caddy was not in the path: its limits are per address too, and one load generator is one address to it.

**Round trips**, from sending an action to the table view that shows it applied, in milliseconds:

| | Actions | p50 | p95 | p99 | Max |
| --- | ---: | ---: | ---: | ---: | ---: |
| All | 6,017 | 6.2 | 8.9 | 10.8 | 63.9 |
| At the shared tables | 4,801 | 6.3 | 9.0 | 10.8 | 63.9 |
| At practice tables | 1,216 | 5.6 | 8.5 | 10.4 | 16.7 |
| During the burst | 2,820 | 6.0 | 8.8 | 10.9 | 63.9 |

The target was a 95th percentile under 250 ms. The times are the server's, on loopback: a player adds their own network's round trip and Caddy's. On a laptop with tables in memory and no database the same round trip was under 2 ms at the 95th percentile, so most of the 6 ms is likely the save to PostgreSQL that follows every change.

**Refusals and errors:** none. All 300 practice guests played their two hands, all 30 shared tables were made and joined, and no socket was sent an error.

**Memory:** the unit started at 1.6 GB with the three champions loaded, held 1.46 to 1.52 GB through the run, and peaked at 1.65 GB (systemd's `MemoryPeak`), against `MemoryHigh` 3 GB. The live unit, for comparison, held 1.43 GB that evening (peak 2.16 GB since its start). In a one-minute trial with 15 people just before, the same unit read 2.74 GB once started and peaked at 2.79 GB, still under `MemoryHigh`. Why that start was charged a gigabyte more than the full run's was not found; a unit's memory includes the page cache it reads, such as the bundles' files. P9.3a's memory-mapped bundles are where this is to be measured properly.

**The host** stayed below a load average of 1 throughout, and the live site answered `/healthz` with its revision and a good database before and after.

**Limits not hit.** Nothing in this run came near a limit: shared tables (200), practice tables (300; at most 40 were followed at once and practice closes idle unfollowed ones), the per-address limits, or memory. Real-time search (P5.8) will change the bots' cost per decision and is to be measured with this test again when it is served.
