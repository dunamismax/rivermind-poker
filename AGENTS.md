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
- **Guests first, optional Google Auth accounts post-1.0** (D-12, updated by D-37). Guests can always play immediately with a signed session cookie; post-1.0 Phase 11 adds optional Google Sign-In (`P11.1`) for custom usernames, cross-device persistence, leaderboards, rich stats/graphs, coin reloads, friends/invites, push notifications, and play-money tournaments while strictly preserving D-1 (play money only, forever) and Q-6 (zero third-party tracking).
- **Player priorities** (D-13). One-click practice, then one evaluated heads-up opponent, then replay from the table, verified together at P5.9 before more bot formats, site features or hardening. The stack migration (D-14) comes first, and table voice (D-15) runs alongside, ahead of a ready Phase 5A step.
- **Post-1.0 roadmap: continuous bot perfection, Table & iOS Essentials, and Accounts/Social/Tournaments** (D-34, D-35, D-36, D-37). RiverMind Poker `v1.0.0` is live at https://rivermindpoker.com on the single clean 2D look (D-18, D-36), and iOS `1.0.0` (build 25) was submitted to App Review (D-42, reversing D-34's TestFlight-only release; TestFlight keeps every build), to be released as an unlisted App Store app reached by its link (D-43); Apple rejected it because a simulated-gambling app must come from an organization account, so it is resubmitted once the owner's developer membership is one (D-44). Under D-35 and D-37, Rust bot training, evaluation, and perfection runs continue until **Phase 9 (`P9.13`, `P9.14`, `P9.6`, `P9.10`)** and **Phase 10 (`P10.3` v2 re-eval, `P10.5` playtest)** are complete, alongside **Phase 8 (Table & iOS Essentials: `P8.1` voluntary mucking, `P8.2` background native iOS E2E voice)** and **Phase 11 (Google Auth accounts, usernames, coin reloads, leaderboards/stats/graphs, friends, push notifications, and play-money Sit-and-Go/MTT tournaments)**.
- **Rust only for offline work** (D-32). No new Python, not even a parity helper or test: the Python engine, bots and trainer were ported to Rust tool by tool and deleted (P9.3c), and none comes back. New bot, training, search and evaluation code goes in `crates/`, held by its own tests and measurements.
- **Table voice is end-to-end encrypted** (D-15). The site’s headline feature: seated people talk live, and the voice server relays only frames it cannot decrypt. No unencrypted fallback, and nothing is recorded or stored. Phase 4C and [docs/voice.md](docs/voice.md) hold the plan.
- **No third-party tracking** (Q-6) and **no free-text chat in 1.0** (Q-4).

When choosing between two ways of doing something, prefer the one that is measured over the one that is assumed: engines and bots are checked against their references byte for byte, evaluations are reproducible from their recorded inputs, and performance targets are met by measurement.

## 2. Session workflow

