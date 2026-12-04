<div align="center">

<a href="https://rivermindpoker.com"><img src="web/static/favicon.svg" alt="" width="88" height="88"></a>

# RiverMind Poker

**Free no-limit Texas hold’em against honest poker bots and anonymous people,
for play money only. Nothing to install, no sign-up, and chips that can never
be bought, sold or cashed out.**

## [Play at rivermindpoker.com &rarr;](https://rivermindpoker.com)

[How to play](https://rivermindpoker.com/learn) &middot;
[Hand rankings](https://rivermindpoker.com/hand-rankings) &middot;
[The bots](https://rivermindpoker.com/bots) &middot;
[Fair dealing](https://rivermindpoker.com/fairness)

Free &middot; Open source &middot; No sign-up &middot; Play money only &middot; No ads or third-party trackers

[![Test](https://github.com/dunamismax/rivermind-poker/actions/workflows/test.yml/badge.svg)](https://github.com/dunamismax/rivermind-poker/actions/workflows/test.yml)

<br>

<a href="https://rivermindpoker.com">
  <img src="docs/screenshots/table.png" alt="A six-seat RiverMind Poker table on the flop: five labelled bots still in the hand, the board showing a queen, a five and an ace, the player holding ace-king, and Check and Bet buttons beside the hand log." width="900">
</a>

</div>

## The game

**[rivermindpoker.com](https://rivermindpoker.com) is no-limit Texas hold’em
at tables of 2 to 9 seats**, in a desktop or phone browser. You sit down as an
anonymous guest with a wallet of play chips and play against other people,
labelled bots, or both.

- **Play in one click.** “Practice vs bots” deals a heads-up hand at once, at
  any balance, without touching your wallet. “Start a table” lets you choose
  the seats, the bots, the blinds and the buy-in.
- **Find a game, or bring your own.** The lobby lists open tables, with quick
  seat and waitlists. A private table is not listed: you send its invite link,
  and bots keep the seats warm until your friends come.
- **Talk at the table.** People seated together can join live table voice. It
  is end-to-end encrypted, so the site relays sound it cannot hear, and
  nothing is recorded or stored.
- **Review any hand you played.** Step through it action by action, from
  “Your hands” or from the table without leaving your seat, next to your
  stats: hands, net chips, VPIP, PFR and big blinds won per 100.
- **Bots that say what they are.** Every bot is labelled, and every claim
  about how well one plays links to a published, reproducible evaluation.
- **Fair dealing.** The server owns the deck and shuffles it with the
  operating system’s cryptographic randomness. Your browser is sent your own
  cards and the board, never anyone else’s.
- **Safe by default.** No free-text chat, only preset reactions, and you can
  mute, block or report anyone at your table.
- **Made to be comfortable.** Keyboard shortcuts (`F` folds, `C` checks or
  calls, `R` raises, `1` to `5` pick a bet size), acting ahead of your turn,
  settings for motion and sound, an optional interactive **3D cardroom** mode
  (lazy-loaded Three.js WebGPU/WebGL2 with instanced cards and clay chips,
  spatial foley, and 3D-panned Table Voice; zero extra download in 2D mode),
  automated WCAG 2.2 AA accessibility checks, and tables that survive a reload,
  a dropped connection and a server restart, mid-hand included.

<table>
  <tr>
    <td width="50%">
      <a href="https://rivermindpoker.com">
        <img src="docs/screenshots/lobby.png" alt="The lobby: Start a table, Play with a friend and Practice vs bots, the guest's play chips, and a list of open tables with Sit down and Watch buttons.">
      </a>
      <p align="center"><sub>The lobby: practice in one click, or pick a table</sub></p>
    </td>
    <td width="50%">
      <a href="https://rivermindpoker.com/hands">
        <img src="docs/screenshots/replay.png" alt="Your hands: the guest's stats, and a finished hand opened at its result with the board, the hands shown at showdown and First, Back, Next and Last buttons.">
      </a>
      <p align="center"><sub>Your stats, and every hand you played, step by step</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <a href="https://rivermindpoker.com/bots">
        <img src="docs/screenshots/bots.png" alt="The bots page: how each bot plays, how RiverMind Hard was trained, and a table of its measured results with 95% intervals.">
      </a>
      <p align="center"><sub>The bots, with the measurements behind each claim</sub></p>
    </td>
    <td width="50%">
      <a href="https://rivermindpoker.com/hand-rankings">
        <img src="docs/screenshots/hand-rankings.png" alt="The poker hand rankings page, from a straight flush down, each with an example drawn in the site's own deck.">
      </a>
      <p align="center"><sub>New to poker? The rules and hand rankings are a click away</sub></p>
    </td>
  </tr>
</table>

## On the iPhone

RiverMind Poker is also a native iPhone app, written in Swift and SwiftUI. It
is one more client of the same server, so people in the app and people in any
browser share every table, invite and voice room. It has no purchases, no ads
and no third-party SDKs. Version 1.0.0 (build 12) is distributed through
TestFlight (not the public App Store); [docs/ios.md](docs/ios.md) is its design.

<table>
  <tr>
    <td width="25%"><a href="docs/ios.md"><img src="docs/screenshots/iphone-lobby.png" alt="The iPhone app's lobby: Start a table, Play with a friend, Practice vs bots and the guest's play chips."></a></td>
    <td width="25%"><a href="docs/ios.md"><img src="docs/screenshots/iphone-table.png" alt="A six-seat table in the iPhone app before the flop, with the player's cards, the pot and Fold, Call and Raise buttons."></a></td>
    <td width="25%"><a href="docs/ios.md"><img src="docs/screenshots/iphone-replay.png" alt="A finished hand in the iPhone app: its result, the board, each seat's outcome and the written hand history."></a></td>
    <td width="25%"><a href="docs/ios.md"><img src="docs/screenshots/iphone-fairness.png" alt="The iPhone app's rules and fair dealing screen, explaining how the cards are dealt."></a></td>
  </tr>
  <tr>
    <td align="center"><sub>The lobby</sub></td>
    <td align="center"><sub>The table</sub></td>
    <td align="center"><sub>Hand replay</sub></td>
    <td align="center"><sub>Fair dealing</sub></td>
  </tr>
</table>

## Bots you can check

RiverMind is also a poker AI project. Its trained bots learn offline by
playing against themselves with Monte Carlo counterfactual regret minimization
(MCCFR), the approach behind Pluribus, and the site serves the result.

| Bot | How it plays |
| --- | --- |
| **RiverMind Hard** | The trained champion for the table’s size: heads-up at two seats, six-max at three to six, and a nine-seat model built on the six-seat champion at seven to nine |
| **RiverMind Medium** | Plays each hand as Hard half the time and as Easy otherwise |
| **RiverMind Easy** | Hand-written rules: raises strong hands, folds weak ones and rarely bluffs |
| **Calling bot**, **Random bot** | The baselines: one checks or calls almost anything, the other picks any legal action |

A model is served only after it passes a promotion gate: in duplicate matches,
where each deal is played twice with the seats swapped so that luck largely
cancels, the lower end of its 95% interval must be above zero against both
RiverMind Easy and the calling bot, and against the champion it would replace.
The gate must hold twice, for the trained checkpoint and for the rounded
strategy the site actually plays. These are the champions on 2026-11-30, in
big blinds won per 100 hands by the served strategy, over 20,000 duplicate
deals each at 100 big blinds:

| Format | Champion | Training iterations | Against RiverMind Easy | Against the calling bot | Evaluations |
| --- | --- | --- | --- | --- | --- |
| Heads-up | `hu-m1-s0-1024m` | 1,024,000,000 | +58.79 (+50.09 to +67.48) | +224.92 (+208.64 to +241.20) | [checkpoint](docs/evaluations/hu-m1-s0-1024m.md), [served](docs/evaluations/hu-m1-s0-1024m-served.md) |
| 6-max | `6max-s1-s0-3600m` | 3,600,000,000 | +20.30 (+15.02 to +25.59) | +596.27 (+540.14 to +652.41) | [checkpoint](docs/evaluations/6max-s1-s0-3600m.md), [served](docs/evaluations/6max-s1-s0-3600m-served.md) |
| 9-max | `9max-o1-e50-s0` | 30,000,000 | +9.13 (+4.61 to +13.64) | +1219.28 (+1174.99 to +1263.57) | [checkpoint](docs/evaluations/9max-o1-e50-s0.md), [served](docs/evaluations/9max-o1-e50-s0-served.md) |

[docs/models.md](docs/models.md) is the registry: every champion and every run
put to the gate, with the hashes of its files, so each report can be
reproduced from its recorded inputs. [docs/bots.md](docs/bots.md) covers the
design, the card abstraction, training and evaluation.

## What RiverMind is

- **Play money only, forever.** Chips can never be bought, sold, cashed out or transferred for value, and the site says so.
- **Bots are honest.** They are always labelled, never pose as people, and their strength claims come from published evaluations.
- **The server decides.** It owns the deck, turn order, validation and payouts. Each browser sees only its own seat’s cards.
- **Fair dealing.** Live tables shuffle with the operating system’s cryptographic randomness. Seeded generators are only for tests, training and evaluation. The site’s [fairness page](https://rivermindpoker.com/fairness) explains how dealing works.
- **Guests, not accounts.** Players stay anonymous with a signed session cookie until at least 1.0.
- **Voice the site cannot hear.** Table voice is end-to-end encrypted with no unencrypted fallback, and nothing is recorded, transcribed or stored.
- **Self-hosted, with no third-party tracking.** No ads, no analytics services and no trackers.

### What it is not

- Not real-money gambling, and never will be.
- No sign-in or user accounts before 1.0.
- No free-text chat in 1.0, only preset reactions.
- No bot that pretends to be a person, and no strength claim without an evaluation behind it.

## Status and roadmap

**Version 1.0.0, live and in maintenance mode.** The site at
[rivermindpoker.com](https://rivermindpoker.com) and the native iPhone app
(version 1.0.0, build 12 on TestFlight) are released with the current promoted
champions (`hu-m1-s0-1024m`, `6max-s1-s0-3600m`, `9max-o1-e50-s0`). Active Rust
poker solver engineering has moved to FeltPrep (D-33).

[BUILD.md](BUILD.md) records the maintenance state and optional post-1.0
backlog, and [docs/roadmap.md](docs/roadmap.md) explains why the phases came in
this order.

| Phase | What | Status |
| --- | --- | --- |
| 0 | Prototype and foundation: training repairs, a bot baseline, a server-owned table, self-hosting | Done |
| 1 | SvelteKit client, with browser tests in Chromium, Firefox and WebKit, and CI | Done |
| 2 | No-limit hold’em engine for 2 to 9 seats: rules, fixtures, property tests, fuzzing, hand histories | Done |
| 3 | Table server v2: multi-seat tables in PostgreSQL, action clocks, the live cutover | Done |
| 4 | Multiplayer and identity: guests, play-chip wallets, the lobby, safety controls, fair dealing | Done |
| 4B | TypeScript stack migration: SvelteKit on Node, Tailwind CSS 4, Drizzle | Done |
| 4C | Table voice, end-to-end encrypted with SFrame under MLS keys | Done |
| 5A | One-click practice, an evaluated heads-up opponent, replay from the table | Done |
| 5B | 6-max and 9-max bots, difficulty levels | Done |
| 5C | A clean, professional look, now the site’s only one | Done |
| 5D | A native iPhone app on TestFlight, with cross-play | Done (1.0.0 build 12 on TestFlight; public App Store declined, D-34) |
| 6 | The rest of the site: stats, settings, acting ahead of the turn, accessibility, content pages, friend invites | Done |
| 6A | Fixes from a code review | Done |
| 7 | Hardening and the 1.0 release: monitoring, backups, a load test, a security review | Done (`v1.0.0` released 2026-12-03) |
| 8 | After 1.0: a guest transfer code, “What would Hard do?” in replay, shared replay links | Optional post-1.0 backlog |
| 9 | Much stronger bots: better measurement, a Rust core and trainer, real-time search | Deferred (D-33): Rust core, trainer and CLI complete; further solver R&D moved to FeltPrep |

## How it works

| Layer | What runs |
| --- | --- |
| Pages and assets | SvelteKit 3, Svelte 5 and strict TypeScript on Node through `adapter-node` |
| Styling | Tailwind CSS 4 on the site’s own theme, one look drawn in CSS and SVG |
| Table server and API | TypeScript in the same Node server, with the `/ws` WebSocket on the same port |
| Game engine | A TypeScript engine kept byte-identical to the Rust reference engine by differential tests |
| Bots | Trained and evaluated offline in Rust, exported as serving bundles that Node reads and checks against the registry |
| Database | PostgreSQL 18 with Drizzle ORM migrations |
| Table voice | SFrame (RFC 9605) under MLS (RFC 9420) keys, relayed by a mediasoup service that cannot decrypt it |
| iPhone app | Swift and SwiftUI on the same protocol, API and voice signalling as a browser |
| Hosting | The owner’s server, with Caddy for HTTPS and systemd services |

Hands follow the written [no-limit rules](docs/rules.md). The engines are pure:
states are immutable and randomness comes only from the caller, so every hand
can be replayed exactly. Table voice is described in
[docs/voice.md](docs/voice.md), the site’s look in
[docs/design.md](docs/design.md), and the security review in
[docs/security-review.md](docs/security-review.md).

## Play locally

The browser game is the no-limit game from the live site. Build the SvelteKit
client once, with Node and pnpm as in
[CONTRIBUTING.md](CONTRIBUTING.md#sveltekit-client), and start the Node server,
which serves the pages, the API and the tables.

```sh
cd web
pnpm install --frozen-lockfile && pnpm build
PORT=8000 ORIGIN=http://127.0.0.1:8000 RIVERMIND_API=1 pnpm start
```

Open http://127.0.0.1:8000, choose the seats, bots, blinds and buy-in, and sit
down. A reload or dropped connection rejoins your table. Set `DATABASE_URL` to
a migrated PostgreSQL database ([CONTRIBUTING.md](CONTRIBUTING.md#postgresql))
to keep tables, mid-hand included, across server restarts.

The offline work (the bots' card tables, training, search and evaluation) is
Rust, in `crates/`, on the toolchain `crates/rust-toolchain.toml` pins, as is
the reference engine with its hand-worked rule hands. The project's first
Python engine and tools were ported to Rust and deleted.

## Repository layout

```text
rivermind-poker/
├── AGENTS.md, BUILD.md, CONTRIBUTING.md   How work is done, where it stands, how to develop
├── web/                    The site: SvelteKit app, its Node server and the TypeScript serving code
│   ├── src/lib/nl/         The lobby and no-limit table UI
│   ├── src/lib/engine/     Browser-safe cards and hand evaluator
│   ├── src/lib/server/     Server-only code: engine, bots, tables, API, voice, Drizzle schema
│   ├── src/lib/voice/      Table voice in the browser: SFrame, the MLS group, signalling
│   ├── server/             The Node server: SvelteKit's handler plus the /ws WebSocket
│   ├── drizzle/            SQL migrations
│   └── e2e/                Playwright tests
├── crates/                 The Rust core: the reference engine, card tables, training, search, evaluation, bundles
├── ios/                    The iPhone app: SwiftUI screens and the RiverMindKit package
├── deploy/                 systemd units, the Caddy site, database setup and the update script
├── docs/                   Rules, bots, design, voice, the app, roadmap, evaluations and build history
└── artifacts/              Generated card tables, checkpoints and bundles (ignored by Git)
```

## Develop

[CONTRIBUTING.md](CONTRIBUTING.md) covers the engine, the database, training and evaluation, the table server, the client, voice, the iPhone app and deploys. The two main test suites, which CI runs, are:

```sh
(cd crates && cargo test)
(cd web && pnpm check && pnpm lint && pnpm test && pnpm build && pnpm e2e)
```

The database tests need a disposable PostgreSQL database whose name contains `test` ([how](CONTRIBUTING.md#postgresql)). The bots’ tools are Rust binaries built by `cargo build --release` in `crates/`: `tables` for card tables, `mccfr-train` for training and `blueprint` for evaluation, export and promotion. The short-deck prototype RiverMind started from (`poker_ai`, with its terminal client) was removed at P7.6 and is in Git history.

| Area | Start here |
| --- | --- |
| No-limit rules, with worked examples | [docs/rules.md](docs/rules.md) |
| Reference engine, hand histories and fuzzing | [crates/rivermind-core](crates/rivermind-core/) |
| Bots, card tables, blueprint training and evaluation | [crates/rivermind-core](crates/rivermind-core/) and [docs/bots.md](docs/bots.md) |
| Published bot evaluations | [docs/evaluations](docs/evaluations/) |
| Champions and promotion decisions | [docs/models.md](docs/models.md) |
| SvelteKit client, Node server and TypeScript ports | [web](web/) |
| Table voice | [docs/voice.md](docs/voice.md) |
| The iPhone app | [ios](ios/) and [docs/ios.md](docs/ios.md) |
| The look and the design kit | [docs/design.md](docs/design.md) and [web/scripts/art](web/scripts/art/) |
| Live site operations | [deploy](deploy/) and [CONTRIBUTING.md](CONTRIBUTING.md#deploy-rivermindpokercom) |

[AGENTS.md](AGENTS.md) is the working manual for anyone changing the code, people and coding agents alike. The source is on [GitHub](https://github.com/dunamismax/rivermind-poker) and [Codeberg](https://codeberg.org/dunamismax/rivermind-poker).

## Feedback

Bug reports and ideas are welcome as issues on [GitHub](https://github.com/dunamismax/rivermind-poker/issues) or [Codeberg](https://codeberg.org/dunamismax/rivermind-poker/issues). The [Code of Conduct](CODE_OF_CONDUCT.md) applies.

## Origins and license

RiverMind started with a copy of Keith Lee’s Pluribus-inspired repository, which builds on the Poker AI implementation by Leon Fedden, Colin Manko and contributors. These projects implement published research ideas independently. The hand evaluator derives from Will Drevo’s Deuces. [Starting source](https://github.com/keithlee96/pluribus-poker-AI/tree/73fb394b26623c897459ffa3e66d7a5cb47e9962) · [Original Poker AI project](https://github.com/fedden/poker_ai) · [Deuces](https://github.com/worldveil/deuces)

On November 18, 2026, RiverMind introduced its own packaging, command-line entry point and training fixes. RiverMind Poker uses the same GNU General Public License, version 3 or later. The original project’s license file added an indemnification section to that license; it is kept, word for word, as a separate notice. The evaluator retains its MIT notice, the SFrame test vectors copied from RFC 9605 carry the IETF Trust’s, the MLS test-vector runners adapted from ts-mls carry its MIT notice, the voice code’s word list, BIP-39’s English one, carries python-mnemonic’s, and table voice’s noise suppression, RNNoise in WebAssembly through web-noise-suppressor, carries the MIT, Apache 2.0 and BSD notices of its three parts. The prototype's own code was removed at P7.6; its notice stays for what descends from it. The packages the site's pages and the app's voice page bundle (Svelte, mediasoup-client, ts-mls and what they import) are listed with their MIT and ISC notices in a file each client build writes and checks, served at `/third-party-notices.txt` and carried in the app; the server's own packages run only on the host and are not distributed. [GPL license](LICENSE) · [Poker AI additional terms](licenses/Poker-AI-additional-terms.txt) · [Deuces notice](licenses/Deuces.txt) · [RFC 9605 notice](licenses/RFC9605.txt) · [ts-mls notice](licenses/ts-mls.txt) · [python-mnemonic notice](licenses/python-mnemonic.txt) · [noise suppression notices](licenses/web-noise-suppressor.txt) · [bundled packages' notices](licenses/browser-packages.txt)

The site’s interface art is original to this project. Its deck is drawn after the code-drawn cards of the owner’s FeltPrep project, whose artwork is otherwise reserved; the owner contributes these card drawings to RiverMind under GPL-3.0-or-later. [Deck notice](licenses/FeltPrep-cards.txt)
