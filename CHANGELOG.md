# Changelog

What changed in each release of RiverMind Poker. Dates are UTC. The step names (`P5.9`) refer to [BUILD.md](BUILD.md) and, once finished, [docs/build-history.md](docs/build-history.md).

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