[BUILD.md](BUILD.md#how-to-keep-this-file)’s **How to keep this file** is the full procedure. The essentials:

1. **Orient.** Read **Now** in BUILD.md, plus the scoped manual for any area you will edit ([web/AGENTS.md](web/AGENTS.md), [ios/AGENTS.md](ios/AGENTS.md), [crates/AGENTS.md](crates/AGENTS.md)). Run `git status --short --branch` and `git log -5 --oneline --decorate`. Preserve unrelated work in the tree. Check whether a training run or another session is using the machine ([section 5](#5-parallel-sessions-and-background-runs)). Read CI for the last pushes (`gh run list --limit 3`): a real failure is the session's first job, before any step ([section 4](#4-git)).
2. **Choose.** The owner’s current request comes first. Under D-35 and D-37, continuous Rust bot perfection (**Phase 9** and **Phase 10**) runs alongside **Phase 8 (Table & iOS Essentials: `P8.1`, `P8.2`)** and **Phase 11 (Accounts, Leaderboards, Stats/Graphs, Social, Push & Tournaments)**. Do **not** make a separate git commit or push just to claim a step (D-28).
3. **Build and verify.** Write tests with the code. Verify every criterion through the real entry point as well as with tests. For engine changes, exercise a reproducible hand or action sequence. For training changes, record rules, seat count, settings and artifacts. While working, run only the tests the change touches; before pushing, run only the local suites matching the directories changed (**Testing in two tiers**, [section 4](#4-git), D-28).
4. **Record concisely.** Tick verified criteria and add a **1–2 sentence** `Evidence:` line (commit hash, test counts, key measured number); longer write-ups belong in `docs/`. For partial work, add a crisp `Remaining:` line. Update **Now** (2–4 sentences per cell).
5. **Hand off.** Prepend **3–5 short bullets** to the handoff log (keep three entries; move older ones to [docs/build-history.md](docs/build-history.md) at its marker line). Move each finished step out of BUILD.md immediately once verified (and deployed, if it changes what is deployed)—in the same commit, without waiting for a separate `CI:`-only commit (D-28). Review the final working tree and diff, then report what was done, what is next and what waits on the owner.

Build on the settled decisions (`D-n`). Use an open question’s default (`Q-n`) rather than waiting for an answer.

## 3. Autonomy and owner gates

**Decide it yourself.** Libraries, code structure, algorithms, file layout, test strategy and tuning are yours to choose. So is splitting a step, adding one you find is needed, or rewording a criterion that turned out to be wrong; say why in the handoff entry. Record anything a later session would wonder about in BUILD.md or the relevant doc.

**Push without asking; the coordinator deploys** (D-21, owner, 2026-11-28; changed 2026-11-30). At the end of each session's work, once the scoped local gate passes, commit and push `main`. A build run started by the coordinating session stops at the push and does not deploy (owner, 2026-11-30). Its handoff, in BUILD.md and its report, says whether it changed what is deployed (anything the release builds from `web/`, `deploy/` or the champions). The coordinating session deploys `origin/main` between runs ([section 10](#10-the-live-server)), runs the live checks and records them in BUILD.md. The next run may already be working, since the deploy runs on ubuntu-vm, not this Mac. A session the owner works in directly still deploys its own work as before. A deploy that fails is fixed forward by a new commit, as always, and is the next run's first job.

**Owner gates.** Get the owner’s explicit approval, in the current conversation, for each separate action of:

- tagging a release or publishing release notes;
- a step marked **Owner gate**, or anything touching money or real identity;
- changing a settled decision, deleting an unfinished step, lowering acceptance criteria or reordering phases (raise these as an open question instead).

Approval for one of these does not carry over to the next.

**Publish the iPhone app without asking** (D-23, owner, 2026-11-28; narrowed to TestFlight-only by D-34, 2026-12-03; the public App Store release restored by D-42, 2026-12-09: the owner asked for the app to be published and listed on the App Store, and version 1.0.0 build 25 was submitted). The owner is enrolled with Apple and signed in on this Mac. Agents may archive, sign and upload batched TestFlight builds (the coordinating session's job, batched under D-28: [section 4](#4-git)) without asking, and record each in BUILD.md, and, since D-42, submit a version to App Review (`ios/appstore.mjs submit`) when the owner asks for an App Store release. Since D-43 the app is unlisted and released by hand: agents never release a version, which the owner does in App Store Connect. Take the team id from Xcode's signed-in account. Never type the owner's Apple password or a verification code: if Apple asks for one, stop and ask the owner to enter it. Agents may create the App Store Connect record (D-26) but never accept an agreement; report a pending one. **Never let `xcodebuild` reach Xcode's accounts:** never pass `-allowProvisioningUpdates`. `ios/release.sh` signs manually with the API-created certificate and profile (CONTRIBUTING.md) and uploads with `altool` and the key. Builds 4 to 7 all exported without dropping Xcode's account (`P6A.8` closed without code under D-27); if an export ever drops the account again, the owner has authorized uploading the exported `.ipa` anyway with the script's release checks and `altool` step, and reporting that Xcode may have signed them out. Simulator builds and `xcodebuild test` without a team are safe.

**Technical decisions, downloads and installs are pre-approved** (D-22, owner, 2026-11-28). Make whatever technical decision is best for the build and carry it out without asking: download, install or use any library, framework, SDK, toolchain, binary, crate, package or tool the work needs (a WebRTC build, Rust targets, crates, Swift packages, npm packages, Docker images). Take each from its official source, pin it to an exact version where its tooling allows, record its license in `licenses/` when it ships ([section 12](#12-repository-boundaries)), and say in the handoff what was added and why. This changes nothing about the owner gates above, settled decisions, money or real identity.

**Server setup is pre-authorized** (D-10). You may SSH into ubuntu-vm as root and install packages, set up databases, roles, services, files and configuration without asking. Keep the host’s other sites working, follow its conventions (see `deploy/setup-database.sh`) and record what changed in BUILD.md. Deploying to the live domain is covered by D-21 above.

**When blocked,** work on a ready prerequisite within the current phase, or record exactly what is needed to proceed, and stop only at an owner gate.

## 4. Git

- **`main` only.** Never create branches, worktrees or pull requests, and never force-push.
- **Commit** verified work to `main` when a step or a coherent part of one is done, or when the owner asks. Never make a separate commit or push just to claim a step (D-28): commit code, `BUILD.md` record and history move together. **Push** at the end of each session's work (D-21), with `git push origin main`. `origin` has two push URLs, so one push updates both GitHub and Codeberg.
- **Testing in two tiers, scoped to changed areas** (owner, 2026-11-30, refined by D-28):
  - **While working on a step:** run only the tests the edit touches (`cargo test`, `pnpm check`, affected Vitest files, affected Chromium Playwright specs). Commit each step once it passes this tier and its criteria are verified.
  - **Once per session, before the last push:** run the local gate **only for the areas this session changed** (mirroring `.github/ci-changes.mjs`, D-28):
    - **Rust** (`crates/`, run there): `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, then `cargo build --release` and `target/release/engine-reference fuzz` and `pnpm engine:parity` (from `web/`) when engine code changed (P9.3c), `chunk-parity` and `train-parity` (against Python's recorded runs, `trainer-digests.json`, on `tables synthetic` and `hu-m1`) when the trainer (`mccfr.rs`, `train.rs`, `nprandom.rs`, `game.rs`, `tree.rs`) changed (P9.3b, P9.3c), `target/release/bundle-parity <bundle>` when bundle code changed (P9.3) or the export changed (P9.3c: re-export a champion and compare its file hashes), `pnpm bots:parity` (from `web/`, on the Rust `bots-reference`; its long run on a real bundle for the policy or abstraction) when the simple bots, a blueprint policy, the abstraction, Medium or the nine-seat trainer changed (P9.3c), and a `target/release/search-match <bundle>` run (its paired result) when search changed.
    - **Web** (`web/`): `pnpm check && pnpm lint`, Vitest with `RIVERMIND_TEST_DATABASE_URL`, `pnpm build`, and `pnpm e2e --project chromium --project chromium-phone` with the database set (plus `pnpm voice:check` when voice changed, `pnpm visual` when styles/markup changed, `pnpm voice:mls` when the MLS group or `ios/mls/` changed).
    - **iOS** (`ios/`, API, protocol v2, voice signalling or ported files): Simulator build + `ios/test.sh package` with the database.
    - **Deploy / ops only** (`deploy/`): run affected deploy/CI checks (e.g. `node --test .github/ci-changes.test.mjs deploy/ci-status.test.mjs`, `actionlint`, host smoke checks); no web Playwright run needed unless `web/` changed.
    - **Docs / prose only** (`BUILD.md`, `**/AGENTS.md`, `docs/` prose): no test suite required.
    A failure in the gate is fixed by a new commit before pushing.
  - **The app's slow checks and batched TestFlight builds are the coordinator's** (owner, 2026-11-30; batched under D-28). A build run never runs full `ios/test.sh` (`ios/test.sh app`), `ios/voice-crossplay.sh`, `ios/crossplay.sh` or `ios/release.sh`. It builds the app for the Simulator and runs `ios/test.sh package` when `ios/` changed. **Batch TestFlight builds (D-28):** only bump `AppBuild.number`, record a new `build-<n>.json`, run local `ios/test.sh app` and upload to TestFlight when a batch of app changes is ready, a protocol/API shape changed, or right before an owner test—not after every micro-tweak.
  - **CI jobs and slow macOS runners (P6A.17, D-27, D-28).** CI runs `changes` (which also runs the CI and deploy scripts' own tests, `node --test`), `web`, six `e2e` projects, `voice-check`, `voice-mls`, fast `ios-package` (`ios/test.sh package` with PostgreSQL, on kit or server/API changes), app-only `ios-ui` (`ios/test.sh app`, ~30 min, on `ios/RiverMind/`, `ios/RiverMindUITests/`, the kit's `Sources/` or native voice; a `concurrency` group lets a later push replace a queued run) `ios-mls` (only when `ios/mls/` changes) (P6A.13) and `rust` (P9.3: `crates/`). `.github/ci-changes.mjs` skips heavy jobs for prose (`BUILD.md`, `**/AGENTS.md`, `docs/` prose); update it and `.github/ci-changes.test.mjs` if a check reads a new path from outside its tree. Run Firefox or WebKit locally only for changes aimed at them or to reproduce a CI failure. Nobody waits for CI after a push: the next session reads it on arrival and fixes real failures forward (check `ios-package`, `web` and `test` before letting a known macOS runner timeout/banner flake derail unrelated work).
- **Before committing:** check `git status` for stray files, make sure every intended change is staged, and never commit anything `.gitignore` excludes.
- **Messages:** a short imperative summary line, then a brief body saying what changed and why, naming the BUILD.md step (`P7.2`) where there is one.
- **Shared checkout:** stage explicit paths (`git commit -- <paths>`).
- **No AI attribution** (see the top of this file).

## 5. Parallel sessions and background runs

The owner runs several sessions at once, often in this checkout, and background training runs on this Mac.

- **Two parallel tracks (D-27, D-28).** Sessions may run simultaneously on disjoint areas without waiting on each other:
  - **Track A (1.0 site, app and ops):** `web/`, `ios/`, `deploy/`, `ubuntu-vm`.
  - **Track B (Phase 9 offline bots):** `crates/`, `docs/evaluations/`, `docs/models*`.
  Each session works on its assigned step, stays out of the other track's files, and makes small edits to shared files (`BUILD.md`, `AGENTS.md`, manifests/locks) right before committing—no separate `Claim` commit needed.
- **Expect half-finished work.** Another session may leave staged or uncommitted changes. If its edits break the build, verify yours in a scratch copy of `main` plus your changes. Do the same before `pnpm add` or `uv add` while another session’s tests are running.
- **Don’t rebuild `web/build` while Playwright is running**, yours or anyone else’s: the run breaks.
- **One heavy browser/simulator run at a time.** Never start Playwright, `ios/test.sh`, a voice crossplay or a screenshot run while another of them is running on this Mac (check `pgrep -fl 'playwright|xcodebuild|simctl'` and the load average). Track B's pure Python/Rust tests (`pytest`, `cargo test`) do not conflict with Playwright or Xcode.
- **Heavy local compute.** Training runs, card-table builds and long evaluations run at `nice -n 19` on this Mac (Q-5, Q-17). **Now** in BUILD.md names any run in progress and its resume command. Leave it running; stop only with SIGTERM/Ctrl-C (finishes the batch and checkpoints) and resume with `--resume` at `nice -n 19`.
- **Heavy load changes timing.** Judge timing-sensitive failures by the load average (record it on any failure), but still inspect races before calling a failure flaky.

## 6. Stack and layout

The stack is SvelteKit 3 · Svelte 5 · TypeScript · Tailwind CSS 4 · PostgreSQL 18 + Drizzle ORM · Node (`adapter-node`) · Caddy (D-14). The live site has run on all of it since the P4B.7 cutover: one Node service, `rivermind-poker-web` on 127.0.0.1:4320, serves the pages, the API and the tables on `/ws`. The Python table server (`serve-nl`, FastAPI, SQLAlchemy and Alembic) was retired at P4B.8. The host follows the web platform contract in `ubuntu-vm-backup/docs/web-platform.md`: pnpm and Node 26 at exact versions, exact dependency pins, the host PostgreSQL cluster, and no rollback.

| | Live |
| --- | --- |
| Pages and assets | SvelteKit on Node (`rivermind-poker-web`, 127.0.0.1:4320) |
| Table API and `/ws` | The same Node server (`web/src/lib/server/table`, `api`) |
| Engine and bots on the site | TypeScript (`web/src/lib/server/engine`, `bots`), held to the Rust core's references (`engine-reference`, `bots-reference`, P9.3c) |
| Table model | TypeScript (`web/src/lib/server/table`), the only one since P7.6a, held by its Vitest tests and the sessions recorded from the retired Python model (`parity.json`) and `serve-nl` (`table-contract.json`) |
| Table voice | `rivermind-poker-voice` (`web/voice/server.ts`, `web/src/lib/server/voice`), a second Node service on 127.0.0.1:4323 with media on UDP and TCP 3478; built and checked by every deploy; pages reach its signalling at `/voice` through Caddy (P4C.9) |
| Schema and migrations | Drizzle (`web/drizzle/`), run by `deploy/update.sh` |
| Styling | Tailwind CSS 4 utilities on the theme in `src/styles/theme.css` (P4B.2), over the kit in `kit.css` |

**Where new code goes.**

- Write new site, API, table, engine-serving and database code in TypeScript in `web/`, with server-only code under `web/src/lib/server/`.
- New offline code (training, search, card tables, evaluation, bundles) goes in Rust, in `crates/` (D-32). Python is gone (P9.3c): the engine's reference, the bots, card tables, training and evaluation are Rust's, and the hand-worked rule hands are `crates/rivermind-core/rule-hands.toml`, which Rust exports to `rules.json`. Never add Python; a Rust tool is held by its own tests and by what the deleted Python recorded (`*-digests.json`, `rules.json`, the reports). The Python table model was retired at P7.6a, and the short-deck prototype (`poker_ai`), its terminal client and its protocol at P7.6.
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
  src/lib/server/engine/         TypeScript engine (P4B.4); rules.json is written by engine-reference rules
  src/lib/server/bots/           TypeScript bots and BlueprintPolicy (P4B.6), with PythonRandom;
                                 champions.ts loads a registered champion's bundle (P5.7a);
                                 multiway.ts plays a six-seat bundle's graph (P5.7)
                                 search.ts plays the Rust core's searching heads-up bot through the addon (P5.8)
  src/lib/champions.json         the site's extract of the model registry, written by blueprint promote (Rust)
  src/lib/server/db/             Drizzle schema, pool, migrator and test-database guard (P4B.3)
  src/lib/server/table/          table, clock, snapshot, runner and Drizzle table store (P4B.5b);
                                 tournament.ts, Sit & Go tournaments (P11.6)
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
  voice/prototype/               the voice prototype (P4C.1): a mediasoup service, a test page and its
                                 Playwright checks (`pnpm voice:proto`); not part of the site or its build
  e2e/                           Playwright tests against the Node table server; journey.e2e.ts against one
                                 on PostgreSQL; *.live.ts run against the live site; visual/ holds the
                                 screenshot comparison's scenes and its seeded test-only server;
                                 seeded-server.ts is the site with seeded decks, for a test that needs a
                                 hand to go one way
crates/                          the Rust core of Phase 9 (P9.3), a cargo workspace with its own rust-toolchain.toml
                                 and its manual (AGENTS.md):
                                 rivermind-core/ ports the engine (cards, evaluator, pots, seating, state, history)
                                 and reads serving bundles through read-only memory maps (bundle.rs, iso.rs);
                                 tables.rs builds the card tables (src/bin/tables.rs, P9.3c);
                                 policy.rs, abstraction.rs and pyrandom.rs play a heads-up bundle as Python does (P5.8);
                                 search.rs re-solves heads-up river decisions and turn.rs solves turn decisions to a depth
                                 limit with the blueprint's continuations at its leaves (P5.8), played by src/bin/search-match.rs;
                                 fuzz.rs, parity.rs and src/bin/engine-reference.rs are the engine's reference (P9.3c):
                                 the fuzzed hands and evaluator digests pnpm engine:parity holds TypeScript to, and the bench;
                                 rule-hands.toml holds the hand-worked rule hands, which rules.rs exports to rules.json;
                                 bundle-parity.rs checks the bundle reader against Python's recorded reports (bundle-digests.json);
                                 mccfr.rs and train.rs train (src/bin/mccfr-train.rs), held by chunk-parity.rs and
                                 train-parity.rs to the runs Python's deleted trainer recorded (trainer-digests.json)
                                 rivermind-benchmark/ plays a heads-up bundle against Slumbot and the GTO Wizard Benchmark
                                 over their APIs (P9.2), the only network code in crates/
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
                                 voice/ is native voice (P8.2), the app's voice: build-apple.sh (pinned WebRTC
                                 M140 and libmediasoupclient), bridge/ (Objective-C++, SFrame frame hooks, the
                                 phone's AVAudioEngine audio device), swift/ (RiverMindMedia, and RiverMindVoice:
                                 the voice session and room), frameworks.sh, notices.sh and test.sh
deploy/                          systemd units (web, voice), Caddy site, setup-database.sh, update.sh
                                 (fix-forward deploy with release candidates), smoke.sh (the site's smoke check),
                                 ci-status.mjs (has CI passed a commit?; its tests are ci-status.test.mjs)
docs/                            rules, bots, design, roadmap, ios, voice, evaluations/, build-history
  screenshots/                   the README's screenshots: the site's are written by `pnpm readme:shots`
                                 (web/e2e/visual/readme.shots.ts: the seeded test sites in Chromium at 1.5 device
                                 pixels, the tables at 1440 x 790, the pages at 1280 x 1050), the app's are half-size
                                 copies of ios/AppStore/screenshots; remake them after a change to the look
artifacts/                       ignored: tables/, blueprints/, bundles/, fuzz/, rm06/
```

## 7. Commands

### CI and deploy scripts

`.github/ci-changes.mjs` (which jobs a push calls for) and `deploy/ci-status.mjs` (has CI passed a commit?) are plain JavaScript with no packages, run by Node (the runner's own in CI, `node-26` on ubuntu-vm). Their tests run in CI's `changes` job; locally, from the root:

```sh
node --test .github/ci-changes.test.mjs deploy/ci-status.test.mjs ios/appstore.test.mjs
```

### Engine

The engine's reference is the Rust core since P9.3c (D-32): `crates/target/release/engine-reference` writes the fuzzed hands and evaluator digests the TypeScript engine is held to, the bytes Python's deleted differential writer wrote. Rule tests are hands written by hand in `crates/rivermind-core/rule-hands.toml` (P9.3c; Python's `fixtures.py` before it), with expected stacks worked out from [the rules](docs/rules.md), never copied from engine output; `engine-reference rules` exports them to `rules.json`, which the Rust and TypeScript suites both run. After an engine change, also run the long fuzz and the benchmark and record their results.

```sh
crates/target/release/engine-reference fuzz --hands 100000 --seats 2-9
crates/target/release/engine-reference bench    # random self-play speed at 2, 6 and 9 seats on one core; --view adds seat views
```

From `web/`, after a change to either engine run `pnpm engine:parity` (CI's `web` job runs it; it builds `engine-reference` with cargo, or runs the binary `RIVERMIND_ENGINE_REFERENCE` names), and for an engine change also the long run and the benchmark. After changing `rule-hands.toml`, rewrite `rules.json` (`cargo test` fails while it is stale).

```sh
pnpm engine:parity -- --hands 100000 --evaluator-hands 10000000 --all-five
pnpm engine:bench
(cd ../crates && cargo run --release --bin engine-reference -- rules)
```

### The Rust core

From `crates/`, with Rust 1.99.1 from `crates/rust-toolchain.toml` and every crate from `Cargo.lock` (pass `--locked`). CI's `rust` job runs the same ([CONTRIBUTING.md](CONTRIBUTING.md#the-rust-core-p93)).

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
cargo build --release
target/release/engine-reference fuzz         # the engine's invariants; --hands 100000 for the long run (P9.3c)
target/release/engine-reference hands|evaluator   # the reference pnpm engine:parity replays
target/release/bundle-parity <bundle>        # buckets and strategy lookups against Python's recorded reports (a kept champion, or a synthetic bundle at seed 0 in CI)
target/release/bots-reference policies|blueprint <bundle>|multiway <bundle>|nine <model> [--medium]|medium <bundle or model>|search <bundle> [--settings JSON]   # the bots' differential hands pnpm bots:parity replays (P9.3c); search, the searching bot through the addon (P5.8)
target/release/bots-reference synthetic <out> [--abstraction 6max-s1 --depths 50] | synthetic-nine <out> <six-seat bundle> | buckets <bundle>   # synthetic models, bucket digests
target/release/blueprint nine-train <out> --bundle <six-seat bundle> --batches N [--easy SHARE]   # the nine-seat early table (P9.3c)
target/release/tables synthetic <out> --seed 0   # the synthetic table set the trainer's checks use (P9.3c)
target/release/chunk-parity <tables>         # MCCFR chunks against Python's recorded ones (trainer-digests.json); --regrets <regrets.npy> to start from a checkpoint
target/release/train-parity <tables> [--abstraction 6max-s1]   # Python's recorded runs again, checkpoint for checkpoint, straight and resumed
target/release/mccfr-train <run> --tables <dir> --until N   # the trainer; compiles the trees itself (--abstraction, or --game <file>); --scheme dcfr; Ctrl-C/SIGTERM stops at a batch's end
target/release/blueprint info <checkpoint or run> [--verify] | strategy <checkpoint> <hole> [<board>] [--history H]   # read a checkpoint (P9.3c)
target/release/blueprint tree [--abstraction 6max-s1] [--against <bundle>]   # compile the trees in Rust; check them against a bundle's trees.json
target/release/blueprint game <out> --tables <dir>   # the training document, for mccfr-train --game
target/release/blueprint export <checkpoint> --out <dir> [--tables <dir>]   # a serving bundle, the file hashes Python's export wrote (P9.3c)
target/release/blueprint evaluate <checkpoint, run, bundle or nine-seat model> --name <name> [--against OPP@BB]... [--level medium] [--seats N] [--aivat] [--tables <dir>]   # duplicate matches, Python's reports (P9.3c)
target/release/blueprint lbr <bundle or nine-seat model> --name <name> [--deals N] [--seats N] [--level search|turn-search]   # local best response, Python's reports (P9.3c); against search (P5.8)
target/release/blueprint gate <report.json> [--incumbent SPEC] [--lbr R --incumbent-lbr R]   # the promotion gate, with LBR's rule (P9.3c)
target/release/tables build [--out DIR --name NAME --flop_buckets N ...]   # card tables, Python's files byte for byte (P9.3c); verify <dir>, bucket <dir> <hole> [<board>]
target/release/benchmark slumbot|gtowizard <bundle> --run <dir> --hands N [--threads 4] [--search [--turn]]   # outside benchmarks (P9.2), resumable; summary <dir>
target/release/search-match <bundle>         # river search against its blueprint, duplicate and paired (P5.8); --deals 20000 at nice -n 19;
                                             # --time-limit MS plays the blueprint where a search runs out of time (timed_out);
                                             # --turn searches the turn too, to a depth limit
RIVERMIND_TEST_BUNDLE=<bundle> cargo test --release --lib turn   # the turn search's tests, which need a heads-up bundle
```

### Bots, card tables and training

After a change to either side of the bots, run `pnpm bots:parity` from `web/` (CI runs it on a synthetic heads-up bundle and a synthetic six-seat one). For a change to the blueprint policy or the bundle format, also run the long parity run against a real bundle; the command is in [docs/bots.md](docs/bots.md#serving-p4b6), as is `pnpm bots:bench`.

| Task | Command | Notes |
| --- | --- | --- |
| Build the heads-up card tables (P5.2) | `crates/target/release/tables build` (Rust since P9.3c) | Writes `artifacts/tables/hu-m1`; about a minute and 2.2 GB, the files Python's build wrote |
| Check a table set | `crates/target/release/tables verify <dir>` | Checks every file against its manifest |
| Train the heads-up blueprint (P5.3) | `nice -n 19 crates/target/release/mccfr-train <run> --tables artifacts/tables/hu-m1 --until N` (Rust since P9.3c) | Add `--resume` to continue; Ctrl-C or SIGTERM stops at the end of a batch with a checkpoint |
| Build the six-seat card tables (P5.6) | `crates/target/release/tables build --out artifacts/tables/c200 --name c200 --flop_buckets 200 --turn_buckets 200 --river_buckets 200` | About 40 seconds and 2.2 GB |
| Compile the six-seat graphs (P5.6) | `crates/target/release/blueprint tree --abstraction 6max-s1` (Rust, P9.3c) | About 2 seconds; `mccfr-train` compiles its own |
| Train the six-seat blueprint (P5.6) | `crates/target/release/mccfr-train <run> --abstraction 6max-s1 --tables artifacts/tables/c200 --until N` with the schedule in [docs/bots.md](docs/bots.md#training-six-seats) | A checkpoint is 5.3 GB; ask the owner before starting one ([section 5](#5-parallel-sessions-and-background-runs)) |
| Look up a hand’s bucket | `crates/target/release/tables bucket <dir> <hole> [<board>]` | For example `artifacts/tables/hu-m1 AsKd Qh7c2s` |
| Read a checkpoint | `crates/target/release/blueprint info <checkpoint or run>`, `blueprint strategy <checkpoint> <hole> [<board>]` (Rust since P9.3c) | |
| Evaluate a checkpoint (P5.4) | `crates/target/release/blueprint evaluate <checkpoint or run> --name <name> --out docs/evaluations` (Rust since P9.3c) | Its average strategy, unrounded, on the card tables it records (`--tables` if they moved); the results of Python's reports, such as [this one](docs/evaluations/hu-m1-s0-128m.md) |
| Check a report against the promotion gate (P5.5) | `crates/target/release/blueprint gate <report.json>` (Rust since P9.3c) | Exits 1 on failure; `--incumbent` for a replacement; `--lbr` and `--incumbent-lbr` add the LBR rule (P9.1) |
| Export a serving bundle (P4B.6) | `crates/target/release/blueprint export <checkpoint> --out <dir>` (Rust, P9.3c) | Bundles go under `artifacts/bundles/`; the same files Python's export wrote |
| Evaluate what the site serves (P5.5) | `crates/target/release/blueprint evaluate <bundle> --name <name>-served` | A bundle plays its rounded strategy on its own card tables |
| Local best response against a model (P9.1) | `crates/target/release/blueprint lbr <bundle or nine-seat model> --name <name>` (Rust since P9.3c) | A lower bound on how exploitable it is, heads-up or from heads-up at a table; `docs/bots.md` has the method |
| AIVAT beside a heads-up match's result (P9.1) | add `--aivat` to `crates/target/release/blueprint evaluate` (Rust since P9.3c) | Same hands, usually a narrower interval; heads-up only |
| Put a run to the gate and record it (P5.5) | `crates/target/release/blueprint promote <report.json> --served <bundle report.json>` (Rust since P9.3c; also `level`, `record-lbr`, `override`) | Writes `docs/models.json`, `docs/models.md` and `champions.json` whatever the outcome, and keeps a promoted run in `artifacts/models/<name>/`; exits 1 unless promoted |
| Put a searching Hard to the raised gate (P5.8) | `crates/target/release/blueprint level <search report.json> --lbr <search lbr.json>` | The report from `blueprint evaluate <champion bundle> --level search\|turn-search` against the gate bots and `bundle:<champion bundle>`; the LBR from `blueprint lbr <champion bundle> --level ...`; only a level that passed reaches `champions.json`; exits 1 unless it passed |
| List the champions and check their kept files | `crates/target/release/blueprint champions --verify artifacts/models` | Exits 1 on a missing or changed file; in Node, `node web/scripts/champions-verify.ts <dir>` (`pnpm champions:verify`) is the same check, the one the deploy runs |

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

`pnpm visual` and `pnpm visual:compare` capture fixed scenes and compare two commits pixel for pixel; run them for any change to styles or markup ([CONTRIBUTING.md](CONTRIBUTING.md#comparing-screenshots-p4b2)). `pnpm readme:shots` retakes the README's pictures of the site into `docs/screenshots/` from the same seeded site (and the tournament's from `e2e/seeded-server.ts`, whose clock runs); look at each before committing it.

`pnpm voice:check` runs SFrame's test vectors and a WebRTC call through the encoded-transform worker in all three browsers, on a page it builds and serves itself under the site's CSP (P4C.2), and puts people in each browser in a table's voice room on the voice service, which it starts from the source on 127.0.0.1:4392 (P4C.4; `VOICE_REMOTE=1` starts none and uses whatever answers there, such as ubuntu-vm's through an SSH tunnel). CI runs it; run it in the session's gate before pushing a change under `web/src/lib/voice/` or `web/voice/`, on a Mac, because CI's Linux WebKit cannot run the call. It has its own `test-results-voice-check`. `scripts/voice-check-linux.sh` runs the same checks in Playwright's Linux browsers in Docker, as CI will, without a push: use it for a change to the checks themselves or to how audio is judged, since the Linux engines differ ([CONTRIBUTING.md](CONTRIBUTING.md#frame-encryption-p4c2)).

`pnpm voice:measure` (P4C.7) prints measurements and asserts little, so it is run by hand on a quiet machine and never in CI: `pnpm voice:measure delay` times a marked tone from one page's audio thread to another's, through RNNoise and the playback graph as the site uses them, and `pnpm voice:measure loss` puts two people's audio through a network that loses and delays packets (the relay in `voice/check/relay.ts`; `scripts/voice-measure-linux.sh` runs it in Docker with Linux's own `tc netem`). `scripts/voice-measure-linux.sh denoise` compares RNNoise with the browser's own noise suppression through Chromium's capture path there. `pnpm voice:load` fills a mediasoup worker with synthetic nine-person rooms and reads its CPU and memory; run it on the machine being sized ([docs/voice.md](docs/voice.md#audio-quality-resilience-and-capacity-p4c7)).

`pnpm voice:app` (P5D.9) puts the iPhone app, running the site's voice code in a web view, and a person in Chromium in one voice room and measures it; it needs `VOICE_APP_DEVICE`, a booted simulator of your own with a debug build installed, and is run by hand, never in CI ([CONTRIBUTING.md](CONTRIBUTING.md#frame-encryption-p4c2)).

The app's voice is native since P8.2 (the web-view page of P5D.10, `voice/app/` and `pnpm voice:bundle`, are gone); `ios/voice-crossplay.sh` checks the native app with the browsers ([CONTRIBUTING.md](CONTRIBUTING.md#frame-encryption-p4c2)).

`pnpm voice:mls` (P5D.9) builds the app's MLS member (`ios/mls`, with cargo) and puts mls-rs and ts-mls members in one group under the voice service's delivery rules, comparing every member's epoch, tree, pending removals, authenticator and SFrame base key at every step of scripted and seeded rooms (`-- --rooms 60 --steps 40 --seed N` for more). CI runs it; run it after a change to `group.ts`, `delivery.ts`, the ts-mls patch or `ios/mls/src`.

`pnpm voice:proto` runs the voice prototype's checks (P4C.1) against a mediasoup service it starts itself; it is not part of `pnpm e2e` or CI, has its own `test-results-voice`, and is for changes under `web/voice/` ([CONTRIBUTING.md](CONTRIBUTING.md#table-voice)).

`pnpm native [out]` (P9.3a) builds the Rust addon that maps serving-bundle files and plays the searching heads-up bot (P5.8, `search.ts`) (`crates/rivermind-node`) with cargo and copies it to `build/native/rivermind.node` (run it after `pnpm build`, which empties `build/`). With `RIVERMIND_NATIVE` naming it, `loadBundle` maps every bundle file from the page cache instead of reading it into the server's memory; the live unit sets it, and so does CI's `web` job for Vitest and `bots:parity` (whose step 8 replays `bots-reference search` through the addon). Without it, files are read as before and the searching bot is unavailable.

`pnpm format` is the quickest way to satisfy the Prettier half of `pnpm lint`. Pass `--project chromium` (and `--project chromium-phone`) to `pnpm e2e` for a quick run, and name the files to run; that is the normal local run ([section 4](#4-git)), and CI runs the other browsers.

### The iPhone app

From the repository root, on a Mac with Xcode 27.2 (CI uses 26.6) and a built `web/` (`pnpm build`), since the checks start the Node server from `web/build`. [docs/ios.md](docs/ios.md) is the design and [CONTRIBUTING.md](CONTRIBUTING.md#the-iphone-app) has more.

```sh
ios/test.sh            # RiverMindKit's tests, then the app's UI tests, against a server it starts on 127.0.0.1:4380
                       # and the seeded site on 4381; with RIVERMIND_TEST_DATABASE_URL also the restart check on 4382
ios/test.sh package    # swift test alone, warnings as errors
ios/test.sh app        # xcodebuild test alone, in the simulator "RiverMind Test" (made if missing)
ios/voice-crossplay.sh # the app (native voice, P8.2) and Chromium, Firefox and WebKit in one table's voice, through the keyless listener;
                       # with `background`, the app talks on in the background and its microphone stops when it leaves;
                       # with `unreachable`, a voice service no audio can reach (4504); with `controls`, the
                       # media worker killed and each control matched with what Firefox hears; with `network`,
                       # the audio cut at a relay and back from new addresses; with `full`, 4503
ios/mls/build-apple.sh # the app's MLS member for an iPhone, the Simulator and the Mac (adds Rust's iOS targets)
(cd ios/mls/swift && swift test -Xswiftc -warnings-as-errors)   # its Swift wrapper, through the C interface
ios/voice/build-apple.sh # native voice media (P8.2): pinned prebuilt WebRTC M140 + libmediasoupclient + the SFrame bridge, no WebRTC compile
ios/voice/test.sh      # its Swift package's tests in a simulator, against a mediasoup Router with the site's SFrame listening (quiet machine);
                       # `room`: the voice session in one room with Chromium and Firefox (RIVERMIND_NATIVE_ROOM_AUDIO=phone: on the app's own audio device)
ios/voice/frameworks.sh # both voice frameworks (media and MLS), incremental; every script that builds the app runs it first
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
| Write the notices of every package the pages and the app's voice page bundle (P7.7); a client build fails on a package or version it does not list | `pnpm notices` |
| Draw the deck, sprites and icons, and the iPhone app's tokens, art and icons (P5D.5) | `pnpm art`, or `pnpm art --preview <dir outside the repo>` for a page to review them on |
| Write the iPhone app's protocol types (P5D.2), and the fixtures its tests read: the protocol's, the display logic's (P5D.4) and the art's reference sheets, drawn in Chromium (P5D.5) | `pnpm protocol:swift`, `pnpm ios:fixtures` |
| Review reports and collusion signals, give a player a new handle, or list and lift speaking suspensions | `DATABASE_URL=… pnpm moderation reports`, `signals`, `rename PLAYER_ID`, `suspensions` or `lift PLAYER_ID`; `build/moderation.js` in a release |
| List the live tables, or close one (P6A.18) | `build/moderation.js tables` or `close TABLE_ID`, as root on ubuntu-vm (the server's admin socket; no database) |
| The owner's counts: tables, guests, hands, errors and voice's tally (P7.1) | `build/moderation.js counts`, as root on ubuntu-vm (the admin socket; numbers, never who) |

## 8. Conventions and invariants

Area-specific invariants moved to scoped manuals under D-28 so sessions load only the rules for the tree they edit. **Read the manual for every area your change touches before editing:**

| Area | Scoped manual | Covers |
| --- | --- | --- |
| Site, server, DB, voice, styles, art | [web/AGENTS.md](web/AGENTS.md) | Drizzle migrations, TypeScript table server & API, champion loading, client/CSP/Caddy, SFrame/MLS/mediasoup voice, Tailwind styles, generated art |
| Native iPhone app | [ios/AGENTS.md](ios/AGENTS.md) | SwiftUI & RiverMindKit rules, generated protocol & art parity, batched TestFlight builds & `OLDEST_APP_BUILD`, `WKWebView` voice, XCUITest |
| Offline engine, bots, training & Rust | [crates/AGENTS.md](crates/AGENTS.md) | Rust/TS engine & bot byte-for-byte parity, deterministic card tables & MCCFR checkpoints, tree hashes, champions |

**Universal invariants (every tree):**

- **Keep wire and saved formats backwards-compatible.** Protocol v2 (`web/src/lib/protocol-v2.ts`), voice signalling v2, session cookies, table snapshots, hand histories and older supported app builds (`OLDEST_APP_BUILD`) must keep working across deploys; breaking changes bump a version and keep a reader for the old version.
- **Land cross-language changes together.** Changes to engine rules, bots, protocol types (`pnpm protocol:swift`), generated art (`pnpm art`), shared wording (`content.ts`, `table.ts`, `layout.ts`, `voice-words.ts`, `pnpm ios:fixtures`) or MLS group rules land in every language in the same commit with parity tests passing.
- **Never edit generated files by hand** (`web/src/lib/art/`, `static/` icons, `ProtocolV2.swift`, `VoiceSignalling.swift`, `Look/Tokens.swift`, `Look/ArtLibrary.swift`, `Assets.xcassets`, `rules.json`, `docs/models.md`, `app-sessions/build-*.json`, `licenses/browser-packages.txt`). Regenerate from source and commit both.

## 9. Testing pitfalls

- **Bound every wait by time, never only by event-loop turns.** A server waiting on PostgreSQL or a slow CI runner burns thousands of microtask turns while idle.
- **Area-specific test pitfalls** live in [web/AGENTS.md](web/AGENTS.md#testing-pitfalls-web) (Vitest `TestServer`, Playwright, axe accessibility, WebRTC voice in Playwright, `races.spec.ts`) and [ios/AGENTS.md](ios/AGENTS.md#testing-pitfalls-ios) (`WKWebView` lifecycle, Safari in the iOS Simulator).

## 10. The live server

The site runs on the owner’s ubuntu-vm under the web platform contract (`/home/sawyer/github/ubuntu-vm-backup/docs/web-platform.md`, which wins over this file where they differ). [CONTRIBUTING.md](CONTRIBUTING.md#deploy-rivermindpokercom) has the full description; the facts later steps rely on are in Phase 0 of BUILD.md.

- **Deploy** (standing approval, D-21; between build runs, the coordinating session's job since 2026-11-30: [section 3](#3-autonomy-and-owner-gates)): after the push, run `ssh root@ubuntu-vm 'bash /home/sawyer/github/rivermind-poker/deploy/update.sh'`. It deploys `origin/main`, fix-forward: it builds `git archive` of the commit in `/home/sawyer/web-work/` as sawyer and runs the champion check (in Node) and the web suite (check, lint, Vitest on the test database, the build; the engine and bot parity checks need Rust, so CI's `web` job runs them). When GitHub's CI has passed the commit's `web` job, it skips Vitest, which CI ran (P6A.14, `deploy/ci-status.mjs`); a job the push left out counts as the earlier push's result for it (P6A.17). Otherwise, a run still going included, it runs them (a few minutes), and its `suites:` line says which. `web` is the quick job, done 4 to 5 minutes after a push, so deploy without waiting: never pass `RIVERMIND_CI_WAIT`, which is kept for a by-hand run. `RIVERMIND_DEPLOY_SUITES=always` forces the suites. Then, inside one `with-deploy-lock` process, it stages a release under `/srv/rivermindpoker.com/` with `REVISION`, dumps and migrates the database, starts the release as a candidate on a port in 4400-4499 and checks it, switches `current`, restarts the Node server (which restores the open tables, hands in progress included), checks that `/healthz` and `web-live` report the commit on Node 26, applies the Caddy fragment through `caddy-apply` if it changed, and smokes the public site. A failure before the switch leaves the old release serving; a failure after it is fixed by a new commit, never by pointing `current` back.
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
- Don’t add third-party art, fonts or code without recording its license in `licenses/`. A package bundled into the pages or the app's voice page is recorded by `pnpm notices` in `licenses/browser-packages.txt`.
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
| This file | Universal workflow, commands, deploy, security baseline and toolchain |
| [web/AGENTS.md](web/AGENTS.md), [ios/AGENTS.md](ios/AGENTS.md), [crates/AGENTS.md](crates/AGENTS.md) | Area-specific invariants and testing pitfalls split out of section 8/9 (D-28); read the one for the tree you edit |

Write plainly, in short sentences. At the end of a session, you may edit this file when you find a durable convention, a verified command or a recurring pitfall that will help later sessions. Put session results, temporary workarounds and plan changes in BUILD.md instead.

## 14. Toolchain

Every version is exact: `web/package.json` pins each dependency (at the host's baseline version where `docs/web-platform.md` in ubuntu-vm-backup names one), `web/pnpm-lock.yaml` pins the rest, and `crates/Cargo.lock` the Rust core's. Install only from the locks: `pnpm install --frozen-lockfile` and cargo's `--locked`. There is no Python toolchain since P9.3c, and no Python at all since P7.8: the scripts are bash, Node and `jq`. Change a web dependency with `pnpm add --save-exact` or by editing the manifest and running `pnpm install`; on the host the baseline moves for every site at once, never for one repository alone.

| Tool | Version | Where it is set |
| --- | --- | --- |
| Node | 26.13.1 | `web/.node-version` and `engines`; `/opt/node-26` on ubuntu-vm |
| pnpm | 12.18.0 | `packageManager`; `/opt/pnpm` on ubuntu-vm; settings in `web/pnpm-workspace.yaml` (`saveExact`, `engineStrict`) |
| SvelteKit, Svelte | 3.4.0, 5.58.1 | with `@sveltejs/adapter-node` 6.0.5 |
| Tailwind CSS | 4.3.5 | through `@tailwindcss/vite` |
| TypeScript, Vite, Vitest | 6.0.3, 8.3.8, 5.1.1 | |
| Playwright | 1.65.1 | Chromium, Firefox and WebKit |
| Drizzle ORM, drizzle-kit, pg | 0.45.4, 0.31.11, 8.23.1 | |
| mediasoup, mediasoup-client, ts-mls | 3.32.2, 3.26.0, 1.6.4 | table voice (Phase 4C); mediasoup's worker binary comes with its install script; ts-mls patched (`web/patches/`) |
| Rust, mls-rs, mls-rs-crypto-rustcrypto | 1.99.1, 0.58.0, 0.24.0 | the app's MLS member (P5D.9); `ios/mls/rust-toolchain.toml` and `Cargo.lock`, built with `--locked` |
| WebRTC (prebuilt), libmediasoupclient, libsdptransform | M140 (`branch-heads/7339`, mediasoup-client-swift 0.13.2's framework), 3.5.0 (`vl-3.5.0.1`), `f0588dd` | the app's native voice media (P8.2); commits and the framework's SHA-256 pinned in `ios/voice/build-apple.sh` |
| Rust, serde, serde_json, sha2, memmap2, toml | 1.99.1, 1.0.229, 1.0.149, 0.10.9, 0.9.12, 1.2.3 | the Phase 9 core (P9.3); `crates/rust-toolchain.toml` and `crates/Cargo.lock`; offline tooling, not distributed |
| ureq (rustls) | 3.5.2 | `crates/rivermind-benchmark`, the outside benchmarks' HTTP client (P9.2), apart from the core; offline tooling, not distributed |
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
