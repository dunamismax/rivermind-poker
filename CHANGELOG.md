# Changelog

What changed in each release of RiverMind Poker. Dates are UTC. The step names (`P5.9`) refer to [BUILD.md](BUILD.md) and, once finished, [docs/build-history.md](docs/build-history.md).

## Unreleased

Post-1.0 bot R&D, four-bot lineup, Strategy Trainer, and clean-2D polish live on https://rivermindpoker.com and TestFlight `1.0.0` (builds 13–14; D-34, D-35, D-36):

### Bots & Rust core
- **Heads-up real-time river search for RiverMind Hard (`P9.12`):** promoted live on `hu-m1-s0-1024m` via `rivermind-node` (+7.03 bb/100 vs blueprint over 50k deals, LBR +91.61 vs +126.52, GTO Wizard AI AIVAT −18.81, Slumbot +0.65, 0% timeouts at 1–4 tables on `ubuntu-vm`).
- **Safe session adaptation for RiverMind Hard (`P9.15`):** strictly in-memory per-table 2-state Bayesian HMM shove detection, Restricted Nash Response subgame bias, and KL trust-region tilts (+94.3 to +488.6 bb/100 vs HU `shover` at 40/100/200 bb, +871.2 vs `calling_station`, zero Phase-2 trap-switcher loss, +0.00 blueprint drift, zero DB persistence).
- **Coherent RiverMind Easy and RiverMind Medium (`P10.2`):** retired the legacy Chen-score nit (frozen as `heuristic_v1` for historical reports) and the 50/50 Hard/Easy coin-flip in favor of coherent stochastic Easy and blueprint-backed `CoherentMedium` across 2–9 seats with strict `Hard > Medium > Easy` ordering and 18/18 `shover` wins at 40/100/200 bb ([docs/evaluations/easy-medium-v2.md](docs/evaluations/easy-medium-v2.md)).
- **`RiverMind Lifelike` (`P10.1`, `P10.3`, `P10.4`):** pure-Rust CC-BY-4.0 University of Toronto PHH human prior (981,172 hands; `licenses/PHH-dataset.txt`) combined with RiverMind's blueprints via KL-regularized `piKL` search (τ = 0.50), 6 distinct cardroom personas with ≤8-letter session names (all wearing the honest `Bot` label, D-7), in-memory table reads, clean cash-game sizing, and entropy-calibrated pacing across 2–9 seats on web and iOS ([docs/evaluations/pikl-lifelike-pareto.md](docs/evaluations/pikl-lifelike-pareto.md)).
- **v2 abstractions & multiway search foundations (`P9.13`, `P9.14`):** deterministic Rust potential-aware EMD card tables (`c200-emd`, `hu-m2-emd`), 200 bb depth class, limper-adjusted opens, IP/OOP 3-bets, non-all-in postflop re-raises, native 9-seat `9max-s2` graph, Web/TS v2 serving parity, and Pluribus-style multiway depth-limited search + N-API bindings (`multiwaySearch*`, awaiting v2 champion promotion gate).

### Practice, replay & iOS
- **Interactive Strategy Trainer / Coach (`P10.6`, closing `P8.6`):** practice-only & replay blueprint advisor (“What would Hard do?”), focused spot drills, and “Play it again from here” against Hard or `RiverMind Lifelike` across web and iOS, strictly disabled on competitive tables.
- **Clean 2D look only (`D-36`):** removed the experimental optional 3D mode, assets, dependencies, and docs completely so the site stays on the single clean 2D look (D-18).
- **iOS TestFlight `1.0.0` (builds 13–14, D-34):** added `RiverMind Lifelike`, Strategy Trainer / Coach, Easy/Medium/Lifelike/Hard-adaptation info parity on the Bots screen, and hardened `AppSessionRecordingTests` against random-deal practice busts (`OLDEST_APP_BUILD = 12`).

## 1.0.0 (2026-12-03)

The first release: a free, play-money poker site at https://rivermindpoker.com and a native iPhone app distributed via TestFlight (version 1.0.0, build 12; public App Store declined, D-34), both clients of one server.

### Playing

- No-limit Texas hold'em at tables of 2 to 9 seats, with play money only, forever (D-1). The rules, side pots and odd chips included, are in [docs/rules.md](docs/rules.md).
- Anonymous guests, with no sign-in (D-12): a guest keeps a play-chip balance with a ledger, a handle, hand histories and basic stats, and can refill at any balance.
- One-click practice against a bot, a lobby with “Start a table” first, waiting lists, and friend invites by link.
- A hand replayer from the table and from the hand list, settings, acting ahead of the turn, and keyboard play.
- Fair dealing: live tables shuffle with the operating system's cryptographic randomness, and the server owns the deck, the turns and the payouts (D-2, D-8).
- Content pages: learning, hand rankings, rules, fairness, bots, privacy, terms and support.

### Table voice

- Live group voice for the people seated at a table, end-to-end encrypted with MLS and SFrame so the voice server relays only frames it cannot decrypt, with nothing recorded (D-15).
- One-click mute, per-player mute and volume, mute all, hold-to-talk, RNNoise noise suppression, and a voice code each person can compare.

### Bots

- RiverMind Easy, Medium and Hard, always labelled as bots (D-7). Hard is a champion trained offline with Monte Carlo CFR: heads-up (`hu-m1-s0-1024m`), six seats (`6max-s1-s0-3600m`) and, at seven to nine, a model built on the six-seat one (`9max-o1-e50-s0`). Every claim about a bot's strength links to a published evaluation in [docs/evaluations](docs/evaluations/), and [docs/models.md](docs/models.md) lists every run put to the promotion gate.

### The iPhone app

- A native SwiftUI app distributed via TestFlight (version 1.0.0, build 12; public App Store declined, D-34), a client of the same server: its players share every table, invite and voice room with browser players (D-19).

### Running it

- SvelteKit on Node with PostgreSQL 18 and Drizzle, behind Caddy, on the owner's server (D-14); the Rust core in `crates/` holds the reference engine and offline training, evaluation and bundle tooling, with serving bundles memory-mapped through `rivermind.node` (D-32, P9.3a, P9.3c).
- Restart-safe tables (hands in progress survive a deploy), fix-forward deploys with a checked release candidate, backups verified by a restore, aggregate counts and uptime monitoring, a load test ([docs/load-test.md](docs/load-test.md)) and a security review ([docs/security-review.md](docs/security-review.md)).
- No third-party tracking, no ads and no free-text chat.
