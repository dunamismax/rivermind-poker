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
- **Review and train on any hand you played.** Step through finished hands
  action by action, from “Your hands” or from the table without leaving your
  seat, next to your stats (hands, net chips, VPIP, PFR and big blinds won per
  100). In practice and replay, the built-in **Strategy Trainer** offers
  blueprint coaching (“What would Hard do?”), focused spot drills, and
  “Play it again from here” against Hard or `RiverMind Lifelike` (never active
  at competitive tables).
- **Bots that say what they are.** Every bot is labelled, and every claim
  about how well one plays links to a published, reproducible evaluation.
- **Fair dealing.** The server owns the deck and shuffles it with the
  operating system’s cryptographic randomness. Your browser is sent your own
  cards and the board, never anyone else’s.
- **Safe by default.** No free-text chat, only preset reactions, and you can
  mute, block or report anyone at your table.
- **Made to be comfortable.** Keyboard shortcuts (`F` folds, `C` checks or
  calls, `R` raises, `1` to `5` pick a bet size), acting ahead of your turn,
  settings for motion and sound, automated WCAG 2.2 AA accessibility checks,
  and tables that survive a reload, a dropped connection and a server restart,
  mid-hand included.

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
and no third-party SDKs. Version 1.0.0 (build 14) is distributed through
TestFlight only (no public App Store submission, D-34); [docs/ios.md](docs/ios.md)
is its design.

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
- **Guests, not accounts.** Players stay anonymous with a signed session cookie until at least 1.0.
- **Voice the site cannot hear.** Table voice is end-to-end encrypted with no unencrypted fallback, and nothing is recorded, transcribed or stored.
- **Self-hosted, with no third-party tracking.** No ads, no analytics services and no trackers.

### What it is not

- Not real-money gambling, and never will be.
- No sign-in or user accounts before 1.0.
- No free-text chat in 1.0, only preset reactions.
- No bot that pretends to be a person, and no strength claim without an evaluation behind it.

## Status and roadmap

**Version 1.0.0 is live, with active post-1.0 bot R&D and a four-bot lineup (D-35).**
The site at [rivermindpoker.com](https://rivermindpoker.com) and the native iPhone app
(version 1.0.0, build 14 on TestFlight; no public App Store submission, D-34) run on the
single clean 2D look (D-18, D-36) and serve coherent **RiverMind Easy**, coherent
**RiverMind Medium**, **RiverMind Hard** (with heads-up real-time river search and
in-memory safe session adaptation), **`RiverMind Lifelike`** (with six named cardroom
personas), and the practice/replay **Strategy Trainer**.

[BUILD.md](BUILD.md) tracks the active remaining bot training, multiway search promotion,
and playtest work alongside the optional post-1.0 backlog, and
[docs/roadmap.md](docs/roadmap.md) explains the architecture and phase order.

| Phase | What | Status |
| --- | --- | --- |
| 0–7 | Engine, SvelteKit/Node/PostgreSQL stack, E2E table voice, clean 2D look, native iOS TestFlight app, stats/settings/a11y/invites, hardening and `v1.0.0` release | Done (`v1.0.0` released 2026-12-03; iOS TestFlight-only, D-34) |
| 8 | Table & iOS Essentials (rescoped, D-37): voluntary mucking (`P8.1`, Show/Muck in Web & iOS) and background native iOS E2E voice (`P8.2`) | Active (`P8.1` voluntary mucking, `P8.2` background native iOS voice) |
| 9 | Pinnacle Hard & rebuilt blueprints (resumed, D-35/D-37): Rust core/trainer/mmap (`P9.3`), HU river search (`P9.12`), safe session adaptation (`P9.15`), potential-aware EMD & 200 bb v2 abstractions (`P9.13`), multiway depth-limited search (`P9.14`), ReBeL value network (`P9.6`), open research write-up (`P9.10`) | Active: `P9.1`–`P9.3c`, `P9.11`, `P9.12`, `P9.15` done; `P9.13` v2 runs, `P9.14` gate, `P9.6` & `P9.10` remaining |
| 10 | Coherent Easy & Medium (`P10.2`), CC-BY-4.0 PHH human prior (`P10.1`), `RiverMind Lifelike` via `piKL` with cardroom personas (`P10.3`/`P10.4`), Strategy Trainer (`P10.6`), structured poker-player playtest loop (`P10.5`) | Active: `P10.1`, `P10.2`, `P10.3` core, `P10.4`, `P10.6` live; `P10.3` v2 re-eval & `P10.5` playtest iteration remaining |
| 11 | Accounts (Google Auth), custom usernames, play-chip reloads, leaderboards, rich stats/graphs, friends & invites, push notifications, and play-money Sit-and-Go / MTT tournaments (`P11.1`–`P11.6`, D-37) | In progress: sign-in, reloads, leaderboards, stats, friends and Sit & Go tournaments are live; push notifications and multi-table tournaments to come (strictly D-1 play money only, Q-6 zero tracking) |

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
