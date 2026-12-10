<div align="center">

<a href="https://rivermindpoker.com"><img src="web/static/favicon.svg" alt="" width="88" height="88"></a>

# RiverMind Poker

**Free no-limit Texas hold’em against honest poker bots and other people, for
play money only: cash tables, tournaments, home games and a built-in strategy
trainer. Nothing to install, no sign-up needed, and chips that can never be
bought, sold or cashed out.**

## [Play at rivermindpoker.com &rarr;](https://rivermindpoker.com)

[How to play](https://rivermindpoker.com/learn) &middot;
[Hand rankings](https://rivermindpoker.com/hand-rankings) &middot;
[The bots](https://rivermindpoker.com/bots) &middot;
[Fair dealing](https://rivermindpoker.com/fairness)

Free &middot; Open source &middot; No sign-up needed &middot; Play money only &middot; No ads or third-party trackers

[![Test](https://github.com/dunamismax/rivermind-poker/actions/workflows/test.yml/badge.svg)](https://github.com/dunamismax/rivermind-poker/actions/workflows/test.yml)

<br>

<a href="https://rivermindpoker.com">
  <img src="docs/screenshots/table.png" alt="A six-seat RiverMind Poker table on the flop: five labelled bots still in the hand, the board showing an eight, a two and an ace, the player holding ace-eight for two pair, and bet sizes, Check and Bet beside the seat tools and the hand log." width="900">
</a>

</div>

## The game

**[rivermindpoker.com](https://rivermindpoker.com) is no-limit Texas hold’em
at tables of 2 to 9 seats**, in a desktop or phone browser. You sit down at
once as an anonymous guest with a wallet of play chips and play against other
people, labelled bots, or both.

- **Play in one click.** “Play now” seats you at the busiest open table, or
  starts one with bots. “Practice vs bots” deals a heads-up hand at once, at
  any balance, without touching your wallet; the Practice tab has 2, 6 or 9
  seats, 20 to 200 big blinds deep, and every bot. “Start a table” lets you
  choose the seats, the bots, the blinds, the antes and the buy-in.
- **Find a game, or bring your own.** The lobby lists open tables, with quick
  seat, filters and waitlists, and you can play up to four tables at once. A
  private table is not listed: you send its invite link, bots keep the seats
  warm until your friends come, and as host you can pause the game, add or
  remove bots, and offer Run It Twice and rabbit hunting.
- **Tournaments.** Sit & Gos and multi-table tournaments for play chips, with
  an always-visible clock and standings, knockout bounties, late registration,
  re-entry and add-ons, scheduled starts, and bots that play the bubble by ICM.
- **Talk at the table.** People seated together can join live table voice. It
  is end-to-end encrypted, so the site relays sound it cannot hear, and
  nothing is recorded or stored.
- **Review every hand you played.** Step through finished hands action by
  action, from “Your hands” or from the table without leaving your seat.
  Filter, bookmark, tag and annotate them, export them as hand histories, or
  paste in a hand played elsewhere.
- **See where your chips go.** Your stats and a graph of what play won, split
  into showdown and non-showdown winnings and all-in EV, ten leak metrics and
  a leak finder that links each leak to a drill. Leaderboards rank signed-in
  players by what play won them, never by free chips.
- **Train.** In practice and replay, the **Strategy Trainer** coaches each
  decision (“What would Hard do?”), with a 13 × 13 range matrix, ten drill
  packs with spaced repetition, and “Play it again from here” against Hard or
  `RiverMind Lifelike`. It is never active at competitive tables.
- **Bots that say what they are.** Every bot is labelled, and every claim
  about how well one plays links to a published, reproducible evaluation.
- **Fair dealing.** The server owns the deck and shuffles it with the
  operating system’s cryptographic randomness. Your browser is sent your own
  cards and the board, never anyone else’s, and every hand’s deal can be
  checked afterwards against a commitment shown at the table.
- **Friends and clubs, if you want them.** Signing in with Google is optional.
  It adds a username, friends you can invite to your table, and invite-only
  home-game clubs with their own tables, tournaments and season standings.
- **Safe by default.** No free-text chat, only preset reactions, and you can
  mute, block or report anyone at your table. Private notes and colour tags on
  other players are yours alone.
- **Made to be comfortable.** Keyboard shortcuts (`F` folds, `C` checks or
  calls, `R` raises, `1` to `5` pick a bet size), acting ahead of your turn,
  amounts in chips or big blinds, four felts, two- or four-colour decks,
  settings for motion and sound, automated WCAG 2.2 AA accessibility checks,
  and tables that survive a reload, a dropped connection and a server restart,
  mid-hand included.

<table>
  <tr>
    <td width="50%">
      <a href="https://rivermindpoker.com">
        <img src="docs/screenshots/lobby.png" alt="The lobby: Play now and Practice vs bots, each one click to a hand; tabs for the cash tables, practice and tournaments; Start a table, Play with a friend and the list of open tables; the guest's play chips and daily bonus.">
      </a>
      <p align="center"><sub>The lobby: a hand in one click, then the cash tables, practice and tournaments</sub></p>
    </td>
    <td width="50%">
      <a href="https://rivermindpoker.com/hands">
        <img src="docs/screenshots/replay.png" alt="Your hands: the guest's stats, and a finished hand opened at its result with the board, the winning pair of jacks, and buttons to step through it street by street or decision by decision.">
      </a>
      <p align="center"><sub>Every hand you played, step by step</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <a href="https://rivermindpoker.com/stats">
        <img src="docs/screenshots/stats.png" alt="Your analytics: all-in EV, showdown and non-showdown winnings, a graph of what play won over twelve hands, ten leak metrics and the leak finder.">
      </a>
      <p align="center"><sub>Your results, your graph and your leaks</sub></p>
    </td>
    <td width="50%">
      <a href="https://rivermindpoker.com">
        <img src="docs/screenshots/tournament.png" alt="A twelve-player knockout tournament at its first hand: the level, the clock, the average stack and the player's place in the bar, and a bounty under every seat.">
      </a>
      <p align="center"><sub>Tournaments, with knockout bounties</sub></p>
    </td>
  </tr>
  <tr>
    <td width="50%">
      <a href="https://rivermindpoker.com/bots">
        <img src="docs/screenshots/bots.png" alt="The bots page: how RiverMind Hard's heads-up champion was measured, and a table of its results against each opponent with 95% intervals.">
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

RiverMind Poker is also a native iPhone and iPad app, written in Swift and
SwiftUI. It is one more client of the same server, so people in the app and
people in any browser share every table, tournament, invite and voice room.
Its table voice is native and end-to-end encrypted like the site’s, and goes
on with the screen locked; an optional Live Activity shows your turn on the lock
screen.
It has no purchases, no ads and no third-party SDKs. Version 1.0.0 (build 25)
was rejected in App Review only because a simulated-gambling app must come from an
organization's developer account; it returns once the owner's is one (D-44), to be
released as an unlisted App Store app reached by its link (D-43);
[docs/ios.md](docs/ios.md) is its design.

<table>
  <tr>
    <td width="25%"><a href="docs/ios.md"><img src="docs/screenshots/iphone-lobby.png" alt="The iPhone app's lobby: Play now and Practice vs bots, each one tap to a hand; rows for the practice choices and the tournaments; Start a table and Play with a friend."></a></td>
    <td width="25%"><a href="docs/ios.md"><img src="docs/screenshots/iphone-table.png" alt="A six-seat table in the iPhone app before the flop, with labelled bots, the player's cards, the pot, bet sizes and Fold, Call and Raise buttons."></a></td>
    <td width="25%"><a href="docs/ios.md"><img src="docs/screenshots/iphone-replay.png" alt="A finished hand in the iPhone app: buttons to step through it street by street, the coach's verdict on each street, its result, the board and each seat's outcome."></a></td>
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
| **RiverMind Hard** | The trained champion for the table’s size: heads-up (`hu-m2-s0-3500m`) with real-time turn + river search backed by a learned PBS value network and exploitability-bounded in-memory session adaptation ([turn search](docs/evaluations/hu-m2-s0-3500m-turn-search-r500-32k-10k.md), [PBS value net](docs/evaluations/p9-6-pbs-value-net.md), [adaptation](docs/evaluations/p9-15-safe-adaptation.md)), six-max (`6max-s2-s0-6000m`) at three to six seats, and nine-max (`9max-s2-s0-12000m`) with real-time multiway search at seven to nine ([multiway search](docs/evaluations/9max-s2-s0-12000m-mw-search-10k.md)) |
| **RiverMind Lifelike** | Human-like AI combining self-play blueprints with a behavioral prior trained on openly licensed CC-BY-4.0 human hand histories via KL-regularized search (`piKL` at τ = 0.50), with six distinct named cardroom personas held per session and entropy-calibrated pacing ([report](docs/evaluations/pikl-lifelike-pareto.md)) |
| **RiverMind Medium** | A single coherent intermediate regular built over each format’s champion blueprint with realistic cash-game sizing, sitting strictly between Easy and Hard at 2, 6 and 9 seats ([report](docs/evaluations/easy-medium-v2.md)) |
| **RiverMind Easy** | Coherent stochastic recreational opponent calibrated from open human play: position- and limper-aware raises, stack-aware shove defense, selective bluffs, and readable leaks ([report](docs/evaluations/easy-medium-v2.md)) |
| **Calling bot**, **Random bot** | The baselines: one checks or calls almost anything, the other picks any legal action |

A trained blueprint is served only after it passes a promotion gate: in duplicate matches,
where each deal is played twice with the seats swapped so that luck largely
cancels, the lower end of its 95% interval must be above zero against both
RiverMind Easy and the calling bot, and against the champion it would replace.
The gate must hold twice, for the trained checkpoint and for the rounded
strategy the site actually plays. These are the live champions in
big blinds won per 100 hands by the served strategy, over 20,000 duplicate
deals each at 100 big blinds (historical pre-P10.2 evaluations played the frozen
legacy Easy probe `heuristic_v1`; current Easy/Medium, Lifelike, and Hard
adaptation reports are linked above):

| Format | Champion | Training iterations | Against RiverMind Easy | Against the calling bot | Evaluations |
| --- | --- | --- | --- | --- | --- |
| Heads-up | `hu-m2-s0-3500m` | 3,500,032,000 | +77.10 (+67.11 to +87.08) | +224.75 (+214.43 to +235.07) | [checkpoint](docs/evaluations/hu-m2-s0-3500m.md), [served](docs/evaluations/hu-m2-s0-3500m-served.md) |
| 6-max | `6max-s2-s0-6000m` | 6,000,000,000 | +73.96 (+62.36 to +85.55) | +644.89 (+585.14 to +704.64) | [checkpoint](docs/evaluations/6max-s2-s0-6000m.md), [served](docs/evaluations/6max-s2-s0-6000m-served.md) |
| 9-max | `9max-s2-s0-12000m` | 12,000,000,000 | +58.20 (+47.73 to +68.67) | +262.77 (+212.51 to +313.02) | [checkpoint](docs/evaluations/9max-s2-s0-12000m.md), [served](docs/evaluations/9max-s2-s0-12000m-served.md) |

The heads-up value is over 50,000 deals. None of the three is shown to beat the
champion it replaced: each came out even head to head (`+1.09`, `−2.58` and
`−2.92`, every interval spanning zero) and was promoted by the owner's override
(D-38, D-40) because it passed every other check, the exploitability rule
included. The nine-seat model also has open defects that its
[audit](docs/evaluations/9max-s2-s0-12000m-audit.md) publishes: its big blind
calls too few early shoves, and it sometimes calls an open-shove with junk.

[docs/models.md](docs/models.md) is the registry: every champion and every run
put to the gate, with the hashes of its files, so each report can be
reproduced from its recorded inputs. [docs/bots.md](docs/bots.md) covers the
design, the card abstraction, training and evaluation.

## What RiverMind is

- **Play money only, forever.** Chips can never be bought, sold, cashed out or transferred for value, and the site says so.
- **Bots are honest.** They are always labelled, never pose as people, and their strength claims come from published evaluations.
- **The server decides.** It owns the deck, turn order, validation and payouts. Each browser sees only its own seat’s cards.
- **Fair dealing.** Live tables shuffle with the operating system’s cryptographic randomness. Seeded generators are only for tests, training and evaluation. The site’s [fairness page](https://rivermindpoker.com/fairness) explains how dealing works.
- **Guests first, accounts optional.** Anyone can play at once as an anonymous guest with a signed session cookie. Signing in with Google is optional, and only adds a username, friends, clubs and a place on the leaderboards.
- **Voice the site cannot hear.** Table voice is end-to-end encrypted with no unencrypted fallback, and nothing is recorded, transcribed or stored.
- **Self-hosted, with no third-party tracking.** No ads, no analytics services and no trackers.
- **Measured, not assumed.** Engines and bots are checked against their references byte for byte, and every evaluation can be reproduced from its recorded inputs.

### What it is not

- Not real-money gambling, and never will be.
- No account needed: signing in is optional, and a guest can always play.
- No free-text chat, at tables or in clubs, only preset reactions.
- No bot that pretends to be a person, and no strength claim without an evaluation behind it.

## Status and roadmap

**Version 1.0.0 was released on 2026-12-03, and the site has kept growing
since.** [rivermindpoker.com](https://rivermindpoker.com) and the native app
(version 1.0.0, build 25, on TestFlight; the unlisted App Store release waits for an
organization developer account, D-43 and D-44)
run on one clean 2D look (D-18, D-36) and serve four trained bots, **RiverMind
Easy**, **Medium**, **Hard** and **`RiverMind Lifelike`**, at 2 to 9 seats.
Since 1.0 the site has gained optional accounts, leaderboards and analytics,
friends and clubs, tournaments, home-game controls, multi-tabling, the hand
history studio and the Strategy Trainer, and Hard now searches in real time
heads-up and at nine seats.

[BUILD.md](BUILD.md) tracks what is left: the owner’s checks on real phones, a
structured playtest, and the remaining bot research. [docs/roadmap.md](docs/roadmap.md)
explains the architecture and the order of the phases, and
[docs/rivermind-ai-technical-report.md](docs/rivermind-ai-technical-report.md)
describes the AI in full.

| Phase | What | Status |
| --- | --- | --- |
| 0–7 | Engine, the SvelteKit, Node and PostgreSQL stack, end-to-end encrypted table voice, the clean 2D look, the native iPhone app, stats, settings, accessibility, invites, hardening and the `v1.0.0` release | Done (`v1.0.0`, 2026-12-03; the app on TestFlight only, D-34) |
| 8 | Table and app essentials (D-37): voluntary mucking (Show or Muck), and native end-to-end encrypted voice in the app that goes on in the background | Built and live; background voice awaits the owner’s check on a real phone |
| 9 | Pinnacle Hard and rebuilt blueprints (D-35): the Rust core, trainer and memory-mapped serving, heads-up river and turn search on a learned value network, safe session adaptation, the v2 abstractions and blueprints at 2, 6 and 9 seats, multiway search, and the technical report | Live: every v2 champion, heads-up turn and river search, nine-seat multiway search. Left: publishing the report outside the repository, and the head-to-head exit checks the six- and nine-seat models have not passed without the owner’s waiver |
| 10 | Coherent Easy and Medium, a human prior from CC-BY-4.0 hand histories, `RiverMind Lifelike` with six cardroom personas, and the Strategy Trainer | Live; a structured playtest with poker players is left |
| 11 | Optional Google accounts, usernames, play-chip reloads, leaderboards, stats and graphs, friends and invites, push notifications, and Sit & Go and multi-table tournaments (D-37; play money only, no tracking) | Live; sign-in in the app and push notifications await the owner’s check on a real phone |
| 12 | Bug fixes, security hardening and operations: bounded resources, rate limits, structured logs and metrics | Done (2026-12-06) |
| 13 | Table ergonomics, feel and multi-tabling: big-blind amounts, street-aware bet sizes, smarter pre-actions, sounds, felts and decks, sit out next big blind, auto-top-up, antes and 200 big blind tables | Done (2026-12-07) |
| 14 | Home games, player notes and clubs: host controls, Run It Twice, rabbit hunting, private notes and tags, invite-only clubs | Done (2026-12-07) |
| 15 | The hand history studio, deep leak analytics, and coaching on an exact postflop solver | Done (2026-12-07) |
| 16 | The complete tournament experience (clock, bounties, lobby, late registration, re-entry, scheduled tournaments) and Live Activities in the app | Done (2026-12-07) |
| 17 | All bots served from the Rust core, tournament play by ICM, and multi-street search | Done (2026-12-08) |

## How it works

| Layer | What runs |
| --- | --- |
| Pages and assets | SvelteKit 3, Svelte 5 and strict TypeScript on Node through `adapter-node` |
| Styling | Tailwind CSS 4 on the site’s own theme, one look drawn in CSS and SVG |
| Table server and API | TypeScript in the same Node server, with the `/ws` WebSocket on the same port |
| Game engine | A TypeScript engine kept byte-identical to the Rust reference engine by differential tests |
| Bots | Trained and evaluated offline in Rust and served by the same Rust core, as a native addon to the Node server that maps each serving bundle from disk and checks it against the registry |
| Database | PostgreSQL 18 with Drizzle ORM migrations |
| Table voice | SFrame (RFC 9605) under MLS (RFC 9420) keys, relayed by a mediasoup service that cannot decrypt it |
| iPhone app | Swift and SwiftUI on the same protocol, API and voice signalling as a browser, with native WebRTC voice |
| Hosting | The owner’s server, with Caddy for HTTPS and systemd services |

Hands follow the written [no-limit rules](docs/rules.md). The engines are pure:
states are immutable and randomness comes only from the caller, so every hand
can be replayed exactly. Table voice is described in
[docs/voice.md](docs/voice.md), the site’s look in
[docs/design.md](docs/design.md), and the security review in
[docs/security-review.md](docs/security-review.md).

## Play locally

The browser game is the no-limit game from the live site. Build the SvelteKit
client and the bots’ Rust addon once, with Node, pnpm and Rust as in
[CONTRIBUTING.md](CONTRIBUTING.md#sveltekit-client), and start the Node server,
which serves the pages, the API and the tables.

```sh
cd web
pnpm install --frozen-lockfile && pnpm build && pnpm native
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
│   ├── src/lib/server/     Server-only code: engine, bot serving, tables, tournaments, API, voice, Drizzle schema
│   ├── src/lib/voice/      Table voice in the browser: SFrame, the MLS group, signalling
│   ├── server/             The Node server: SvelteKit's handler plus the /ws WebSocket
│   ├── drizzle/            SQL migrations
│   └── e2e/                Playwright tests
├── crates/                 The Rust core: the reference engine, card tables, training, search, evaluation, bundles, the Node addon
├── ios/                    The iPhone app: SwiftUI screens, the RiverMindKit package, native voice and MLS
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

On November 18, 2026, RiverMind introduced its own packaging, command-line entry point and training fixes. RiverMind Poker uses the same GNU General Public License, version 3 or later. The original project’s license file added an indemnification section to that license; it is kept, word for word, as a separate notice. The evaluator retains its MIT notice, the SFrame test vectors copied from RFC 9605 carry the IETF Trust’s, the MLS test-vector runners adapted from ts-mls carry its MIT notice, the voice code’s word list, BIP-39’s English one, carries python-mnemonic’s, and table voice’s noise suppression, RNNoise in WebAssembly through web-noise-suppressor, carries the MIT, Apache 2.0 and BSD notices of its three parts. The prototype's own code was removed at P7.6; its notice stays for what descends from it. The packages the site's pages and the app's voice page bundle (Svelte, mediasoup-client, ts-mls and what they import) are listed with their MIT and ISC notices in a file each client build writes and checks, served at `/third-party-notices.txt` and carried in the app; the server's own packages run only on the host and are not distributed. [GPL license](LICENSE) · [Poker AI additional terms](licenses/Poker-AI-additional-terms.txt) · [Deuces notice](licenses/Deuces.txt) · [RFC 9605 notice](licenses/RFC9605.txt) · [ts-mls notice](licenses/ts-mls.txt) · [python-mnemonic notice](licenses/python-mnemonic.txt) · [noise suppression notices](licenses/web-noise-suppressor.txt) · [bundled packages' notices](licenses/browser-packages.txt) · [the app's native voice notices](licenses/native-voice.txt) · [the Rust addon's crates](licenses/rust-crates.txt) · [FeltPrep solver engine notice](licenses/FeltPrep-MIT.txt) · [PHH dataset notice](licenses/PHH-dataset.txt)

The site’s interface art is original to this project. Its deck is drawn after the code-drawn cards of the owner’s FeltPrep project, whose artwork is otherwise reserved; the owner contributes these card drawings to RiverMind under GPL-3.0-or-later. [Deck notice](licenses/FeltPrep-cards.txt)
