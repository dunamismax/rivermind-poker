# RiverMind Poker build tracker

What is left to do before and after 1.0, and where it stands. Start with **Now**, then read [AGENTS.md](AGENTS.md) for how to work. The [phase overview](#phase-overview) gives the order, and every open step has its acceptance criteria. [docs/roadmap.md](docs/roadmap.md) explains why the phases come in this order.

**Finished work is not kept here.** Once a step or phase is done and recorded, it moves word for word to [docs/build-history.md](docs/build-history.md), with older handoffs. Agents do not read that file: what still applies is here, in AGENTS.md and in the other docs (see [How to keep this file](#how-to-keep-this-file)).

**Jump to:** [Now](#now) · [How to keep this file](#how-to-keep-this-file) · [Settled decisions](#settled-decisions) · [Open questions](#open-questions) · [Phase overview](#phase-overview) · [Phase 5D](#phase-5d--native-ios-app) · [Phase 6A](#phase-6a--review-fixes) · [Phase 7](#phase-7--hardening-and-10-release) · [Release checklist](#10-release-checklist) · [Phase 8](#phase-8--after-10-not-gating) · [Phase 9](#phase-9--much-stronger-bots-parallel-track-serving-after-10) · [Handoff log](#handoff-log)

## Now

| | |
| --- | --- |
| **Current phase** | [Phase 5D · Native iOS app](#phase-5d--native-ios-app) (waits only on the owner), [Phase 6A](#phase-6a--review-fixes), and [Phase 7](#phase-7--hardening-and-10-release) (Track A); [Phase 9](#phase-9--much-stronger-bots-parallel-track-serving-after-10) runs in parallel on offline Python/Rust (Track B, D-27). Phases 0–5C and 6 are closed. |
| **Next step** | **Track A (1.0):** read the next `ios-ui` runs (`P6A.13` needs three clean ones in a row), `P6A.12` (~2-hr 9-max retrain at `nice -n 19`), `P7.3` (load test), `P7.7` docs prep. **Track B (Phase 9, D-27):** `P9.1` (LBR + AIVAT) and `P9.3` (Rust engine, card tables, bundle reader). **Waiting on the owner:** re-test two-iPhone table voice on TestFlight build 8 and run the consolidated 25-min sitting (`P5D.16`, closing `P7.1b`, `P5D.10`, `P5D.13`, `P6A.3`, `P6A.9`, `P6.0c`, `P7.1a`), an OK to leave the dev-only `esbuild` advisory documented (`P7.5`), plus final `v1.0.0` approval (`P7.7`). |
| **In progress** | `P6A.13` (the first split `ios-ui` run's two failures, 46527423658, were a tap on a row's sliver above the home indicator and a 10 s wait for the voice page; both UI tests fixed; three clean `ios-ui` runs left). `P7.5` (all reviews done in `docs/security-review.md`, voice included; only the owner's OK on the dev-only `esbuild` advisory left). `P5D.16` (builds 1–8 uploaded to TestFlight; build 8 holds `P6A.10` V held to talk and `bebbdeb`'s real-iPhone voice fix; owner's 25-min sitting left). |
| **Background run** | None. Promoted checkpoints and bundles live in `artifacts/models/` (verified by `blueprint champions --verify`). |
| **Blockers** | None. Standing limits: heavy local compute runs at `nice -n 19` (32 GB RAM; 81 GiB free disk after `artifacts/visual` went); `pnpm install` fetches mediasoup's worker from GitHub; iOS Simulator microphone gives Safari no audio; `ssh root@ubuntu-vm` may prompt Tailscale SSH in a browser. |
| **Live site** | https://rivermindpoker.com runs `6042193` (release `20261201T001552Z-6042193d31d8`, deployed 2026-11-30 by the owner's own session: suites ran, pytest 369, Vitest 1,393; candidate and voice candidate passed; `/healthz` reports the commit; `pnpm e2e:live` 25 passed / 3 skipped; the hand review at 1.5 device pixels per CSS pixel no wider than the window at 1280 and 1024px; voice unchanged on `20261130T195355Z-68d258ce6e4b`). Stack: `rivermind-poker-web` (Node 26, 127.0.0.1:4320, 3/4 GB limits, D-17), `rivermind-poker-voice` (127.0.0.1:4323, UDP/TCP 3478, cap 8 rooms / 72 people), PostgreSQL 18 (`rivermind_poker`), Caddy. Champions in `/srv/rivermind-poker/models/`: `hu-m1-s0-1024m`, `6max-s1-s0-3600m`, `9max-o1-s0` (clean look only, D-18). See [CONTRIBUTING.md](CONTRIBUTING.md#deploy-rivermindpokercom). |
| **`main`** | Pushed and deployed through the hand replay's board fix (`6042193`). Pushed through P6A.13's UI-test fixes and P7.7's fold-ins (web app manifest, two `counts` lines), deployed as `34cf246`. No app change since the P6A.13 UI-test timeout fix, which is not yet in a TestFlight build (build 8 is the latest uploaded). |
| **Last updated** | 2026-12-01 (the hand review's board at every pixel density, `P6A.19` added; before it: P6A.13 `ios-ui` failures fixed in the tests; P7.7 light fold-ins, deployed as `34cf246`) |

## The 1.0 product

RiverMind Poker 1.0 is a free, self-hosted, full-featured poker website at rivermindpoker.com. It uses **play money only, forever**. People play no-limit Texas hold’em at tables of 2 to 9 seats. They can play anonymous strangers, strong AI bots, or both. The site keeps their play-chip balance, hand histories and basic stats. People seated together can talk over live table voice, end-to-end encrypted so that not even the site can listen, which is its headline feature. It works well on desktop and phone, and on the iPhone it is also a native app from the App Store whose players share every table and voice room with browser players (D-19). The bots are the best this project can train and measure, and they are always labelled as bots.

The first release after Phase 4 lets a guest practice at any balance, choose a heads-up opponent with a published evaluation, then revisit a decision from the table and play another hand. Table voice (Phase 4C) lands alongside that release. Later work gives people ways to find the game through a rules page or a friend’s link (P6.7, P6.7a). A small playtest (P7.1a) will show where players get stuck.

**Kept small on purpose** (D-24, owner, 2026-11-28). 1.0 is the working game, not every feature: tournaments, leaderboards, shared replay links, an installable web app, a usage study, native voice in the app and the long real-phone measurements come after 1.0 ([Phase 8](#phase-8--after-10-not-gating)), so that the stronger bots of [Phase 9](#phase-9--much-stronger-bots-after-10) can start sooner.

The [release checklist](#10-release-checklist) at the end defines "done" precisely.

## How to keep this file

1. **Orient.** Read **Now**, then [AGENTS.md](AGENTS.md) (and the scoped `AGENTS.md` in any directory you edit). Run `git status --short --branch` and `git log -5 --oneline`. Preserve unrelated work in the tree.
2. **Choose.** The owner’s current request comes first. Otherwise take **Next step** for your track (Track A: web/ios/ops; Track B: Phase 9 Python/Rust). Follow phase entry conditions and step dependencies.
3. **Claim without commit churn (D-28).** Do not make a separate git commit or push just to claim a step. Take the step assigned by the coordinator (or note it locally in **In progress** if working manually alongside another session) and commit code, `BUILD.md` record and history move together when finished.
4. **Build and verify.** Verify every indented criterion through the real entry point as well as with tests. Before pushing, run only the local suites matching the directories changed (AGENTS.md section 4, D-28).
5. **Record concisely.** Tick verified criteria and add a **1–2 sentence** `Evidence:` line (commit hash, test counts, key measured number); longer write-ups go in `docs/`. For partial work, leave the step unchecked and add a crisp `Remaining:` line.
6. **Move finished work out immediately (D-28).** As soon as a ticked step is verified (and deployed, if it changes what is deployed), cut it from here and paste it verbatim under the marker at the top of [docs/build-history.md](docs/build-history.md) in the same commit—do not wait for a separate `CI:`-only commit. Durable rules belong in `AGENTS.md` or `docs/`, never only in the history.
7. **Advance.** Keep each cell of **Now** to 2–4 crisp sentences of current state. Tick closed phases in **Phase overview** and archive closed phase sections to `docs/build-history.md`.
8. **Hand off.** Prepend **3–5 short bullets** to the [handoff log](#handoff-log) (keep three entries; move older ones to [docs/build-history.md](docs/build-history.md)).

**Changing the plan.** You may split a step, add a step you discover is needed, or reword criteria that turned out to be wrong; say why in the handoff. Deleting an unfinished step, lowering acceptance criteria, reordering phases or changing a settled decision needs the owner.

**Owner gates.** Pushing `main` and deploying to the live site have standing approval (D-21; between build runs the coordinator deploys), and App Store/TestFlight uploads and releases have standing approval (D-23). Tagging `v1.0.0`, publishing release notes, decisions marked **Owner gate**, and anything touching money or real identity need explicit owner approval each time. Server setup is pre-authorized (D-10).

**Step format.** `- [ ] **P<phase>.<step> · Title** · Depends on: <IDs or none>` (plus `· **Owner gate:** <action>` if any), followed by indented criteria checkboxes and brief `Evidence:` / `Deployed:` / `Remaining:` lines.

## Settled decisions

These were decided with the owner. Build on them; change one only with the owner’s approval, and record the change here.

| ID | Decision |
| --- | --- |
| D-1 | **Play money only, forever.** Chips can never be bought, sold, cashed out or transferred for value, and the site says so. |
| D-2 | **Backend** (changed by D-14): the site and the table server are one SvelteKit app in TypeScript (strict), run on Node with `adapter-node`. A small custom server built on the adapter’s `handler.js` adds the `/ws` WebSocket (the `ws` package) on the same port. The server is authoritative: it owns the deck, turn order, validation and payouts. Clients see only their own seat’s private information. Python 3.12 with uv stays only for offline work: the reference engine, card tables, training and evaluation. Until the P4B.7 cutover the live backend is still the Python FastAPI server, `serve-nl`. |
| D-3 | **Frontend** (changed by D-14): SvelteKit 3 with Svelte 5 and TypeScript (strict), styled with Tailwind CSS 4 through `@tailwindcss/vite`, on `adapter-node`. The table and lobby stay client-rendered; content pages are server-rendered or pre-rendered. Use pnpm with a committed lockfile, Vitest for unit tests and Playwright for browser tests. Astro is not used for this project. |
| D-4 | **Database** (changed by D-14): PostgreSQL 18, accessed through Drizzle ORM on node-postgres, with SQL migrations kept in Git and generated by `drizzle-kit`. PostgreSQL already runs on ubuntu-vm. From Phase 3 on, persisted state is versioned JSON, not pickle. Until the P4B.7 cutover the live database is migrated by Alembic through SQLAlchemy 2 and psycopg 3. |
| D-5 | **Main game:** no-limit Texas hold’em with a 52-card deck at 2 to 9 seats, played on a new engine. It replaced the Phase 0 short-deck prototype on the live site at P3.7 (D-11). |
| D-6 | **Code layout** (changed by D-14): the site, table server, TypeScript engine, bot serving and database code go in the `web/` SvelteKit app, with server-only code under `web/src/lib/server/`. The `rivermind/` Python package keeps `engine` (the reference engine for training and evaluation) and `bots` (card tables, training, evaluation and the export of serving bundles). `rivermind/server` and `rivermind/db` are fixed but not extended from now on and are removed at P4B.8. `poker_ai/` is legacy, fixed but not extended, until P7.6. The `rivermind-poker` and `poker_ai` commands keep working for offline work. |
| D-7 | **Bots are honest.** Bots are always labelled, never pose as humans, and their strength claims come from published evaluations. |
| D-8 | **Fair dealing:** live tables shuffle with the operating system’s cryptographic randomness: `crypto.randomInt` from `node:crypto` after the P4B.7 cutover, `secrets.SystemRandom` before it. Seeded generators are only for tests, evaluation and training. |
| D-9 | **Hosting:** self-hosted on the owner’s ubuntu-vm. Caddy terminates HTTPS automatically and reverse-proxies to the Node service on 127.0.0.1, which runs as a sandboxed systemd unit (D-14). Deployed with [`deploy/update.sh`](deploy/update.sh). Pushes and deploys go ahead under D-21; every release tag needs the owner’s approval (see [AGENTS.md](AGENTS.md)). |
| D-10 | **Server administration** (owner, 2026-11-19): agents may SSH into ubuntu-vm as root and install packages, create and change databases, roles, services, files and configuration, and do whatever setup the project needs there, without asking first. Keep other sites on the host working, follow its conventions and record what changed. Pushing, deploying to the live domain and release tags still follow D-9. |
| D-11 | **Short-deck prototype** (owner, 2026-11-19, answering Q-2): the no-limit game replaces the short-deck game on the live site at the P3.7 cutover. Open short-deck tables are closed with a clear message. Its code stays for reference until P7.6. |
| D-12 | **No sign-in or user accounts before 1.0** (owner, 2026-11-19, answering Q-1): players stay anonymous guests with a signed session cookie (P4.1). P4.7 is declined for 1.0, and optional sign-in (such as passkeys that claim a guest identity) moves to Phase 8. |
| D-13 | **Player priorities** (owner, 2026-11-19). Complete one-click practice, one evaluated heads-up opponent and replay from the table, in that order, before expanding to more bot formats, other site features or release hardening. P5.9 verifies the complete player experience. D-14 puts the stack migration ahead of the remaining two. D-15 runs table voice alongside them and ahead of everything after P5.9. |
| D-14 | **Stack** (owner, 2026-11-20): SvelteKit 3 · Svelte 5 · TypeScript · Tailwind CSS 4 · PostgreSQL 18 with Drizzle ORM · Node (`adapter-node`) · Caddy. This replaces FastAPI, Uvicorn, SQLAlchemy, psycopg and Alembic on the serving path, and `adapter-static` for the client. The live site, table server, WebSockets, engine and bot serving move to TypeScript. Python stays only for offline training and evaluation. It exports versioned serving bundles that Node reads, and differential tests keep the TypeScript engine and bots in step with the Python reference. The migration is Phase 4B and comes before P5.5. D-2, D-3, D-4, D-6, D-8 and D-9 were rewritten to match. |
| D-15 | **Table voice** (owner, 2026-11-20). Live group voice for the people seated at a table is the site’s headline feature and ships in 1.0. It is end-to-end encrypted with no unencrypted fallback: each browser encrypts its Opus frames with SFrame (RFC 9605) under keys from an MLS group (RFC 9420) of the people in voice, and a mediasoup forwarding server relays frames it cannot decrypt. Nothing is recorded, transcribed or stored. Joining is opt-in: the microphone is requested only after a person chooses to join. Bots never take part (D-7). The media server runs as a second Node service, `rivermind-poker-voice`, built from `web/` beside the D-2 server, because it binds a public UDP port and should survive site deploys. The plan is Phase 4C and [docs/voice.md](docs/voice.md): it starts now with the parts that touch no table code, launches after the P4B.7 cutover, runs alongside Phase 5A and goes first when both have a ready step, and must pass before Phase 5B. Text chat stays out of 1.0 (Q-4). The owner’s answers the same day: only seated people speak and hear, with an 18+ note on the voice card and in the terms (Q-10); voice gets stronger noise suppression than the browser’s own, an RNNoise build in WebAssembly, and for it alone the page CSP adds `'wasm-unsafe-eval'` to `script-src` (Q-11). |
| D-16 | **Phase 4C's open items, and real phones** (2026-11-22). The owner approved the launch, had no phone to offer, named the iOS Simulator on this Mac for device checks, and left every open item of Phase 4C to the session's judgment. The session's decisions, each of which the owner may overturn: (1) P4C.8's three findings: a cap of 32 TCP connections to 3478 from one address, in a table of the site's own; the four sandbox settings, once tried with real calls; and the one moderate `pnpm audit` advisory in a development tool accepted. (2) RNNoise's 20.7 ms stands: it is 0.7 ms over the 20 ms aimed at, and a processor of our own could save no more than that. (3) A block keeps the two who blocked each other from hearing each other and removes nobody from the room, as built at P4C.5. (4) Someone who has just left their seat has three seconds before a page counts them as a stranger, as built at P4C.3. (5) Safari in the iOS Simulator stands in for a phone wherever it is a faithful stand-in: the engine, its WebRTC and its rules for the microphone and for a hidden page. It is not one for a phone's processor, microphone and speakers or for a mobile network, so those checks are gathered in P7.1b, which gates 1.0 and does not hold Phase 5B back. |
| D-17 | **Six seats go live with the run's final champion, and the web unit's memory may grow** (owner, 2026-11-22). Serving a six-seat bot is deployed only after the six-seat run `6max-s1-s0` has finished and its final checkpoint has been through the gate; six-seat serving is not deployed with `6max-s1-s0-100m`, though it is built and tested against it. The web service's memory limits on ubuntu-vm (`MemoryHigh` and `MemoryMax` in `deploy/rivermind-poker-web.service`) may be raised or removed as needed: the host has 16 GB with plenty free. P5.7 raised them from 2 GB and 3 GB to 3 GB and 4 GB, on a measured peak of 1.5 GB with both champions loaded. |
| D-18 | **One look, clean and professional** (owner, 2026-11-27; changed by the owner the same day). The site has a clean, professional look with no pixel art, drawn in CSS and hand-drawn SVG, and it is the only one: the pixel-art look, built first and kept beside the clean one through Phase 5C with a switch between them, was removed entirely, its code, art, card sprites, font, tests and docs alike. The deck is the code-drawn cards from the owner's FeltPrep project, which the owner contributes to RiverMind under GPL-3.0-or-later. This was Phase 5C, which went ahead of Phase 6. |
| D-20 | **The App Store identity and the app's license** (owner, 2026-11-28, answering Q-13 and Q-14). The owner publishes the app as an individual (the listing shows their legal name) as “RiverMind Poker”, “RiverMind” under the icon, with the bundle id `com.rivermindpoker.app`, in every country whose rules allow a free simulated-gambling app with no purchase. “RiverMind Poker” was already taken on the App Store, so the App Store name is “RiverMind Poker: Hold’em” (App Store Connect app id `6840760635`, SKU `rivermind-poker`, made by the owner and the coordinating session on 2026-11-29); the site and the icon's label keep RiverMind Poker and RiverMind. The app holds only code the owner wrote and permissively licensed libraries; its source stays GPL-3.0-or-later with the owner's additional permission, under section 7, to distribute it through the App Store (`licenses/App-Store-permission.txt`). |
| D-21 | **Standing approval to push and deploy** (owner, 2026-11-28). At the end of each session's work, agents commit and push `main` without asking, after the full suites pass, and deploy to the live site with `deploy/update.sh` whenever what is deployed changed, then run the live checks and record them. Tagging a release, publishing (App Store uploads, release notes) and anything touching money or real identity still need the owner's approval each time. This changes D-9's “every push and deploy”. (Changed by D-23: App Store and TestFlight uploads and releases no longer need it.) (Changed 2026-11-30, owner: a build run started by the coordinating session pushes but does not deploy; the coordinating session deploys between runs, runs the live checks and records them, and a failed deploy is the next run's first job. A session the owner works in directly still deploys.) |
| D-22 | **Technical decisions, downloads and installs are pre-approved** (owner, 2026-11-28). Agents do not ask before a technical choice or before downloading, installing or using what the work needs (libraries, SDKs, toolchains, prebuilt binaries such as a WebRTC build, Rust targets and crates, Swift and npm packages, Docker images): they make the decision that is best for the build and carry it out, from official sources, pinned, with licenses recorded and the reason in the handoff. Owner gates (tags, publishing, money, real identity, settled decisions, lowering criteria) are unchanged. AGENTS.md section 3 says how. |
| D-19 | **A native iOS app, with cross-play** (owner, 2026-11-27). RiverMind Poker comes to the App Store as a native iPhone app, beautiful and native rather than a web page in a frame, and people in the app play and talk with people in any browser at the same tables. It is Phase 5D, the next phase, ahead of the rest of Phase 6. The app is written in Swift with SwiftUI. It is one more client of the same server: protocol v2 on `/ws`, the HTTP API and voice signalling v2 on `/voice`, with the same guests, wallets, lobby, tables, invites and table voice, and no table, wallet or rule of its own. Every settled decision holds in the app: no purchase of any kind and no ads (D-1), bots always labelled with their evaluations (D-7), the server authoritative (D-2), guests without sign-in (D-12), table voice end-to-end encrypted with no unencrypted path (D-15), no free-text chat (Q-4) and no third-party SDKs or tracking (Q-6). A native Android app is not part of this decision: Android players keep the site, and an app for them is a Phase 8 idea. |
| D-23 | **Agents publish the iPhone app** (owner, 2026-11-28). The owner is enrolled in the Apple Developer Program and signed in to it on this Mac. Once the app is done, agents archive, sign and upload TestFlight builds, submit them to App Review and release them on the App Store without asking, as they push and deploy under D-21; the team id comes from the signed-in account. The owner approved the App Store permission as drafted (`licenses/App-Store-permission.txt`, Q-14). Agents never type the owner's password or a verification code: if Apple asks for one, the owner enters it. Tagging `v1.0.0` and publishing release notes still need the owner each time. This changes D-21 for the App Store and lifts the owner gates on P5D.8a, P5D.15, P5D.16 and P5D.17, except P5D.16's test on the owner's own iPhone. |
| D-24 | **A smaller 1.0, so Phase 9 starts sooner** (owner, 2026-11-28). The owner reviewed Phases 5D to 7 to cut what does not make the working game. Out of 1.0, into [Phase 8](#phase-8--after-10-not-gating): sit-and-go tournaments (P6.4, changing Q-3), leaderboards (P6.3), the stats graph (P6.2 keeps a simple stats panel), shared replay links (P6.1a), the installable web app (P6.8), the usage study (from P7.1a, which keeps a small playtest), the external TestFlight group (P5D.16), native voice in the app (P5D.9's candidate (a), changing Q-16: voice ends when the app goes to the background), and P7.1b's Android, delay and per-phone measurements (it keeps the owner's iPhone on cellular). Made smaller: observability (P7.1), the load test (P7.3) and restart time (P7.4). Retired: the Python table model and its parity check, whose job ended with the migration (P7.6a). Kept as written: landscape and iPad (P6.0d, P5D.12), the settings (P6.5), accessibility (P6.6, P5D.13), the content pages (P6.7) and invites (P6.7a). |
| D-25 | **Large text and the accessibility audit are low priority** (owner, 2026-11-29, through the coordinating session: “no one is using this app at max text size”). The app's accessibility tests are loosened: `AccessibilityUITests` no longer audits text clipping (beside Dynamic Type and contrast, already out), and its largest-text walk runs only when asked for (`TEST_RUNNER_RIVERMIND_A11Y_LARGE_TEXT=1 ios/test.sh app`). Sessions do not chase large-text or clipping reports unless the owner asks; P6.6's site accessibility keeps its own criteria until the owner says otherwise. |
| D-26 | **Agents create the App Store Connect record** (owner, 2026-11-29, through the coordinating session: “Agents can create App Store Connect records”). Agents may create the record for `com.rivermindpoker.app` themselves (App Store Connect's site, or Xcode's Distribute App), as part of D-23. They never accept an agreement on the owner's behalf; a pending one is reported to the owner. |
| D-27 | **Phase 9 starts in parallel, and Phase 6A/5D blockers trimmed** (owner, 2026-11-30). (1) Phase 9's offline Python and Rust work (`P9.1`, `P9.2`, `P9.3`, `P9.3b`) starts now in parallel with Phase 7 on disjoint files (`rivermind/`, `crates/`), without waiting for `P7.7`. `P9.3` is split so the Rust engine and memory-mapped bundle reader (`P9.3`, `P9.3a`) unlock heads-up real-time search (`P5.8`) before the Rust MCCFR trainer (`P9.3b`). (2) `P6A.12` stays in 1.0: run the ~2-hour nine-seat retrain at `nice -n 19` in parallel so 1.0 ships with Hard > Medium > Easy at every format. (3) `P6A.8` is closed without code (builds 4 to 7 kept Xcode's signed-in account, and D-23 already permits exporting without asking). (4) `P6A.9` and `P5D.13` drop the Simulator `<100 ms` first-frame target (`dyld_sim`, not app code) and Instruments-on-iPhone profiling; both verify smoothness during the owner's TestFlight test (`P5D.16`). (5) `P5D.12`'s remaining iPad hardware-keyboard, replay-key and 600 × 480 Stage Manager leftovers move to Phase 8. (6) `P6A.13` splits CI's `ios` job into `ios-package` (fast, on `ios/` or server/API changes) and `ios-ui` (app/UI changes only, with concurrency cancellation, moving `ios/mls` out of `ios` to `voice-mls`) and lowers the gate from ten consecutive runs to three consecutive clean `ios-ui` runs (or one clean run on the release build). (7) `P6A.11` owner gate answered: delete `artifacts/visual` (5.8 GB), keep the three replaced models in `artifacts/models` (12.5 GB) so published reports stay reproducible, and close `P6A.11` once `artifacts/visual` is deleted and `blueprint champions --verify artifacts/models` passes. |
| D-28 | **Phase 8 shrunk, Phase 7 trimmed and velocity rules tightened** (owner, 2026-11-30). (1) **Phase 8:** keep `P8.5` (transfer code), `P8.6` (“What would Hard do?” in replay), `P6.1a` (shared replay) and `P5D.12` (iPad keyboard / 600 × 480 polish). Fold manifest-only `P6.8` and 2–3 aggregate SQL retention counters from `P8.3` into `P7.7`. Demote `P6.4` (sit-and-go tournaments), `P6.3` (leaderboards + stats graph), `P8.2` (native voice in background), `P8.4` (Android/cross-network voice telemetry) and `P8.1` (voluntary mucking) to post-release ideas. (2) **Phase 7 and 1.0 timing:** fold `P7.4` (restart time) into `P7.2` (backups/restore); trim `P7.3` (load test) to 100 WS players / 20 bot tables + 300-guest practice burst on a staging instance on `ubuntu-vm`, dropping simultaneous synthetic 72-person voice load (already verified at `P4C.7`); consolidate `P5D.16`, `P7.1b`, `P5D.10`, `P5D.13`, `P6A.3`, `P6A.9` and `P7.1a` into one 25-minute owner sitting checklist; keep `v1.0.0` waiting for App Store approval (`P5D.17`). (3) **Velocity and context tax:** slim `BUILD.md` by moving finished steps, closed Phase 6 and decided `Q-n` rows to `docs/build-history.md` and enforcing brief `Now`, `Evidence:` and handoff entries; split `AGENTS.md` section 8 into scoped `web/AGENTS.md`, `ios/AGENTS.md` and `rivermind/AGENTS.md`; scope the local test gate to changed areas (mirroring `.github/ci-changes.py`) and formalize two parallel tracks (Track A: web/ios/ops; Track B: Phase 9 Python/Rust); batch TestFlight builds and bump `OLDEST_APP_BUILD` before `P5D.17` to prune pre-release `build-1..7.json` recordings; drop separate `Claim` commits/pushes. (4) **Standing constraints confirmed:** `Q-5`/`Q-17` (MacBook-only training, no rented compute), `Q-6` (no third-party analytics ever), `Q-12` (dark only for 1.0), `Q-15` (no cross-device guest carry in 1.0), `Q-18` (no site hand histories for `P9.7`) and `Q-19` (GitHub/Codeberg support, 7-day report review, leave France out) remain in force. |

## Open questions

Use each default until the owner decides otherwise. Decided questions (`Q-1`–`Q-8`, `Q-10`–`Q-17`, `Q-19`) were archived to [docs/build-history.md](docs/build-history.md) (D-28); their settled answers live in **Settled decisions** (`D-1`–`D-28`).

| ID | Question | Default until decided | Needed by |
| --- | --- | --- | --- |
| Q-9 | Public media port 3478 (UDP/TCP) from outside the home network? | Forwarded through router → Windows host → ubuntu-vm (`ufw` allows 3478; uplink 385–484 Mbps from VM). Works inside LAN; outside cellular check runs at P7.1b / P5D.16. | P7.1b, P5D.16 |
| Q-18 | May the site's stored hands train the model of how people play (P9.7)? | No (confirmed D-28): only hand histories whose license allows training. If allowed later, update terms first; data never leaves the host and no bundle carries a hand or identifies a player. | P9.7 |

## Phase overview

- [x] **Phase 0 · Prototype and foundation.** Training repairs, a bot baseline, a server-owned table, the browser client, self-hosting and restart-safe tables.
- [x] **Phase 1 · SvelteKit client.** Replace the vanilla client with SvelteKit on the existing protocol, with browser tests and CI.
- [x] **Phase 2 · No-limit hold’em engine.** A correct, tested 52-card no-limit engine for 2 to 9 seats, with hand histories.
- [x] **Phase 3 · Table server v2.** Multi-seat tables on the new engine with PostgreSQL persistence, action clocks and the live cutover.
- [x] **Phase 4 · Multiplayer and identity.** Anonymous players, a play-chip wallet, a lobby, safe multi-human tables and fair dealing.
- [x] **Phase 4B · TypeScript stack migration.** Move the site and table server to SvelteKit on Node with Tailwind CSS 4 and Drizzle (D-14), with no change in what players see. Python keeps only training and evaluation.
- [x] **Phase 4C · Table voice.** Live, end-to-end encrypted group voice for the people at a table, with one-click mute, per-player mute and volume, and mute all (D-15). Launched on 2026-11-22 (P4C.9); real phones and a second network are P7.1b (D-16).
- [x] **Phase 5A · Practice, heads-up opponent and replay.** Build the three player priorities in order. Verify them together through the live browser at P5.9.
- [x] **Phase 5B · Multi-seat bots and difficulty levels.** After P5.9 and the Phase 4C exit, extend the evaluated heads-up pipeline to 6-max, then 9-max.
- [x] **Phase 5C · The clean look.** A clean, professional look with no pixel art, built beside the pixel-art look and the default once finished; the pixel look was removed afterwards, leaving the clean look the only one (D-18).
- [ ] **Phase 5D · Native iOS app.** A native SwiftUI iPhone app on the App Store, a client of the same server, so people in the app and in any browser share tables, invites and end-to-end encrypted table voice (D-19).
- [x] **Phase 6 · Full-featured site.** After Phase 5D, finish the phone held sideways, basic stats, settings and pre-actions, accessibility, content pages and friend invites (D-24 moved the rest to Phase 8).
- [ ] **Phase 6A · Review fixes.** Beside Phase 6 and before Phase 7: the bugs and risks a code review found (owner, 2026-11-29), each checked against the code, and “Start a table” first in the lobby and the app.
- [ ] **Phase 7 · Hardening and 1.0.** Monitoring, backups, a load test, restart time, a security review, a small playtest, cleanup and the release.
- Phase 8 · After 1.0 (shrunk by D-28). Guest transfer code (`P8.5`), “What would Hard do?” in replay (`P8.6`), shared replays (`P6.1a`) and iPad keyboard / 600 × 480 polish (`P5D.12`).
- Phase 9 · Much stronger bots (parallel offline track; serving after 1.0, D-27). Measurement by local best response and outside benchmarks, a Rust core and trainer, real-time search at every format, finer abstractions, and Easy and Medium rebuilt as coherent, calibrated players.

---


## Phase 5D · Native iOS app

**Goal** (D-19): RiverMind Poker on the App Store as a native iPhone app that people find, install and play at once, sharing every table, invite and voice room with people in browsers. It is the next phase, ahead of the rest of Phase 6. Each step is sized for one or two sessions. P5D.1 comes first; after it, three lines of work can run side by side in separate sessions: the protocol and the table (P5D.2, P5D.3, P5D.4), the look (P5D.5) and voice (P5D.9).

**How the app is built.** These hold for every step, beside AGENTS.md:

- **One server, one game.** The app speaks protocol v2 on `/ws`, the HTTP API and voice signalling v2 on `/voice`, exactly as a page does. Nothing on the server is app-only except what the App Store needs (P5D.8, P5D.11), and a browser sees no change. The server stays authoritative (D-2): the app decides nothing about cards, turns or chips, and what it computes for display (hand names, bet sizes, replay steps) is ported from the page's code and held to it by fixtures the TypeScript writes, as the engines are held to each other.
- **Native.** Swift 6 with strict concurrency, SwiftUI and the Observation framework, `URLSession` for HTTP and WebSockets, Swift Testing for unit tests and XCUITest for the app. A web view is allowed only where P5D.9 measures that the site's own voice code is the better choice, and for content pages a player opens to read. App Review refuses apps that are a web site in a frame (guideline 4.2), and the owner asked for a native app.
- **What the app is made of.** All logic lives in a Swift package (`RiverMindKit`) that `swift test` runs on this Mac without a simulator; the app target holds the screens. Every dependency is pinned to an exact version through Swift Package Manager, with `Package.resolved` committed, and its license is recorded in `licenses/` (Q-14). No analytics, crash-reporting, advertising or attribution SDK, ever (Q-6); crash reports come from Apple's own, which the player opts into.
- **Builds in the wild.** A web page updates with every deploy; an app build stays on phones for weeks, and App Review takes days. Every server change must keep working with the oldest app build still supported (P5D.11). A change an old build would misread gets a new protocol version and a reader for the old one, as AGENTS.md already asks of protocol v2 and voice signalling.
- **Checked through the real entry point.** The iOS Simulator on this Mac (Xcode 27.2, iOS 27.2 on 2026-11-27) runs the app against a local Node server, the seeded server (`e2e/seeded-server.ts`) where a test needs a hand to go one way, and a local voice service. The Simulator's microphone gives no audio on this Mac (blockers in **Now**), so voice checks use a tone source, as the voice check page does. A real iPhone and cellular data need the owner (D-16): that check is P5D.16's, and it also closes P7.1b. Uploads, App Review and the release are the agents' (D-23).
- **The look.** The app has the site's look (D-18): its tokens, its deck and its icon, drawn natively from the same sources so the two cannot drift.

**Exit criteria**
- [ ] Every step below is ticked. P5D.12 may ship in an update after the first release, since an iPhone app runs on an iPad until then.
- [ ] RiverMind Poker is on the App Store, free, with no in-app purchase and no ads, released under D-23 (P5D.17).
- [ ] On the live site, a player in the app, one in a desktop browser and one in a phone browser play hands together at one table, talk over table voice, and see the same voice code.
- [ ] CI's iOS job passes: the package's tests, the app's UI tests on a simulator, and the parity checks between the Swift and TypeScript code.
- [ ] `docs/ios.md` describes the app as built, CONTRIBUTING.md says how to build, run, test and release it, AGENTS.md holds its conventions, commands and toolchain, and [docs/voice.md](docs/voice.md) and the privacy page cover voice in the app.

- Done, in [docs/build-history.md](docs/build-history.md): **P5D.1–P5D.9**, **P5D.11**, **P5D.14**, **P5D.15**. **P5D.12**'s iPad and landscape layouts shipped (`210c120`, build 1+) and V held to talk shipped (`b96252e`, build 8); remaining iPad keyboard / 600 × 480 polish moved to [Phase 8](#phase-8--after-10-not-gating) (D-27).

- [ ] **P5D.10 · Voice in the app** · Depends on: P5D.9, P5D.7
  - [x] Everything voice does on a page ([docs/voice.md](docs/voice.md#voice-at-the-table-as-a-person-sees-it-p4c6)) works in the app: opt-in join, 18+ note, voice code, stranger warning, mute/deafen/PTT, per-player mute/volume, listen only, leave, noise suppression and recovery (4503, 4504).
  - [ ] Audio session follows AirPods, speaker, receiver and phone-call interruptions on a real iPhone (background clean departure verified).
  - [ ] Voice works on an IPv6-only NAT64 network (Mac Internet Sharing + real iPhone), or plays on and explains why voice cannot connect (fallback verified).
  - [x] RFC 9605 vectors, cross-browser call with Chromium/Firefox/WebKit and keyless-listener check pass (`ios/voice-crossplay.sh`).
  - Evidence: `3733d8d`, `82a5f32`, `29b09db`, `4682e16`, `46a8d67`, and `bebbdeb` (real-iPhone audio session fix: removed competing host-app `VoiceAudio` `.playAndRecord` session in favor of `navigator.audioSession` in `bridge.svelte.ts`, plus `Playback` / `TableVoice` WKWebView hardening; deployed `20261130T212047Z-bebbdebe3419`, TestFlight build 8); `ios/voice-crossplay.sh` passed call, tap, `unreachable`, `controls`, `network` and `full` (details in `docs/build-history.md` and `docs/voice.md`).
  - Remaining: real-iPhone two-phone voice, audio routes/call interruption and NAT64 at P5D.16 on build 8.

- [ ] **P5D.13 · Accessibility, settings and polish** · Depends on: P5D.8, P5D.10 · Trimmed by D-27
  - [x] VoiceOver names controls and announces turns/events; Dynamic Type works outside the table; Reduce Motion and Increase Contrast are followed; XCUITest audit passes.
  - [ ] Settings screen holds card backs, voice settings, haptics and sounds; on the owner's iPhone at P5D.16, the release build opens promptly and table animations feel smooth (D-27).
  - Evidence: `beb6926` (deployed `20261129T172146Z-beb69262fb62`); `AccessibilityUITests`, `ContrastTests` and `SettingsUITests` passed (details in `docs/build-history.md`).
  - Remaining: confirm prompt launch and smooth animations on the owner's iPhone at P5D.16 (D-27).

- [ ] **P5D.16 · TestFlight (consolidated 25-minute owner sitting)** · Depends on: P5D.15 · Agents upload (D-23); **needs the owner:** iPhone, cellular and 1–2 friends (D-28)
  - [ ] Run this single sitting on `https://rivermindpoker.com` with TestFlight build 8. Fix any crash or blocker and re-verify. Closes **P5D.16, P7.1b, P5D.10, P5D.13, P6A.3, P6A.9, P6.0c's real-phone look and P7.1a** together:
    1. **Launch & feel (`P5D.13`, `P6A.9`):** open TestFlight build — confirm prompt launch, open a practice table, play a hand, confirm smooth animations and turn haptic.
    2. **Messages invite (`P6A.3`):** create a private table on desktop, send invite in Messages, tap once from the lobby and once while seated at a practice table (“Leave and join” / “Stay here”).
    3. **Cellular voice in app & Safari (`P7.1b`, `P5D.10`, `Q-9`, `P6.0c`):** switch iPhone to cellular (Wi-Fi off) with desktop on Wi-Fi. Test voice in app (real mics, matching voice code, touch controls, speaker/receiver/AirPods, phone-call interruption, background leave + one-tap rejoin), then in mobile Safari on cellular (checking Safari safe areas); record UDP vs TCP (Q-9).
    4. **NAT64 (`P5D.10`):** join Mac Internet Sharing (“Create NAT64 Network”), open a live table in the app, confirm gameplay works and voice connects or explains why not.
    5. **Friend playtest (`P7.1a`):** 1–2 people new to the site (phone browser or TestFlight — no need to wait for Beta App Review) play a first hand, review it, join by invite link and talk over voice; record any blockers.
  - Evidence: builds 1–8 uploaded to App Store Connect app `6840760635` (“RiverMind Poker: Hold’em”); build 8 (`bebbdeb`, containing `P6A.10` V held to talk and the real-iPhone table voice fix) verified by `ios/test.sh package` (157 passed), `ios/voice-crossplay.sh` (call + controls), and `ios/test.sh app` (26 passed, 9 skipped), uploaded via `ios/release.sh upload` (2.8 MB `.ipa`), `VALID` (`usesNonExemptEncryption: false`), and live (`IN_BETA_TESTING`) in both “Owner” and “Friends” TestFlight groups.
  - Remaining: the 25-minute owner sitting above (with both testers on build 8).

- [ ] **P5D.17 · On the App Store** · Depends on: P5D.16 · Agents submit and release (D-23)
  - [ ] Before submission, raise `OLDEST_APP_BUILD` to the App Store release build and prune pre-release `build-1..7.json` recordings (`app-sessions/`, D-28). Leave France out of availability (Q-19).
  - [ ] The app is submitted, approved and released. The site's pages offer it to visitors on an iPhone (a Smart App Banner, which needs no script), and the README links it.
  - [ ] From the App Store on the owner's iPhone, a fresh install plays at a live table with browser players and talks with them over voice.
  - [ ] How to cut a new version is in CONTRIBUTING.md, and AGENTS.md says that agents upload and release under D-23, as they push and deploy under D-21.

---

## Phase 6A · Review fixes

**Why** (owner, 2026-11-29). A code review of the whole repository found bugs and risks to fix before 1.0, and the owner asked for each to become a step here, with a change to the lobby they asked for themselves (P6A.1). Every finding was checked against the code at `1a08f0b` before it was written down. Each step's **Found** line says what the check saw and where; where the review was wrong, it says that too, so nobody builds on the wrong claim. The review's ideas for after 1.0 are P8.5 and P8.6 in Phase 8, and P9.3a and the new place of P5.8 in Phase 9.

**Order.** These steps go beside P6.7a and whatever of Phase 5D waits on the owner, and before Phase 7: P7.3 and P7.5 measure what P6A.4 to P6A.7 change. The steps do not depend on each other, and each is sized for one session. P6A.1 comes first, as the owner's own request. What a step changes in the app goes out in the next TestFlight build. P6A.8 was closed without code under D-27.

**Exit criteria**
- [ ] Every step below is ticked. P6A.10 may ship in an update after the first release, as P5D.12 may.
- [ ] The site's part is deployed and the live checks pass; the app's part is in a TestFlight build.

- Done / closed, in [docs/build-history.md](docs/build-history.md): **P6A.1**, **P6A.2**, **P6A.4–P6A.7**, **P6A.8** (closed without code, D-27), **P6A.10**, **P6A.11**, **P6A.14–P6A.18**.

- [ ] **P6A.3 · An invite opens over a table in the app** · Depends on: none
  - [x] An invite opened while the app is at a table shows over the table with “Leave and join” and “Stay here”, explaining what leaving a hand in progress costs.
  - [x] XCUITest covers opening an invite at a practice table (stay vs leave-and-join) and cold launch by link; late lobby config populates practice opponents (`InviteAtTableTests`, `InviteUITests`).
  - [ ] P5D.16's invite from Messages on the owner's iPhone, once from the lobby and once from a table.
  - Evidence: `3c47c61` (in TestFlight build 4+); `InviteAtTableTests` (8) and `InviteUITests` (3) passed (`ios/test.sh`: 150 package, 26 UI; details in `docs/build-history.md`).
  - Remaining: real-iPhone Messages check at P5D.16.

- [ ] **P6A.9 · The voice page is not made on the way to a table** · Depends on: none · Trimmed by D-27
  - [x] First-second stall measured; no voice page made at practice tables; `TableSounds` initialized off the main thread and `VoicePage` deferred 1 s after a shared table appears; `ios/voice-crossplay.sh` passed.
  - [ ] No perceptible stall opening a table on the owner's iPhone at P5D.16 (D-27 dropped the Simulator `<100 ms` `dyld_sim` target).
  - Evidence: `dc129b5` / build 5 (`1d5c805`); Simulator first-frame stall reduced from 0.45–0.98 s to 0.16–0.35 s (remaining time is `dyld_sim`, not app code; details in `docs/ios.md` and `docs/build-history.md`).
  - Remaining: confirm smooth table opening on the owner's iPhone at P5D.16.

- [ ] **P6A.12 · The nine-seat model beats the fixed Easy again** · Depends on: P6A.2 · Heavy work on this Mac at `nice -n 19` (may run in parallel with Phase 7)
  - Found (P6A.2): against eight of the fixed RiverMind Easy, `9max-o1-s0` as served wins −4.72 (−9.57 to +0.13) over 20,000 deals at 100 bb (+6.48 against the old Easy); heads-up and six-seat champions are unaffected.
  - [ ] Measured first: the model against the fixed Easy with its fallback's decisions counted, and its early seats' share of hands entered against the six-seat champion's first seat.
  - [ ] A nine-seat model trained on `6max-s1-s0-3600m` with the fixed Easy is put to the gate (`blueprint promote`) and promoted, or the reason it cannot be is recorded and the bots page and the app say plainly that RiverMind Hard does not beat RiverMind Easy at seven to nine seats.
  - [ ] Once every champion's results against Easy are measured against the fixed one, the caveat P6A.2 added (`BOT_CAVEATS` in `content.ts`, `ContentWords.swift`) is removed or reworded.

- [ ] **P6A.13 · CI's `ios` job is split and passes on a slow runner** · Depends on: none · Reshaped by D-27, D-28
  - [x] Read run 46487637012's `ios` failure (on `88130db`, after `1a3be57`) from its result bundle and fix any remaining wait or race in the test or app (earlier failures from runs 46415260126–46469167921 fixed in `1a3be57`).
  - [x] Split CI's `ios` job (`.github/workflows/test.yml`, `.github/ci-changes.py` and `test_ci_changes.py`): `ios-package` (~3 min: `ios/test.sh package` with PostgreSQL 18) runs on `ios/` or server/API/protocol changes; `ios-ui` (~30 min: `ios/test.sh app`) runs only when `ios/RiverMind/`, `ios/RiverMindUITests/`, `ios/RiverMindKit/Sources/` or `web/voice/app/` changes, with a `concurrency` group cancelling stale queued runs; move `ios/mls/build-apple.sh` and `ios/mls/swift` tests out of `ios` to run only when `ios/mls/` changes (D-27); and treat subdirectory `AGENTS.md` files (`(^|/)AGENTS\.md$`) as `TEXT` in `.github/ci-changes.py` (D-28).
  - [ ] Three consecutive clean `ios-ui` runs pass, or one clean `ios-ui` run passes on the release build (D-27).
  - Evidence: `1a3be57` / build 7 (`UITestSupport.swift` 60 s / 30 s waits and banner-safe taps, refill overlap fixed, 15 s package waits); coordinator ran full `ios/test.sh` on `57ba4e8` (152 package, 26 UI passed, 0 failed) and uploaded build 7 (details in `docs/build-history.md`).
  - Evidence (2026-11-30, this commit): runs 46487637012 (`LobbyPlayUITests` waitlist, `InviteUITests` leave-and-join) and 46514487595 (`GalleryUITests`) failed the same way: their recordings show “The server could not be reached: The request timed out” after the app's 15 s request timeout on a starved runner (one tap took 40 s to synthesize). A debug build against a local server now waits 60 s (`RIVERMIND_REQUEST_TIMEOUT`), `toLobby` presses “Try again”, `gone` waits 60 s, and the waitlist row is kept clear of the navigation bar. CI is now `ios-package`, `ios-ui` (concurrency group, a later push replaces a queued run) and `ios-mls`, with `**/AGENTS.md` as text; `test_ci_changes.py` 47 passed, actionlint clean, `ios/test.sh package` 157 passed (DB), Gallery/LobbyPlay/Invite UI tests 9 of 9 on the Simulator.
  - Evidence (2026-11-30, run 2): run 46527423658's result bundle and recordings: “Your hands” rested at 862–915 pt of an 874-pt screen, so XCUITest tapped its sliver in the home-indicator strip and nothing opened; the voice page answered the push-to-talk flip after the test's 10 s wait. New `XCUIApplication.reveal` (whole element between the bar and the strip; TablePlay, LobbyPlay and Settings use it) and voice flips wait 30 s and tap once more (the same value); Settings, TablePlay and LobbyPlay 10 of 10 twice on the Simulator, `ios/test.sh package` 157 (DB).
  - Remaining: three consecutive clean `ios-ui` runs on CI (or one on the release build); the app change rides in the next batched TestFlight build.
- [x] **P6A.19 · The table's board fits a phone-width window at every pixel density** · Depends on: none · Small; may ship after 1.0 if the owner prefers
  - Found (2026-11-30, while fixing the hand review's board): a card's unit snaps to whole device pixels, so between whole densities a card is not the size asked for: 94.7px wide at 1.5 device pixels per CSS pixel and 81.1px at 1.75 and 2.625, for 71px at 1, 2 and 3. On a phone-width window the table's own board (`.centre .board` in `NlTable.svelte`) keeps its fixed overlap, so at 1.5 it is 449px in a 390px window and the page scrolls sideways by 30px, and at 2.625 in a 375px window it is 382px, 3px over. A 412px phone at 2.625 (a Pixel) fits, as every desktop width does.
  - [x] The board stands inside the felt, and the page does not scroll sideways, at 360 to 430px wide at 1.25, 1.5, 1.75 and 2.625 device pixels per CSS pixel, with a browser test; `pnpm visual` is unchanged at 1, 2 and 3.
  - Evidence (2026-12-01): on a phone the board's overlap is `--lap`, 6px or more where five cards would not fit `100vw − 40px` (the page's 4px sides and the felt's 16px rail); measured at 360–430px × seven densities, no board passes the rail (it did by up to 64.6px at 1.5, and by 5.5px at 1× on a 360px phone), and the new `table.e2e.ts` test fails on the old CSS (65px) and passes in the three phone engines. `pnpm visual` at 375 × 812 and 768 × 1024 at 1, 2 and 3: 324 captures identical in three browsers; the replay test now includes the phone at the table.
  - Deployed: not yet (the coordinator's deploy; it changes the pages' stylesheet).

---

## Phase 7 · Hardening and 1.0 release

**Starts after the Phase 6 exit criteria and Phase 6A's.** Verify the site’s operations, recovery and performance, then ship 1.0.

**Exit criteria**
- [ ] Every item in the [1.0 release checklist](#10-release-checklist) is ticked.

- Done, in [docs/build-history.md](docs/build-history.md): **P7.1** (live `counts` and status monitoring, `68d258c`), **P7.2** (backups verified by a restore drill, live mid-hand restart in 7 s), **P7.6** (`poker_ai` removed, `34c3198`), **P7.6a** (Python table model retired, `9d9ed8c`).

- [ ] **P7.1a · First-time playtest** · Depends on: P6.1, P6.7, P6.7a · Made smaller by D-24 · **Needs the owner:** a friend or two (folded into P5D.16's 25-min sitting, D-28)
  - [ ] The owner and one or two people new to the site, on phone and desktop (phone browser or TestFlight), play a first hand, review it, join each other from a link and talk over table voice. Record where they stop or ask for help, fix reproducible blockers and repeat affected checks.

- [ ] **P7.1b · Table voice on a real phone and a second network** · Depends on: P4C.9 · Made smaller by D-24 · **Needs the owner:** iPhone and cellular (done by P5D.16's sitting)
  - [ ] Done by P5D.16's check: owner's iPhone on cellular (app + Safari) and desktop on home Wi-Fi share table voice; record UDP vs TCP (Q-9).
  - [x] Stranger-in-group warning opens the panel automatically with the microphone held (`b6db750`, verified live at `2a3de6d`; details in `docs/build-history.md` and `docs/voice.md`).
  - Remaining: cellular voice check at P5D.16.
- [ ] **P7.3 · Load test** · Depends on: P4.4, P5.7, P4C.7 · Trimmed by D-24 and D-28
  - [ ] A scripted load test (at least 100 simulated players across 20 tables with bots) on a staging instance on ubuntu-vm keeps 95th-percentile action round-trips under 250 ms and memory within limits. Simultaneous synthetic 72-person voice load is dropped (D-28: voice runs in its own systemd unit and already passed `P4C.7` load testing). Record the results and any limit hit.
  - [ ] Include P6A.5's burst through Caddy (or staging proxy): 300 guests start practice, play two hands and leave while shared tables are created and joined without refusal (spread over addresses or lift the per-address guest limit for the test, and note which).
- **P7.4 · Restart time** — folded into **P7.2** (D-28), done.
- [ ] **P7.5 · Security review** · Depends on: P4.5
  - [x] Dependencies are audited (pip-audit and pnpm audit), and headers, CSP and cookie flags are reviewed. The voice service, mediasoup, ts-mls and the SFrame code are reviewed from P4C.8’s findings.
  - [ ] Authorization tests show that no one can see another seat’s cards, act for another player or alter balances. Rate limits are checked. Findings are fixed or documented with owner approval.
  - Evidence (2026-11-30, [docs/security-review.md](docs/security-review.md)): pip-audit clean; `cargo audit` on `ios/mls` found RUSTSEC-2026-0620 (x86 AVX-512 only), fixed by `curve25519-dalek` 5.1.0 (`pnpm voice:mls` 47 rooms agreed); `pnpm audit` one moderate (`esbuild` via dev-only `drizzle-kit`); live headers, CSP and cookie flags match the baseline; other-origin API, `/ws` and `/voice` refused 403; Caddy's `safety` zone answered 429 on the 31st request; the existing authorization tests are listed.
  - Evidence (2026-11-30, voice pass in the same doc): P4C.8's fixes confirmed on the host (nft cap, voice unit sandbox 1.3, signalling on loopback only, `/voice` from another origin 403); mediasoup, mediasoup-client, ts-mls and ws have no open advisories; the service, tokens, seat lists, MLS delivery rules and SFrame reviewed with no code finding; authorization and voice specs 14 files / 221 tests passed with the database.
  - Remaining: the owner's OK to leave the dev-only `esbuild` advisory documented (D-16 accepted it at P4C.8).
- [ ] **P7.7 · Documentation, light fold-ins and release** · Depends on: P5D.17, P7.1a, P7.2, P7.3, P7.5, and Phase 6A · **Owner gate** for the `v1.0.0` tag and the release notes (pushes and deploys are D-21's; `v1.0.0` waits for App Store approval `P5D.17` per D-28)
  - [x] **Light fold-ins (D-28):** add a manifest-only PWA (`manifest.webmanifest` referencing existing `pnpm art` icons, linked in `app.html`, folded from `P6.8`), and add 2–3 aggregate SQL counters to `moderation.js counts` (guests who played ≥1 hand, guests active on ≥2 distinct days; numbers only, Q-6, folded from `P8.3`).
  - Evidence (2026-11-30): `static/manifest.webmanifest` (the three `pnpm art` icons, night colours, standalone at `/`) linked in `app.html`, held by `art.spec.ts` and `content.e2e.ts` (served as `application/manifest+json`; the CSP's `default-src 'self'` covers it); `counts` adds “Guests who played a hand” and those who played on two days or more (UTC), from `hand_players` (`counts.db.spec.ts`), read back through `build/moderation.js counts` on a local server. Vitest 1,394 (DB), Chromium desktop and phone 107 passed / 9 skipped. Deploy-gated: the coordinator's deploy.
  - [ ] README, CONTRIBUTING and the operations notes are current. CHANGELOG.md is written. The version is set to 1.0.0 in `pyproject.toml` and `web/package.json`.
  - [ ] Every piece of third-party art, code and data, the deck's provenance included (`licenses/FeltPrep-cards.txt`), is recorded in `licenses/` and the README credits.
  - [ ] Verify the pre-release checklist items and a passing CI run. With the owner’s approval for each release action, tag `v1.0.0`, push it to both remotes, publish the release notes and verify the deployment live. Then tick the final release item.

---

## 1.0 release checklist

- [ ] No-limit hold’em at 2 to 9 seats, matching `docs/rules.md`, on the live site.
- [ ] Anonymous players can play each other and bots, with persistent play-chip balances and a ledger that balances.
- [ ] P5.9 has live evidence that a guest can start one-click practice at any balance, play the evaluated heads-up opponent, replay the settled hand from the table and return to play.
- [ ] Guests can join friends by link. A small first-time playtest's findings are recorded (P7.1a).
- [ ] Champion bots for heads-up, 6-max and 9-max, with published evaluations, plus difficulty levels. Bots are always labelled.
- [ ] People at a table talk over live table voice that is end-to-end encrypted, with one-click mute, per-player mute and volume, and mute all, verified live at phone and desktop sizes in all three browser engines (P4C.9) and on a real iPhone over cellular (P7.1b).
- [ ] Hand histories, a replayer and basic stats.
- [ ] Works on current Chromium, Firefox and Safari (WebKit), from phone to desktop. Accessibility checks pass and the game is fully keyboard playable.
- [ ] RiverMind Poker is on the App Store as a native iPhone app, free with no in-app purchase, and its players share tables, invites and table voice with browser players (Phase 5D).
- [ ] Live state and histories persist in PostgreSQL and survive restarts. Backups are verified by a restore.
- [ ] Monitoring, load-test results and the security review are on record.
- [ ] Play-money terms (D-1) are on the site. There is no third-party tracking.
- [ ] CI passes. The `v1.0.0` tag and release notes were published with the owner’s approval.

## Phase 8 · After 1.0 (not gating)

Shrunk by D-28 (owner, 2026-11-30) so effort goes to Phase 9's bots: `P6.8` (manifest-only) and lightweight SQL counters from `P8.3` folded into `P7.7`; `P6.4`, `P6.3`, `P8.2`, `P8.4` and `P8.1` moved to **Other post-release ideas** below. Each kept feature ships on the site and in the iOS app.

- [ ] **P8.5 · A transfer code for a guest** · Depends on: P7.7 · Q-15's “one-time transfer code”
  - Why: a guest lives in one browser's cookie or one phone's Keychain. Clearing the cookies loses the chips, hands and stats for good, and the app and a browser are two guests (Q-15). A code with no name, email or password behind it fixes both and keeps D-12 and Q-6.
  - [ ] A guest can ask for a transfer code on the site and in the app. It comes from the operating system's randomness, at least 96 bits, is shown once, is stored only as a hash, works once and runs out after a short time. Entering it on another browser or phone signs that one in as the same guest: one wallet, one history, one set of stats.
  - [ ] Two guests are never merged and no chips move between them (D-1): the device that enters a code leaves its own guest as it was, and is told so before it does.
  - [ ] Asking for a code and entering one are rate limited per player and per address (P6A.7's key). A wrong code tells nothing. Deleting the guest (P5D.11) ends every device's session, and the guest's page lists how many devices are signed in, with a way to sign the others out.
  - [ ] Tests cover a used code, an expired one, a guessed one and two devices at one table (one seat, as two tabs are now). The privacy policy, the App Store answers and the terms say what a code is. Verified between a browser and the app on the live site.

- [ ] **P8.6 · “What would RiverMind Hard do?” in the replay** · Depends on: P6.1, P7.7 · Better still after P5.8, when Hard searches
  - Why: the server already holds the champions, and the replayer already steps through a hand. Showing the champion's play at the guest's own decisions joins the card room to the research, as a way to learn.
  - [ ] In the review of a finished hand the guest played, each of their own decisions can show what that format's champion plays there: its action probabilities, from the guest's own cards and the public actions alone. It is shown as what this bot plays, never as the right answer, with a link to the bot's evaluation (D-7). Where the hand is outside what the bot was trained on (stacks far from its depths, a bet between its sizes), it says the answer is approximate or shows none.
  - [ ] The server answers only for a hand that is over, only for the asking guest's own seat, and uses and reveals no card that guest could not see. It is rate limited (P6A.4), its cost is measured, and it stays off the table loop if it is slow.
  - [ ] “Play it again from here against Hard” starts a practice table from a decision: the guest's cards, the board and the pot as they were, the cards to come dealt afresh, and Hard in the other seat with cards the guest was not shown. It is practice, labelled as a set-up hand, and never touches the wallet. Heads-up first.
  - [ ] On the site and in the app, with its words in `content.ts`, and tests that no hidden card is in any answer.

- [ ] **P6.1a · Share a finished replay** · Depends on: P6.1, P7.7 · Moved from Phase 6 (D-24)
  - [ ] Sharing requires the player to create a revocable link from a finished hand. The shared view contains the public actions, board and cards shown at showdown, with generic seat labels. Shared pages serve `noindex`. Verify access and revocation in a second browser context and check the response payload for hidden cards and private table metadata.
  - [ ] The site association file names shared replays, and the app opens them (P5D.8a).

- [ ] **P5D.12 · iPad keyboard and small-window polish** · Depends on: P5D.16 · Remaining items moved from Phase 5D (D-27)
  - [ ] Verify replay keyboard shortcuts and an iPad hardware keyboard; clean up crowding in the 600 × 480 Stage Manager window (iPad and landscape layouts already shipped at `210c120` and V held to talk at `b96252e`).

### Other post-release ideas

Real-time search, a Rust training core and the research write-ups on the bots are steps of [Phase 9](#phase-9--much-stronger-bots-parallel-track-serving-after-10). The first five bullets were demoted from Phase 8 by D-28 (2026-11-30):

- **P8.1 · Voluntary mucking at private tables** (Show / Muck and concede in showdown order at invite-only tables, cross-play in site and app; demoted by D-28);
- **P6.4 · Sit-and-go tournaments** and multi-table tournaments after them (blind levels, eliminations, play-chip payouts; demoted by D-28);
- **P6.3 · Leaderboards and stats graph** (daily/weekly/all-time wallet-backed boards plus net-chips graph; demoted by D-28);
- **P8.2 · Native voice in the app in the background** (`libmediasoupclient` + WebRTC + Swift SFrame + `ios/mls`; demoted by D-28 — keep `ios/mls` dormant until wanted);
- **P8.4 · Voice on Android and cross-network telemetry** (Android Chrome check, cross-network delay, per-phone RNNoise CPU, Chrome direct echo-cancellation; demoted by D-28 — revisit on demand if users report issues);
- an external TestFlight group with its Beta App Review, for testers beyond the owner (dropped from P5D.16 by D-24);
- a fuller observability stack (`/readyz`, a metrics system, decision latency) or full funnel/cohort usage study (original P8.3), if `moderation.js counts` turns out not to be enough;
- offline page / service worker for the PWA beyond `P7.7`'s manifest-only installability;
- other games such as pot-limit Omaha, with short-deck back as a variant;
- richer spectator features and table chat with moderation (basic spectating shipped in P4.3);
- video at the table and spectator listening, on the Phase 4C voice service and its encryption;
- optional sign-in, such as passkeys that claim a guest identity so chips and history follow a player across devices (D-12);
- a native Android app, on the same server as the iOS app (the iOS app itself is Phase 5D, D-19);
- notifications for an app player, such as their turn while the app is in the background, which need a push service and are left out of Phase 5D;
- a shareable weekly practice hand that asks the player to solve a worked example from the rules, such as awarding a side pot. After the answer, show the reasoning and a link to play against a bot.

## Phase 9 · Much stronger bots (parallel track; serving after 1.0)

The owner asked on 2026-11-28 for a phase given over to making the bots much stronger at every level, Hard above all, by whatever means work. The research behind it, with its sources, is in [docs/bots.md](docs/bots.md#stronger-bots-phase-9). In short:

- Today's bots are blueprints alone. They are measured only against the site's own simple bots and each other, on abstractions coarser than the published systems' (one bet size after the flop at six seats), and trained in Python.
- Every bot that has beaten strong players searches in real time on top of its blueprint. Bots built on abstraction alone, with no search, were measured exploitable by several big blinds a hand (Lisý and Bowling, 2017). Modicum beat Slumbot with search on a 4-core machine, where its blueprint alone lost to it.
- So the order is: measure (`P9.1`, `P9.2`), build the Rust engine and bundle reader (`P9.3`, `P9.3a`), add heads-up search to `hu-m1` (`P5.8`), build the Rust MCCFR trainer (`P9.3b`), refine abstractions where measurements say it pays (`P9.4`), take search to more seats (`P9.5`), and rebuild Easy and Medium as coherent players (`P9.7`, `P9.8`).
- **Search before finer blueprints and before the Rust trainer** (owner, 2026-11-29; extended by D-27, 2026-11-30). `P5.8` comes before `P9.4` and needs only the Rust engine and bundle reader (`P9.3`), not the full Rust MCCFR trainer (`P9.3b`). All training runs on the owner's MacBook (Q-17), where each finer blueprint costs days; search on `hu-m1` needs no new training run and shows which finer abstractions are worth those days.

**Entry:** `P9.1`, `P9.2`, `P9.3` and `P9.3b` may start immediately in parallel with Phase 7 on disjoint files (`rivermind/`, `crates/`), without waiting for `P7.7` (D-27). Deploying a new Phase 9 champion or changing the live serving path waits until 1.0 is released (`P7.7`) unless the owner says otherwise. Training, table builds and long evaluations follow AGENTS.md section 5 and run on this Mac (Q-5, Q-17).

**Rules for every step.**

- A strength claim needs a published, reproducible evaluation (D-7).
- Every new Hard goes through the promotion gate (P5.5), with the gate as raised by P9.1.
- The site plays what was evaluated: either one implementation shared by evaluation and serving, or two held to each other by a parity check, as the bots are now.
- Live play keeps D-8.
- No player's data leaves the host, and none trains a bot unless Q-18 allows it.

**Exit criteria:**

- [ ] Hard at every format, 2 to 9 seats, plays with real-time search. It was promoted through the raised gate, and its published LBR exploitability is below that of the blueprint champion it replaced.
- [ ] Heads-up Hard beats Slumbot with a 95% interval wholly above zero, and its GTO Wizard Benchmark result is published, whatever it is (P9.2).
- [ ] Easy, Medium and Hard are each one coherent player, never a mix of two others. They are strictly ordered by measured head-to-head results at every format, and calibrated against people (P9.8).
- [ ] The bots page and the app show each level's evaluations, LBR included, and docs/bots.md describes how each level is built.

- [ ] **P9.1 · Measure exploitability: local best response and AIVAT** · Depends on: none (lifted from P7.7 by D-27)
  - [ ] `blueprint lbr <checkpoint or bundle>` computes a local best response (Lisý and Bowling, 2017) against a heads-up policy. It tracks the policy's range from its served probabilities. At each of its own decisions it chooses among fold, call and at least half pot, pot and all-in, by equity against that range, assuming the hand is checked or called to the end. On a game small enough for an exact best response (Kuhn or Leduc), its value is never above the exact one, and the test records both.
  - [ ] AIVAT (Burch et al., 2018) reduces the variance of duplicate matches. A test checks that its estimate is unbiased on a game whose value is known. The reduction it gives on `hu-m1` matches is measured and recorded, and reports show the AIVAT and plain results side by side.
  - [ ] Every current champion has a published LBR report in `docs/evaluations/`, with the LBR's settings and seed, and the registry records it. Six and nine seats get the nearest measure that can be computed, such as LBR in one seat while the champion plays the others, with the method written down.
  - [ ] The promotion gate adds LBR: a replacement's exploitability may not be above the incumbent's interval. `blueprint gate` and docs/models.md say so. This raises the gate; it lowers nothing.

- [ ] **P9.2 · Outside benchmarks** · Depends on: P9.1 · **Owner gate:** an account or API key with each service, and publishing results anywhere beyond this repository
  - [ ] A client plays a served bundle against Slumbot's public API and the GTO Wizard Benchmark API (2026, AIVAT built in; GTO Wizard AI beat Slumbot by 19.4 ± 4.1 bb/100). It sends only the hand's actions, never anything about a player. It keeps each service's terms and limits (the GTO Wizard Benchmark allows 100,000 hands a month and ranks from 2,500), and resumes a run where it stopped.
  - [ ] The heads-up champion's results against both are published in `docs/evaluations/` with their intervals, as the baseline for every later step. Both play deeper stacks than `hu-m1`'s trees: the GTO Wizard Benchmark plays 200 big blinds, and Slumbot's depth is to be checked. The report says what that costs, and P9.4 adds the depth.

- [ ] **P9.3 · Rust core: engine, card tables and bundle reader** · Depends on: none · Split with P9.3b (D-27)
  - [ ] A Rust crate (`crates/`) holds the no-limit engine, card-table lookups and serving bundle reader that read the same trees, card tables and bundles as Python. The engine is held to `rivermind/engine` byte for byte by the differential fuzz (100,000 hands at 2 to 9 seats), as the TypeScript engine is.
  - [ ] Card-table lookups and blueprint action lookups match Python byte for byte on a real serving bundle, with read-only memory mapping ready for `P9.3a` and `P5.8`.

- [ ] **P9.3a · Bundles served from mapped files** · Depends on: P9.3, P7.7 · Before P9.4's larger bundles · From the code review of 2026-11-29
  - Found: the Node server reads every bundle file into a buffer of its own (`web/src/lib/server/bots/bundle.ts`), which is private memory. The heads-up bundle is about 0.45 GB and the six-seat one about 0.9 GB, of which the card tables are some 0.4 GB each. During a deploy the release candidate loads the champions a second time beside the live server. D-17 measured a peak of 1.5 GB with both champions loaded, under limits of 3 GB and 4 GB; a 200 big blind tree and finer six-seat and nine-seat abstractions (P9.4) will multiply that. The review also said the two bundles' river tables are the same bytes: they are not (`river.u16` differs, since the bucket tables differ). Only the board class and permutation files match, about 14 MB, so sharing files between bundles saves little. The gain is in sharing pages between processes.
  - [ ] Measured first, on ubuntu-vm: the live web unit's memory, the candidate's during a deploy, and the restart time (P7.4's figure).
  - [ ] Bot serving reads its bundle files through read-only memory maps, so the live server and a candidate share one copy in the page cache and a restart does not read them again. It is done in the Rust core of P9.3, reached from Node as P5.8 chooses (a native addon, or a local bot service). Every file's hash is still checked against `champions.json` before a bundle is served (`loadChampion`'s check is never loosened).
  - [ ] The bots play the same, seed for seed (`pnpm bots:parity`, the long run on a real bundle).
  - [ ] Measured again: memory with live and candidate together, and the restart time. The room left for P9.4's bundles is recorded, and the web unit's limits are changed if they need to be (D-17).

- [ ] **P5.8 · Real-time search, heads-up** (moved from Phase 5B to Phase 8, then into this phase, 2026-11-28) · Depends on: P5.9, P9.1, P9.3 (serving deploy after P7.7)
  - [ ] Depth-limited subgame solving for heads-up runs within the serving budget, and its evaluation shows a significant gain over the blueprint alone.
  - [ ] The method is depth-limited solving with several continuation strategies at the leaves (Brown, Sandholm and Amos, 2018): the blueprint, and copies of it biased toward folding, calling and raising. It re-solves with safe, nested subgame solving (Brown and Sandholm, 2017), so an opponent's off-tree bet is solved at the size it was made, not mapped to a nearby size. The min-bet probe and LBR show the translation leak closed.
  - [ ] The serving budget is measured on ubuntu-vm. Every decision's search finishes within its time limit, at most two seconds at the 95th percentile, with as many tables searching at once as P7.3's load test seats. When a search runs out of time the bot plays the blueprint, and reports count how often. Its memory fits the web unit's limits, or the limits are changed and recorded (D-17).
  - [ ] The site plays what was evaluated. The search is one Rust implementation, called from Python for evaluation and from the Node server (a native addon, or a local service the web unit talks to), with the same results seed for seed in both. Otherwise, two implementations are held to each other by `pnpm bots:parity`.
  - [ ] It is promoted as heads-up Hard through the raised gate: it beats the blueprint champion head to head with a 95% interval above zero, and its LBR exploitability is lower. Its Slumbot and GTO Wizard Benchmark results (P9.2) are published.

- [ ] **P9.3b · Fast MCCFR trainer in Rust** · Depends on: P9.1, P9.3 · Split from P9.3 (D-27)
  - [ ] Builds the MCCFR trainer on `P9.3`'s Rust core, reading and writing the same trees, card tables, settings and checkpoints as Python. A run is byte for byte a function of its settings, trees and card tables, whatever the worker count or where it was stopped and resumed. On Kuhn poker it reaches the Python trainer's exploitability. On `hu-m1` it either reproduces the Python trainer's checkpoint exactly, or is a new trainer version whose 1-billion-iteration checkpoint is no worse than `hu-m1-s0-1024m` head to head and by LBR.
  - [ ] Its speed on `hu-m1` and `6max-s1` is measured on this Mac and recorded in docs/bots.md. It reaches at least ten times the Python trainer's iterations a second on the same cores.
  - [ ] Linear CFR stays the default, because it works well with sampling where CFR+ and DCFR do not. Other schemes (DCFR's discounting, predictive CFR+) are tried on small games and kept only where measured better.
  - [ ] The card tables build in Rust too, if Python's build is what limits P9.4's finer abstractions.

- [ ] **P9.4 · Finer abstractions, chosen by measurement** · Depends on: P9.3a, P9.3b, P5.8 (owner, 2026-11-29: search first)
  - [ ] Potential-aware flop and turn buckets (Ganzfried and Sandholm, 2014) are built as a candidate table set and compared with today's buckets at equal training, by LBR and head to head; the better one is kept. LBR found card abstraction the larger source of exploitability.
  - [ ] Heads-up gets a larger tree: at least P5.1's "large" candidate, with more bet and raise sizes and overbets after the flop, and a 200 big blind depth class beside 50 and 100. Deep stacks and the outside benchmarks then play a tree built for them. More than 1,000 buckets a street are measured where memory allows.
  - [ ] Six seats get a graph with at least two bet sizes on every street after the flop and a raise short of all-in (today there is one ¾-pot bet), keeping as much of the betting history as memory allows, such as who raised before the flop. Its size, memory and run time are counted before training, and either fit this Mac or are recorded as Q-17's shortfall.
  - [ ] Nine seats get a blueprint of their own (P5.6's option 2 or 3), if the Rust trainer makes one fit. It replaces option 1's early table once it wins head to head.
  - [ ] Each new blueprint is promoted through the raised gate before anything is built on it.

- [ ] **P9.5 · Real-time search at six and nine seats** · Depends on: P5.8, P9.4
  - [ ] Pluribus's approach for three to nine seats: depth-limited search from the multi-seat blueprint, with continuation strategies at the leaves. It runs from the flop on, or once few enough players are left, and keeps the same serving budget at a nine-seat table where several bots search.
  - [ ] Each format's searching bot is promoted as Hard through the gate, against its blueprint champion (five or eight copies at a table), RiverMind Easy and the calling station.

- [ ] **P9.6 · Learned values: self-play with search** · Depends on: P5.8 · A stretch step, kept only if it wins
  - [ ] A value network over public belief states replaces the continuation strategies at the depth limit, trained by self-play with search, as ReBeL (Brown et al., 2020) and Student of Games (Schmid et al., 2023) did. It trains on this Mac's GPU, or on compute Q-17 allows, reproducibly from recorded settings and seeds. Its inference runs on ubuntu-vm's CPUs within the serving budget.
  - [ ] It is kept only if it beats P5.8's search head to head, lowers LBR exploitability, and does at least as well against the outside benchmarks. Otherwise its measurements are recorded and the search stays as it was.

- [ ] **P9.7 · A model of how people play** · Depends on: P9.1 · Uses Q-18
  - [ ] Training data comes only from hand histories whose license allows it, recorded in `licenses/`, and from the site's own stored hands only if Q-18 allows it, with the terms updated first. No bundle carries a hand or anything that identifies a player.
  - [ ] A policy that predicts people's actions, by behaviour cloning, is trained with position and stack depth (and a skill measure where the data has one). Its prediction accuracy on held-out hands is published beside simple baselines: the blueprint and RiverMind Easy.

- [ ] **P9.8 · Easy and Medium as coherent players** · Depends on: P5.8, and P9.7 where it is available
  - [ ] Each level is one consistent player, never a per-hand mix of two bots, as Medium is now. With P9.7's model, a level is search regularized toward the human model (piKL: Jacob et al., 2022; Hu et al., 2022 used the regularization's weight as a skill dial), with the weight chosen per level. Without the model, the levels are a measured ladder of weaker settings of the same bot: an earlier checkpoint, a coarser abstraction, a softened strategy, shallower search, and deliberate human leaks such as calling too often and bluffing too little.
  - [ ] The levels are strictly ordered at every format. Hard beats Medium, and Medium beats Easy, head to head with 95% intervals above zero, and each level does better than the one below it against the calling station and random.
  - [ ] Tests over many hands check that no level folds when it could check, or folds the best possible hand on the river.
  - [ ] Each level is calibrated against people with server-side aggregate counts only (Q-6). Over at least 10,000 hands at each level, people as a whole win against Easy, are near break-even against Medium and lose to Hard. The numbers are published, and the dials are adjusted until they hold.
  - [ ] A playtest, as at P7.1a, finds that Easy and Medium play like people of their level, not like a broken machine, and the findings are recorded.
  - [ ] The bots page and the app describe each level and link its evaluations (D-7, `content.ts`).

- [ ] **P9.9 · A Hard that adapts, safely** · Depends on: P9.5 · Optional
  - [ ] During a session, Hard models the people at its table and shifts toward exploiting them only within a safe-exploitation bound (Ganzfried and Sandholm, 2015). Against an opponent who plays the equilibrium it gives up no more than a stated amount, measured against an adaptive exploiter as well as the fixed bots.
  - [ ] It is kept only if it wins measurably more than the static Hard from RiverMind Easy, the calling station and P9.7's human model, and the bots page says it adapts.

- [ ] **P9.10 · Publish the research** · Depends on: P5.8 · **Owner gate:** each publication
  - [ ] A write-up of the methods and every measured result (LBR, the outside benchmarks, and what each step gained or failed to gain), reproducible from the repository and the recorded evaluations.

---

## Handoff log

Newest first. Keep three entries (3–5 short bullets each) and move older ones to [docs/build-history.md](docs/build-history.md), at its marker line.

**2026-11-30 · The hand review's board fits at every pixel density (owner's request); P6A.19 added for the phone table's own board.**
- **Found:** a card's unit snaps to whole device pixels, so at 1.5 device pixels per CSS pixel (Windows at 150%) a card is 94.7px wide, not 71px. The review's five places were then 377px in the table's 332px side column (272px on a laptop) and the page scrolled sideways by 15 to 80px; on “Your hands” a phone-width window scrolled by 73 to 110px at 1.5 and a 412px phone at 2.625 (a Pixel) by 6px.
- **Fix:** `HandReplay.svelte`'s board is a size container and its cards overlap by `--lap`: the 24px (14px on “Your hands”) they had, or more where five would not fit (`100cqw`). Nothing changes at 1, 2 and 3 device pixels. web/AGENTS.md's art rules say why a card is wider between them.
- **Verified:** measured at eight window sizes and seven densities, no replay board is wider than its panel; a new `replay.e2e.ts` test at 1.5 passes in all six projects; `pnpm visual` twice before and once after (from scratch copies of `e2f02f6`): every replay scene identical in three browsers, and the six Chromium captures that differ are run-to-run noise (two more captures of the fixed build differ from each other the same way). Check, lint, Vitest 1,394 with the database, Playwright Chromium desktop and phone 109 passed / 9 skipped with the journey.
- **Not fixed, now `P6A.19`:** on a phone-width window the table's own board is wider than the window at 1.5 (449px in 390px) and by 3px at 2.625 in 375px. The new test leaves the phone table out for that reason.
- **Changes what is deployed:** yes, the pages' stylesheet and the replay. **Deployed** by this session (the owner's own) as `20261201T001552Z-6042193d31d8`: the host's suites ran (pytest 369, Vitest 1,393), `/healthz` reports `6042193`, `pnpm e2e:live` 25 passed / 3 skipped, and on the live site the review at 1.5 device pixels is no wider than the window at 1280 and 1024px. **Next:** `P6A.19` if the owner wants it before 1.0.

**2026-11-30 · P6A.13: the first split `ios-ui` run's two failures fixed in the tests; P7.7's light fold-ins (web app manifest, two `counts` lines).**
- **`ios-ui` run 46527423658** (from its result bundle and recordings): `TablePlayUITests` tapped “Your hands” while it rested at 862–915 pt of an 874-pt screen; XCUITest calls a sliver hittable and tapped the home-indicator strip, so the list never opened. `SettingsUITests` waited 10 s for the voice page (in WebKit's process) to answer a push-to-talk flip on the starved runner. Both pass unchanged on this Mac: not app bugs.
- **Fix:** `XCUIApplication.reveal` in `UITestSupport.swift` scrolls until an element stands whole between the navigation bar and the strip (a slow drag when near); TablePlay's `scrollTo`, LobbyPlay's `reveal` and Settings use it, and voice flips wait 30 s and tap once more (the same value). Settings, TablePlay and LobbyPlay 10 of 10 twice on an iOS 27.2 Simulator; `ios/test.sh package` 157 (DB).
- **P7.7 fold-ins:** `manifest.webmanifest` (existing icons, no service worker) linked in `app.html`; `counts` prints guests who played a hand and those who played on two days or more (from `hand_players`, numbers only, Q-6). Vitest 1,394 (DB), Chromium desktop and phone 107 passed / 9 skipped; `build/moderation.js counts` checked on a local server. CONTRIBUTING.md and `docs/design.md` say so.
- **Changes what is deployed:** yes (`web/`: the manifest, `app.html`, `counts`); no champion change. **App:** UI tests only, no app change; nothing for TestFlight. **Next:** the next three `ios-ui` runs, `P7.3`, `P6A.12`.

**2026-11-30 · README rewritten with screenshots, after c-from-the-ground-up's (owner's request).**
- **README.md:** a centred header (the icon, one line of what it is, the link to play, a table mid-hand), the site's features beside four screenshots, the iPhone app, the bots with the champions' gate results and reports, then the reference sections as before. The status, the roadmap table and “How it works” now match **Now** (Phase 6 closed; 5D, 6A and 7 open; Phase 9 a parallel track). The origins and license section is word for word.
- **`docs/screenshots/`:** five captures of the built site from the seeded visual server (`web/e2e/visual/server.ts`) in Chromium at 1.5 device pixels (the table at 1440 × 900, the rest at 1280 × 1050), and half-size copies of `ios/AppStore/screenshots/en-US`. AGENTS.md's layout names the folder and how to remake it. The champions' numbers in the README are dated 2026-11-30: update them when `blueprint promote` changes `docs/models.md`.
- **Seen while capturing, not fixed:** at 1280 × 800 the hand review open at the table makes the page 15px wider than the window (the review's empty board slots reach past its panel).
- **Changes what is deployed:** no. Links and images checked against the tree, and the page rendered through GitHub's Markdown API. No suite run: prose and images only (the PNGs under `docs/` call for CI's `test` and `web` jobs once).
