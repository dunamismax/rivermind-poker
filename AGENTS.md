# Working on RiverMind Poker

The working manual for every coding agent, and every person, who changes this repository. Read it before you change anything, then read **Now** in [BUILD.md](BUILD.md). BUILD.md says what to build and records where work stands; this file says how to work. When they disagree about what to build, BUILD.md wins. When they disagree about how to work, this file wins.

> **No AI attribution, ever.** Commit messages, tags, release notes, code, comments, docs and file headers never mention Claude, Anthropic, ChatGPT, OpenAI or any other AI tool. No `Co-Authored-By` trailers, no “Generated with …” lines, no tool signatures. Use the configured git identity and never change git config. Re-read every commit message before committing and remove anything your tooling added by default.

Contents:

1. [What RiverMind is](#1-what-rivermind-is)
2. [Session workflow](#2-session-workflow)
3. [Autonomy and owner gates](#3-autonomy-and-owner-gates)
4. [Git](#4-git)
5. [Parallel sessions and background runs](#5-parallel-sessions-and-background-runs)
6. [Stack and layout](#6-stack-and-layout)
7. [Commands](#7-commands)
8. [Conventions and invariants](#8-conventions-and-invariants)
9. [Testing pitfalls](#9-testing-pitfalls)
10. [The live server](#10-the-live-server)
11. [Security baseline](#11-security-baseline)
12. [Repository boundaries](#12-repository-boundaries)
13. [Documentation](#13-documentation)
14. [Toolchain](#14-toolchain)
15. [Context7 documentation lookup](#15-context7-documentation-lookup)

---

## 1. What RiverMind is

A free, self-hosted poker site at https://rivermindpoker.com: no-limit Texas hold’em at 2 to 9 seats against anonymous people and labelled bots, for play money only. It is also a poker AI project, whose bots are trained offline with MCCFR and served by the site. [BUILD.md](BUILD.md#the-10-product) defines the 1.0 product, and [docs/roadmap.md](docs/roadmap.md) explains the architecture and the order of the phases.

These settled decisions (the `D-n` table in BUILD.md) settle most design questions. Change one only with the owner’s approval.

- **Play money only, forever** (D-1). Nothing may let chips be bought, sold, cashed out or transferred for value.
- **Bots are honest** (D-7). They are always labelled, never pose as people, and every strength claim links to a published evaluation in `docs/evaluations/`.
- **The server is authoritative** (D-2). It owns the deck, turns, validation and payouts, and a client sees only its own seat’s private information.
- **Fair dealing** (D-8). Live tables shuffle with the operating system’s cryptographic randomness. Seeded generators are for tests, training and evaluation only.
- **Guests, not accounts** (D-12). No sign-in before 1.0.
- **Player priorities** (D-13). One-click practice, then one evaluated heads-up opponent, then replay from the table, verified together at P5.9 before more bot formats, site features or hardening. The stack migration (D-14) comes first, and table voice (D-15) runs alongside, ahead of a ready Phase 5A step.
- **Table voice is end-to-end encrypted** (D-15). The site’s headline feature: seated people talk live, and the voice server relays only frames it cannot decrypt. No unencrypted fallback, and nothing is recorded or stored. Phase 4C and [docs/voice.md](docs/voice.md) hold the plan.
- **No third-party tracking** (Q-6) and **no free-text chat in 1.0** (Q-4).

When choosing between two ways of doing something, prefer the one that is measured over the one that is assumed: engines and bots are checked against their references byte for byte, evaluations are reproducible from their recorded inputs, and performance targets are met by measurement.

## 2. Session workflow

[BUILD.md](BUILD.md#how-to-keep-this-file)’s **How to keep this file** is the full procedure. The essentials:

1. **Orient.** Read **Now** in BUILD.md, then run `git status --short --branch` and `git log -5 --oneline --decorate`. Preserve unrelated work in the tree. Check whether a training run or another session is using the machine ([section 5](#5-parallel-sessions-and-background-runs)). Read CI for the last pushes (`gh run list --limit 3`): a failed run is the session's first job, before any step ([section 4](#4-git)).
2. **Choose.** The owner’s current request comes first. Otherwise take **Next step**, or the first unchecked step in the current phase whose dependencies are checked. Claim it under **In progress** before you start.
3. **Build and verify.** Write tests with the code. Verify every criterion of the step through the real entry point (the CLI, the browser, the server or the live site) as well as with tests. For engine changes, exercise a reproducible hand or action sequence. For training changes, record the rules, seat count, settings and artifacts used. While working, run only the tests the change touches; run the full local gate once, before the session's last push (**Testing in two tiers**, [section 4](#4-git)).
4. **Record.** Tick verified criteria and add an `Evidence:` line with the commit and the checks you ran. For partial work, add a `Remaining:` line instead of ticking the step. Update **Now**.
5. **Hand off.** Prepend a dated entry to the handoff log (keep three; move older ones to [docs/build-history.md](docs/build-history.md) at its marker line). Move each finished step whose record is complete out of BUILD.md the same way, so BUILD.md holds only what is left. Review the final working tree and diff, including new files. Report what was done, what is next and what waits on the owner.

Build on the settled decisions (`D-n`). Use an open question’s default (`Q-n`) rather than waiting for an answer.

## 3. Autonomy and owner gates

**Decide it yourself.** Libraries, code structure, algorithms, file layout, test strategy and tuning are yours to choose. So is splitting a step, adding one you find is needed, or rewording a criterion that turned out to be wrong; say why in the handoff entry. Record anything a later session would wonder about in BUILD.md or the relevant doc.

**Push without asking; the coordinator deploys** (D-21, owner, 2026-11-28; changed 2026-11-30). At the end of each session's work, once the full suites pass, commit and push `main`. A build run started by the coordinating session stops at the push and does not deploy (owner, 2026-11-30: build runs sat waiting on the server). Its handoff, in BUILD.md and its report, says whether it changed what is deployed (anything the release builds from `web/`, `deploy/` or the champions). The coordinating session deploys `origin/main` between runs ([section 10](#10-the-live-server)), runs the live checks and records them in BUILD.md. The next run may already be working, since the deploy runs on ubuntu-vm, not this Mac. A session the owner works in directly still deploys its own work as before. A deploy that fails is fixed forward by a new commit, as always, and is the next run's first job.

**Owner gates.** Get the owner’s explicit approval, in the current conversation, for each separate action of:

- tagging a release or publishing release notes;
- a step marked **Owner gate**, or anything touching money or real identity;
- changing a settled decision, deleting an unfinished step, lowering acceptance criteria or reordering phases (raise these as an open question instead).

Approval for one of these does not carry over to the next.

**Publish the iPhone app without asking** (D-23, owner, 2026-11-28). The owner is enrolled with Apple and signed in on this Mac. Once the app is done, archive, sign and upload TestFlight builds (the coordinating session's job since 2026-11-30, not a build run's: [section 4](#4-git)), submit them to App Review and release them on the App Store, as you push and deploy, and record each in BUILD.md. Take the team id from Xcode's signed-in account. Never type the owner's Apple password or a verification code: if Apple asks for one, stop and ask the owner to enter it. Agents may create the App Store Connect record (D-26) but never accept an agreement; report a pending one. **Never let `xcodebuild` reach Xcode's accounts:** with `-allowProvisioningUpdates` (archive, export or upload) it found the Apple ID signed in to Xcode invalid in the keychain and signed the owner out of Xcode, every time, with the App Store Connect API key passed too (2026-11-29). `ios/release.sh` signs manually with the certificate and profile made through the API (CONTRIBUTING.md) and uploads with `altool` and the key; never add those flags back. Even so, on 2026-11-29 (build 3) the manual-signing `xcodebuild -exportArchive` loaded the account, found its keychain item missing `Xcode-Username` and dropped it (the script's account check stopped it before the upload): the owner has said to export anyway (2026-11-30): they want TestFlight builds and will sign back in to Xcode themselves. So run release exports without asking, and when the script's account check stops after an export, upload the `.ipa` it exported with the script's release checks and `altool` step, then tell the owner in your report that Xcode may have signed them out. An `.ipa` already exported needs no `xcodebuild` to upload: run the script's release checks and its `altool` step on it, as build 3 went up. Simulator builds and `xcodebuild test` without a team are safe.

**Technical decisions, downloads and installs are pre-approved** (D-22, owner, 2026-11-28). Make whatever technical decision is best for the build and carry it out without asking: download, install or use any library, framework, SDK, toolchain, binary, crate, package or tool the work needs (a WebRTC build, Rust targets, crates, Swift packages, npm packages, Docker images). Take each from its official source, pin it to an exact version where its tooling allows, record its license in `licenses/` when it ships ([section 12](#12-repository-boundaries)), and say in the handoff what was added and why. This changes nothing about the owner gates below, settled decisions, money or real identity.

**Server setup is pre-authorized** (D-10). You may SSH into ubuntu-vm as root and install packages, set up databases, roles, services, files and configuration without asking. Keep the host’s other sites working, follow its conventions (see `deploy/setup-database.sh`) and record what changed in BUILD.md. Deploying to the live domain is covered by D-21 above.

**When blocked,** work on a ready prerequisite within the current phase, or record exactly what is needed to proceed, and stop only at an owner gate.

## 4. Git

- **`main` only.** Never create branches, worktrees or pull requests, and never force-push.
- **Commit** verified work to `main` when a step or a coherent part of one is done, or when the owner asks. **Push** at the end of each session's work (D-21), with `git push origin main`. `origin` has two push URLs, so one push updates both GitHub and Codeberg.
- **Testing in two tiers** (owner, 2026-11-30, so the build moves faster):
  - **While working on a step:** run only what the change touches: the affected pytest files, `pnpm check`, Vitest on the affected files (the database tests too when the change touches the database), and Playwright in Chromium on the affected files (`pnpm e2e --project chromium --project chromium-phone e2e/<file>`). Commit each step once it passes this tier and its criteria are verified. Don't run the full suites after every step.
  - **Once per session, before the last push:** the full local gate. Always: `uv run --locked pytest`; from `web/`, `pnpm check && pnpm lint`, Vitest with `RIVERMIND_TEST_DATABASE_URL` set, `pnpm build`, and `pnpm e2e --project chromium --project chromium-phone` with the database set, so the journey runs. Then only the checks the session's changes call for ([section 7](#7-commands)): `ios/test.sh package` (the package's tests, about a minute) when `ios/`, the API, protocol v2, voice signalling or a ported file changed; `pnpm voice:check` (and `ios/voice-crossplay.sh` for the app's voice) when voice changed; `pnpm visual` when styles or markup changed; the parity checks when an engine or a bot changed; `pnpm voice:mls` when the MLS group changed. A failure here is fixed by a new commit before the push.
  - **The app's slow checks are the coordinator's** (owner, 2026-11-30: a build run waited over 12 minutes on `ios/test.sh`). A build run never runs the app's UI tests (`ios/test.sh` in full, or `ios/test.sh app`), `ios/voice-crossplay.sh`, `ios/crossplay.sh` or `ios/release.sh`. It builds the app for the Simulator when it changed `ios/`, runs `ios/test.sh package`, commits the app's change with a new build number and its recorded session when the app changed, and names in its handoff (BUILD.md and its report) what waits for the coordinator: the UI tests to run and review, and the TestFlight build to archive and upload. The coordinating session runs those between runs, one at a time, and records them in BUILD.md.
  - **The other browsers are CI's.** CI runs Playwright in all six projects (a job each), `pnpm voice:check`, `pnpm voice:mls` and `ios/test.sh`, each a job of its own beside the quick `web` job (P6A.17). A push runs only the jobs its changes call for (`.github/ci-changes.py`, with `test_ci_changes.py`): text alone (BUILD.md, AGENTS.md, the docs' prose) runs nothing heavy, and a job left out counts as the previous push's result. A new file that a check reads from outside its own tree (as Vitest reads the app's fixtures and the Caddy site) needs a line in that script and its test. Run Firefox or WebKit locally only for a change aimed at one of them or to reproduce a CI failure. Nobody waits for CI after a push: the next session reads it when it orients and fixes a failure first, forward.
- **Before committing:** check `git status` for stray files, make sure every intended change is staged (including files edited after a rename), and never commit anything `.gitignore` excludes.
- **Messages:** a short imperative summary line, then a brief body saying what changed and why, naming the BUILD.md step (`P4B.5a`) where there is one.
- **Shared checkout:** stage explicit paths. Commit only your own files (`git commit -- <paths>`, or a temporary index when a file mixes your hunks with another session’s).
- **No AI attribution** (see the top of this file).

## 5. Parallel sessions and background runs

The owner runs several sessions at once, often in this checkout, and long training runs on this Mac.

- **Claim one step per session** under **In progress**, and stay out of the files another session’s step owns. Shared files (BUILD.md, AGENTS.md, `web/package.json`, `web/pnpm-lock.yaml`, `pyproject.toml`, `uv.lock`) take small edits, made right before committing.
- **Expect half-finished work.** Another session may leave staged or uncommitted changes. If its edits break the build, verify yours in a scratch copy of `main` plus your changes. Do the same before `pnpm add` or `uv add` while another session’s tests are running.
- **Don’t rebuild `web/build` while Playwright is running**, yours or anyone else’s: the run breaks.
- **One heavy test run at a time.** Never start Playwright, `ios/test.sh`, a voice crossplay or a screenshot run while another of them is running, yours or another session's: look first (`pgrep -fl 'playwright|xcodebuild|simctl'`, and the load average). Overlapping runs pushed the load past 150 and turned timing-sensitive tests into re-runs that cost more than waiting.
- **Ask before heavy local work.** A training run, a card-table build or a long evaluation takes every core of this Mac for minutes to days. **Now** in BUILD.md says whether the owner has put such work on hold; when it has, do the code, tests and documentation and leave the run for later.
- **Training runs in the background.** **Now** names any run in progress and the command that resumes it. Leave it running. Stop it only with SIGTERM (or Ctrl-C), which finishes the batch and writes a checkpoint first, and resume it with `--resume` at low priority (`nice -n 19`).
- **Heavy load changes timing.** With training and other sessions running, the load average can pass 100. A timing-sensitive test that fails under load and passes alone is still worth a look before you call it flaky: a ledger check that failed once under load turned out to be a real race in `serve-nl` (see the P4.2/P4.4 handoff in [docs/build-history.md](docs/build-history.md)). Record the load when you report a failure.

## 6. Stack and layout

The stack is SvelteKit 3 · Svelte 5 · TypeScript · Tailwind CSS 4 · PostgreSQL 18 + Drizzle ORM · Node (`adapter-node`) · Caddy (D-14). The live site has run on all of it since the P4B.7 cutover: one Node service, `rivermind-poker-web` on 127.0.0.1:4320, serves the pages, the API and the tables on `/ws`. The Python table server (`serve-nl`, FastAPI, SQLAlchemy and Alembic) was retired at P4B.8. The host follows the web platform contract in `ubuntu-vm-backup/docs/web-platform.md`: pnpm and Node 26 at exact versions, exact dependency pins, the host PostgreSQL cluster, and no rollback.

| | Live |
| --- | --- |
| Pages and assets | SvelteKit on Node (`rivermind-poker-web`, 127.0.0.1:4320) |
| Table API and `/ws` | The same Node server (`web/src/lib/server/table`, `api`) |
| Engine and bots on the site | TypeScript (`web/src/lib/server/engine`, `bots`), kept in step with the Python references (`rivermind/engine`, `rivermind/bots`) |
| Table model | TypeScript (`web/src/lib/server/table`), the only one since P7.6a, held by its Vitest tests and the sessions recorded from the retired Python model (`parity.json`) and `serve-nl` (`table-contract.json`) |
| Table voice | `rivermind-poker-voice` (`web/voice/server.ts`, `web/src/lib/server/voice`), a second Node service on 127.0.0.1:4323 with media on UDP and TCP 3478; built and checked by every deploy; pages reach its signalling at `/voice` through Caddy (P4C.9) |
| Schema and migrations | Drizzle (`web/drizzle/`), run by `deploy/update.sh` |
| Styling | Tailwind CSS 4 utilities on the theme in `src/styles/theme.css` (P4B.2), over the kit in `kit.css` |

**Where new code goes.**

- Write new site, API, table, engine-serving and database code in TypeScript in `web/`, with server-only code under `web/src/lib/server/`.
- Python stays for offline work alone: `rivermind/engine` is the reference engine and `rivermind/bots` builds card tables, trains, evaluates and exports serving bundles, behind the `rivermind-poker` command (`rivermind/cli.py`). The Python table model was retired at P7.6a, and the short-deck prototype (`poker_ai`), its terminal client and its protocol at P7.6.
- The iPhone app's logic goes in the `RiverMindKit` package (`ios/RiverMindKit/`), and only its screens in the app target (`ios/RiverMind/`). The app is a client of the same server: never give it a rule, table or wallet of its own (D-19).
- Keep protocol v2, session cookies, table snapshots and hand histories readable by the next release, so open tables, stored hands and guests survive every deploy. A format change gets a version bump and a reader for the old version.

**Layout.**

```text
web/                             SvelteKit app (Node 26.13.1 from web/.node-version, pnpm 12.18.0 from packageManager)
  src/routes/                    pages: the lobby and table (/), /hands, /guest, /settings (P6.5), /style, and the content pages
                                 (/learn, /hand-rankings, /rules, /fairness, /bots, /privacy, /terms, /support:
                                 P6.7), /sitemap.xml
  src/lib/nl/                    no-limit lobby and table UI; connection.svelte.ts owns the socket;
                                 preferences.ts, preaction.ts and shortcuts.ts are the settings, acting ahead
                                 of the turn and the keys (P6.5), ported to the app as Preferences.swift and
                                 PreAction.swift;
                                 voice.svelte.ts and NlVoice.svelte are table voice at the table (P4C.6)
  src/lib/engine/                browser-safe cards and evaluator
  src/lib/server/engine/         TypeScript engine (P4B.4); rules.json is generated from Python fixtures
  src/lib/server/bots/           TypeScript bots and BlueprintPolicy (P4B.6), with PythonRandom;
                                 champions.ts loads a registered champion's bundle (P5.7a);
                                 multiway.ts plays a six-seat bundle's graph (P5.7)
  src/lib/champions.json         the site's extract of the model registry, written by blueprint promote
  src/lib/server/db/             Drizzle schema, pool, migrator and test-database guard (P4B.3)
  src/lib/server/table/          table, clock, snapshot, runner and Drizzle table store (P4B.5b)
  src/lib/server/api/            sessions, players, wallets, safety, hands, the HTTP API (P4B.5a),
                                 the lobby, seating, practice and /ws sockets (P4B.5b)
  src/lib/server/voice/          the voice service's rooms, media server, tokens, announced address
                                 and log (P4C.4)
  src/lib/server/csp.ts          page Content-Security-Policy helper
  src/lib/protocol-v2.ts         protocol v2's types, the protocol's only source
  src/styles/                    the theme's tokens (theme.css), the kit (kit.css) and its sprites (sprites.css)
  src/lib/art/, static/          the deck, sprites and icons, generated by pnpm art; never edit by hand
  server/                        Node server: SvelteKit handler + /ws, /healthz (with REVISION), /api
  drizzle/                       SQL migrations (never edit an applied one)
  scripts/                       art generator (art/), parity and benchmark scripts, migrator, moderation commands,
                                 inline-code check, voice-load.ts (`pnpm voice:load`)
  src/lib/voice/                 table voice (Phase 4C): SFrame (sframe.ts), its encoded-transform worker and
                                 the page's handle on it (P4C.2); the MLS group (group.ts), the service's
                                 delivery rules (delivery.ts), each epoch's keys (group-keys.ts) and the
                                 voice code (P4C.3); voice signalling v2 (signalling.ts), shared with the
                                 service, and a page's side of it (signalling-client.ts, room.ts: P4C.4);
                                 the ts-mls design check (P4C.1); a page's microphone, RNNoise, playback
                                 and kept settings (microphone.ts, denoise.ts, playback.ts, settings.ts:
                                 P4C.6); and, in
                                 mls-vectors/, the MLS working group's test vectors against ts-mls
  voice/server.ts                the voice service's entry point, bundled into build/voice/ with mediasoup's
                                 worker by vite.voice.config.ts (P4C.4)
  voice/check/                   the voice checks' pages and Playwright checks (`pnpm voice:check`, in CI):
                                 SFrame's vectors and a call through the worker, and people in a room on
                                 the voice service (room.check.ts), and RNNoise under the site's CSP
                                 (denoise.check.ts), in each browser; tap-server.ts is a test build of
                                 the voice service with a keyless listener at the SFU (tap.check.ts, P4C.8);
                                 recovery.check.ts kills a media worker, breaks the network with relay.ts
                                 and fills a service (P4C.7); *.measure.ts are `pnpm voice:measure`
  voice/app/                     the iPhone app's voice page (P5D.10): bridge.svelte.ts runs the site's
                                 TableVoice for the app; `pnpm voice:bundle` builds it into
                                 ios/RiverMind/Voice.bundle (ignored)
  voice/prototype/               the voice prototype (P4C.1): a mediasoup service, a test page and its
                                 Playwright checks (`pnpm voice:proto`); not part of the site or its build
  e2e/                           Playwright tests against the Node table server; journey.e2e.ts against one
                                 on PostgreSQL; *.live.ts run against the live site; visual/ holds the
                                 screenshot comparison's scenes and its seeded test-only server;
                                 seeded-server.ts is the site with seeded decks, for a test that needs a
                                 hand to go one way
rivermind/engine/                reference no-limit engine, fuzz, bench, differential reference writer
rivermind/bots/                  simple bots, cards/ (card tables), blueprint/ (training, policy, bundles),
                                 match.py (evaluation), differential.py (bot parity reference)
rivermind/cli.py                 the rivermind-poker command: tables and blueprint
ios/                             the iPhone app (Phase 5D, docs/ios.md): RiverMind.xcodeproj with
                                 folder-synchronized groups; RiverMind/ (the screens, SwiftUI),
                                 RiverMindUITests/ (XCUITest), RiverMindKit/ (a Swift package with
                                 everything that is not a screen, and its Swift Testing tests;
                                 Sources/RiverMindKit/Protocol/ holds the generated protocol types,
                                 Look/ the site's look as SwiftUI (P5D.5), and Fixtures/ what the
                                 TypeScript writes for the tests and the kit's snapshots),
                                 Config/Debug-Info.plist, and test.sh, the app's checks;
                                 mls/ is the app's voice MLS member (P5D.9): a Rust crate on mls-rs with a
                                 C interface (src/ffi.rs, include/), the driver the interop check runs
                                 (src/bin/peer.rs), build-apple.sh, and swift/, the Swift package over it
test/engine/                     every Python test: the engine, the bots, card tables, training, evaluation
deploy/                          systemd units (web, voice), Caddy site, setup-database.sh, update.sh
                                 (fix-forward deploy with release candidates), smoke.sh (the site's smoke check)
docs/                            rules, bots, design, roadmap, ios, voice, evaluations/, build-history
artifacts/                       ignored: tables/, blueprints/, bundles/, fuzz/, rm06/
```

## 7. Commands

### Python

From the repository root, with uv, which takes Python 3.12.15 from `.python-version` and every package from `uv.lock`. Always pass `--locked`, so a stale lock fails instead of being rewritten. These are the local equivalents of the `test` job in [the CI workflow](.github/workflows/test.yml).

```sh
uv sync --locked
uv run --locked rivermind-poker --help
uv run --locked pytest
```

The Python suite needs no database since P4B.8; the web suite's database tests do (below).

For focused checks, name the affected test file under `test/engine`.

### Engine

Engine tests live in `test/engine`. Rule tests are hands in `test/engine/fixtures.py`, with expected stacks worked out by hand from [the rules](docs/rules.md), never copied from engine output. After an engine change, also run the long fuzz and the benchmark and record their results.

```sh
uv run --locked python -m rivermind.engine.fuzz --hands 100000 --seats 2-9
uv run --locked python -m rivermind.engine.bench
```

From `web/`, after a change to either engine run `pnpm engine:parity` (CI runs it), and for an engine change also the long run and the benchmark. After changing `test/engine/fixtures.py`, rewrite `rules.json` from the root (pytest fails while it is stale).

```sh
pnpm engine:parity -- --hands 100000 --evaluator-hands 10000000 --all-five
pnpm engine:bench
uv run --locked python -m test.engine.export_fixtures
```

### Bots, card tables and training

After a change to either side of the bots, run `pnpm bots:parity` from `web/` (CI runs it on a synthetic heads-up bundle and a synthetic six-seat one). For a change to the blueprint policy or the bundle format, also run the long parity run against a real bundle; the command is in [docs/bots.md](docs/bots.md#serving-p4b6), as is `pnpm bots:bench`.

| Task | Command | Notes |
| --- | --- | --- |
| Build the heads-up card tables (P5.2) | `uv run --locked rivermind-poker tables build` | Writes `artifacts/tables/hu-m1`; about 4 minutes and 3 GB |
| Check a table set | `uv run --locked rivermind-poker tables verify <dir>` | Checks every file against its manifest |
| Train the heads-up blueprint (P5.3) | `uv run --locked rivermind-poker blueprint train <run> --iterations N` | Add `--resume` to continue |
| Build the six-seat card tables (P5.6) | `uv run --locked rivermind-poker tables build --out artifacts/tables/c200 --name c200 --flop_buckets 200 --turn_buckets 200 --river_buckets 200` | About 3 minutes and 3 GB |
| Compile the six-seat graphs (P5.6) | `uv run --locked rivermind-poker blueprint tree --abstraction 6max-s1` | About a minute the first time; then read from `artifacts/trees/` |
| Train the six-seat blueprint (P5.6) | `blueprint train <run> --abstraction 6max-s1 --tables artifacts/tables/c200 --iterations N` with the schedule in [docs/bots.md](docs/bots.md#training-six-seats) | A checkpoint is 5.3 GB; ask the owner before starting one ([section 5](#5-parallel-sessions-and-background-runs)) |
| Look up a hand’s bucket | `tables bucket <dir> <hole> [<board>]` | For example `artifacts/tables/hu-m1 AsKd Qh7c2s` |
| Read a checkpoint | `blueprint info <checkpoint or run>`, `blueprint strategy <checkpoint> <hole> [<board>]` | |
| Evaluate a checkpoint (P5.4) | `blueprint evaluate <checkpoint> --name <name> --out docs/evaluations` | See [an example report](docs/evaluations/hu-m1-s0-128m.md) for the full command |
| Check a report against the promotion gate (P5.5) | `blueprint gate <report.json>` | Exits 1 on failure; `--incumbent` for a replacement |
| Export a serving bundle (P4B.6) | `uv run --locked rivermind-poker blueprint export <checkpoint> --out <dir>` | Bundles go under `artifacts/bundles/` |
| Evaluate what the site serves (P5.5) | `blueprint evaluate <bundle> --name <name>-served` | A bundle plays its rounded strategy on its own card tables |
| Put a run to the gate and record it (P5.5) | `blueprint promote <report.json> --served <bundle report.json>` | Writes `docs/models.json` and `docs/models.md` whatever the outcome, and keeps a promoted run in `artifacts/models/<name>/`; exits 1 unless promoted |
| List the champions and check their kept files | `blueprint champions --verify artifacts/models` | Exits 1 on a missing or changed file |

### Web

From `web/`, with Node 26.13.1 (`web/.node-version`) and pnpm 12.18.0 (`packageManager`; on ubuntu-vm prefix each command with `node-26`, which puts both first on `PATH`). CI runs the same steps in its `web` job. Run them in the session's gate before pushing a web change ([section 4](#4-git)). The Vitest database tests (`*.db.spec.ts`) need `RIVERMIND_TEST_DATABASE_URL`, a disposable database whose name contains `test`, and a role that may create databases: each run clones one per worker from a migrated template and drops them (P6A.15); they are skipped without one locally but fail in CI, and the session's gate must include them ([CONTRIBUTING.md](CONTRIBUTING.md#postgresql)).

```sh
pnpm install --frozen-lockfile
pnpm check && pnpm lint && pnpm test && pnpm build
pnpm e2e        # Chromium, Firefox and WebKit, desktop and phone, against the Node server and its own tables;
                # with RIVERMIND_TEST_DATABASE_URL set, also the P5.9 journey on PostgreSQL
pnpm e2e:live   # against https://rivermindpoker.com (or LIVE_URL)
```

The journey tests (`journey.e2e.ts`) share one database-backed server and empty `RIVERMIND_TEST_DATABASE_URL` when the run starts, so never run `pnpm e2e` beside `pnpm test` with that variable set; without it they are skipped locally, and the session's gate must include them.

`pnpm visual` and `pnpm visual:compare` capture fixed scenes and compare two commits pixel for pixel; run them for any change to styles or markup ([CONTRIBUTING.md](CONTRIBUTING.md#comparing-screenshots-p4b2)).

`pnpm voice:check` runs SFrame's test vectors and a WebRTC call through the encoded-transform worker in all three browsers, on a page it builds and serves itself under the site's CSP (P4C.2), and puts people in each browser in a table's voice room on the voice service, which it starts from the source on 127.0.0.1:4392 (P4C.4; `VOICE_REMOTE=1` starts none and uses whatever answers there, such as ubuntu-vm's through an SSH tunnel). CI runs it; run it in the session's gate before pushing a change under `web/src/lib/voice/` or `web/voice/`, on a Mac, because CI's Linux WebKit cannot run the call. It has its own `test-results-voice-check`. `scripts/voice-check-linux.sh` runs the same checks in Playwright's Linux browsers in Docker, as CI will, without a push: use it for a change to the checks themselves or to how audio is judged, since the Linux engines differ ([CONTRIBUTING.md](CONTRIBUTING.md#frame-encryption-p4c2)).

`pnpm voice:measure` (P4C.7) prints measurements and asserts little, so it is run by hand on a quiet machine and never in CI: `pnpm voice:measure delay` times a marked tone from one page's audio thread to another's, through RNNoise and the playback graph as the site uses them, and `pnpm voice:measure loss` puts two people's audio through a network that loses and delays packets (the relay in `voice/check/relay.ts`; `scripts/voice-measure-linux.sh` runs it in Docker with Linux's own `tc netem`). `scripts/voice-measure-linux.sh denoise` compares RNNoise with the browser's own noise suppression through Chromium's capture path there. `pnpm voice:load` fills a mediasoup worker with synthetic nine-person rooms and reads its CPU and memory; run it on the machine being sized ([docs/voice.md](docs/voice.md#audio-quality-resilience-and-capacity-p4c7)).

`pnpm voice:app` (P5D.9) puts the iPhone app, running the site's voice code in a web view, and a person in Chromium in one voice room and measures it; it needs `VOICE_APP_DEVICE`, a booted simulator of your own with a debug build installed, and is run by hand, never in CI ([CONTRIBUTING.md](CONTRIBUTING.md#frame-encryption-p4c2)).

`pnpm voice:bundle` (P5D.10) builds the iPhone app's voice page from `voice/app/` into `ios/RiverMind/Voice.bundle`; a by-hand check of voice between the app and a browser is in [CONTRIBUTING.md](CONTRIBUTING.md#frame-encryption-p4c2).

`pnpm voice:mls` (P5D.9) builds the app's MLS member (`ios/mls`, with cargo) and puts mls-rs and ts-mls members in one group under the voice service's delivery rules, comparing every member's epoch, tree, pending removals, authenticator and SFrame base key at every step of scripted and seeded rooms (`-- --rooms 60 --steps 40 --seed N` for more). CI runs it; run it after a change to `group.ts`, `delivery.ts`, the ts-mls patch or `ios/mls/src`.

`pnpm voice:proto` runs the voice prototype's checks (P4C.1) against a mediasoup service it starts itself; it is not part of `pnpm e2e` or CI, has its own `test-results-voice`, and is for changes under `web/voice/` ([CONTRIBUTING.md](CONTRIBUTING.md#table-voice)).

`pnpm format` is the quickest way to satisfy the Prettier half of `pnpm lint`. Pass `--project chromium` (and `--project chromium-phone`) to `pnpm e2e` for a quick run, and name the files to run; that is the normal local run ([section 4](#4-git)), and CI runs the other browsers.

### The iPhone app

From the repository root, on a Mac with Xcode 27.2 (CI uses 26.6) and a built `web/` (`pnpm build`), since the checks start the Node server from `web/build`. [docs/ios.md](docs/ios.md) is the design and [CONTRIBUTING.md](CONTRIBUTING.md#the-iphone-app) has more.

```sh
ios/test.sh            # RiverMindKit's tests, then the app's UI tests, against a server it starts on 127.0.0.1:4380
                       # and the seeded site on 4381; with RIVERMIND_TEST_DATABASE_URL also the restart check on 4382
ios/test.sh package    # swift test alone, warnings as errors
ios/test.sh app        # xcodebuild test alone, in the simulator "RiverMind Test" (made if missing)
ios/voice-crossplay.sh # the app and Chromium, Firefox and WebKit in one table's voice, through the keyless listener (P5D.10);
                       # with `unreachable`, a voice service no audio can reach (4504); with `controls`, the
                       # media worker killed and each control matched with what Firefox hears; with `network`,
                       # the audio cut at a relay and back from new addresses; with `full`, 4503
ios/mls/build-apple.sh # the app's MLS member for an iPhone, the Simulator and the Mac (adds Rust's iOS targets)
(cd ios/mls/swift && swift test -Xswiftc -warnings-as-errors)   # its Swift wrapper, through the C interface
ios/screenshots.sh     # the App Store's screenshots, against a fresh seeded site, into ios/AppStore/screenshots (P5D.15)
ios/release.sh         # a release archive signed with the owner's team, exported for App Store Connect and checked;
                       # `upload` uploads it (P5D.16); RIVERMIND_ASC_* names an App Store Connect API key instead of
                       # the account signed in to Xcode
```

`RIVERMIND_SERVER` points the checks at a server already running, and `RIVERMIND_TEST_PORT` moves the one the script starts. To look at the app, build it, then launch it in the script's simulator with `SIMCTL_CHILD_RIVERMIND_SERVER=http://127.0.0.1:4380 xcrun simctl launch <udid> com.rivermindpoker.app`. Run `ios/test.sh package` in the session's gate before pushing a change under `ios/` (and `build-apple.sh` with the MLS package's `swift test` for one under `ios/mls/`), and after a change to `web/` that the app reads (the API, protocol v2, voice signalling or a ported file); the full `ios/test.sh` and the release scripts are the coordinating session's ([section 4](#4-git)).

### Database, art and protocol

| Task | Command (from `web/`) |
| --- | --- |
| Generate a Drizzle migration from `schema.ts` | `pnpm db:generate` |
| Apply migrations (what production will run) | `pnpm db:migrate` |
| Draw the deck, sprites and icons, and the iPhone app's tokens, art and icons (P5D.5) | `pnpm art`, or `pnpm art --preview <dir outside the repo>` for a page to review them on |
| Write the iPhone app's protocol types (P5D.2), and the fixtures its tests read: the protocol's, the display logic's (P5D.4) and the art's reference sheets, drawn in Chromium (P5D.5) | `pnpm protocol:swift`, `pnpm ios:fixtures` |
| Review reports and collusion signals, give a player a new handle, or list and lift speaking suspensions | `DATABASE_URL=… pnpm moderation reports`, `signals`, `rename PLAYER_ID`, `suspensions` or `lift PLAYER_ID`; `build/moderation.js` in a release |
| List the live tables, or close one (P6A.18) | `build/moderation.js tables` or `close TABLE_ID`, as root on ubuntu-vm (the server's admin socket; no database) |
| The owner's counts: tables, guests, hands, errors and voice's tally (P7.1) | `build/moderation.js counts`, as root on ubuntu-vm (the admin socket; numbers, never who) |

## 8. Conventions and invariants

### One engine, two languages

- The Python engine is the reference. A rule change lands in both engines in the same commit, with a hand-worked fixture, and the differential fuzz must pass.
- The TypeScript engine in `web/src/lib/server/engine` must stay byte-identical to the Python one: `dumps` writes what Python’s `json.dumps(..., separators=(",", ":"), sort_keys=True)` writes.
- Keep the engine and bot files free of `$lib` imports and non-erasable TypeScript (enums, parameter properties), and import with relative `.ts` paths, so Node runs the parity and benchmark scripts directly.

### Bots in two languages

- The bots in `web/src/lib/server/bots` must play exactly as `rivermind/bots` does, seed for seed. Both draw from CPython’s `random.Random` (ported as `PythonRandom`), so keep every random draw in the same order in both languages, and land a bot change in both in the same commit.
- The multiway policy (`multiway.ts`, `MultiwayBlueprintPolicy` in `policy.py`) is a separate class in both languages, so the heads-up policy the champion plays through stays as it is. A change to either multiway class lands in both, and `pnpm bots:parity` checks them on a synthetic six-seat bundle; `-- --multiway-decisions 20000` is the long run.
- The nine-seat policy (`nine.ts`, `NineSeatPolicy` in `nine.py`, P5.6 option 1) extends the six-seat one in both languages, and a change to either lands in both. `pnpm bots:parity` checks it on a synthetic nine-seat model (`synthetic-nine`); `-- --multiway-bundle <six-seat bundle> --nine-model <its nine-seat bundle> --nine-decisions 20000` is the long run.
- A format 2 bundle's `trees.json` is columns, read into typed arrays (`graphFromDocument`). Never give a graph an array a node: the 100 big blind graph has 654,597 of them.
- A bundle file is read into its own `ArrayBuffer`. `readFileSync` may return a pooled buffer whose offset breaks typed-array views.

### Training and artifacts

- **Nine-seat early tables** (`blueprint nine-train`) learn by plain regret matching from a folding start, on sampled play-outs. A uniform start and regret matching plus both made a wrong table, one that shoved trash under the gun: [docs/bots.md](docs/bots.md#nine-seats-as-built-option-1-9max-o1) has the measurement. Keep both, and check a changed trainer by the share of hands each early seat enters, against the six-seat champion's first seat (86.5% folds).
- **Card tables** are byte-for-byte reproducible for their seed whatever the worker count. Keep it that way: scikit-learn’s k-means gave slightly different centres between runs, so the build uses its own. After changing the pipeline, compare two builds’ manifests. Tests build a small set with the hidden `--limit` option.
- **Blueprint runs** are byte-for-byte a function of their settings, trees and card tables, whatever the worker count or where they were stopped and resumed. After changing the trainer, compare the `regrets.npy` and `strategy.npy` hashes of two runs with different worker counts.
- **Two walks, one answer.** `mccfr.py` has the heads-up walk and the multiway one (P5.6), which trains any number of seats and merged graphs. On two seats and an unmerged tree the multiway walk must make the heads-up walk's draws and updates exactly; `test_blueprint_multiway.py` checks it. Change either only with the other, and never in a way that moves a `hu-m1` result: the champion's checkpoint is a function of that walk.
- **Tree hashes are pinned.** `test_blueprint.py` and `test_blueprint_multiway.py` hold the node counts of the `hu-m1` trees and the SHA-256s of the `6max-s1` graphs. A change to the engine, the size tables or the merge key that moves one makes every checkpoint trained on it unreadable, so it is a new abstraction name, not an edit.
- **A merged graph's key** (`_merge_key` in `tree.py`) must hold everything that decides a node's actions and the chips at every terminal under it. Leaving something out does not fail: it silently joins states that play differently. `test_merging_keeps_every_line_of_the_betting` walks the unmerged tree against the graph; extend its small abstraction when the key or the size rules change.
- **Compiled multiway trees are cached** in `artifacts/trees/`, in files named by a hash of the abstraction, `tree.py`, `abstraction.py` and the engine's source. `RIVERMIND_TREE_CACHE` names another directory, and set empty turns the cache off. The files are pickles this code wrote; never put one there from elsewhere.
- Every chunk of a batch starts from the same regrets, so the number of batches limits how far the strategy can move. On Kuhn poker ([the test helpers](test/engine/blueprint_helpers.py)), 25 batches of 64,000 iterations left an exploitability of 0.078, while 750 batches of 400 (300,000 iterations) reached 0.011. Tests train Kuhn poker in small batches; the CLI test uses the real card tables and is skipped without them.
- **Training workers are separate processes**, and macOS starts them with spawn, so pytest monkeypatches do not reach them. Keep a real-worker CLI run for the end-to-end check.
- **Champions.** `docs/models.json` is the registry and `blueprint promote` is the only thing that writes it or the generated part of `docs/models.md`; pytest fails when the page, the registry or a recorded report disagree. Never edit a recorded report: the registry holds its SHA-256. A run prunes its old checkpoints (`--keep`), so a promoted checkpoint lives on in `artifacts/models/<name>/`, and reports name an incumbent by that path. Commit code before evaluating, so a report records a clean commit.
- **Artifacts** (card tables, checkpoints, bundles, local runs) go under the ignored `artifacts/` directory and never into Git. Keep checkpoints paired with the tables that define their buckets.
- **Saved state.** When changing a saved format, check its writer and every consumer (resume, evaluation, export, the site's loader). Exercise existing-format data and document any migration or regeneration it needs. Load only trusted pickle and joblib artifacts.

### Database

- The Drizzle schema (`web/src/lib/server/db/schema.ts`) and migrations (`web/drizzle/`) are the only source since P4B.8; Alembic's last revision, `0006`, is recorded in [docs/build-history.md](docs/build-history.md). Keep each table's columns in their database order, the constraint names, and tables unqualified: they live in `app` on ubuntu-vm through `search_path`. Delete the `"public".` that `drizzle-kit generate` writes into foreign keys.
- Never edit an applied migration's SQL. Drizzle records each migration's hash and runs only entries newer than the last one recorded.
- Every migration must leave the release still serving working, because the deploy migrates before the switch and never goes back: add tables, nullable or defaulted columns and indexes; remove or rename only in a later release, once nothing deployed reads the old shape.
- Run the Vitest database tests with `RIVERMIND_TEST_DATABASE_URL` set.
- The stats read `hand_players`' `big_blind`, `vpip` and `pfr` (P6A.4), which the table store writes from each finished hand (`seatStats`), never a replay. A change to what VPIP or PFR count changes `seatStats` and needs the stored rows emptied and filled again: `fillSeatStats`, run by `build/migrate.js` and at the server's start, fills only empty rows. `stats.db.spec.ts` holds the aggregate to the replay (`playerStats`).

### The TypeScript table server

- `web/src/lib/server/table` is the only table since P7.6a, which retired the Python table model it was ported from. Two recordings hold it to how it played then, and Vitest replays both: `parity.json`, fuzzed requests recorded from the Python model with a digest of every answer, event and snapshot and two tables saved mid-hand in snapshot formats 1 and 2, and `table-contract.json`, a session recorded from the retired `serve-nl`. Both are fixed fixtures: a deliberate change to the table's behaviour updates them by hand, with the reason in BUILD.md. Prettier must not touch either file.
- Every runner request goes through `TableRunner.change`, never a bare `lock.run` around a table call: the change is applied, saved and published as one unit, and the loop wakes only afterwards. Nothing cancels it part-way; a caller that went away only stops reading the answer.
- `sit` and `rebuy` refuse once the runner is closed, and their callers refund. Practice tables never touch the wallet (`runner.practice`).
- Someone seated is marked connected before their first view is sent (`Tables.join`), never after: sent first, the view showed their own seat as “Away” and their hand log opened with their own “reconnected”.
- A table that closes pays back each person's stack and what they put into a hand under way (`Table.inPotOf`, `in_pot_of` in Python): a hand cut short is never paid out.
- While the database is away a table plays on from memory: its `TableSaver` keeps the hands that finish and the chips people take away until a save succeeds. A close takes them over (`TableSaver.leftover`) and stores and pays them in its own transaction, and a close that fails is tried again with a growing wait until it lands or the server stops (`closeStored`, P6A.6). Never drop what a saver holds: before P6A.6, a guest who left while saves failed was never paid.
- Every pool comes from `createPool`, which listens for `error`: without a listener a broken idle connection, as every one is when PostgreSQL restarts, is uncaught and ends the process. Log the error's code, never its message, which can carry the database's address.
- `/ws` pings every socket every 15 seconds and ends one that missed the last ping (`pingMs` in `server/app.ts`), which marks its seat as a closed socket does. Browsers and the app's URLSession answer pings by themselves, hidden or idle.
- Practice tables have their own limit beside the shared tables' (`maxPractice`, `maxTables`), and both count open tables only (`openCount`), never ones being closed. A full practice limit closes the unfollowed practice table idle longest; a followed one is never taken (P6A.5).
- A table's use is a person's, never a bot's (P6A.18): `runner.humanAt` moves when a person follows the table, sends a message at it, makes an HTTP request about it (`lobbyRunner`) or asks for its voice (`Tables.used`), and the minute's sweep (`evict`) moves it for every followed table; `lastActive` moves with every change, bots' play included, and decides nothing about closing. A table unused for `TABLE_IDLE_SECONDS` (a practice table, `PRACTICE_IDLE_SECONDS`) closes. `human_at` is saved in the table's lobby settings, optional both ways.
- The owner's admin socket (`web/server/admin.ts`, `RIVERMIND_ADMIN_SOCKET`) is a Unix socket and only that: never give it a TCP port, a route through Caddy or a path in `/api`, where a guest could reach it. A release candidate never opens it.
- A bot's turn yields to the event loop first, even with no delay, so requests already due go ahead of it. Keep that: the recorded session depends on it, and so does a table of quick bots not starving sockets.
- The live tables' waits are in `pace.ts` (P6A.16): the pause after a hand by how it ended, and a bot's thinking by what it chose, waited after it decides. A bot's wait is drawn from `thinkRandom`, never the bot's generator or the dealer's, so a seeded table plays the same at any pace (`runner.spec.ts` checks it). A flat number (`RIVERMIND_HAND_PAUSE`, `RIVERMIND_BOT_DELAY`) keeps the old behaviour, and the test servers use it.
- An all-in runout is dealt by the engine in the step that ends the hand; the page (`runoutView` in `table.ts`) and the app (`Runout.swift`) show it a street at a time, `RUNOUT_BEAT` apart (`web/src/lib/engine/runout.ts`), and the server's pause waits the beats out. Change the beat or the rule in both, with `pnpm ios:fixtures`.
- Record sessions only at settled points. The recorder and the replay both wait until every socket is idle and every table waits on a person or the clock; a request sent while bots are still acting lands in a different batch of events in each server.
- JavaScript writes `20` where Python writes `20.0`. Clients do not care, and either server reads the other's snapshots, but compare recorded socket messages as parsed JSON or by canonical digest, never as text. HTTP bodies stay byte-identical because their only floats are times with a fraction.

### Serving a champion

- The Node server plays only a bundle whose every file matches `web/src/lib/champions.json` (`loadChampion`). Never loosen that check, and never point a live server at `RIVERMIND_CHAMPIONS`: it replaces the registry and is for tests.
- A trained bot keeps a memory of each hand's mapping, so the runner asks a policy for its own copy per table (`forTable`). Give a new stateful bot one too.
- A nine-seat model plays only beside the six-seat champion it builds on (`builds_on` in the registry, `loadNineChampion`). After a new six-seat champion is promoted, the server leaves the old nine-seat model out with a warning, and the bots play at most six seats until a nine-seat model is trained on the new champion and promoted.
- A trained bot plays its format's table size only (`Site.botPlays`). Check it wherever a bot kind is accepted: table creation and practice do.
- A saved table whose bot the server does not run plays on against `FALLBACK_BOT` under that bot's name. Keep that: closing such a table at start-up would lose its seats' chips.
- A release candidate (`RIVERMIND_CANDIDATE=1`) starts beside the live server on the same database. It must never restore, deal or save a table: it only checks that every saved table can be restored (`Tables.restorable`), the database and the champion, on `/healthz`.
- The practice opponent changes through `TableRunner.switchBot`, which seats the new bot inside a change once the old one is out of the hand, so no hand is dealt in between.

### The TypeScript API

- `web/src/lib/server/api/contract.json` is the retired `serve-nl`'s answers to a fixed script of requests, and Vitest expects the TypeScript API to give the same bytes. It is a fixed fixture now: a deliberate change to the API's HTTP behaviour updates it by hand, with the reason in BUILD.md. Prettier must not touch it.
- `/api/*` is served by the Node server ahead of SvelteKit (`web/server/api.ts`), never by a `+server.ts` route: SvelteKit 3's CSRF check cannot be turned off and refuses bodiless unsafe requests from non-browser clients and loopback dev pages, which the API's own origin check allows. It is on only with `RIVERMIND_API=1`; the live unit sets it.
- `/healthz` answers `{"status":"ok","revision":"<commit>","database":"ok"}`, and 503 when a check fails; the deploy compares `revision` with the commit it deployed.
- Read stored times as `extract(epoch …)::float8` (`epochOf` in `time.ts`). A JavaScript `Date` drops PostgreSQL's microseconds, so the wire value would no longer match Python's.

### Client, CSP and Caddy

- `@sveltejs/adapter-node` fixes its list of static files when `vite build` runs, so a file written into `build/client/` afterwards is a 404. `scripts/voice-files.js` writes `voice-files.json` after the build, and the Node server serves it itself (`voiceFiles` in `server/app.ts`).
- Keep the client free of inline script and style: the site CSP blocks them, and `pnpm build` fails on them. The one exception is SvelteKit’s start-up script, whose hash each page’s policy carries. Svelte transitions inject styles at run time, so animate with CSS classes.
- Caddy must never add a policy to a page or an asset from the Node server (it adds one to `/api/*`, `/ws` and its own error page). Node leaves the policy off a 304, and Chromium applies a 304’s headers to the cached page, so a Caddy policy there blanks the page on reload. The local Playwright suite does not go through Caddy, so check Caddy changes with `pnpm e2e:live`, against a local Caddy or the live site.
- `adapter-node` assumes https unless `ORIGIN` or `PROTOCOL_HEADER` is set, so set `ORIGIN` when running `pnpm start` locally. Unknown paths are 404s, not an SPA fallback; invites use `/?invite=`.
- The content pages render on the server (`export const ssr = true` in each one's `+page.ts`), so readers, search engines and link previews get the page without its script; the lobby and a guest's own pages render in the browser alone (`+layout.ts`). A content page that reads `window` or the socket breaks that: keep them to text, links and cards. They are server-rendered rather than prerendered because a prerendered page carries the CSP only in a `<meta>` tag, which cannot hold `frame-ancestors`, and skips `hooks.server.ts`.
- Every public page's title, description and social card come from `PUBLIC_PAGES` in `src/lib/nl/pages.ts`, which the sitemap lists exactly (P6.7). A new public page gets an entry there and `<PageMeta path=… />`; a new page that is a guest's own goes in `PRIVATE_PATHS`, which answers `noindex` and stays out of the sitemap. app.html has no `<title>`: the server writes the head of each page that renders in the browser at `%rivermind.head%` (`src/lib/server/head.ts`, through `hooks.server.ts`), the lobby's social card and an invite's `noindex` among it, since a link preview never runs the lobby's script. Two `<title>` elements in a server-rendered page would show crawlers the first.
- SvelteKit writes a server-rendered page's links relative (`./learn`), so test for those, not `/learn`.
- Build an each block's list in the script with `$derived`, never inline in the template. Svelte 5.58 compiles `{#each Array.from({ length: 5 }, (_, n) => step.board[n]) as card, i (i)}` with items that are not reactive, so a place whose value changes keeps showing the old one. `/hands` showed the first opened hand's board for every hand opened after it until P6.1.
- On a phone or an upright tablet the first screen is the game and adds up to `100svh`: what stands above the table (`--above`), the table, and a zone as tall as the action panel (`--zone`), in `NlTable.svelte`. Anything that makes the bar, the panel or the page's padding taller must change those numbers with it, or the panel covers the viewer's seat; `table.e2e.ts` measures it at iPhone sizes. A menu that opens from the bar is laid over the table at every size, never pushed into the flow, where it moved the table from under the pointer.
- A phone held sideways (`side:`, P6.0d) is in the `phone` variant too, so it keeps the pods, but on the wide oval's places (`seat-places.css` keeps the tall map to `TALL_MEDIA`, which leaves it out), with the bar, the seat tools and the dock in a column at the right. `NlSeat.svelte`'s `<style>` repeats the `phone` query for a pod's shown cards: change both together, or a sideways pod shows whole cards over the board. The dock there keeps the panel's height, so anything added to the bar or the seat tools must still fit 360px above it; `table.e2e.ts` measures it at three device pixels, since the board's cards snap to device pixels and are larger at one.
- The boxes for acting ahead of the turn (P6.5, “Check/fold” and “Call any”) stand where the action panel's sizes and slider rise, never where Fold, Call or Raise land: above the waiting line where the dock stands at the screen's foot, and at the dock's foot on a wide screen, which is why the wide dock is `min-h-112`. `settings.e2e.ts` measures the boxes against the main buttons in all six projects; a change to the dock, the panel or the boxes must keep it passing. The app puts them in the dock line's row for the same reason (`DockLine`).
- The table's motion follows the settings' speed (P6.5): every one-shot duration in `theme.css` is `calc(<time> * var(--motion, 1))`, “Fast” sets `--motion: 0.5` on the root and “Off” stills everything as reduced motion does (`data-motion` in app.css). A new one-shot animation takes the same form; the loops (the turn, a speaker, a waiting lamp) keep their pace.
- The table speaks to a screen reader (P6.6) from two visually hidden regions in `NlTable.svelte`: a `log` of each new event (`spokenEvent`) and an assertive line for the turn (`turnText`), both in `table.ts` and ported to the app's VoiceOver as `TableWords.swift`. When the turn comes the action panel takes the keyboard, but only from the dock or from nowhere (a removed button leaves focus on the body), never from a field or a menu; when it ends the dock keeps it. Always `focus({ preventScroll: true })`: nothing moves when the turn comes round.
- A menu that opens from the bar (the settings, the invite, the player menu, voice's panel) takes the keyboard when its button opens it (`giveKeys`), and Escape or Close gives it back to that button: on a phone the button can be in the hand log or on a seat, after the menu in the page's order. Voice's card that comes by itself on sitting down does not take it.
- Dim text by a palette colour (`text-haze`), never by `opacity`: axe judges the blended contrast, and a folded name at 55% failed it.
- The seat tools sit at the top of that zone, in one row, and the turn's panel covers them. A second row is covered by the waiting strip, so a new control for a seated player goes somewhere else: “Review last hand” is in the hand log's heading for that reason.
- Nothing may move under a finger when the turn comes round, and Fold, Call and Raise never land where another button was. A panel that can be open at that moment (the hand review) keeps a fixed height above its controls, and on an upright screen sits above the table, since the action panel rises from the bottom.
- A seat's box never changes size (`NlSeat.svelte`). A seat is centred on its place, so anything that comes and goes in its flow moves the plate by half its height: the plate jumped 21px on a fold and 10px when the turn's clock appeared. The hand keeps its cards' height with no cards, another seat keeps a row for its tags, the viewer's tags and clock hang under the seat (`absolute`), and on a wide table another seat's clock is a bar on its plate.
- On the wide table a bet keeps clear of its seat, its tags and the board by pixels (`betSpot` in `layout.ts`, and `--seat-drop`, `--tag-level`, `--tag-side`, `--seat-clear`, `--board-above` and `--board-below` on the stage in `NlTable.svelte`). After changing a seat's width, its tags, the cards' size or the centre of the table, change those numbers with it and look at tables of Calling bots, which all bet, at 9, 6, 5 and 2 seats, at 1024 × 768, 1280 × 720 and 1440 × 900: every bet is on the felt at the first turn. `pnpm visual`'s scenes show only the blinds.
- A compact hand (`.card-peek`, and a pod's shown cards) starts its second card 36 card units along, where a ten's index ends (34.5). Any nearer and a ten reads as a one: “10 7” was “17” in the hand list.
- A phone's felt can be 356px tall. A pod with its badge and tags is 82px, so the tall seat map (`layout.ts`) has one row above the board; check a change to it at 402 × 677 with nine seats, at a showdown and with blinds posted from the bottom corners.
- `web/src/lib/protocol-v2.ts` is the protocol's only source. After changing it, run `pnpm protocol:swift` for the iPhone app's types.

### Table voice

[docs/voice.md](docs/voice.md) is the design, with what the P4C.1 prototype found and how the frame encryption is built (P4C.2).

- No frame passes a transform as it came. Sealing and opening go through `KeyStore` (`sframe.ts`) alone: a frame it cannot seal is dropped (`unsent`), and one it will not open is dropped under its reason. Never add a path that enqueues a frame untouched, for a missing key or anything else (D-15).
- A key is bytes only until the page imports it. Give the worker each epoch's base key as a non-extractable `CryptoKey`, and derive AES keys with `deriveKey`, for one direction. `deriveBits` on a key is for the test vectors alone.
- `sframe-vectors.json` is RFC 9605's appendix C as the RFC prints it, written by `node scripts/sframe-vectors.ts rfc9605.txt`. Never edit it by hand, and keep key ids and counters as hex strings: they are 64-bit.
- An MLS proposal dies with its epoch, and a commit refers to the proposals it carries out. So after every accepted commit the voice service proposes again each removal still wanted (`Delivery.submit` returns them), and sends them to everyone, a newcomer included: a member who missed a proposal cannot apply the commit that follows.
- A member's state changes only through `Member.receive`. `commit` and `join` return a candidate, and the member moves to it only when the service has accepted the commit; a losing candidate is dropped.
- Nothing on a page in voice makes a long WebCrypto call. Browsers run WebCrypto in one queue, the worker's AES included: a single 50 ms PBKDF2 call cost every Firefox listener that much audio. The voice code is stretched in sixty short rounds for that reason (`voice-code.ts`).
- `EpochKeys` gives listeners a new epoch's key and moves the page's own sending in one step, and holds sending before `sendAs` when the group holds a stranger. Keep that order. A page tells `EpochKeys.seats` who is seated before it advances, or its own leaf is a stranger to it.
- The MLS working group's test vectors are fetched at a pinned commit and checked by hash (`web/src/lib/voice/mls-vectors/load.ts`), never committed: their repository states no license. A Vitest run that reports skipped tests there could not reach GitHub; CI fails instead. After changing the ts-mls pin, run them with the network up.
- `sframe.ts`, `sframe-transform.ts` and the worker follow the engine files' rule: no `#lib` imports, relative `.ts` paths and only erasable TypeScript, so the worker, the check page and Node all load them as they are.

- `VOICE_ORIGINS` is read by `origins.ts`: a web origin as a handshake writes it, and an app's own scheme (`rivermind-voice://app`, which WebKit sends for the app's voice page) kept as written, because a URL parser makes it the opaque `"null"`. Never admit `"null"`: every sandboxed page sends it.
- The voice service is the one process facing the internet beyond loopback, through a C++ media worker. It holds the voice key (`voiceKey` in `tokens.ts`, derived from the session secret), never the secret itself, and a token names the player's public reference, never the player id. Keep both: either would let a compromised voice service forge a guest's session.
- Who is in a table's voice is the table server's to say (`voicePeople` in `api/voice.ts`), and it sends the voice service the whole signed list (`seats.ts`) whenever that changes. The lists ride on the runner's listeners, which run only for a change that emits events: a test that changes a table must do it through a real action (`untilBust` in `voice.spec.ts` plays to a bust), not by writing to the table.
- The voice service ends a departing person's consumers itself, before it says they left. mediasoup's own `producerclose` comes later and is ignored then: without that, under load a page heard `left` before its stream ended.
- `VoiceRoom` (`room.ts`) is what a page holds, and each connection a `VoiceSession` with its own worker and keys: a new group starts again at epoch 0, and a key store never goes back. Produce with `stopTracks: false`, or the microphone ends with the session. Playwright's WebKit reports a close with 1012 as 1005, so 1005 brings a room back too.
- Everything a room does goes through its `serial` queue (`service.ts`): its sockets' requests and their departures. The delivery service is not safe to call twice at once, and the order is what tells a commit's author before the removals that follow it.
- The voice service logs counts, durations and errors, never a table, a player, a handle, a token or an address; `service.spec.ts` reads a session's log for each. Rooms are numbered by the process.
- Voice signalling outlives a site deploy: `update.sh` restarts the voice service only when `build/voice/` changed, and pages from the release before stay connected. A change a page or service of the other version would misread gets a new protocol version and a reader for the old one. An answer's `id` and `ok` come last in its envelope, and no response names a field `id`, `ok` or `error`.
- `build/voice/` is bundled on its own (`vite.voice.config.ts`), sharing no chunk with the site's server, so that it changes only when voice does. mediasoup in that bundle finds its directory through `__dirname`, which the bundle's banner defines: without it the service fails wherever no `node_modules` sits above the release, and works on this Mac because one does.
- ts-mls 1.6.4 is patched (`web/patches/ts-mls@1.6.4.patch`, pnpm's `patchedDependencies`) where it departs from RFC 9420 and mls-rs does not: `external_pub` is written and read with its length, both forms of `external_senders` are read, and the commit secret is one derivation past the last path secret of the filtered direct path, as ts-mls 2 has it ([docs/voice.md](docs/voice.md#mls-rs-and-ts-mls-in-one-group)). Keep the patch until the site moves to ts-mls 2, and write `external_senders` as RFC 9420's vector (`serviceExtension` in `group.ts`), never as one sender: the iPhone app's mls-rs cannot read that. To change the patch, `pnpm patch ts-mls@1.6.4`, edit, `pnpm patch-commit`, then run the voice tests (the working group's vectors among them) and `pnpm voice:mls`.
- The app's MLS member (`ios/mls/src/lib.rs`) follows `group.ts` rule for rule, as the bots follow their Python: a change to what a member creates, joins from, applies, commits or exports lands in both in the same commit, and `pnpm voice:mls` must agree. A change either side of the group a page of the other version would misread is a new voice signalling version, as v2 was.
- Import ts-mls by subpath (`ts-mls/createCommit.js`), never from `'ts-mls'`: its root loads a provider that needs `@noble/hashes`, which it does not declare, and the import fails under pnpm.
- Never call `joinGroupExternal` with `resync` set for a member whose signature key may not be in the group. ts-mls 1.6.4 finds the old leaf by signature key alone and never returns when there is none. A reloaded page joins as a newcomer, and the service proposes its stale leaf's removal.
- A ts-mls state is never changed in place: every call returns the next one. Keep the state a commit was made from until the service has accepted that commit.
- The service gives a client the Router's capabilities without `urn:ietf:params:rtp-hdrext:ssrc-audio-level` and refuses a producer that names it. Audio levels on the wire would tell the server who is speaking.
- Pages offer voice only where `GET /api/voice` says so (`RIVERMIND_VOICE_OFFER=1` with a voice service). The live web unit sets it since P4C.9, and Caddy routes `/voice` to the voice service; to take voice off the site, remove that line and deploy. Never set `RIVERMIND_VOICE_PROXY` on the live unit: it is for development and the browser tests, and a web deploy would cut every conversation it carried.
- Caddy matches `/voice` by path alone, as it does `/ws`. A WebSocket handshake over HTTP/2 has no `Upgrade` header, so a matcher on one would send those handshakes to the Node server, which drops them.
- The cap on TCP connections to the media port is a table of this site's own, `inet rivermind_voice` (`deploy/voice-firewall.nft`), loaded by the voice unit's `ExecStartPre=+` and by `update.sh`. Never put its rule into `ufw`'s tables or flush the ruleset: the host's other tables belong to `ufw`, Docker and Tailscale. A voice candidate leaves that line out, so it never touches the live table.
- The voice unit's `SystemCallFilter=@system-service` answers a system call outside the set with EPERM, and the candidate check only starts the service: a call that mediasoup's worker makes mid-conversation would fail there unseen. After changing the mediasoup or Node version, run calls through a scratch copy of the unit on the host over UDP and TCP and kill its worker once ([docs/voice.md](docs/voice.md#the-launch-p4c9) has how); add a group of calls to the filter if one is needed, never drop the filter.
- Chromium echo-cancels only what it plays from a peer connection, so in Chromium the voice mix goes through `Playback`'s local loopback into an audio element (`playback.ts`). Never play voice straight from Web Audio there. Tell Chromium apart by `navigator.userAgentData`, never the user agent string: Playwright gives every engine its project's string, and a Firefox page claiming Chrome took the loopback.
- A page sends `status` only to a service whose welcome says `statuses: true`; a service from before P4C.6 closes a socket that sends a request it does not know.
- The keyless listener exists only in `voice/check/tap-server.ts`, which runs `voice/server.ts` with mediasoup's observers attached and is never bundled. Never give the service itself a way to copy audio out, for tests or anything else.
- A suspended person's speaking (P4C.8) is enforced by the voice service from the seat list's `silenced`, whose times end it by themselves: a page's own state only shows it. A list from before P4C.8 has no `silenced`, so keep the field optional.
- A media worker that dies is replaced in the same process (`Media`, P4C.7), and the service sends every page away with 1012 to come back into new rooms: nothing of a Router survives its worker, so never try to carry a room across. The process exits only when no worker can be started (`onfailed`), and systemd's `RestartSec=3` is then the wait.
- A page's recovery has one order (`VoiceSession` and `VoiceRoom` in `room.ts`): ICE again on a transport that lost its path (`transport.restart`, asked only of a service whose welcome says `restarts: true`), a new session when that has not connected it within `ICE_GIVE_UP_MS`, and tries less and less often until `GIVE_UP_MS`, when the room ends. A hello the service refuses for good (`REFUSALS`: full, not seated, a bad token) ends the room at once; never make it retry those. Two sessions in a row whose audio never reached the media server end it too, with 4504 (`unreachable`), a close code only the page uses: the network blocks voice's port, and the table says so.
- A person who chooses “Listen only” after joining with the microphone keeps a paused producer, so they say so with `status`'s `listening` (P5D.10), and `VoiceRoom.people` counts them as not sending; without it every other page showed them “In voice”. The field is optional both ways: a service from before ignores it, and the service names it in `PeerInfo` only while it is true.
- `full` is the service's own word for its limit (`VOICE_MAX_ROOMS`, `VOICE_MAX_PEOPLE`), with close code 4503. A page from before P4C.7 shows it as a failure to start; nothing else reads it.
- A room is closed the moment its last person goes, and one opened for a hello that was then refused is closed too (`#shut`): an empty room left open would count against the limit for good.
- An AudioWorklet module must be a file of its own. Vite inlines a small asset as a `data:` URL, which the CSP blocks, so anything that builds one sets `assetsInlineLimit` (the site's config and `voice/check/vite.config.ts` do).
- In Chromium the playback loopback is a second Opus encode and jitter buffer on the listener's side. It asks for 10 ms frames and the smallest buffer (`forLoopback`, `jitterBufferTarget`); measure with `pnpm voice:measure delay` before changing either.
- The RNNoise node takes one channel, set explicitly (`rnnoiseNode`). With its defaults it put out a second, silent channel, and the mix down to mono halved the voice's level. A Web Audio render of a mono signal does not show that: judge a change to the microphone's path by a real capture (`scripts/voice-measure-linux.sh denoise`, Chromium on Linux with a file as its microphone).
- RNNoise's worklet starts its WebAssembly asynchronously and plays silence until it has, so an `OfflineAudioContext` render must wait for it (`suspend` at the first block, or a lead of unmeasured audio in Firefox, which has no `suspend`); `voice/check/denoise.ts` does both. Import `denoise.ts` only dynamically: the library defines an `AudioWorkletNode` subclass on import, which Node and any page without voice have no use for.
- A seat's voice glyph sits on an ink tag or plate, so every part of a voice sprite has a face colour inside its outline: a stand drawn in ink alone vanished.
- mediasoup's install script downloads its worker binary from GitHub for the platform, the architecture and, on Linux, the kernel's major version. `allowBuilds` in `web/pnpm-workspace.yaml` permits it. A release carries no `node_modules`, so a bundled service needs the binary beside it and `MEDIASOUP_WORKER_BIN` naming it (`web/voice/prototype/bundle.ts` shows how).

### Styles

Pages and components are styled with Tailwind utilities on the theme in `web/src/styles/theme.css` ([docs/design.md](docs/design.md#styling-tailwind-on-the-kits-own-theme) has the tokens, variants and what stays outside utilities). Check every change to styles or markup with `pnpm visual` against captures of the commit before it.

- One utility per property on an element. When two set the same property at the same variant, the stylesheet's order decides, not the markup's: a tag with `ml-3` and `ml-0` kept `ml-3`. Build class strings so that never happens.
- Layers decide before specificity: preflight, then `base` (app.css), then the kit (`kit.css` and `sprites.css`, `components`), then utilities. A component's `<style>` block is unlayered and beats them all, so a property set there cannot be changed by a utility.
- Preflight removes margins, borders, list markers and link underlines. A page that needs one says so (`list-disc`, `my-10`). Checkboxes keep each browser's own margins (`margin: revert` in `base`): WebKit's differ from Chromium's.
- `grid-cols-5` and `auto-cols-fr` are `minmax(0, 1fr)`. Where the layout was drawn with plain `1fr`, write `grid-cols-[repeat(5,1fr)]`.
- Write a value out when it must match exactly: `bg-[rgb(12_13_21/0.94)]`, not `bg-ink/94` (the modifier rounds the alpha), and `[box-shadow:…]`, not `shadow-[…]` (which brings Tailwind's ring and shadow variables into the page).
- The translate utilities set the `translate` property, not `transform`. A keyframe that animates `transform` then moves on top of it, so write keyframes as offsets from the resting place.
- Tailwind reads every word of a scanned file as a possible class. Do not name a class after a utility (`grow`), and add an ordinary word that turns into one to the `@source not inline(...)` list in `app.css`.
- A variable named `state` in a component makes `$state(...)` a store read; Svelte only warns.
- The theme holds no font weights, so `font-normal`, `font-bold` and their kin make no CSS and no warning: write `font-[400]`. The bots page's row headings stayed bold that way until the UI pass of 2026-11-27. Check a utility that seems to do nothing in the built stylesheet.

### Art

The site has one look (D-18), drawn in CSS and SVG. Its tokens are in `web/src/styles/theme.css`, whose contrast `theme.spec.ts` measures; the kit is `kit.css` and `sprites.css`. The deck, the sprites and the site's icons are drawn by `web/scripts/art/` (`deck.js`, `ui.js`, `icons.js`) from the palette in `theme.css`, and `pnpm art` writes them into `src/lib/art/` and `static/`. [The design notes](docs/design.md) and the `/style` page describe the kit.

- Never edit a generated file by hand. Change the generator, run `pnpm art --preview <dir outside the repo>`, open `art.html` at each device-pixel ratio, and commit both; `art.spec.ts` fails on a file that drifts. `pnpm art` writes the iPhone app's look too (`scripts/art/swift.js`), so a change to the art or the palette changes the app in the same commit.
- Draw only with palette colours. The icons' PNGs come from `icons.js`'s own rasteriser, not a browser, so they are the same on every machine.
- Size cards with `--k`; they snap to whole device pixels per card unit, so check them at DPR 1, 2 and 3.
- Nothing loops in place by moving: an infinite animation changes colour, opacity or a shadow, never `transform` or a box's position. Playwright waits for an element to stand still before it clicks, so a smooth bob on the seat to act never let it click that seat's name (`pnpm visual` stalled there), and a finger met the same moving target. `--animate-nudge` is a glow (`turn` in `theme.css`), and `theme.spec.ts` holds it to that.
- Name a group by `aria-label`: a group named by `aria-labelledby` crashed Firefox's page at a nine-seat table in Playwright every time a test looked a group up by name.

### The iPhone app

[docs/ios.md](docs/ios.md) is the design (Phase 5D, D-19).

- **One server, one game.** The app speaks protocol v2 on `/ws`, the HTTP API and voice signalling v2 on `/voice`, as a page does, and decides nothing about cards, turns or chips (D-2). Every settled decision holds in it: no purchase and no ads (D-1), bots labelled with their evaluations (D-7), guests (D-12), voice end-to-end encrypted with no unencrypted path (D-15), no free text (Q-4), no third-party SDK (Q-6).
- **A newer server must never break an older build.** Decode every server message so that unknown fields are ignored and an unknown kind or code decodes as itself (every string union in `ProtocolV2.swift` is an open type with `known` and `isKnown`, and `ServerMessage` and `VoiceNotice` have an `unknown` case), never as a closed `enum` that fails.
- **The protocol types are generated.** `ios/RiverMindKit/Sources/RiverMindKit/Protocol/ProtocolV2.swift` and `VoiceSignalling.swift` are written by `pnpm protocol:swift` (`web/scripts/protocol-swift.ts`) from `protocol-v2.ts` and `signalling.ts`; never edit them, and run it after changing either source (Vitest fails while they are stale). A new `number` field is an `Int` unless the generator's `FRACTIONAL` lists it. An optional field that may be null (`x?: T | null`) is written as null only when its struct's `nulls` names it: the server reads a missing `bots` as the default bot and a null one as no bots. `ios/RiverMindKit/Fixtures/protocol.json` is every message and body of the two recorded sessions, written by `pnpm ios:fixtures` (Vitest fails while it is stale), and the Swift tests decode each and encode it back to the same JSON.
- **The look is generated** (P5D.5, [docs/ios.md](docs/ios.md#the-look-p5d5)). `Look/Tokens.swift`, `Look/ArtLibrary.swift` and `RiverMind/Assets.xcassets` are written by `pnpm art` from `theme.css`, `kit.css` and `scripts/art/`; never edit them, and colour and size everything in the app from them, never from a hex or a number typed in a view. After a change to the art, run `pnpm ios:fixtures` too, so `ArtParityTests` compares with the new reference. The kit's snapshots are compared only on the macOS they were recorded on: after a deliberate change, record them with `RIVERMIND_RECORD_SNAPSHOTS=1 swift test --filter KitSnapshotTests` and look at every image that changed before committing it. A new test that draws goes under `LookRendering`, which runs them one at a time: drawing holds the main actor, and run together they starved the table connection's two-second waits until those tests crashed.
- **Logic in the package.** Anything a test needs goes in `RiverMindKit`; the app target holds SwiftUI views. The package must build with Swift 6.2 (CI's Xcode 26.6) as well as this Mac's: its `swift-tools-version` stays 6.2 until CI's Xcode moves.
- **Warnings fail.** Both targets and `ios/test.sh` treat warnings as errors; the script also fails on a `@preconcurrency` warning the compiler will not promote. Mark an `XCTestCase` `@MainActor`.
- **Files, not project churn.** The app's folders are synchronized groups: add a file to the folder, never to `project.pbxproj`. A new target or build setting is an edit Xcode makes; keep the project free of absolute paths and of a development team until Q-13.
- **Every supported build keeps working** (P5D.11). The server serves every app build from `OLDEST_APP_BUILD` (`site.ts`, in `GET /api/config`) on, and `app-sessions.spec.ts` replays each one's recorded session (`web/src/lib/server/api/app-sessions/build-<n>.json`). A server change that fails it either keeps the old shape beside the new one, or raises `OLDEST_APP_BUILD`, which needs the owner (it sends every older app to the App Store) and deletes the retired builds' recordings. A build that changes what it sends gets a new `AppBuild.number`, equal to `CURRENT_PROJECT_VERSION` (`ios/test.sh` checks), and a new recording (`RIVERMIND_RECORD_APP_SESSION=1 ios/test.sh package`); never edit a recording by hand. The replay deals from a seeded deck and checks the types each field had, so record on the same deck: a recording on random cards whose practice hand reached a showdown saw the bot's cards, and the replay, where it does not, failed on `$.seats[1].cards: null, where build saw array` (build 4 once; build 5 three times running, since P6A.2's Easy calls more). Record against the seeded site on the replay's first deck: `PORT=4496 SEED=7000 PRACTICE_STACK=10000 node e2e/seeded-server.ts` from `web/`, then `RIVERMIND_SERVER=http://127.0.0.1:4496 RIVERMIND_RECORD_APP_SESSION=1 swift test --filter AppSessionRecordingTests` from `ios/RiverMindKit` (`TestServer({ seed: 7 })` deals from 7000 on).
- **Deleting a guest** goes through `Tables.deleteGuest` alone, which marks them, takes them out of every table and erases them once no table seats them (`Site.erase`). A new table or column that names a player needs a line in `erase`, in the order it keeps: anything a later step's cascade would lose first. A guest's seat in a stored hand becomes `DELETED_PLAYER` ('deleted', “Former guest”), never null: `hand_players` ties a null player to a bot. Stats (P6.2) and, after 1.0, leaderboards (P6.3) must leave that player out.
- **Which server.** A release build talks to the live site alone. Only a debug build reads `RIVERMIND_SERVER` and allows plain HTTP to a local address (`Config/Debug-Info.plist`); never add that exception to a release build.
- **Voice is the site's own code** (P5D.10, D-24). The app runs `TableVoice` in a web view from its own files (`web/voice/app/bridge.svelte.ts`, `VoicePage.swift`), hands it the table and each tap, and draws what it posts (`AppVoice` in RiverMindKit). Never give Swift a voice rule, key, group or room: change the site's voice code, and the app follows. The page is served under `rivermind-voice://app/` with the site's policy, and the app makes only its two API calls (`/api/voice`, `/api/tables/{id}/voice`) for it; add no other. `Voice.bundle` is built by `pnpm voice:bundle` (`ios/test.sh`, `ios/crossplay.sh` and `ios/voice-crossplay.sh` run it) and never committed. The tone and the vectors that a debug build's voice UI tests use (`RIVERMIND_VOICE_TONE`, `RIVERMIND_VOICE_VECTORS`) stay under `#if DEBUG`; never let a release build replace the microphone. The panel's and seats' voice words are in `voice-words.ts`, ported as `VoiceWords.swift`. When the app goes to the background or a call takes the audio, it leaves voice cleanly and says so on return (Q-16): never let a room sit with a page WebKit has silenced.
- **Ported code is held to its source.** What the app computes only to show (hand names, bet sizes, replay steps, wording) is ported from the page with fixtures the TypeScript writes, and a change to either side lands in both in the same commit, as the engines do. The ports are in `RiverMindKit/Display/`; `ios/RiverMindKit/Fixtures/display.json` is written by `pnpm ios:fixtures` (`ios-display.spec.ts`, which fails while it is stale) and `DisplayParityTests.swift` matches it. Wording a component needs that the app shows too goes in a `.ts` module, not inline in the `.svelte` file, so the fixture can reach it. Port JavaScript's number formatting by its rule, never by `String(format:)`: `toFixed` rounds a tie up and the C formatter does not (`Faces.toFixed`).
- **The session lives in the Keychain**, not a cookie store: `APIClient`'s URL session keeps no cookies, and the client sends and stores `rm_session` itself (`KeychainSessionStore`). A 401 makes the guest again once with `POST /api/session`, as a page's reload does; a 429 is reported (`APIError.limited`) and never retried.
- **The table connection** (`TableConnection`, P5D.3) follows `connection.svelte.ts`: a change to how the page's socket behaves lands in both, with a test on each side. Never send a refused action again by itself: ask for a fresh view and let the guest decide. The socket closes only after what is queued on it has gone (`unsent`): closed at once, a leave was never sent and the guest kept their seat and chips (P5D.12). `ios/RiverMindKit/Fixtures/session.json` is what a TypeScript client sees at the seeded practice table (`ios-session.spec.ts`, `pnpm ios:fixtures`), and the app's connection must see the same there; it starts at the second hand because the first may be dealt before the socket joins. The seeded site is built in one place, `web/e2e/seeded-site.ts`, for `seeded-server.ts` and the fixture alike, and the session check needs a fresh one, since each table deals from the next seed. A server for a restart check keeps one session secret across restarts (`RIVERMIND_SECRET` in `web/e2e/restart-server.ts`): a new secret signs the guest out, and the check then sees that instead.
- **Node runs the test servers as they are.** `seeded-server.ts`, `seeded-site.ts` and `restart-server.ts` are run by Node's type stripping, so they import nothing with parameter properties or enums: `e2e/server.ts` has them, and Node refuses it.
- **The voice UI test starts from a fresh install.** The voice page keeps the person's choice to join in its storage, so a second run skipped the card; `ios/voice-crossplay.sh` uninstalls the app first. It also passes `-collect-test-diagnostics never`: xcodebuild otherwise spent ten minutes collecting the simulator's diagnostics after a passing test, and the browsers' side gave up waiting. On the guest's turn the action panel covers the seat tools, “Voice” among them, so the test takes the turn before it opens voice (`openVoice`).
- **Measuring a tone in decoded frames:** a decoder started afresh per frame clicks every 20 ms, which puts lines at every multiple of 50 Hz. Decode a run as one stream and measure between those harmonics (733 Hz, against a band 25 Hz past each multiple of 50), with enough windows for a median to mean something (four at least: two one-second windows once read 21 dB from noise), as `app-voice.crossplay.ts` does.
- **XCUITest reads a row as one element.** SwiftUI folds a `LabeledContent`'s label and value into one label (`RiverMind Easy, 2 to 9 seats`): find a row by its accessibility identifier and compare its label. A test run that hangs after “Restarting after unexpected exit” is stuck in xcodebuild's retry: stop it and read the log.
- **A launch rejoins the table.** The app follows the table it last followed, per server, as a page's reload does, so a UI test that ends at a table leaves the next test's launch there: leave the table at the end, and start from the lobby whatever the launch shows (`LobbyPlayUITests.launch`). Practice returns the guest's existing practice table, where a guest who never acted is sitting out. The debug launch options `RIVERMIND_TABLE_SEATS` and `RIVERMIND_JOIN_TABLE` leave a rejoined table first.
- **The table keeps the site's rules for a phone** (P5D.7, `TableScreen.swift`). The bar, the table and the zone at the foot never change size; Fold, Call and Raise stand in three fixed places in a row at the foot of the zone, an empty place where one is not offered, and no other control ever stands there: put a new control in the seat tools' row at the top of the zone, or in a sheet or menu, which open over the table. A pod has a fixed size (`PodView.size`, the frame's six-point border included), so nothing that comes and goes moves it. `TablePlayUITests` checks the frames. On a screen wider than tall and at least 700 points (an iPad, a large window, an iPhone held sideways: P5D.12) the bar and the zone stand in a column at the right instead, the zone's foot at the screen's foot; the layout follows the size it is given, never the device. After changing the table's layout, run `LayoutUITests` on an iPhone and an iPad ([docs/ios.md](docs/ios.md#ipad-and-landscape-p5d12)): XCTest's own screenshot of a sideways iPad comes back cropped, so look with `xcrun simctl io <device> screenshot`.
- **Never give a screen's root an accessibility identifier on a plain container.** On a `Group` or stack it overwrote every control's own identifier inside (P5D.7's bar); make the root `.accessibilityElement(children: .contain)` first.
- **Large text and the accessibility audit are low priority** (owner, 2026-11-29). `AccessibilityUITests` audits labels, hit areas and the rest, but not text clipping, Dynamic Type or contrast, and its largest-text walk runs only with `TEST_RUNNER_RIVERMIND_A11Y_LARGE_TEXT=1`. Don't spend a session on a large-text or clipping report; keep the app usable at the default sizes.
- **What the site keeps is said in three places** (P5D.15): the privacy policy (`/privacy`), the privacy label's answers in [docs/ios.md](docs/ios.md#what-the-app-sends-and-the-app-stores-questions-p5d15), and the code. A change to what the site or the app stores, logs or sends (a new column naming a player, a new log line, a new header) updates the first two in the same commit. The facts the pages state are in `web/src/lib/nl/policies.ts`, and `policies.spec.ts` holds them to `auth.ts` and the Caddy site.
- **Every uploaded build has its own build number** and a recorded session (`build-<n>.json`); `ios/release.sh` refuses one without. The version is the app's own, not the site's.
- **Content both show is in `content.ts`** (P5D.8). The table rules, how bots play, the simple bots, the caveats and how a model was measured are in `web/src/lib/nl/content.ts`, which `/fairness` and `/bots` render and `ContentWords.swift` ports; `display.json`'s `content` holds them together. Change the words there, never in the page.
- **The site association file** (`/.well-known/apple-app-site-association`, `appSiteAssociation` in `web/server/app.ts`) is served by the Node server only when `RIVERMIND_APPLE_APP_IDS` names the app's ids, and names `/?invite=` alone. Add a path to it only for a link the app opens (such as P6.1a's shared replays, after 1.0), and keep it free of any policy header and redirect, which iOS refuses.
- **The table's words are the page's.** What `NlTable.svelte` works out from a view to show is in `web/src/lib/nl/table.ts`, ported as `TableWords.swift`, and the seat map and clock as `TableLayout.swift` from `layout.ts`; `display.json`'s `table` and `layout` parts hold them to each other. SwiftUI has a `Layout` of its own, hence the name.

## 9. Testing pitfalls

**Waits in tests.** Bound a wait by time, never only by turns of the event loop. A server saving to PostgreSQL spends the wait idle, where a turn takes microseconds: 20,000 of them passed in CI before a few dozen saves had, and the same test passed on a busy Mac, where turns are slow. The helpers in `tables.testing.ts` wait for at least their turns and at least ten seconds.

**Vitest table-server tests.** `TestServer` (`web/src/lib/server/api/tables.testing.ts`) is the whole table server in one process, with seeded decks and a `ManualClock`. Nothing times out unless the test moves the clock. Call `await server.settle()` before reading a table's state after a request, and before moving the clock: it waits until the bots have stopped acting.

**Playwright.**

- The turn’s action panel opens above the table controls and pushes them down. Wait for the `Your action` group before clicking a button below it, or the click can land where the button was. On a phone the panel covers the seat tools instead; Playwright scrolls them clear of it before it clicks.
- The lobby lists every open table on the test server, each with its own “Sit down”, and has its own “Blinds” filter. Reach the new-table form through `newTableForm()` and a listed table through its `li[data-table]` row.
- After an action the panel stays up, disabled, until the table answers. Decide on an enabled button and click it by its exact label, as `playUntil` does: a click on a stale decision waits and lands on the next turn’s button. Give every check of a button’s state a timeout.
- `playUntil` acts between two looks at its condition, so never use it to wait for our own turn: it can act on a panel that came up after it looked, and then report the turn that action ended. `ourTurn` in `e2e/review.ts` waits without acting.
- RiverMind Easy folds to almost every raise, so a guest who shoves or folds rarely busts, and it often folds to a short stack's blind, so one who folds everything can trade blinds with it for minutes. On live random cards a guest who checks or calls every turn busts in 3 to 72 seconds, and now and then not within any limit. A test that needs a bust therefore runs against a site of its own whose table is seeded (`seededServer` in `e2e/server.ts`, which starts `e2e/seeded-server.ts`), where the same play busts in the same hand every run; `practice.e2e.ts` says how to pick a seed again after a change to the engine or the bot.
- Playwright empties its output directory when a run starts. A second run with the same configuration in `web/` deletes the first one's traces, and its tests then fail on `ENOENT`. `pnpm visual` has its own directory for that reason; do not start a second `pnpm e2e` beside a running one.
- `pnpm e2e` and `pnpm visual` build the working tree when they start (unless `E2E_SKIP_BUILD` is set). Capture every “before” run of a screenshot comparison before the first edit, or from a copy of the commit (`git archive HEAD web`, its own `pnpm install --frozen-lockfile`, `E2E_MODELS_TAG` set, and `VISUAL_OUT` as an absolute path). A second “before” run started after editing began captured the half-made change, and the comparison then passed pixels it should have flagged.
- The trace keeps DOM snapshots but not the screencast (`screenshots: false` in `playwright.config.ts`). The screencast made every WebKit action slow enough to time tests out in CI; don’t turn it back on.

**Accessibility in Playwright** (P6.6, `a11y.e2e.ts`). axe (`@axe-core/playwright`) runs against WCAG 2.2 AA and fails on serious and critical findings. Let entrance animations finish first: mid-fade, the action panel's buttons failed on contrast. WebKit's Tab on a Mac skips buttons and links, as Safari's does by default, so the tests press Option-Tab there (Linux's WebKit, in CI, tabs to them). Playwright's Firefox crashes a page now and then while axe reads it with someone else playing at the table (any rule, any part of the page; legacy mode too), so the two-person scenes are scanned in Chromium and WebKit only, which read the same document.

**Voice in Playwright.** Each engine needs its own handling, and what it cannot do is in [docs/voice.md](docs/voice.md#testing) and `web/voice/check/browsers.ts`. In short: Firefox's fake microphone works from preferences; Chromium's works on Linux but not on this Mac (`getUserMedia` never settles), where a Web Audio tone stands in; Playwright's WebKit needs the `microphone` permission, one browser per person and no `AudioContext`, and connects only from a page that has captured. On Linux, as in CI, Playwright's WebKit has no `RTCRtpScriptTransform`, and with no sound device Firefox's `AudioContext.resume()` never settles: a check that must pass there reads WebRTC's statistics instead of an analyser. Two Firefox pages connected directly hand each other's receivers padding as frames with no bytes, which the transform counts as `empty`. Firefox's ICE fails against a media address on loopback alone, so a test service also listens on the LAN address. The relay (`voice/check/relay.ts`) reaches the service from its own LAN address, never loopback: the service tells a page the address it saw, and Firefox drops a path whose address is loopback. Clocks for a delay are read on the audio thread (`Date.now()` in a worklet's `process`), never from the page's thread, whose timers wait behind everything else. A hung `getUserMedia` or a hung `page.evaluate` keeps a browser alive past its test: bound such experiments with a kill, and check for stray browsers afterwards.

**A web view in the app** (P5D.9). A `WKWebView` in no window never runs its page: a hidden one must be in the window, as a transparent point will do. When the app goes to the background, WebKit interrupts the page's `AudioContext`, stops its audio both ways and ends its microphone track for good, whatever the app's audio session and background modes say.

**Safari in the iOS Simulator.** It is Safari itself, where Playwright's WebKit is not, and it shares this Mac's loopback, so `http://127.0.0.1:<port>` is a secure context there. Its microphone gave no audio on this Mac: a call through it connects and sends no frame, so the voice check page has “Call with a tone” (`web/voice/check/`), and at a live table the Simulator's person is heard by nobody. `xcrun simctl privacy <device> grant microphone com.apple.mobilesafari` ends Safari; open the page again after it. Safari asks for the microphone again when a page that was hidden comes back, by its own rule. Other sessions boot simulators too: make one of your own (`xcrun simctl create`) and name it in every call.

**`races.spec.ts`'s random requests.** Which of its 900 requests land depends on the order every request awaits things in, and a sit that lands is rare. After a change to that order a seed can lose its last one: pick a seed that has every kind again, as the comment there says, once the invariants themselves still hold.

**The browser pane.** When the pane is hidden, the page runs in the background and CSS animations stay on their first frame, so an element with an entrance animation (a reaction bubble, a win label) looks invisible. Finish them with `document.getAnimations()` before judging a screenshot.

## 10. The live server

The site runs on the owner’s ubuntu-vm under the web platform contract (`/home/sawyer/github/ubuntu-vm-backup/docs/web-platform.md`, which wins over this file where they differ). [CONTRIBUTING.md](CONTRIBUTING.md#deploy-rivermindpokercom) has the full description; the facts later steps rely on are in Phase 0 of BUILD.md.

- **Deploy** (standing approval, D-21; between build runs, the coordinating session's job since 2026-11-30: [section 3](#3-autonomy-and-owner-gates)): after the push, run `ssh root@ubuntu-vm 'bash /home/sawyer/github/rivermind-poker/deploy/update.sh'`. It deploys `origin/main`, fix-forward: it builds `git archive` of the commit in `/home/sawyer/web-work/` as sawyer and runs the Python suite, the champion check and the web suite (check, lint, Vitest on the test database, the engine and bot parity checks, the build). When GitHub's CI has passed the commit's `test` and `web` jobs, it skips pytest, Vitest and the parity checks, which CI ran (P6A.14, `deploy/ci-status.py`); a job the push left out counts as the earlier push's result for it (P6A.17). Otherwise, a run still going included, it runs them (about 6 minutes), and its `suites:` line says which. `web` is the quick job, done 4 to 5 minutes after a push, so deploy without waiting: never pass `RIVERMIND_CI_WAIT`, which is kept for a by-hand run. `RIVERMIND_DEPLOY_SUITES=always` forces the suites. Then, inside one `with-deploy-lock` process, it stages a release under `/srv/rivermindpoker.com/` with `REVISION`, dumps and migrates the database, starts the release as a candidate on a port in 4400-4499 and checks it, switches `current`, restarts the Node server (which restores the open tables, hands in progress included), checks that `/healthz` and `web-live` report the commit on Node 26, applies the Caddy fragment through `caddy-apply` if it changed, and smokes the public site. A failure before the switch leaves the old release serving; a failure after it is fixed by a new commit, never by pointing `current` back.
- **Check it live** with `bash deploy/smoke.sh https://rivermindpoker.com` on the host, and `pnpm e2e:live` from `web/`, which also puts guests in table voice through the site's `/voice` and the public media port (`voice.live.ts`). With `LIVE_RESTART_COMMAND="ssh root@ubuntu-vm systemctl restart rivermind-poker-web"` the latter also restarts the server mid-hand. What is live is what `/healthz` and `sudo /home/sawyer/github/ubuntu-vm-backup/bin/web-live rivermind-poker-web.service` report, never the checkout. Record the revision, the release and the results in BUILD.md.
- **Models:** `/srv/rivermind-poker/models/champions/<name>/{checkpoint,bundle}` and `/srv/rivermind-poker/models/tables/hu-m1`, root-owned and world-readable. The web unit reads the champions through `RIVERMIND_MODELS`, and `update.sh` verifies them against the registry before the site changes. Copy a newly promoted champion there before deploying ([docs/bots.md](docs/bots.md#where-models-are-kept)).
- **Services:** `rivermind-poker-web` (Node 26 from `/opt/node-26`, 127.0.0.1:4320, a dynamic user) behind [the Caddy site](deploy/rivermindpoker.com.caddy). There is no other table server. `rivermind-poker-voice` ([its unit](deploy/rivermind-poker-voice.service): 127.0.0.1:4323, media on UDP and TCP 3478, another dynamic user bound to those ports alone) runs beside it since P4C.4, and Caddy routes `/voice` to it since P4C.9; its key is `/var/lib/rivermind-poker/voice-key`, which `update.sh` derives from the session secret, `ufw` allows 3478, and the table `inet rivermind_voice` caps TCP connections to it at 32 an address. `update.sh voice-candidate RELEASE`, inside `with-deploy-lock`, checks a staged release's voice service alone. Port 4322 is fieldcadence.app's.
- **Database:** `rivermind_poker` on the host cluster, with its tables in the `app` schema, set up by [`deploy/setup-database.sh`](deploy/setup-database.sh), which is safe to rerun. Credentials for the web, migration and test roles are in root-only `/etc/web-apps/rivermind_poker/{web,migration,test}.env`.
- **The owner's tables** (P6A.18): as root on the host, `/opt/node-26/bin/node /srv/rivermindpoker.com/current/build/moderation.js tables` lists the open tables and `close TABLE_ID` closes one, paying its people back. They speak to the server's Unix socket, `/run/rivermind-poker-web/admin.sock`; the deploy checks that it answers. A table no person has used for six hours closes by itself. `counts` prints the aggregate counts (P7.1): the open tables, guests and hands from the database, errors logged, and the voice service's tally from its loopback `GET /counts`. Uptime and `/healthz` are watched by the owner's status service (status.dunamismax.com).
- **Session secret:** `/var/lib/rivermind-poker/secret`, root-only; the web unit reads it as a systemd credential. Replacing it signs every guest out for good.
- **Shared host:** take `with-deploy-lock` around anything that changes shared state, touch only this site's release tree, unit, Caddy fragment, database and env files, and change Caddy only through `caddy-apply`. On the host, run git as `sawyer`. When copying files from this Mac, set `COPYFILE_DISABLE=1` so macOS does not add `._*` files. Never edit another site’s files.

## 11. Security baseline

- Every client message is untrusted. The server validates type, size, rate and authority, refuses stale or duplicate actions by `seq`, and rejects unsafe requests and socket handshakes from other origins.
- A seat view never includes another seat’s private cards, and stored hands are shown only to the players dealt into them.
- Session cookies are signed with HMAC-SHA256, `HttpOnly`, `SameSite=Lax` and `Secure` outside loopback. Keep their format so guests stay signed in across the cutover.
- Rate limits exist in the app and in Caddy; keep both.
- The CSP stays as strict as it is now: no inline script or style, no third-party origins. The one approved addition, `'wasm-unsafe-eval'` in `script-src` for voice's noise suppression (D-15, Q-11), is in since P4C.6; nothing else joins it.
- Secrets never go in the repository. They live in root-only env files on the host.
- The voice service gets the voice key, derived from the session secret, and never the secret (P4C.4). Voice tokens live 60 seconds, name one table and seat, and are admitted once.
- Load only trusted pickle and joblib files.

## 12. Repository boundaries

- Keep RiverMind’s independent Git history rooted at its source snapshot (`0cca63f`).
- Preserve GPL-3.0-or-later, the [license](LICENSE), the [original human credits](README.md#origins-and-license) and every third-party notice, including the [Deuces evaluator notice](licenses/Deuces.txt). Preserve existing human authorship credits.
- Don’t add third-party art, fonts or code without recording its license in `licenses/`.
- Keep generated tables, checkpoints, bundles and training runs under `artifacts/`, out of Git.

## 13. Documentation

| File | What belongs there |
| --- | --- |
| [BUILD.md](BUILD.md) | The plan, step status, evidence, decisions, open questions and the handoff log |
| [docs/build-history.md](docs/build-history.md) | Finished steps and phases, their evidence and older handoffs, moved out of BUILD.md word for word. **Do not read it** unless the owner asks about the history or a link points into it, and then search it rather than reading it through. Paste into it at its marker line, newest first |
| [docs/roadmap.md](docs/roadmap.md) | Where 1.0 is going and why; changes only when the plan does |
| [CONTRIBUTING.md](CONTRIBUTING.md) | How to develop, run and deploy each part; each Phase 4B step updates it as it lands |
| [docs/rules.md](docs/rules.md) | The no-limit rules, with worked examples |
| [docs/bots.md](docs/bots.md) | Bot design, card tables, training, evaluation and serving |
| [docs/evaluations/](docs/evaluations/) | One report per evaluated checkpoint or bundle, with everything needed to reproduce it |
| [docs/models.md](docs/models.md) | The champions and every run put to the promotion gate, generated from `docs/models.json` |
| [docs/design.md](docs/design.md) | The site's look: its tokens, kit, art and rules |
| [docs/voice.md](docs/voice.md) | Table voice: threat model, encryption, media server, audio settings and host needs |
| This file | Durable conventions, verified commands and recurring pitfalls |

Write plainly, in short sentences. At the end of a session, you may edit this file when you find a durable convention, a verified command or a recurring pitfall that will help later sessions. Put session results, temporary workarounds and plan changes in BUILD.md instead.

## 14. Toolchain

Every version is exact: `web/package.json` pins each dependency (at the host's baseline version where `docs/web-platform.md` in ubuntu-vm-backup names one), `web/pnpm-lock.yaml` pins the rest, and `uv.lock` pins Python's. Install only from the locks: `pnpm install --frozen-lockfile` and `uv sync --locked`. Change a web dependency with `pnpm add --save-exact` or by editing the manifest and running `pnpm install`; on the host the baseline moves for every site at once, never for one repository alone.

| Tool | Version | Where it is set |
| --- | --- | --- |
| Python | 3.12.15 | `.python-version`, through uv |
| Node | 26.13.1 | `web/.node-version` and `engines`; `/opt/node-26` on ubuntu-vm |
| pnpm | 12.18.0 | `packageManager`; `/opt/pnpm` on ubuntu-vm; settings in `web/pnpm-workspace.yaml` (`saveExact`, `engineStrict`) |
| SvelteKit, Svelte | 3.4.0, 5.58.1 | with `@sveltejs/adapter-node` 6.0.5 |
| Tailwind CSS | 4.3.5 | through `@tailwindcss/vite` |
| TypeScript, Vite, Vitest | 6.0.3, 8.3.8, 5.1.1 | |
| Playwright | 1.65.1 | Chromium, Firefox and WebKit |
| Drizzle ORM, drizzle-kit, pg | 0.45.4, 0.31.11, 8.23.1 | |
| mediasoup, mediasoup-client, ts-mls | 3.32.2, 3.26.0, 1.6.4 | table voice (Phase 4C); mediasoup's worker binary comes with its install script; ts-mls patched (`web/patches/`) |
| Rust, mls-rs, mls-rs-crypto-rustcrypto | 1.99.1, 0.58.0, 0.24.0 | the app's MLS member (P5D.9); `ios/mls/rust-toolchain.toml` and `Cargo.lock`, built with `--locked` |
| PostgreSQL | 18 | the host cluster on ubuntu-vm, and the `postgres:18` service in CI |
| Xcode, Swift | 27.2 with Swift 6.4 on this Mac; 26.6 with Swift 6.2 in CI | the app (Phase 5D); `DEVELOPER_DIR` in the CI workflow, `swift-tools-version: 6.2` in `ios/RiverMindKit/Package.swift` |
| iOS | 26.0 and later (`IPHONEOS_DEPLOYMENT_TARGET`); simulators on iOS 27.2 here and 26.5 in CI | [docs/ios.md](docs/ios.md#the-oldest-ios-26) says why 26 |

These tools change quickly. Look up current documentation rather than relying on memory ([section 15](#15-context7-documentation-lookup)).

## 15. Context7 documentation lookup

Use Context7 MCP whenever the user asks about a library, framework, SDK, API, CLI tool or cloud service, including familiar tools. This covers syntax, configuration, setup, CLI usage, version migrations, porting between libraries, platforms or SQL dialects, and library-specific debugging. Prefer Context7 to web search for library docs. Skip it for general programming concepts and for refactoring, debugging or review that is independent of a library or platform API.

1. Start with `resolve-library-id` using the library name and what you need to look up, unless the user supplied an exact `/org/project` ID.
2. Choose by exact name, description relevance, snippet count, source reputation (prefer High or Medium) and benchmark score. Retry with an alternate name or query if the results are poor. Use a version-specific ID when the user names a version.
3. Call `query-docs` with the selected ID and a specific question. Query distinct concepts separately unless the question concerns their interaction.
4. Answer using the fetched documentation.
