# Developing RiverMind Poker

The site runs on SvelteKit on Node (`adapter-node`) with Tailwind CSS 4 and Drizzle ORM on PostgreSQL 18, behind Caddy. Offline work (card tables, training, search, evaluation) is Rust, in `crates/` (D-32). Since the P4B.7 cutover the live table server is the TypeScript one in the Node server. The Python table server (`serve-nl`), SQLAlchemy and Alembic were retired at P4B.8; its table model, which the TypeScript table was ported from and checked against, was retired at P7.6a, and its engine, bots, card tables, training and evaluation were ported to Rust and deleted at P9.3c (D-32), so no Python is left to install. The host's web platform contract (`docs/web-platform.md` in ubuntu-vm-backup) sets the toolchain: exact versions everywhere, pnpm and Node 26, and fix-forward deploys.

Run commands from the repository root unless a step changes directory. The toolchains are Node and pnpm for `web/` (below), Rust for `crates/` (`crates/rust-toolchain.toml`), and Xcode for `ios/`.

## No-limit engine

The engine for the main game, 52-card no-limit hold’em at 2 to 9 seats implementing [the rules specification](docs/rules.md), exists twice: in Rust (`crates/rivermind-core`: `state`, `pots`, `seating`, `history`, `view`), the reference since P9.3c, and in TypeScript (`web/src/lib/server/engine`), which the live tables run. Both are pure. States are immutable, nothing global changes, and randomness comes only from the caller. `start_hand` posts antes and blinds and deals from a given deck. `legal_actions` gives fold, check or call, and the bet or raise range as street totals. `apply` returns the next state, or refuses an illegal action. A finished state’s `result` holds the returned uncalled bet, the pots with their winners and shares, and who showed or mucked. `seating` moves the button between hands, and `history` writes versioned JSON (`"format": 1`) for states and replayable hand records, plus plain-text histories for one viewer. Bots decide from `seat_view`, which holds only that seat’s cards and public information. Python's engine, the first, was the reference until P9.3c.

The rule hands are written by hand in [`crates/rivermind-core/rule-hands.toml`](crates/rivermind-core/rule-hands.toml): more than 30 hands from the rules' worked examples, each with its stacks, button, cards and an action script such as `"S5:r300 S0:c S1:f"`, and the final stacks (and usually the pots, the uncalled bet and who showed) worked out by hand from the rules, never copied from engine output. To add a rule test, add a hand there and rewrite `rules.json`, which both engines' tests read (`cargo test` fails while it is stale). From `crates/`:

```sh
cargo run --release --bin engine-reference -- rules                  # rule-hands.toml to web/src/lib/server/engine/rules.json
cargo test --test engine                                             # the rule hands, payouts and an invariant fuzz
target/release/engine-reference fuzz --hands 100000                  # long self-play fuzz, all seat counts
target/release/engine-reference bench                                # random self-play speed for 2, 6 and 9 seats
```

### The TypeScript engine

`web/src/lib/server/engine` is the engine in TypeScript (P4B.4, D-14), ported from Python's, for the Node server: `startHand`, `legalActions`, `apply`, `seatView`, pots, seating and the `history` documents, with the same immutable states and caller-supplied randomness (`Random`; live tables use `cryptoRandom`, D-8). The browser-safe cards and evaluator are in `web/src/lib/engine`. The Rust core's engine is the reference since P9.3c (D-32): a rule change lands in both engines in the same commit. Documents from either are byte-identical, because `dumps` writes what Python's `json.dumps(..., separators=(",", ":"), sort_keys=True)` writes.

`crates/target/release/engine-reference` writes the reference outputs, the bytes Python's deleted `rivermind.engine.differential` wrote. `pnpm engine:parity` (from `web/`, also run in CI's `web` job) builds it with cargo (or runs the binary `RIVERMIND_ENGINE_REFERENCE` names) and replays 5,000 of its fuzzed hands, 625 at each of 2 to 9 seats, and checks the hand record, the final state and a digest of every intermediate state, legal-action set and text history byte for byte; it also compares evaluator digests on seeded samples. The Vitest suite runs every rule hand of `rule-hands.toml`, through `web/src/lib/server/engine/rules.json`:

```sh
cd web && pnpm engine:parity -- --hands 100000 --evaluator-hands 10000000 --all-five   # the long run
cd web && pnpm engine:bench                                                            # the TypeScript engine's speed, as engine-reference bench
```

### The Rust core (P9.3)

`crates/rivermind-core` is the Phase 9 core in Rust: the engine (cards, the evaluator, pots, seating, the state machine and the `history` documents and text), a reader for serving bundles that maps their files read-only and looks up card buckets and served probabilities, and the heads-up `BlueprintPolicy` with the `hu-m1` and `6max-s1` abstractions and CPython's generator (P5.8), `search`, which re-solves each heads-up river decision from the blueprint's ranges, and `turn`, which solves each heads-up turn decision to a depth limit with the blueprint's continuations at its leaves (P5.8). The live site maps serving bundles through `crates/rivermind-node` (`pnpm native`, P9.3a); P5.8's search, P9.3b's trainer and P9.3c's tree compiler (`tree`, `game`, `blueprint tree`) build on it. Since P9.3c its engine is the reference (`fuzz`, `parity`, `engine-reference`), and a rule change lands in it and the TypeScript engine in the same commit; the hand-worked rule hands are its `rule-hands.toml` (`rules`, `engine-reference rules`).

`engine-reference hands` and `evaluator` write the engine's differential reference (P9.3c: on 2026-12-01 its 800,000 hands, the evaluator samples and all five-card hands were Python's bytes before Python's writer was deleted), and `engine-reference fuzz` plays random hands with every invariant checked; `bundle-parity` compares every pair's bucket on seeded boards and seeded strategy lookups in each tree with the reports Python's reader wrote before it was deleted (P9.3c), recorded in `rivermind-core/src/bundle-digests.json` for every kept heads-up and six-seat champion and the synthetic bundles at seed 0. `bots-reference` writes the bots' differential hands, Python's bytes before Python's bots were deleted (P9.3c; `cargo test` pins them), which `pnpm bots:parity` holds the TypeScript bots to. `search-match` plays the searching bot against its blueprint in Python's duplicate format, on Python's decks and seat seeds, and reports the plain result and a paired one against a blueprint control played on the same draws ([docs/bots.md](docs/bots.md#river-search-p58)). `cargo test` runs the rule hands of `rules.json`, an invariant fuzz and the solver's checks; the turn search's tests need a heads-up bundle named by `RIVERMIND_TEST_BUNDLE` and check nothing without one. CI's `rust` job runs all of them on synthetic bundles. From `crates/`:

```sh
cargo test
cargo build --release
target/release/engine-reference fuzz --hands 100000                                    # the long fuzz
target/release/engine-reference hands --hands 625 | head -1                             # the reference pnpm engine:parity replays
target/release/bundle-parity ../artifacts/models/hu-m1-s0-1024m/bundle                 # a recorded bundle: a kept heads-up or six-seat champion
target/release/bots-reference policies --hands 300 | head -1                           # the bots' differential hands: the simple bots, RiverMind Easy among them (P9.3c)
target/release/bots-reference multiway ../artifacts/models/6max-s1-s0-3600m/bundle --decisions 20000 | head -1   # the six-seat policy
(cd .. && crates/target/release/bots-reference nine artifacts/models/9max-o1-e50-s0/bundle | head -1)   # the nine-seat model, from the root, where it names its six-seat bundle
target/release/bots-reference medium ../artifacts/models/hu-m1-s0-1024m/bundle | head -1   # RiverMind Medium (also a six-seat bundle or a nine-seat model)
target/release/bots-reference synthetic /tmp/hu                                         # a synthetic bundle (--abstraction 6max-s1 --depths 50 for six seats; synthetic-nine on one)
RIVERMIND_TEST_SIX_BUNDLE=../artifacts/models/6max-s1-s0-3600m/bundle cargo test --release --lib nine   # the nine-seat trainer's checks
nice -n 19 target/release/search-match ../artifacts/models/hu-m1-s0-1024m/bundle --deals 20000 --out report.json   # search against the blueprint
nice -n 19 target/release/search-match ../artifacts/models/hu-m1-s0-1024m/bundle --turn --deals 20000 --out report.json   # the turn searched too
cargo test --release time_a_solve -- --ignored --nocapture                              # one river solve's speed and convergence
RIVERMIND_TEST_BUNDLE=../artifacts/models/hu-m1-s0-1024m/bundle cargo test --release --lib turn -- --include-ignored --nocapture   # the turn search's checks, speed and convergence
target/release/chunk-parity ../artifacts/tables/hu-m1 --first 1000000 --regrets ../artifacts/models/hu-m1-s0-1024m/checkpoint/regrets.npy   # MCCFR chunks against Python's recorded ones
target/release/tables synthetic /tmp/synthetic --seed 0                                 # the synthetic table set Python's runs were recorded on
target/release/train-parity /tmp/synthetic --workers 8                                   # Python's recorded runs, checkpoint for checkpoint, straight and resumed (--abstraction 6max-s1 too)
```

**Outside benchmarks (P9.2).** `crates/rivermind-benchmark` plays a heads-up serving bundle against [Slumbot](https://slumbot.com)'s API and the [GTO Wizard Benchmark](https://researcher.gtowizard.com/docs), both 200 big blinds deep. At each of its decisions it rebuilds the hand the service describes in the Rust engine and lets the policy decide from the engine's seat view (`--search`, `--turn` for search). A run directory under `artifacts/benchmarks/` keeps `run.json` and one line per finished hand in `hands.jsonl`, so a run stopped for any reason resumes where it was (GTO Wizard's unfinished hand first), and `summary` writes `summary.json`: the result, by position, Slumbot's result less its baseline and GTO Wizard's AIVAT, each with a 95% interval. Slumbot needs no account and is played on one thread without logging in; GTO Wizard reads `GTOWIZARD_API_KEY` from `~/.config/rivermind-poker/gtowizard.env` and allows 20 hands at once (`--threads 4` is plenty) and 100,000 a month. Playing GTO Wizard puts the hands on its public leaderboard, which the owner approved when applying for the key; its data is for evaluation only. From `crates/`:

```sh
target/release/benchmark slumbot ../artifacts/models/hu-m1-s0-1024m/bundle --run ../artifacts/benchmarks/slumbot-hu-m1-s0-1024m --hands 20000
target/release/benchmark gtowizard ../artifacts/models/hu-m1-s0-1024m/bundle --run ../artifacts/benchmarks/gtowizard-hu-m1-s0-1024m --hands 3000 --threads 4
target/release/benchmark summary ../artifacts/benchmarks/slumbot-hu-m1-s0-1024m
```

**The Rust trainer (P9.3b).** `mccfr-train` trains a heads-up or six-seat blueprint (`--abstraction hu-m1` or `6max-s1`) and computes the run Python's retired `blueprint train` computed, byte for byte, much faster on the same cores ([docs/bots.md](docs/bots.md#the-trainer-in-rust-p93b-first-part)). It compiles the trees itself, in Rust (P9.3c), with the same hashes; its checkpoints are Python's format, so it resumes the runs Python trained, and `blueprint evaluate`, `info` and `strategy` read them. Python's trainer was deleted at P9.3c; `chunk-parity` and `train-parity` hold this one to what it recorded (`trainer-digests.json`). Ctrl-C or SIGTERM stops at the end of a batch with a checkpoint. `crates/target/release/blueprint export CHECKPOINT --out DIR` exports either trainer's checkpoint as a serving bundle with the same files Python's retired export wrote (P9.3c). Run it at `nice -n 19` like any training:

```sh
cd crates && nice -n 19 target/release/mccfr-train ../artifacts/blueprints/<run> --tables ../artifacts/tables/hu-m1 --until 1024000000
# add --resume to continue a run; --workers, --checkpoint-every and every Settings field (--chunk-size, --prune-after, …) as flags
```

### The TypeScript bots

`web/src/lib/server/bots` ports `rivermind/bots` (P4B.6): the simple bots, the hu-m1 abstraction and `BlueprintPolicy`, reading a serving bundle exported by `crates/target/release/blueprint export`. Bots draw from `PythonRandom`, CPython's Mersenne Twister in TypeScript. As with the engine, the Rust core (`crates/rivermind-core`, `bots-reference`) is the reference since P9.3c, and a change to a bot lands in both languages in the same commit. `pnpm bots:parity` (also in CI) plays the same deals with the same seeds in both and compares hand records, the blueprint's probabilities and statistics, and card buckets; [docs/bots.md](docs/bots.md#serving-p4b6) has the long run against a real bundle and `pnpm bots:bench`. Since P5.7 the same check plays a six-seat bundle too: `multiway.ts` ports `MultiwayBlueprintPolicy`, `loadBundle` reads the format 2 bundle a multiway graph is stored in, and `compileGraph` builds the `6max-s1` graphs from the TypeScript engine to Python's SHA-256s ([docs/bots.md](docs/bots.md#serving-bundles-for-a-graph)).

## PostgreSQL

Players, wallets, tables and hand histories live in PostgreSQL (D-4), through Drizzle ORM on node-postgres in the Node server. The site runs on the host's PostgreSQL 18 cluster and CI uses `postgres:18`; locally any PostgreSQL 16 or later works. With Homebrew, install and start a server, then create a development database and a separate test database.

```sh
brew install postgresql@18 && brew services start postgresql@18
createdb rivermind
createdb rivermind_test
(cd web && DATABASE_URL=postgresql://localhost/rivermind pnpm db:migrate)
```

SQLAlchemy and Alembic built the schema until P4B.8; Alembic's last revision was `0006`, which Drizzle's `0000_baseline` reproduces ([docs/build-history.md](docs/build-history.md)).

### Drizzle (P4B.3)

[`web/src/lib/server/db/schema.ts`](web/src/lib/server/db/schema.ts) declares every table, constraint and index, and [`web/drizzle/`](web/drizzle/) holds the SQL migrations, starting with `0000_baseline`, which builds exactly the schema of Alembic's last revision `0006`. Since P4B.8 they are the only source of the schema. Every migration must leave the release still serving working, because a deploy migrates before it switches and never goes back: add tables, nullable or defaulted columns and indexes, and remove or rename only in a later release. Tables are not schema-qualified: they follow `search_path`, which is `app` on ubuntu-vm and `public` locally.

`pnpm db:migrate` (from `web/`) applies pending migrations to `DATABASE_URL`, after `SET ROLE` to `DB_OWNER_ROLE` (or the older `RIVERMIND_MIGRATION_ROLE`) when that is set; `pnpm build` bundles the same program as `build/migrate.js`, which a release runs with plain Node. A database that Alembic has already migrated to `0006`, such as the live one, is adopted: the baseline is recorded as applied in `drizzle.__drizzle_migrations` and nothing else changes. To change the schema, edit `schema.ts`, generate a migration and review it. `drizzle-kit` writes `"public".` before referenced tables, so delete that qualifier; a Vitest test fails while it is there.

```sh
cd web
pnpm db:generate --name describe_the_change
DATABASE_URL=postgresql://localhost/rivermind pnpm db:migrate
```

The Vitest database tests (`*.db.spec.ts`) use `RIVERMIND_TEST_DATABASE_URL`, refuse a database whose name lacks `test`, and are skipped locally without it but fail in CI, where the `web` job has its own PostgreSQL 18 service. They drop the `public` and `drizzle` schemas. Since P6A.15 they run four files at a time, each worker on a database of its own: a run makes `<name>_r<pid>_template` from the variable's database, migrates it once, clones `<name>_r<pid>_w<n>` from it for each worker (`vitest-global.ts`, `vitest-worker.ts` in `web/src/lib/server/db/`), and drops them all at the end, along with any left by a run whose process has gone. So the role needs `CREATEDB` (on ubuntu-vm `deploy/setup-database.sh` grants it and lets the test role into those clones); a role without it fails the run saying so. The variable's own database is only made from, and other programs that read the variable (the journey tests, `ios/test.sh`'s restart check, `scripts/stats-measure.ts`) still use it directly. Set the variable for the full run before committing.

```sh
cd web && RIVERMIND_TEST_DATABASE_URL=postgresql://localhost/rivermind_test pnpm test
```

## Train and evaluate the bots

`crates/target/release/tables` builds the card tables (Rust since P9.3c), `crates/target/release/mccfr-train` trains them and `crates/target/release/blueprint` reads, evaluates, promotes and exports them (all Rust since P9.3c; the deploy's champion check is Node's); [docs/bots.md](docs/bots.md) has the design and every command, and AGENTS.md's command table the common ones. The short-deck prototype these sections once described (`poker_ai`, its clustering, trainer, benchmark, terminal client and FastAPI server) was removed at P7.6 and is in Git history before that commit.

## No-limit table server

The Node server in [`web/`](web/) runs the site's tables: no-limit hold'em at 2 to 9 seats on the [TypeScript engine](#the-typescript-engine) and [bots](#the-typescript-bots). It took over from the Phase 3 Python server, `serve-nl`, at the P4B.7 cutover and keeps its protocol, cookie format, wallets, safety rules and hand histories, so guests, chips and open tables carried across; `serve-nl` itself was removed at P4B.8 and is in Git history before `1154b38`. The two subsections below say which module does what and how the port was checked. This section says what the server does.

**Protocol.** Protocol v2 is defined once, in [`web/src/lib/protocol-v2.ts`](web/src/lib/protocol-v2.ts), and every request body and socket message is checked against it at run time ([`protocol.ts`](web/src/lib/server/api/protocol.ts)). After every change, each follower of a table gets a `table` message with their own view and the new public events, numbered by `seq` without gaps. An `act` carries the `seq` of the view it answers, so an action meant for an earlier turn is refused as `stale`.

**Guests and sessions** (P4.1, [`auth.ts`](web/src/lib/server/api/auth.ts), [`players.ts`](web/src/lib/server/api/players.ts)). Players are anonymous. `POST /api/session` makes a player with a random handle, such as `Quiet Heron 42`, on a browser's first visit, or returns the player it already is, and sets the `rm_session` cookie: the player id and issue time signed with HMAC-SHA256, `HttpOnly`, `SameSite=Lax`, valid for 180 days and renewed on a visit after a day. It is `Secure` except over plain HTTP to a loopback host, where browsers would drop it. The cookie authenticates `POST /api/tables`, which creates a table with bots and seats the player, and the WebSocket at `/ws`, which opens with `hello` and can follow up to eight tables. Unsafe HTTP requests and WebSocket handshakes whose `Origin` is another host are refused with 403, except loopback pages calling a loopback server (the Vite proxy) and the origins in `RIVERMIND_ALLOWED_ORIGINS`. Players are stored in the `players` table with a database, or in memory without one. A Phase 3 bearer token sent once as `legacy_token` moves that player onto a cookie with their old guest handle. Sessions are signed with the secret in `RIVERMIND_SECRET` or the file named by `RIVERMIND_SECRET_FILE` (created with mode 600 if missing), so they survive restarts.

**Wallets** (P4.2, [`wallet.ts`](web/src/lib/server/api/wallet.ts); play money only, D-1). The first visit grants 20,000 play chips, and a visit with less than 10,000 tops the balance back up to 10,000 at most once a day. The balance changes only together with a row in `ledger_entries` (grant, top-up, buy-in, rebuy, cash-out or refund), in one statement that refuses to go below zero, so the entries always add up to the balance. Buy-ins and rebuys are paid when asked for and refunded if the table refuses them. Chips come back when the player leaves, when a waiting rebuy no longer fits the buy-in range, and when an idle table closes with them seated; with a database these credits are written in the same transaction as the table save, so a crash cannot pay them twice or lose them. A crash between a buy-in and the table's next save can still lose that buy-in. `GET /api/wallet` returns the balance, the play-money notice, the newest entries, the bankroll and the reload offers. Practice tables (P6.0b) never touch the wallet.

**Reloads and the bankroll** (P11.2, [`wallet.ts`](web/src/lib/server/api/wallet.ts); play money only, D-1). `POST /api/wallet/reload` with `{"kind": "daily"}` pays the daily bonus, 2,000 chips once every 24 hours (`reload_daily`), and with `{"kind": "bust"}` a bust reload back to 20,000 when the wallet and the player's chips at wallet tables (stacks, chips in a hand under way and waiting rebuys: `Tables.chipsInPlay`) together are below 2,000, the smallest buy-in, at most three times in 24 hours (`reload_bust`); a refusal is a 409 that says why. Each is a ledger entry of its own kind, written under the player row's lock and dated by the server's clock that judged its cooldown. `players.reload_count` and `players.reloaded` count every free chip since the starting grant (visit top-ups and both reloads, kept by `applyEntry`; migration `0005_reloads` backfilled the top-ups), so the bankroll's `net`, `balance + chips_in_play - 20,000 - reloaded`, is what play won or lost, apart from free chips (P11.3's leaderboards rank by it). The wallet answers with `bankroll` and `reloads` (optional in the protocol, so an app reads an older server); the lobby offers the buttons (`NlReloads.svelte`, `LobbyView.swift`) and the profile shows the bankroll, in the words of `reload.ts` and its port `ReloadWords.swift`.

**Sit & Go tournaments** (P11.6, [`tournament.ts`](web/src/lib/server/table/tournament.ts); play money only, D-1). A tournament is a table in tournament mode (`Table.tournament`: everyone with chips is dealt in, a player sitting out has their turns folded at once, no rebuys, a player out of chips is eliminated when the hand ends) and a state the runner keeps with the table's lobby settings (`lobby.tournament`), so every save carries it and a restart restores it with the table. `POST /api/tournaments` makes one (2 to 9 seats, a buy-in of 0, 1,000, 5,000 or 10,000 play chips, 3- or 5-minute levels, the bot kind that fills empty seats at an early start, private or not) and seats its host; `POST /api/tournaments/{id}/register` seats someone else (a private one's invite, or any client's ordinary `/seat` request at a tournament, registers too), `/unregister` gives the seat and the entry back before the start, and `/start` lets the host start early. It starts by itself when every seat is taken. The blinds follow `LEVELS` from the start, applied between hands; places fall from the bottom as players go out (those out in one hand by the chips they started it with), and once one player has chips, or no person has, the rest are placed by chips and the pool (the buy-in times the entrants, bots' entries the house's) is paid by `payoutsFor` (a bot's place pays nothing). The entry is a `tourney_entry` ledger entry; prizes (`tourney_prize`) and entries given back (`tourney_refund`, when a tournament is cut short) are paid by the table's saver in the same transaction as the save that set them, with each person's finish in `tournament_results` (migration `0008_tournaments`). Tournament tables are stored as `practice` rows, so their hands stay out of the cash leaderboards and stats. `GET /api/tournaments` lists them for the lobby (`NlTournaments.svelte`, the app's `TournamentsView`), `GET /api/tournaments/history` is a player's record, and `GET /api/tournaments/leaderboard` the board (`TournamentBoard.svelte` on `/leaderboard`); at the table the view's `tournament` drives the bar's button and its panel (`TournamentPanel.svelte`, `TournamentSheet`), in the words of `nl/tournament.ts` and its port `TournamentWords.swift`.

**Durable tables** ([`store.ts`](web/src/lib/server/table/store.ts), [`snapshot.ts`](web/src/lib/server/table/snapshot.ts)). With `DATABASE_URL` set to a migrated database, each table is saved as a versioned JSON snapshot in `poker_tables.state` after every change and before any socket hears of it, with its seats mirrored and each finished hand's replayable history in `hand_histories`. Open tables are restored at start-up with their people marked disconnected until they rejoin, so a crash, a restart or a deploy mid-hand only shows a reconnect. If a save fails the table plays on from memory and the next save catches up. Without a database, tables live only in memory.

**Safety and abuse controls** (P4.5, [`safety.ts`](web/src/lib/server/api/safety.ts)). The app rate-limits unsafe HTTP requests per player (or per address without a session, 429 with `Retry-After`), new players per address and messages per socket (a `rate_limited` error, then a closed socket); Caddy limits the same endpoints per address in front of it. Behind Caddy the client's address is read from `X-Forwarded-For`, trusted only from a loopback peer. Tests that send requests faster than people give the site `limits: UNLIMITED`. There is no free-text chat (Q-4): seated people send preset `react` messages, which every follower receives as a `reaction` unless they muted or blocked the sender. `POST /api/reports` reports the person in a seat (once a day per reporter, person and reason) and `PUT /api/relations` mutes or blocks them; people are named to each other by a public `ref` (a hash of the player id), never the id. Blocked players are kept apart by quick seat and their tables are tagged in the lobby. When two people sit at one table from the same address, a `same_address` signal is stored with a keyed hash of the address, never the address. Every handle the server makes passes a blocked-word filter. Reports and signals are rows in `player_reports` and `safety_signals`, and a moderator reads them with [`scripts/moderation.ts`](web/scripts/moderation.ts) (P4B.8a, [`moderation.ts`](web/src/lib/server/api/moderation.ts)), which replaced `rivermind-poker moderation`:

```sh
cd web
DATABASE_URL=postgresql://localhost/rivermind pnpm moderation reports             # newest first; --limit N
DATABASE_URL=postgresql://localhost/rivermind pnpm moderation signals --limit 20
DATABASE_URL=postgresql://localhost/rivermind pnpm moderation rename p_0123abcd   # a new random handle
DATABASE_URL=postgresql://localhost/rivermind pnpm moderation suspensions          # who may not speak in voice
DATABASE_URL=postgresql://localhost/rivermind pnpm moderation lift p_0123abcd     # let them speak again
```

A report line gives the time, the reason, the reported player's handle as it was then and their id, the reporter, and the table and hand when there were any. `rename` prints the old and the new handle; tables the player sits at show the new one after they sit down again. Voice reports (P4C.8) from three people at three tables on three addresses within a day suspend that guest's speaking in voice for a day (`voice_suspensions`, [docs/voice.md](docs/voice.md#voice-reports-and-suspended-speaking)); `suspensions` lists who may not speak now and until when, and `lift` ends one, which takes effect when the guest next joins voice. `pnpm build` bundles the script as `build/moderation.js`, so a release runs it with no `node_modules`. On ubuntu-vm, as root:

```sh
set -a; . /etc/web-apps/rivermind_poker/web.env; set +a
/opt/node-26/bin/node /srv/rivermindpoker.com/current/build/moderation.js reports
```

**The owner's tables** (P6A.18). Two more commands work on the tables the live server holds in memory, so they need no database: `tables` lists the open tables, least recently used first, each with its kind, seats, hand, when a person last used it, how many people follow it and when someone last asked for its voice, then each seat's person (with chips, connected or away, sitting out) or bot; `close TABLE_ID` closes one as every close does: each person gets their stack and what they had put into a hand under way back in their wallet (a practice table's chips never came from one), everyone following it is told “The owner closed this table.” and goes to the lobby, its voice room ends, and nothing restores it; its stored hands stay. They reach the server on a Unix socket (`RIVERMIND_ADMIN_SOCKET`, `/run/rivermind-poker-web/admin.sock` from the unit's `RuntimeDirectory`, mode 0600), which only root and the server's own user can open and nothing on the network can reach, so it needs no secret ([`server/admin.ts`](web/server/admin.ts)). On ubuntu-vm, as root:

```sh
/opt/node-26/bin/node /srv/rivermindpoker.com/current/build/moderation.js tables
/opt/node-26/bin/node /srv/rivermindpoker.com/current/build/moderation.js close TABLE_ID
```

A table's id is 12 base64url characters and may start with “-”; `close` takes such an id as it is, or after `--` (`close -- -xqX32FODPWc`).

**The owner's counts** (P7.1, [`counts.ts`](web/src/lib/server/api/counts.ts)). `counts` speaks to the same socket and prints what the live server and the voice service have seen, as numbers and never as who: when the server started; the open tables by kind, how many have a hand under way, the people seated (and connected), the bots and the sockets following a table; from the database, the guests (in all, new and seen in the last 24 hours, deleted ones left out), the stored hands (in all and in the last 24 hours), and the guests dealt into at least one stored hand and, of them, those dealt in on two or more days (UTC), whether people play and come back (P7.7); the errors the server has logged since it started; and the voice service's tally, which the web server reads from its loopback port (`GET /counts` on `RIVERMIND_VOICE_URL`, which Caddy never routes to): rooms open and people in voice, rooms opened and joins since it started, hellos refused by reason, sockets dropped, failed requests, media paths lost, ICE restarts, DTLS failures and media worker deaths. Nothing records who spoke or for how long, and nothing leaves the host (Q-6). Uptime of the site, its `/healthz` with the database, and both units are watched by the owner's status service, status.dunamismax.com, every five minutes.

```sh
/opt/node-26/bin/node /srv/rivermindpoker.com/current/build/moderation.js counts
```

A table no person has used for six hours closes by itself (`TABLE_IDLE_SECONDS`), and a practice table after an hour: nobody following it (seated and connected, or watching), and no person's request at it, asking for its voice included. Bots' play never counts. A sweep looks every minute of the table clock, and the time of the last use is saved with the table (`human_at` in its lobby settings), so the six hours run on across a restart. A person who walked away from a table of bots gets their chips back when it closes.

**Hand histories and replay** (P4.6 and P6.1, [`hands.ts`](web/src/lib/server/api/hands.ts), [`views.ts`](web/src/lib/server/api/views.ts)). When a hand ends the table records who was dealt into each seat; with a database the store writes them to `hand_players` (with each seat's net) beside the hand's history, and without one the server keeps the newest 5,000 hands in memory. `GET /api/hands` lists the hands the player was dealt into, newest first (`limit` up to 50, `before` a hand id for the next page), and `GET /api/hands/{hand_id}` returns one with the player's own cards, the board, the blinds, every action, the pots with who could win and who did, the hands shown at showdown and a readable history with names; folded and mucked hands are never included, and other players get 404. That answer is all a replay needs, so the replay is built in the browser: [`replay.ts`](web/src/lib/nl/replay.ts) turns it into steps (the blinds, each action, each street, hands turned over when the betting ended all-in, the showdown and the result) with the board, the pot, each seat's cards and bets as of each step and a sentence on why each pot went where it did, and [`HandReplay.svelte`](web/src/lib/nl/HandReplay.svelte) steps through them with First, Back, Next and Last or the arrow keys. It can show only the cards the answer holds, and shows another player's from the step at which they were turned over. `/hands` opens any of the player's hands in it. At the table, “Review hand” beside a settled result and “Review last hand” in the hand log open one without leaving the seat: the replay takes the hand log's place beside the table, or sits above the table on an upright screen, so the action panel and the clocks stay where they are and the next hand can be played with the review open. The table has no hand id in its view, so it finds the hand in `GET /api/hands` by table and hand number (`findHand`); the hand is stored before its result is published. `/fairness` explains dealing and the table rules, and names the generator live tables deal from: `crypto.randomInt` (D-8).

**Stats** (P6.2, [`stats.ts`](web/src/lib/server/api/stats.ts)). `GET /api/stats` answers the guest's hands played, net chips, VPIP, PFR and big blinds won per 100 hands from their newest 10,000 hands at wallet tables, and how many practice hands there are (up to as many); practice hands never count and never push a wallet hand out of the 10,000. A call, bet or raise before the flop counts for VPIP, a bet or raise for PFR, and each hand's win counts at its own big blind. A stored record holds the actions without their seats, so since P6A.4 the table store works out each seat's big blind, VPIP and PFR when it stores the hand (`seatStats`) and keeps them on the seat's `hand_players` row, and the stats are one SQL aggregate over those columns (`DatabaseHands.stats`): 4.6 ms for a guest with 10,000 hands, where replaying them took 279 ms (`node scripts/stats-measure.ts`, which empties the test database, prints both and the query's plan). Rows stored before the columns are filled by replaying their hands once (`fillSeatStats`): `build/migrate.js` does it after migrating, and the server once more as it starts, for hands the release before stored in between. A server without a database still replays (`playerStats`), and `stats.db.spec.ts` holds the two to the same figures. The stats, the hand list and a hand are limited to 60 reads at once and one a second per guest (`readRate`), and to 300 a minute per address in Caddy's `reads` zone. `/hands` shows them above the list, in the words of [`nl/stats.ts`](web/src/lib/nl/stats.ts), kept apart from the page for the app: from build 2 the app's “Your hands” shows the same figures (`StatsSection` in `HandsView.swift`), in those words ported as `StatsWords.swift`, which `display.json`'s `stats` holds to them.

**The client** is the SvelteKit app's main page ([`web/src/lib/nl/`](web/src/lib/nl/)): a lobby to pick 2 to 9 seats, the bots, the blinds and a buy-in, and a table that keeps your seat at the bottom, shows each turn's clock as a bar (green for the action time, red for the time bank), and offers a bet slider with minimum, ½ pot, ¾ pot, pot and all-in presets clamped to the legal range, plus sitting out, rebuys and leaving. Seat and bet positions are CSS classes generated from `layout.ts` into `seat-places.css`, a wide map for landscape screens and a tall one for phones and upright tablets, because the CSP blocks inline styles; a Vitest check fails if the file is stale. A browser that still holds a short-deck seat from before the Phase 3 cutover is told in the lobby that its table closed.

### The TypeScript API (P4B.5a)

[`web/src/lib/server/api/`](web/src/lib/server/api/) ports the parts of `serve-nl` that need no running table to TypeScript (D-14): session cookies and legacy tokens (`auth.ts`, the same format, signed message and secret, so guests stay signed in across the cutover), players and handles (`players.ts`), wallets and the ledger (`wallet.ts`), rate limits, the handle filter, reports, mutes, blocks and signals (`safety.ts`), hand histories (`hands.ts`, `views.ts`), runtime checks of every request body and socket message with Pydantic's rules and wording (`protocol.ts` on `validate.ts`, each schema type-checked against the generated `protocol-v2.ts`), and the routes `GET /api/config`, `POST /api/session`, `DELETE /api/guest` (P5D.11), `GET /api/wallet`, `GET /api/hands`, `GET /api/hands/{id}`, `GET /api/stats` (P6.2), `GET /api/relations` and `DELETE /api/relations/{ref}` (`api.ts`). Each store has a memory and a Drizzle version. The lobby, seating, practice, reports and new mutes and blocks act on a running table and are part of [the table server](#the-typescript-table-server-p4b5b).

With `RIVERMIND_API=1`, the Node server answers `/api/*` with it ahead of SvelteKit ([`web/server/api.ts`](web/server/api.ts)), and `/ws` with the table server, as the live unit does. It runs ahead of SvelteKit because SvelteKit 3's CSRF check, which cannot be turned off, refuses unsafe requests with no body type whose `Origin` is not the site's own, which the API allows from loopback dev pages and non-browser clients, as `serve-nl` did; it makes its own origin checks. It reads `RIVERMIND_SECRET` or `RIVERMIND_SECRET_FILE`, `DATABASE_URL`, `RIVERMIND_ALLOWED_ORIGINS` (comma-separated), `RIVERMIND_PRACTICE_STACK`, `RIVERMIND_HAND_PAUSE`, `RIVERMIND_BOT_DELAY`, `RIVERMIND_MAX_TABLES` (shared tables, 200) and `RIVERMIND_MAX_PRACTICE` (practice tables, 300: P6A.5), as listed in [`runtime.ts`](web/src/lib/server/api/runtime.ts). Without the two timings a table keeps the live pace, named in [`pace.ts`](web/src/lib/server/table/pace.ts) (P6A.16): 3 s after a hand everyone else folded, 6.5 s to 9 s after a showdown by the hands shown, 1.2 s more per street of an all-in runout (which the page and the app show a street at a time, `runout.ts`), and bots that take 0.7 s to 3 s by what they do, drawn from a generator of their own. Each set to a number makes that wait flat, as the test servers do (0.4 s and 0.05 s) to keep the suites quick. `node scripts/pace-measure.ts` (from `web/`) sums the waits of seeded bot tables at 2, 6 and 9 seats, flat and natural. From `web/`, after `pnpm build` and `pnpm db:migrate`:

```sh
PORT=3000 RIVERMIND_API=1 DATABASE_URL=postgresql://localhost/rivermind RIVERMIND_SECRET_FILE=../artifacts/secret pnpm start
```

`contract.json` holds `serve-nl`'s answers to a fixed script of requests and the values of its pure functions (cookies, tokens, refs, guest names, address tags, the handle filter, origin rules), recorded with a fixed clock before P4B.8 and now a fixed fixture: a deliberate change to the API's HTTP behaviour updates it by hand, with the reason in BUILD.md. Vitest replays the script against the TypeScript API in memory (`contract.spec.ts`) and on PostgreSQL (`contract.db.spec.ts`) and expects the same status, headers and body text byte for byte.

### The TypeScript table server (P4B.5b)

The tables themselves are ported too, so the Node server runs the whole site without Python, as it has live since the P4B.7 cutover.

| Module | What it ports |
| --- | --- |
| [`web/src/lib/server/table/table.ts`](web/src/lib/server/table/table.ts) | `table.py`: seats, buy-ins, holds, the waitlist, hands and the turn clock |
| [`clock.ts`](web/src/lib/server/table/clock.ts), [`snapshot.ts`](web/src/lib/server/table/snapshot.ts) | `clock.py` and `snapshot.py`: the system and manual clocks, and snapshot formats 1 and 2 |
| [`runner.ts`](web/src/lib/server/table/runner.ts) | `runner.py`: one loop per table, the lock every change goes through, bots, and `cryptoDealer` (`crypto.randomInt`, D-8) |
| [`store.ts`](web/src/lib/server/table/store.ts) | `store.py` on Drizzle: the same rows, written before a change is published |
| [`web/src/lib/server/api/tables.ts`](web/src/lib/server/api/tables.ts) | `Server` in `app.py`: the lobby, seating, quick seat, practice, wallets at the table, closing and eviction |
| [`socket.ts`](web/src/lib/server/api/socket.ts) | the `/ws` endpoint: the hello, the session cookie, one message at a time |

`api.ts` gains the table routes: `POST` and `GET /api/tables`, `GET /api/invites/{code}`, `POST` and `DELETE /api/tables/{id}/seat` and `/waitlist`, `POST /api/quick-seat`, `POST /api/practice`, `POST /api/reports` and `PUT /api/relations`. [`web/server/app.ts`](web/server/app.ts) hands each `/ws` connection to `socket.ts`: a handshake from another origin gets 403, a frame over 64 KB or a binary one closes the socket, and a shutdown closes every socket with code 1012 after the changes in flight are saved.

Three things differ from `serve-nl` on purpose. Bots decide on the event loop, since they answer in microseconds; a bot's turn first yields to the requests already due. The runner wakes its loop only after a change is saved and published, so events come in one order whether tables are in memory or in PostgreSQL. And a refused action says what is allowed (“you may check, bet 100 to 4900 or fold”) where `serve-nl` quoted the engine's `repr`.

Parity with `serve-nl` was measured in three ways, each with a small recorded file that Vitest replays without Python. All three are fixed fixtures now: the HTTP and table-server recordings since P4B.8, and the table's since P7.6a retired the Python table model.

- **The table.** [`parity.json`](web/src/lib/server/table/parity.json), recorded from the Python table model before P7.6a: seeded random requests (seating, holds, the waitlist, hands, clocks, snapshot round trips) with a digest of every answer, event and snapshot, and two tables saved mid-hand in snapshot formats 1 and 2. `parity.spec.ts` and `snapshot.spec.ts` replay it. A deliberate change to the table's behaviour updates it by hand, with the reason in BUILD.md.
- **The whole server.** [`table-contract.json`](web/src/lib/server/api/table-contract.json), recorded from `serve-nl` before P4B.8: a session of 168 steps played against it on one event loop, with fixed clocks, seeded decks and numbered table ids. Each step records its HTTP response as text and a digest of every socket message. `table-contract.spec.ts` and `tables.db.spec.ts` replay it in memory and on PostgreSQL. A deliberate change to the table server's behaviour updates it by hand, with the reason in BUILD.md. To read such a change first, give `Replay` a `differs` callback (`table-contract.testing.ts`): it is told each socket whose messages differ, with the messages themselves, in place of failing, and the new digests it is handed are what goes into the file (which `JSON.stringify(…, null, '\t')` and a newline reproduce byte for byte). P4C.9 changed one step that way: a rejoining player gets one message where they got two.
- **One database, two servers.** Until P4B.8, `tables.db.spec.ts` handed a table mid-hand between a real `serve-nl` and the TypeScript server and back. Now `store.db.spec.ts` stops a Node server mid-hand without a last save and checks the next one deals on the same hand, and that a release candidate's check (`Tables.restorable`) reads every saved table without changing one.

Seeded tests deal the same cards in both servers: `seededDealer(seed)` (in `table/dealer.testing.ts` since P7.9) draws as `random.Random(seed)` does, for the shuffle and for the bots' own generator.

### Fair dealing (P7.9)

[docs/fairness.md](docs/fairness.md) proves the shuffle: exact odds, the live dealer's tests and the audit of stored deals. From `web/`:

```sh
node scripts/fairness.ts odds                      # exact odds into src/lib/fairness-odds.json (about 30 s)
nice -n 19 node scripts/fairness.ts dealer --hands 5000000   # the live dealer through Table.startHand
node scripts/fairness.ts dealer --generator off-by-one --hands 20000   # a generator biased on purpose fails
```

The audit runs on ubuntu-vm from a release (`build/fairness.js audit`, as root with the web service's environment) and prints counts and p-values only. The seeded generators live in `*.testing.ts` files, which no production module may import (`fairness/guard.spec.ts`).

Every live hand is also dealt with a commitment (commit and reveal): `table/deal.ts` draws the salts and makes the proofs, `src/lib/deal.ts` checks them in the browser (`DealCheck.svelte`, under every replay), and [docs/fairness.md](docs/fairness.md#a-deal-anyone-can-verify-commit-and-reveal) has the scheme. A test server that must match a recording deals without one (`dealSalts: null`, as `table-contract.testing.ts` does); the visual server uses fixed salts.

### RiverMind Hard: serving a champion (P5.7a)

With `RIVERMIND_MODELS` set, the Node server plays the registry's heads-up champion ([docs/models.md](docs/models.md)) as **RiverMind Hard**, at two-seat tables and in practice. [`champions.ts`](web/src/lib/server/bots/champions.ts) loads `<models>/<name>/bundle` and refuses it unless every file's SHA-256 is the one in [`web/src/lib/champions.json`](web/src/lib/champions.json), the extract of the registry that `crates/target/release/blueprint promote` writes and the release is built with. It also checks the card table set and the checkpoint the bundle names. So the strategy at a table is the one whose evaluation its label links to (D-7). Without the variable, or when the check fails, the server logs why and runs without that bot.

```sh
PORT=3000 RIVERMIND_API=1 RIVERMIND_MODELS=../artifacts/models ORIGIN=http://127.0.0.1:3000 pnpm start
# RiverMind Hard plays hu-m1-s0-1024m: bundle … checked against the registry in 0.8 s (strategy.u8 31a782ea…, table set 4ff8b0ef…)
```

- **What players see.** `GET /api/config` lists the bot with `seats: [2]` and `champion`: the model's name and the promotion gate's results for the served strategy. The lobby's Practice tab shows the result against RiverMind Easy with its 95% interval beside “Practice vs RiverMind Hard”, and links to [`/bots`](web/src/routes/bots/+page.svelte), which shows every matchup of the champion's evaluations from `champions.json` and what they do not say. A bot that was also measured against RiverMind Hard (Medium, Lifelike) says that result too (`championLine` in `faces.ts`): two bots can win the same from Easy and be far apart from each other. RiverMind Lifelike's numbers have one source, `web/src/lib/nl/lifelike-eval.ts`, which the lobby's line (`describeLifelike`) and the table on `/bots` both read and `lifelike-eval.spec.ts` holds to the report's files in `docs/evaluations`: after a new `pikl-eval` run, write the report's JSON, copy its cells there and run the spec. “Practice vs bots”, above the tabs, still starts RiverMind Easy in one click.
- **Changing opponents.** `POST /api/practice` takes `{"bot": "hard"}`. At a new table it chooses the opponent; at a table already running it changes it, at once between hands and otherwise when the hand ends, and the answer's `next_bot` names the bot still waiting. The practice table's “Opponent” control does this.
- **One policy a table.** The policy remembers how it mapped each hand's bets, so every table gets its own (`forTable`) over the one copy of the arrays.
- **A missing bot.** A saved table whose bot the server does not run, which is RiverMind Hard after its bundle went missing, plays on against RiverMind Easy under that label. Seats, stacks and the hand in progress are kept.
- **Tests.** [`champion.spec.ts`](web/src/lib/server/api/champion.spec.ts) writes a small champion and its registry extract, and also loads the registered bundle from `artifacts/models` when it is there. The browser tests' server gets one from `e2e/global-setup.ts` through `RIVERMIND_MODELS` and `RIVERMIND_CHAMPIONS`, a registry extract to use instead of the built-in one; that variable is for tests only.

### Six seats (P5.7)

When the registry also has a six-seat champion, the server loads it beside the heads-up one, and RiverMind Hard plays tables of 2 to 6 seats. Each table's `TablePolicy` (`champions.ts`) hands a hand to a model by the players dealt in: two to the heads-up champion, whatever the table's size, and three to six to the six-seat one. RiverMind Medium does the same where the six-seat champion's Medium is recorded too, and plays two seats only otherwise. A six-seat bundle that fails its check is logged and leaves both bots at two seats, and a release candidate's `champions` check then fails, so a deploy stops before the switch.

```sh
PORT=3000 RIVERMIND_API=1 RIVERMIND_MODELS=../artifacts/models ORIGIN=http://127.0.0.1:3000 pnpm start
# RiverMind Hard plays 6max-s1-s0-100m: bundle … checked against the registry in 1.5 s (…)
# RiverMind Hard plays tables of 2 to 6 seats: hu-m1-s0-1024m with two dealt in, 6max-s1-s0-100m with three or more
```

`GET /api/config` keeps `champion` as the heads-up model, which pages from before six seats read, and adds `champions`: each model with the table sizes it plays. The lobby's note gives the sizes (“Trained by self-play. 2 to 6 seats.”). [`six-seat.spec.ts`](web/src/lib/server/api/six-seat.spec.ts) writes a heads-up and a six-seat champion (the 50 big blind graph alone), and the browser tests' server gets the same pair. `pnpm bots:bench -- --bundle A --bundle B` times each bundle's decisions, the six-seat one at tables of three to six, with both held in memory as the server holds them.

### Nine seats (P5.6, option 1)

A table of seven to nine plays on the six-seat champion. The first `k - 6` players to act before the flop are the early seats; their first decision comes from a small early table, and everything else is the six-seat policy, with the players placed on its seats in their order of play ([docs/bots.md](docs/bots.md#nine-seats)). The early table is trained on the six-seat champion's served bundle, exported, evaluated at nine seats and promoted like any model; the registry records which six-seat champion it builds on, and the server loads it only beside that one.

```sh
crates/target/release/blueprint nine-train artifacts/nine/<run> --bundle artifacts/models/<six-seat champion>/bundle --batches 1500   # Rust (P9.3c)
crates/target/release/blueprint export artifacts/nine/<run> --out artifacts/bundles/<run>   # Rust (P9.3c), the early.u8 Python's nine-export wrote
crates/target/release/blueprint evaluate artifacts/nine/<run> --name <run>   # Rust (P9.3c)
crates/target/release/blueprint evaluate artifacts/bundles/<run> --name <run>-served
crates/target/release/blueprint promote docs/evaluations/<run>.json --served docs/evaluations/<run>-served.json   # Rust (P9.3c)
```

Training gives the same files whatever `--threads` is, and the same bytes as Python's retired `nine-train` on this Mac (it reproduces both promoted runs). `bots-reference nine <model>` writes the nine-seat policy's hands, which Python's deleted writer wrote byte for byte (P9.3c). `--easy SHARE` plays that share of deals against a table of RiverMind Easy instead of the six-seat field (P6A.12), from a draw of its own, so a run without it is unchanged. In TypeScript, [`nine.ts`](web/src/lib/server/bots/nine.ts) ports the policy, `TablePolicy` gives it the hands of seven to nine dealt in, and `pnpm bots:parity` checks it against the Rust reference on a synthetic nine-seat model (`--nine-model` for a real one, which must build on `--multiway-bundle`). [`nine-seat.spec.ts`](web/src/lib/server/api/nine-seat.spec.ts) serves a synthetic one, and the browser tests' server has one too.

### RiverMind Easy, Medium, Hard & Lifelike (P5.7, P9.12, P9.15, P10.1–P10.4)

Since Phase 10 (`D-35`), the site and app serve a four-bot lineup across 2 to 9 seats (plus the Calling and Random baselines):

- **RiverMind Easy** (`heuristic`, [`policies.ts`](web/src/lib/server/bots/policies.ts), [`simple.rs`](crates/rivermind-core/src/simple.rs)) is a coherent stochastic recreational opponent calibrated from open human play (`P10.2`), replacing the legacy Chen-score nit (frozen as `heuristic_v1` so historical reports stay reproducible).
- **RiverMind Medium** (`medium`, [`levels.ts`](web/src/lib/server/bots/levels.ts), [`levels.rs`](crates/rivermind-core/src/levels.rs)) is `CoherentMedium` (`P10.2`): a single consistent intermediate regular built over each format's champion blueprint with realistic cash-game sizing (retiring the legacy 50/50 per-hand coin-flip). `pnpm bots:parity` checks Rust and TypeScript draw for draw.
- **RiverMind Hard** (`hard`) plays the promoted champion blueprint at each format, upgraded heads-up with real-time river search (`P9.12`, [`search.ts`](web/src/lib/server/bots/search.ts), [`search.rs`](crates/rivermind-core/src/search.rs)) and strictly in-memory exploitability-bounded session adaptation (`P9.15`, [`adaptive.rs`](crates/rivermind-core/src/adaptive.rs), [`session-tracker.ts`](web/src/lib/server/bots/session-tracker.ts)).
- **`RiverMind Lifelike`** (`lifelike`, [`lifelike.ts`](web/src/lib/server/bots/lifelike.ts), [`personas.ts`](web/src/lib/server/bots/personas.ts), [`pikl.rs`](crates/rivermind-core/src/pikl.rs)) combines RiverMind's blueprints with a CC-BY-4.0 PHH human behavioral prior (`P10.1`, `licenses/PHH-dataset.txt`) via KL-regularized `piKL` search (τ = 0.50), six named cardroom personas held per session (all labelled `Bot`, D-7), in-memory table reads, and entropy-calibrated pacing (`P10.3`, `P10.4`).

In practice and replay (never at competitive tables), the **Strategy Trainer** (`P10.6`, [`coach.ts`](web/src/lib/server/bots/coach.ts)) offers blueprint coaching (“What would Hard do?”), focused spot drills, and “Play it again from here”.

To evaluate and record a champion's Medium level in the registry:

```sh
crates/target/release/blueprint evaluate artifacts/models/<champion>/bundle --level medium --name <champion>-medium \
  --against heuristic@100 --against calling_station@100 --against random@100 --against bundle:artifacts/models/<champion>/bundle@100
crates/target/release/blueprint level docs/evaluations/<champion>-medium.json   # Rust (P9.3c)
```

`blueprint level` checks that the report's Medium is made from the champion's registered bundle and has played RiverMind Easy, the calling station and the champion itself at 100 big blinds, then records it in `docs/models.json` and writes `docs/models.md` and `champions.json`. `GET /api/config` lists `medium`, `hard` and `lifelike`, with published evaluations linked from `/bots` and the iOS Bots screen.

## SvelteKit client

The browser client lives in [`web/`](web/). It is a SvelteKit app (Svelte 5, strict TypeScript) built with `adapter-node` and served by a small Node server of its own (P4B.1, D-14). The pages are client-rendered (`ssr = false` in the root layout). Use Node 26.13.1, as [`web/.node-version`](web/.node-version) and `engines` say (mise reads the file), and pnpm 12.18.0, as `packageManager` says; `web/pnpm-workspace.yaml` sets `saveExact` and `engineStrict`, so a wrong Node fails the install. On ubuntu-vm run each command through `node-26`, which puts the host's pinned Node and pnpm first on `PATH`. Every dependency is pinned to an exact version: add one with `pnpm add --save-exact`. Run these from `web/`.

```sh
pnpm install --frozen-lockfile
pnpm check   # svelte-kit sync and svelte-check, warnings fail
pnpm lint    # Prettier and ESLint; `pnpm format` rewrites files
pnpm test    # Vitest unit tests
pnpm build   # the Node build in web/build, with the server bundled as build/start.js
pnpm start   # node build/start.js
```

For development, run the built Node server and the Vite dev server side by side. Vite proxies `/api` and `/ws` to `http://127.0.0.1:8000`, so the client stays same-origin as it is behind Caddy. Set `RIVERMIND_BACKEND` to proxy somewhere else.

```sh
pnpm build && PORT=8000 ORIGIN=http://127.0.0.1:5173 RIVERMIND_API=1 pnpm start &
pnpm dev
```

The no-limit protocol is defined once, in [`web/src/lib/protocol-v2.ts`](web/src/lib/protocol-v2.ts), its source since P4B.5b. The TypeScript server checks every incoming message against it ([`protocol.ts`](web/src/lib/server/api/protocol.ts)). Malformed messages, including a `seq` sent as a string, are rejected with `bad_request`.

To run the production build the way the site serves it, start the Node server. [`web/server/`](web/server/) puts SvelteKit's `handler.js` and the `/ws` WebSocket on one HTTP server, answers `/healthz` (`{"status":"ok","revision":…,"database":"ok"}`, the revision from the release's `REVISION`), sends the site's security headers, caches `/_app/immutable/*` as immutable and makes everything else revalidate, and on SIGTERM finishes open requests before exiting. With `RIVERMIND_API=1` the Node server serves `/api/*` and `/ws` itself (see [the TypeScript table server](#the-typescript-table-server-p4b5b)); with `RIVERMIND_CANDIDATE=1` as well it is a release candidate, which checks the database, the saved tables and the champion on `/healthz` but never restores or deals a table. Without either, `/api/*` goes to SvelteKit (a 404) and `/ws` closes every socket with code 1013. Set `ORIGIN` to the address the browser uses, since adapter-node otherwise assumes https. `PORT`, `HOST`, `RIVERMIND_BUILD_DIR`, `SHUTDOWN_TIMEOUT` and adapter-node's handler variables are listed in [`web/server/index.ts`](web/server/index.ts).

```sh
pnpm build
DATABASE_URL=postgresql://localhost/rivermind PORT=3000 ORIGIN=http://127.0.0.1:3000 RIVERMIND_API=1 pnpm start
```

The CSP allows no inline script or style apart from SvelteKit's start-up script. Its hash goes in each page's policy (`csp` in `web/vite.config.ts`), and `web/src/hooks.server.ts` adds the page's own `ws://` or `wss://` origin to `connect-src`. `pnpm build` fails if a client module renders a style attribute, or if any page the built handler serves has an unhashed inline script, a `<style>` element, a style attribute or an inline event handler (`web/scripts/check-inline-code.js`). A small Vite plugin in `web/vite.config.ts` removes the inline style from SvelteKit's route announcer. Svelte transitions also inject styles at run time, so animate with CSS classes instead.

Every client build of the site checks that [`licenses/browser-packages.txt`](licenses/browser-packages.txt) lists each package it bundles at the version it bundles, with its licence, and emits it as `third-party-notices.txt`: the site serves it at `/third-party-notices.txt`, which the terms link (P7.7, [`web/scripts/third-party.js`](web/scripts/third-party.js)). A build that bundles a new package or version fails until `pnpm notices` writes the file again; read the new notices before committing it.

The no-limit UI is in `web/src/lib/nl/`. `NlConnection` (`connection.svelte.ts`) owns the socket: on page load it calls `POST /api/session`, says hello (the cookie authenticates it), follows the saved table, sends actions with the view's `seq`, rejoins with backoff (1, 2, 4, then 8 seconds) and keeps the table in `localStorage`. The page never sees the session. Bet sizes and log wording live in `bet.ts`. The short-deck components and their protocol were removed at P7.6; `web/src/lib/components/` keeps what the pages share, `PlayingCard` among them. The site has one look (D-18), drawn in CSS and SVG: its tokens are in `web/src/styles/theme.css`, its kit in `kit.css` and `sprites.css`, and its deck, sprites and icons are drawn by `web/scripts/art/`, which `pnpm art` writes into `web/src/lib/art/` and `web/static/`; see [the design notes](docs/design.md) and the `/style` reference page.

`pnpm e2e` runs the Playwright tests in `web/e2e/` in Chromium, Firefox and WebKit at desktop (1440×900) and phone (375×812) sizes. It builds the client once. Then each worker starts the built Node server (`node build/start.js`) on port 8800 and up, serving the pages, the API and the tables itself, with tables in memory (their durability is tested in Vitest on PostgreSQL). The tests play at 2, 6 and 9 seats. Install the browsers once with `pnpm exec playwright install`, and pass `--project chromium` for a quick run.

The player journey ([`journey.e2e.ts`](web/e2e/journey.e2e.ts), P5.9) is the exception: it runs against one Node server that keeps its players, wallets, tables and hands in PostgreSQL, started by [`journey-setup.ts`](web/e2e/journey-setup.ts) on port 8790 for every browser project to share. A new guest, and a guest with no chips left, practise in one click, choose RiverMind Hard, finish a hand against it, open it from its result, return and play again, and the test reads the wallet and its ledger from the database before and after. It needs `RIVERMIND_TEST_DATABASE_URL`, which it empties and migrates, so do not run it beside `pnpm test`; without the variable it is skipped locally, and CI sets it.

```sh
RIVERMIND_TEST_DATABASE_URL=postgresql://localhost/rivermind_test pnpm e2e
```

### Comparing screenshots (P4B.2)

`pnpm visual` captures fixed scenes of the production build for comparing two commits pixel for pixel: the lobby, a table being watched and the player menu, a heads-up table at the first turn, with a bet being sized, at the result and with that hand under review (at its result and stepped back), a practice table, a private table's invite, a full nine-seat table and the seat tools, `/style`, `/fairness`, and `/hands` with a hand open at its result and at its first step. It takes them at 375×812, 768×1024 and 1440×900 at one, two and three device pixels per CSS pixel, and at 1024×768 and 860×600 at one, in Chromium, Firefox and WebKit, into `VISUAL_OUT` (`artifacts/visual/current` by default). Captures from P5C.7 until the pixel look was removed hold each look under its own directory, `clean/` and `pixel/`; compare a later capture with `clean/`.

Each size gets its own site from [`web/e2e/visual/server.ts`](web/e2e/visual/server.ts), a test-only server built from the same parts as the live one, with seeded decks and bots, handles from a fixed list, numbered table ids and clocks that stand still; the browser's clock, time zone and locale are pinned too. The live server has no seeding switch (D-8). A scene is saved once two captures in a row agree.

```sh
git stash                                              # or check out the commit to compare with
VISUAL_OUT=../artifacts/visual/before-1 pnpm visual    # two or three times, into before-1, before-2, ...
git stash pop
VISUAL_OUT=../artifacts/visual/after pnpm visual
pnpm visual:compare ../artifacts/visual/before-{1,2} ../artifacts/visual/after --diff ../artifacts/visual/diff
```

`pnpm visual:compare` passes a pixel only when some "before" capture has exactly that value there. One "before" run is the strict test. Several allow for what a browser does not draw the same way twice: Chromium anti-aliases the fanned (rotated) cards differently between runs of one build at three device pixels per CSS pixel, by 15 to 130 pixels in a capture of 11.6 million, so capture that size a few more times (`--project chromium -g "@3"`) when it is the only difference. `--diff` writes each failing capture with the changed pixels in magenta. `pnpm visual` builds first unless `E2E_SKIP_BUILD` is set, keeps its own `test-results-visual`, and takes ports from 8950 (`VISUAL_PORT`).

## Table voice

Table voice is Phase 4C; [docs/voice.md](docs/voice.md) holds the design and what each step found. What exists is the frame encryption (P4C.2) and the group key (P4C.3) in [`web/src/lib/voice/`](web/src/lib/voice/), the voice service and its signalling (P4C.4) in [`web/voice/server.ts`](web/voice/server.ts) and [`web/src/lib/server/voice/`](web/src/lib/server/voice/), the table server's side (P4C.5), the voice card and controls at the table (P4C.6) in [`web/src/lib/nl/voice.svelte.ts`](web/src/lib/nl/voice.svelte.ts) and [`NlVoice.svelte`](web/src/lib/nl/NlVoice.svelte), and the prototype (P4C.1) in [`web/voice/prototype/`](web/voice/prototype/), which is not part of the site, the build or `pnpm e2e`. The live site has offered table voice since P4C.9.

### Frame encryption (P4C.2)

Every Opus frame is sealed in the sender's browser and opened in each listener's with SFrame (RFC 9605), cipher suite `AES_128_GCM_SHA256_128`, over WebCrypto.

| File | What it holds |
| --- | --- |
| [`sframe.ts`](web/src/lib/voice/sframe.ts) | The RFC: the header, the key and salt, the nonce, sealing and opening, and key ids made of an MLS sender and epoch. Then `KeyStore`, the keys one page holds: counters that never repeat, epochs added and retired, and what it refuses. |
| [`sframe-transform.ts`](web/src/lib/voice/sframe-transform.ts) | What the worker does to each frame, and its tallies. Kept apart from the worker so Vitest can run it. |
| [`sframe.worker.ts`](web/src/lib/voice/sframe.worker.ts) | The encoded-transform worker: one for a page's sender and all its receivers. |
| [`sframe-client.ts`](web/src/lib/voice/sframe-client.ts) | `FrameCrypto`, the page's handle on the worker: `addEpoch`, `sendAs`, `retire`, `encrypt(sender)`, `decrypt(receiver, id, from)` and `tallies()`. |
| [`sframe-vectors.json`](web/src/lib/voice/sframe-vectors.json) | RFC 9605's appendix C, written from the RFC's text by `node scripts/sframe-vectors.ts rfc9605.txt`. Prettier must not touch it. |

```sh
pnpm test src/lib/voice/sframe.spec.ts   # the vectors and every refusal, under Node
pnpm voice:check                         # the same vectors and a real call through the worker, in three browsers
pnpm voice:check --project webkit -g cost
VOICE_DEBUG=1 pnpm voice:check -g heard  # with the page's console
```

`pnpm voice:check` (CI runs it) builds [`web/voice/check/`](web/voice/check/) with Vite, the worker a bundled module of its own, and serves it on `127.0.0.1:4391` with the site's CSP. Its page runs the vectors on the engine's own WebCrypto, then a WebRTC call between two peer connections on the one page, a speaker's and a listener's, each with a worker and key store of its own. The checks are a call that is heard, a listener with another secret, with no key and with the stream taken for another person's, a speaker with no key, a sender with no worker at all, a change of epoch and a retired one, and what SFrame costs a page in a full room. Its second page, `room.html`, is a person in a table's voice room on the real voice service, which the run starts beside it ([below](#the-voice-service-p4c4)).

**Voice in the app's web view (P5D.9).** `pnpm voice:app` puts a person in Chromium and the iPhone app in one table's voice room, the app running the site's own voice code in a `WKWebView` ([`ios/RiverMind/VoiceCheckView.swift`](ios/RiverMind/VoiceCheckView.swift), debug builds only), and measures it, the background included ([docs/voice.md](docs/voice.md#voice-in-the-app-the-design-check-p5d9)). It needs a booted simulator of your own with a debug build installed, and writes what it finds to `artifacts/voice-app/`:

```sh
xcodebuild build -project ios/RiverMind.xcodeproj -scheme RiverMind -destination "id=$UDID" -derivedDataPath ios/DerivedData
xcrun simctl install "$UDID" ios/DerivedData/Build/Products/Debug-iphonesimulator/RiverMind.app
xcrun simctl privacy "$UDID" grant microphone com.rivermindpoker.app
cd web && VOICE_APP_DEVICE="$UDID" pnpm voice:app      # VOICE_APP_SOURCE=capture, VOICE_APP_HIDDEN=1 or 2
```

**Voice in the app (P5D.10, native since P8.2).** The app's voice is native (`ios/voice/`, below); every script that builds the app builds its frameworks first (`ios/voice/frameworks.sh`). The web view's page (`web/voice/app/`, `pnpm voice:bundle`) was removed after P8.2. `ios/voice-crossplay.sh` checks voice between the app and every engine, with a built `web/` (`pnpm build`) and the simulator “RiverMind Test”:

```sh
ios/voice-crossplay.sh
```

It starts the voice service from the source as its test build with a keyless listener at the SFU (`web/voice/check/tap-server.ts`, on 127.0.0.1:4388 and 4389) and a Node server from `web/build` that offers voice (4387), and runs `web/e2e/app-voice.crossplay.ts` (the cross-play config), which seats people in Firefox and WebKit, whose fake microphones send tones, and one in Chromium, which cannot capture on a Mac and listens, at a table with no bots and puts them in voice. It then installs the app afresh and runs `VoiceCrossPlayUITests` there: the app joins voice on a 733 Hz tone pulsed like speech (`RIVERMIND_VOICE_TONE`, a debug build's stand-in for the Simulator's silent microphone, through the phone's own speaker and audio session), checks the card, the panel and the people in it, and records every voice code it shows while WebKit leaves voice; then it mutes, unmutes and leaves. The browsers' side checks that Firefox heard the app speak and that the group moved to a new code each time someone left, and what the listener kept: every packet a sealed SFrame frame, no audio level, and no tone at the app's pitch in any producer's copy decoded by Chromium's Opus decoder (beside a control, the same tone in the clear, which must stand out). The script checks that the app showed the codes the browsers shared, in order. `ios/voice-crossplay.sh unreachable` runs another test: the voice service announces 192.0.2.1, where nothing answers, and the app must say that voice could not connect (close code 4504) while a person in Firefox and the app play on. `ios/voice-crossplay.sh controls` puts people in Firefox (talking) and Chromium (listening) in voice before the app joins; once Firefox hears the app, the browsers' side kills the voice service's media worker, and the app must show a new shared code by itself. The app then works each control for eight seconds, printing `VOICE-STEP <name> <ms>` (mute, deafen, Firefox's mute and its volume at nothing, listen only, push to talk idle, held and let go) and checking what it hears of Firefox from its diagnostics (`RIVERMIND_VOICE_DIAGNOSTICS=1`, which also logs the room's report every five seconds under the subsystem `com.rivermindpoker.app`: `xcrun simctl spawn <udid> log show --info --predicate 'subsystem == "com.rivermindpoker.app"'`); Firefox samples what it shows of the app's seat and whether it hears the app every quarter second, and the script matches the two. `ios/voice-crossplay.sh network` puts the media port on loopback behind a relay on this Mac's LAN address (`web/voice/check/relay.ts`, on the server's port + 3); once Firefox hears the app, the relay passes nothing for `CROSSPLAY_GAP_MS` (6 s) and then reaches the service from new addresses, as after a move to another network, and the app, told nothing, must end in the browsers' group, heard and hearing; the script says which rung brought it back (ICE again, the code unchanged, or a new session). `ios/voice-crossplay.sh background` (P8.2) puts Firefox and Chromium in voice; the app joins, talks for eight seconds, goes to the background for twenty (as when the screen locks), comes back and leaves voice, and the script checks that Firefox heard it in front, in the background and back again on one code, and nothing once it left. `ios/voice-crossplay.sh full` gives the voice service room for two people (`VOICE_MAX_PEOPLE=2`), Firefox and Chromium, and the app must say voice is full while the two keep their code and the table deals on. The browsers' results of the last run are kept in `ios/DerivedData/logs/voice-crossplay-results.json`. Logs are in `ios/DerivedData/logs/voice-crossplay-*.log`; without the script, `VoiceCrossPlayUITests` skips.

`pnpm voice:app -g mouth-to-ear` alone measures the delay between the app and Chromium both ways, by `pnpm voice:measure`'s method, with the app's web view on the delay page (`delay.html#join=…`, which joins and posts its marks by itself), raw and as a table plays; `MEASURE_SECONDS` sets the window (40). Run it on a quiet machine: under load the jitter buffers grow and the figures with them.

CI runs the checks in Playwright's Linux browsers, which differ from the macOS ones: Chromium's fake microphone works there, Firefox has no sound device, and WebKit has no `RTCRtpScriptTransform`, so its call checks are skipped. To run them that way before a push, with Docker running:

```sh
scripts/voice-check-linux.sh              # every check, as CI runs them
scripts/voice-check-linux.sh -g "behind"  # arguments go to playwright test
```

It copies the working tree into Playwright's image for the pinned version (3.6 GB, which stays until `docker rmi` removes it), installs Node and pnpm at the repository's versions and runs `pnpm voice:check` with `CI` set.

A frame that is not opened is never passed to the decoder, and a frame that cannot be sealed is never sent. Each is counted in its transform's tally under the reason: `malformed`, `unknown-key`, `stale-epoch`, `wrong-sender`, `tampered` or `replayed` on the way in, `unsent` on the way out.

### The group key (P4C.3)

The people in voice agree a key for each epoch through an MLS group (RFC 9420) on ts-mls. [docs/voice.md](docs/voice.md#the-group-key-as-built-p4c3) says how it works and what it refuses.

| File | What it holds |
| --- | --- |
| [`group.ts`](web/src/lib/voice/group.ts) | `Member`, one person's side: create, join by external commit, apply what the service passes on, commit the removals the service proposed. |
| [`delivery.ts`](web/src/lib/voice/delivery.ts) | `Delivery`, the voice service's side: one commit an epoch, what each sender may change, and removals signed as the external sender. |
| [`group-keys.ts`](web/src/lib/voice/group-keys.ts) | `EpochKeys`: each epoch's SFrame base key into the worker, the grace window, and the check of members against seats. |
| [`voice-code.ts`](web/src/lib/voice/voice-code.ts) | The four-word table voice code, from the epoch authenticator. [`voice-words.json`](web/src/lib/voice/voice-words.json) is the BIP-39 English list; Prettier must not touch it. |

```sh
pnpm test src/lib/voice/group.spec.ts src/lib/voice/group-keys.spec.ts
pnpm voice:check -g "ms behind"   # a join and a leave during a real call, in three browsers
```

### The MLS test vectors (P4C.3)

`pnpm test` also holds the pinned ts-mls to the MLS working group's interoperability test vectors for ciphersuite 0x0001 ([`web/src/lib/voice/mls-vectors/`](web/src/lib/voice/mls-vectors/), 395 cases in 14 spec files). The vectors are not in this repository, because the working group's states no license: [`load.ts`](web/src/lib/voice/mls-vectors/load.ts) fetches them from GitHub at the commit [`source.json`](web/src/lib/voice/mls-vectors/source.json) pins, checks each file's SHA-256 and keeps them in `node_modules/.cache/mls-vectors/`. The first run needs the network. Without it the vector checks are reported as skipped, except in CI, where that is a failure.

To move to a newer commit of the working group's files, change `commit` in `source.json`, then each file's `sha256` (`shasum -a 256`) and `cases` (its cases with `cipher_suite` 1, or all of them where the file has no such field), and run the specs.

### The voice service (P4C.4)

`rivermind-poker-voice` relays each table's encrypted audio through mediasoup and carries its MLS group, behind voice signalling v2 on `127.0.0.1:4323` at `/voice`. [docs/voice.md](docs/voice.md#the-voice-service-as-built-p4c4) says how it works, what it refuses and what it logs.

| File | What it holds |
| --- | --- |
| [`signalling.ts`](web/src/lib/voice/signalling.ts) | Voice signalling v2, the one module the page and the service share: every request, answer, notice, error and close code. |
| [`signalling-client.ts`](web/src/lib/voice/signalling-client.ts), [`room.ts`](web/src/lib/voice/room.ts) | A page's side: `VoiceSocket`, and `VoiceRoom`, which joins the group, takes each epoch's key, commits removals in its turn and carries the audio through mediasoup-client. P4C.5 puts it at the table. |
| [`server/voice/service.ts`](web/src/lib/server/voice/service.ts) | The rooms: tokens, one socket a seat, the delivery rules on the wire, transports, producers and consumers, limits. |
| [`server/voice/media.ts`](web/src/lib/server/voice/media.ts) | The mediasoup worker, its one `WebRtcServer` and the Opus settings. |
| [`server/voice/tokens.ts`](web/src/lib/server/voice/tokens.ts) | Voice tokens and the voice key, derived from the site secret. |
| [`server/voice/address.ts`](web/src/lib/server/voice/address.ts), [`log.ts`](web/src/lib/server/voice/log.ts) | The announced public address from DNS, and the log's redaction. |
| [`voice/server.ts`](web/voice/server.ts) | The entry point, bundled by `pnpm build` into `build/voice/voice.js` with mediasoup's worker beside it ([`vite.voice.config.ts`](web/vite.voice.config.ts)). |

```sh
pnpm test src/lib/server/voice                  # tokens, the service with a real mediasoup worker, the log
pnpm voice:check --project=chromium room.check  # people in a room on the service, in a browser
RIVERMIND_SECRET=dev VOICE_ORIGINS=http://127.0.0.1:4391 VOICE_LISTEN_IPS=127.0.0.1 VOICE_MEDIA_PORT=0 \
  node voice/server.ts                          # the service alone, from the source
node build/voice/voice.js derive-key < secret   # the voice key for a site secret
```

The table server's side (P4C.5) is [`api/voice.ts`](web/src/lib/server/api/voice.ts): `POST /api/tables/{id}/voice` issues a seated person's token, and every change in who a table has in voice sends the voice service a signed list ([`server/voice/seats.ts`](web/src/lib/server/voice/seats.ts)) at `POST /seats`. Both are on when the Node server has `RIVERMIND_VOICE_URL` (the live unit sets `http://127.0.0.1:4323`); without it the token route answers 503 and nothing is sent.

`room.check.ts` also starts a voice service of its own on 4393 (the check page's CSP allows it) and restarts it with SIGTERM, to show pages coming back by themselves; a run that is stopped can leave it holding the port (`lsof -ti tcp:4393 | xargs kill`).

`tap.check.ts` (P4C.8) starts the test build [`voice/check/tap-server.ts`](web/voice/check/tap-server.ts) on 4394, which keeps every packet the SFU forwards and says what it kept on 4395 (`GET /tap`), and checks that copy against what each person can open ([docs/voice.md](docs/voice.md#what-a-copy-of-the-audio-is-worth-the-keyless-listener)):

```sh
pnpm voice:check tap.check   # the keyless listener, in three browsers
```

The voice service limits hellos and messages per player and new sockets per address, and closes a socket that has not said hello within 10 seconds; the table server limits voice tokens per player and per address ([docs/voice.md](docs/voice.md#limits-on-joining-and-signalling)). `pnpm build` also writes `build/client/voice-files.json`, the SHA-256 of every file the pages run ([`scripts/voice-files.js`](web/scripts/voice-files.js)), which the Node server serves at `/voice-files.json`.

The voice service takes its settings from the environment (the comment at the top of `voice/server.ts` lists them). Locally, `RIVERMIND_SECRET` stands in for the live unit's `VOICE_KEY_FILE`. `pnpm voice:check` starts it from the source on `127.0.0.1:4392`, with media on loopback and this machine's first LAN address (for Firefox) and a secret of the checks' own, and its room checks sign their tokens with the same secret. With `VOICE_REMOTE=1` it starts no service and the room checks talk to whatever answers on 4392, such as a service on ubuntu-vm through `ssh -N -L 4392:127.0.0.1:4323 root@ubuntu-vm`, with media over the host's public address (how P4C.4 was checked; docs/voice.md has the host setup).

### Recovery, measurements and capacity (P4C.7)

[docs/voice.md](docs/voice.md#audio-quality-resilience-and-capacity-p4c7) has what was measured and how a room comes back by itself. The checks and tools:

| Command (from `web/`) | What it does |
| --- | --- |
| `pnpm voice:check recovery` | In each browser: a media worker killed under four people, a network that goes away and comes back as another, and a service with no room left ([`recovery.check.ts`](web/voice/check/recovery.check.ts)). It starts services of its own on 4393 and 4396. CI runs it with the rest of `pnpm voice:check`. |
| `pnpm voice:measure delay` | Mouth-to-ear delay with a marked tone, for pairs in each engine, across engines and nine in a room, as each track arrives and as the site sends and plays it. Prints `[delay]` lines; `MEASURE_SECONDS` sets each run's length (40). |
| `pnpm voice:measure loss` | Speech from one person to another through a network that loses and delays packets, in each engine. Prints `[loss]` lines and writes what the listener heard to `artifacts/voice-loss/*.wav`. On macOS the speech is the system's own voice (`say`); elsewhere `MEASURE_SPEECH` names a WAVE file. |
| `scripts/voice-measure-linux.sh` | The loss measure in Playwright's Linux browsers in Docker, the network impaired by `tc netem` on the container's loopback (`IMPAIR=netem`). |
| `scripts/voice-measure-linux.sh denoise` | RNNoise against the browser's own noise suppression, the same room and voice played into Chromium's microphone from a file four times ([`denoise.measure.ts`](web/voice/check/denoise.measure.ts)). Prints `[capture]` lines. Linux only: Chromium's fake microphone does not work on macOS. |
| `pnpm voice:load` | Fills a mediasoup worker with synthetic rooms and prints its share of a core, its memory and what it sent: `--rooms 1,2,4,8 --talking 9,2 --seconds 20`. Run it on the machine being sized. |

`pnpm voice:measure` is not in CI and asserts almost nothing: its figures mean little on a shared runner. Run it on a quiet machine and record what it prints with the machine and its load.

The network in the recovery check and the loss measure is [`relay.ts`](web/voice/check/relay.ts), a UDP relay between the pages and the service's media port: the service listens on loopback and announces the relay's address (`VOICE_ANNOUNCED_ADDRESS`), so all audio passes through it. `relay.gap(ms)` takes the network away and brings back another; `relay.impairment` loses and delays packets in either direction.

The voice service takes `VOICE_MAX_ROOMS` and `VOICE_MAX_PEOPLE`; at either limit a hello is refused with `full` and the table says voice is full.

### Voice at the table (P4C.6)

Pages offer voice only where `GET /api/voice` says so: a voice service in `RIVERMIND_VOICE_URL` and `RIVERMIND_VOICE_OFFER=1`. A page reaches the voice service on its own origin's `/voice`, which Caddy routes to it on the live site (P4C.9), where the web unit sets `RIVERMIND_VOICE_OFFER=1`. Locally the Node server passes `/voice` on itself when given `RIVERMIND_VOICE_PROXY`, and `vite dev` forwards it to `RIVERMIND_VOICE_BACKEND` (127.0.0.1:4323 by default). Both servers need the same secret, and the voice service the page's origin:

```sh
cd web && pnpm build
RIVERMIND_SECRET=dev PORT=4323 VOICE_ORIGINS=http://127.0.0.1:8000 VOICE_MEDIA_PORT=0 \
  VOICE_LISTEN_IPS=127.0.0.1,$(ipconfig getifaddr en0) node voice/server.ts
RIVERMIND_API=1 RIVERMIND_SECRET=dev PORT=8000 ORIGIN=http://127.0.0.1:8000 \
  RIVERMIND_VOICE_URL=http://127.0.0.1:4323 RIVERMIND_VOICE_OFFER=1 \
  RIVERMIND_VOICE_PROXY=http://127.0.0.1:4323 node build/start.js
```

Two people need two browsers (or a private window): voice is offered only to someone seated with another person. `pnpm voice:check` includes RNNoise's check (`denoise.check.ts`), which prints what it measured in each engine. `window.rivermindVoice()` on a table page returns what the page knows of voice (its phase, how it plays sound, each voice's gain and pan, the voice code), never a key. `pnpm e2e` runs [`voice.e2e.ts`](web/e2e/voice.e2e.ts) against a server of its own with a voice service from the source (`TableServer`'s `voicePort`, on 8860 and 8880 upwards), each person a browser started with the engine's fake microphone.

### The prototype (P4C.1)

The prototype talks through a mediasoup service, with frames sealed by the site's own worker since P4C.2.

```sh
pnpm voice:proto                       # every check: Chromium, Firefox, WebKit, then one room of all three
pnpm voice:proto --project firefox     # one engine
VOICE_DEBUG=1 pnpm voice:proto -g TCP  # with each page's console
node voice/prototype/server.ts         # the service alone, at http://127.0.0.1:4390/?room=a&freq=440
```

`pnpm voice:proto` starts the prototype service itself: one mediasoup worker with a `WebRtcServer` on UDP and TCP 44390, a Router per room, signalling on a WebSocket and the test page under the site's CSP, on `127.0.0.1:4390`. Each person is a browser context that sends one audio track through the SFrame worker and reports what it decoded from everyone else. The checks are two-person rooms, a nine-person room that also measures the service, a member with the wrong key, a control that leaves the audio-level extension in, media over TCP, and fake capture devices. Media also listens on this machine's first LAN address, because Firefox's ICE fails against a loopback address alone (`VOICE_SERVER_ARGS="--listen-ip 127.0.0.1"` shows it); nothing else is exposed.

How each engine has to be started is in [`browsers.ts`](web/voice/check/browsers.ts): Playwright's WebKit needs a browser per person, the microphone permission and no Web Audio, and Chromium's fake microphone does not work on macOS here, so its capture check is skipped.

The group-key check is an ordinary Vitest spec, [`mls-design.spec.ts`](web/src/lib/voice/mls-design.spec.ts), and runs with `pnpm test`. Import ts-mls by subpath (`ts-mls/createCommit.js`), never from its root: the root loads a provider that needs a package ts-mls does not declare.

`mediasoup` runs a C++ worker beside Node. Its install script downloads the worker built for the platform, the architecture and, on Linux, the kernel's major version from mediasoup's GitHub release, which `allowBuilds` in `web/pnpm-workspace.yaml` permits; with no download it tries to compile one. To check a host, run the self-test, or bundle it as a release would be and run that where there is no `node_modules`:

```sh
node voice/prototype/sfu-selftest.ts
node voice/prototype/bundle.ts /tmp/voice-selftest
MEDIASOUP_WORKER_BIN=/tmp/voice-selftest/mediasoup-worker node /tmp/voice-selftest/sfu-selftest.js
```

## The iPhone app

The native iPhone app (Phase 5D, D-19) is in [`ios/`](ios/), and [docs/ios.md](docs/ios.md) is its design. It needs a Mac with Xcode (27.2 here; CI uses 26.6, whose Swift 6.2 the package must also build with) and the iOS Simulator. It has no dependencies of its own yet, so there is nothing to install beyond Xcode.

All of the app's logic is in the Swift package [`ios/RiverMindKit`](ios/RiverMindKit/), which runs on a Mac without a simulator:

```sh
cd ios/RiverMindKit
swift test -Xswiftc -warnings-as-errors
```

The app and its UI tests are in `ios/RiverMind.xcodeproj`. Open it in Xcode, choose the RiverMind scheme and an iPhone simulator, and run. A debug build talks to the server named by the `RIVERMIND_SERVER` environment variable (set it in the scheme's Run options, or with `SIMCTL_CHILD_RIVERMIND_SERVER` for `xcrun simctl launch`), and otherwise to https://rivermindpoker.com. Start a local server from `web/` for it:

```sh
PORT=4380 ORIGIN=http://127.0.0.1:4380 RIVERMIND_API=1 pnpm start
```

`ios/test.sh` is what CI's app jobs run (P6A.13): `ios-package` runs `ios/test.sh package` on a change to the kit or to the server it is tested against, `ios-ui` runs `ios/test.sh app` only on a change to the app's screens, its UI tests, the kit's sources or the app's voice page (a later push replaces one still waiting), and `ios-mls` builds `ios/mls` and runs its Swift tests only when `ios/mls/` changes. The script starts that server from `web/build` (so run `pnpm build` in `web/` first), runs the package's tests against it, makes or reuses a simulator called “RiverMind Test” (an iPhone 17 on the newest iOS runtime installed, apart from the simulators other sessions use), and runs the UI tests there. `ios/test.sh package` and `ios/test.sh app` run one half. For the package's tests it also starts the seeded site (`web/e2e/seeded-server.ts` with seed 27, on the next port), where the table connection plays the recorded practice session, and, when `RIVERMIND_TEST_DATABASE_URL` names a disposable test database, the site on PostgreSQL (`web/e2e/restart-server.ts`, on the two ports after), which the restart check kills mid-hand and starts again; it empties that database, so never run it beside `pnpm test` or `pnpm e2e` with the same one. CI's `ios-package` job starts a PostgreSQL 18 of its own for it (P6A.11). For the UI tests it starts a seeded site of their own (seed 27, on the fourth port after the server's), whose first table is the table tests' practice table, where checking and calling busts in the fourth hand. Results and logs are kept under `ios/DerivedData/`, which Git ignores.

A debug build also reads, at launch: `-practice`, to sit at the guest's practice table; `RIVERMIND_TABLE_SEATS=n`, with `RIVERMIND_TABLE_BOTS` (a bot kind, `calling_station` by default) and `RIVERMIND_TABLE_BUY_IN` (in big blinds, 100 by default), to sit at a new table of n seats with bots; and `RIVERMIND_JOIN_TABLE=id`, to take a seat at that table. Each leaves the table a launch rejoined first. They are how the table's UI tests start and how to look at a table of any size.

**Accessibility and polish (P5D.13).** `AccessibilityUITests` runs XCUITest's accessibility audit on every screen (the lobby, the new-table form, your hands, the bots, fairness, the settings, the practice table and its sheets) and walks the screens outside the table at the largest accessibility text size, keeping a screenshot of each in the result bundle (`xcrun xcresulttool export attachments --path <result> --output-path <dir>` writes them out) and failing on clipped text; [docs/ios.md](docs/ios.md#accessibility-and-settings-p5d13) says which reports it does not count and why. Contrast is held by `ContrastTests` in the package instead, measured from the palette. Two debug launch variables measure the app: `RIVERMIND_LAUNCH_TIMING=1` prints `APP-INIT` and `LOBBY-READY` with the milliseconds since the process started, and `RIVERMIND_FRAME_TIMING=1` prints, every five seconds at a table, how many frames the display link ran and how many came late, and each frame more than 100 ms late in the first three seconds at a table as `LATE-FRAME` (Instruments' hitch template does not run in the Simulator, and `xctrace` would not attach to a simulator's app here; `sample <pid> 5 1` on the app's process, which is a Mac process, gives the main thread's call tree):

```sh
SIMCTL_CHILD_RIVERMIND_SERVER=http://127.0.0.1:4380 SIMCTL_CHILD_RIVERMIND_LAUNCH_TIMING=1 \
  xcrun simctl launch --console-pty --terminate-running-process <udid> com.rivermindpoker.app
```

`ios/crossplay.sh` (P5D.7) puts the app and Playwright's browsers at one table: it starts a server from `web/build` on 127.0.0.1:4386, runs `web/e2e/app.crossplay.ts` (its own config, `playwright.crossplay.config.ts`, not part of `pnpm e2e`), which seats a person in Chromium and one in WebKit at a table with no bots, then runs the app's `CrossPlayUITests` at that table in “RiverMind Test”; everyone checks or calls for `CROSSPLAY_HANDS` hands (3), and the script checks that each hand ended the same on every screen and that each side saw the others act. Without the script, `CrossPlayUITests` skips.

To look at a table:

```sh
SIMCTL_CHILD_RIVERMIND_SERVER=http://127.0.0.1:4380 SIMCTL_CHILD_RIVERMIND_TABLE_SEATS=9 \
  xcrun simctl launch <udid> com.rivermindpoker.app
```

```sh
RIVERMIND_TEST_DATABASE_URL=postgresql://localhost/rivermind_test ios/test.sh
```

Add a Swift file by putting it in its folder: the app's folders are synchronized groups, so the project file does not change.

The app's protocol types are generated from the TypeScript (P5D.2). After changing `web/src/lib/protocol-v2.ts` or `web/src/lib/voice/signalling.ts`, write them again, and after a change to what the server sends in the recorded sessions, to the page's display code that the app ports (`hand-name.ts`, `bet.ts`, `faces.ts`, `replay.ts`, `safety.ts`, `wording.ts`'s card names, P5D.4; `lobby.ts`, P5D.6; `layout.ts` and `table.ts`, P5D.7), or to how the seeded practice table plays (the engine, the dealing, RiverMind Easy; P5D.3's `session.json`), write the fixtures the Swift tests read; Vitest fails while any of them is stale, and the Swift tests fail until the port says the same.

```sh
cd web
pnpm protocol:swift
pnpm ios:fixtures
```

**The look (P5D.5).** The app's tokens, cards, sprites, icon and launch colour are written by `pnpm art` from the site's own sources, never by hand ([docs/ios.md](docs/ios.md#the-look-p5d5)). After changing the palette, the kit's colours or the art, run `pnpm art` and then `pnpm ios:fixtures`, which draws the reference sheets the Swift tests compare the app's cards and sprites with in Chromium. The kit's components are snapshot-tested in the package; after a deliberate change to how one looks, record them again on this Mac and look at the new images before committing them. A debug build has the gallery, the app's `/style`, under the lobby's toolbar or at launch with `-gallery`.

```sh
cd ios/RiverMindKit
RIVERMIND_RECORD_SNAPSHOTS=1 swift test --filter KitSnapshotTests
```

**Old builds (P5D.11).** An app build stays on phones for weeks, so the server must keep serving every build from the oldest it names (`OLDEST_APP_BUILD` in `web/src/lib/server/api/site.ts`, sent in `GET /api/config` as `oldest_app_build`; an older build shows “Update RiverMind Poker”). Each build's session is recorded in `web/src/lib/server/api/app-sessions/build-<n>.json`: `AppSessionRecordingTests.swift` plays a fixed script through the app's own API client and table connection (every route it uses, a practice table played to two hands, a reaction, sitting out and in, a refill, its hands, a private table and its invite, and deleting the guest) and records each request with its answer and each socket frame, ids put by name. `app-sessions.spec.ts` replays every supported build's recording against the server in Vitest, so a server change that would break one fails before a deploy; normally the Swift test checks that the committed recording still matches what the build sends. A build that changes what it sends gets a new number (`AppBuild.number`, which `ios/test.sh` holds equal to `CURRENT_PROJECT_VERSION`) and its own recording:

```sh
RIVERMIND_RECORD_APP_SESSION=1 ios/test.sh package
```

**Hands, the bots and fairness (P5D.8).** “Your hands”, the replayer, the review at the table, the bots and the fairness screen read only what a page reads: `GET /api/hands`, `GET /api/hands/{id}` and `GET /api/config`, whose trained bots now name the published report their results come from (`report`, a path in the repository). The words the site's `/fairness` and `/bots` pages and the app both show (the table rules, how bots play, the simple bots, the caveats, how a model was measured) are in `web/src/lib/nl/content.ts`, which the pages render as they are; `ContentWords.swift` ports them and `pnpm ios:fixtures` holds the two together.

**Invite links open the app (P5D.8, P5D.8a).** The Node server serves `/.well-known/apple-app-site-association`, which tells iOS that the app opens a private table's invite (`/?invite=`) and no other link, when `RIVERMIND_APPLE_APP_IDS` names the app's ids (`<team id>.com.rivermindpoker.app`, comma-separated). The live web unit names `D9QMP3LP8H.com.rivermindpoker.app` (the owner's team, D-20); elsewhere the variable is unset and the path an ordinary 404. The app's half is the Associated Domains entitlement (`applinks:rivermindpoker.com`, in `ios/Config/RiverMind.entitlements`), which every build carries; automatic signing adds the capability to the App ID and its profiles, and `ios/release.sh` fails a release without it.

**The privacy policy, terms and support (P5D.15).** `/privacy`, `/terms` and `/support` are the site's pages (`web/src/routes/`), linked from the lobby and the foot of every content page (`PolicyLinks.svelte`), and from the app's lobby, which opens them in Safari's own view. The facts they state (how long the cookie and the access log last, how soon reports are reviewed, where to reach the operator) are in `web/src/lib/nl/policies.ts`; `policies.spec.ts` holds the first two to `auth.ts` and the Caddy site. A change to what the site keeps changes these pages and the privacy label in [docs/ios.md](docs/ios.md#what-the-app-sends-and-the-app-stores-questions-p5d15) with it.

**Versions and builds.** The app's version (`MARKETING_VERSION`, 1.0.0 for the 1.0 TestFlight release under D-34) is its own, not the site's: the minor goes up for a release with something new, the patch for a fix. The build number (`CURRENT_PROJECT_VERSION`, the `CFBundleVersion`) goes up by one for every build uploaded to App Store Connect, whatever the version, and is `AppBuild.number`, which the app names to the server (P5D.11): so every uploaded build has a session recorded in `web/src/lib/server/api/app-sessions/build-<n>.json` (`RIVERMIND_RECORD_APP_SESSION=1 ios/test.sh package`), and `ios/release.sh` refuses a build without one.

**A release build (P5D.15).** `ios/release.sh` builds the native voice's frameworks, archives the app with manual signing for the owner's team (`D9QMP3LP8H`, or `RIVERMIND_TEAM`), exports it for App Store Connect as an `.ipa`, and checks the app inside it: the bundle id, the build number, the microphone's usage description, no plain-HTTP exception, `WebRTC.framework`, the native voice's notices, the camera's purpose string (WebRTC.framework references the camera, ITMS-90683) and the `audio` background mode, no debug-only switch, an Apple Distribution signature, no `get-task-allow` and the Associated Domains entitlement. `ios/release.sh upload` then uploads the `.ipa` with `xcrun altool` (P5D.16, D-23). It signs with the Apple Distribution certificate in the login keychain (`33J7PT677Q` in App Store Connect) and the App Store profile “RiverMind Poker App Store Push” (`8QRF6QZ4R5`, made 2026-12-06 when adding the Push Notifications capability invalidated the first, “RiverMind Poker App Store”, `HKUZCU2KHC`), made through the App Store Connect API with the owner's key like the certificate on 2026-11-29 (the owner chose “the key only”), and uploads with that key: `RIVERMIND_ASC_KEY_ID=FL7FBMC22J` and `RIVERMIND_ASC_ISSUER=31251b25-f99d-4fa1-a9e9-3a88ca759691`, whose `.p8` altool finds in `~/.appstoreconnect/private_keys/` (it stays there, never in the repository, a log or a message). **Never pass `-allowProvisioningUpdates` or an `-authentication*` flag to `xcodebuild`:** with them it loaded the Apple ID signed in to Xcode, found its keychain entry invalid (“missing Xcode-Username”) and signed the owner out of Xcode every time, with the API key passed too. The script stops if Xcode's list of signed-in accounts shrinks across an `xcodebuild`. When the certificate or the profile expires (2027-11-29), make new ones the same way with the owner's approval. The archive and the export go to `ios/DerivedData/release/`, which Git ignores.

```sh
ios/release.sh
```

**Cutting a new version (P5D.17).** Under **D-42** (2026-12-09, reversing D-34's TestFlight-only release), the app is published on the App Store, unlisted since D-43 (reached only by its link, and released by the owner by hand), and submitted from an organization developer account since D-44 (Apple reviews a simulated-gambling app from no other): each version is listed and submitted with `node ios/appstore.mjs` (`version`, `listing`, `screenshots`, `build N`, `submit`), and TestFlight keeps every build. Agents upload TestFlight builds under D-23, as they push and deploy under D-21; the owner is asked only for what Apple asks of a person (a password, a code, an agreement). The App Store listing tooling in [`ios/appstore.mjs`](ios/appstore.mjs), plain Node with no packages (P7.8), uses the same API key as the upload (`node ios/appstore.mjs`, with `RIVERMIND_ASC_KEY_ID` and `RIVERMIND_ASC_ISSUER` set); it never touches Xcode's accounts. For each version:

1. Raise `MARKETING_VERSION` in the project (the patch for fixes, the minor for something new) and the build number (`AppBuild.number` and `CURRENT_PROJECT_VERSION`), and record the build's session (above).
2. Run `ios/test.sh` with the test database, then `ios/release.sh upload`. Once App Store Connect has processed the build (`VALID`, a few minutes), it is in TestFlight for the internal groups.
3. `node ios/appstore.mjs version X.Y.Z` makes the version (the first release is 1.0.0), `listing` sends `ios/AppStore/metadata/` (a later version also sends `metadata/en-US/release_notes.txt` as What's New), `screenshots` replaces the screenshots after `ios/screenshots.sh` remade them, and `build N` attaches the build.
4. `node ios/appstore.mjs status` must show a build, a complete listing, eight screenshots, the App Review contact and France left out; then `submit`. A version is released by itself once approved (`AFTER_APPROVAL`).
5. Raise `OLDEST_APP_BUILD` only when a server change has to break older builds (P5D.11), and delete the retired builds' recordings with it.

Set once and kept by App Store Connect: the price (free), the availability (every territory but France, Q-19), the age rating and the content rights, which the API set on 2026-12-01 ([docs/ios.md](docs/ios.md#what-the-app-sends-and-the-app-stores-questions-p5d15) has the answers), and two things the API cannot set: the privacy label (App Privacy, answered on the website from the same section) and the App Review contact, the owner's own name, phone and email, which `listing` reads from `~/.config/rivermind-poker/review-contact.json` (`firstName`, `lastName`, `phone` as `+1 …`, `email`) and which never goes in the repository.

**The listing and its screenshots (P5D.15).** `ios/AppStore/metadata/` holds the listing's fields as App Store Connect names them, and `ios/screenshots.sh` makes the screenshots into `ios/AppStore/screenshots/en-US/`: `ScreenshotUITests` against a fresh seeded site (`web/e2e/seeded-server.ts`, port 4390), in an iPhone 17 Pro Max simulator of its own (“RiverMind Screenshots”) with the status bar at 9:41 and full, checked to be 1320 × 2868, then in an iPad Pro 13-inch one (“RiverMind Screenshots iPad”) into `en-US/ipad/`, checked to be 2064 × 2752 (P5D.12), each against a fresh seeded site. It needs a built `web/`.

**iPad and landscape (P5D.12).** The table lays itself out by the size it is given ([docs/ios.md](docs/ios.md#ipad-and-landscape-p5d12)). `LayoutUITests` checks a nine-seat table upright and sideways with the app's other UI tests; to run them on an iPad, name a simulator of one (made if missing):

```sh
RIVERMIND_SIMULATOR="RiverMind iPad" RIVERMIND_DEVICE_TYPE=com.apple.CoreSimulator.SimDeviceType.iPad-Pro-13-inch-M5-12GB ios/test.sh app
```

```sh
ios/screenshots.sh
```

**Voice's MLS in the app (P5D.9).** The app's member of a table's voice group is [`ios/mls`](ios/mls/), a Rust crate on mls-rs that follows `web/src/lib/voice/group.ts` rule for rule, with a C interface for Swift and the Swift package [`ios/mls/swift`](ios/mls/swift/) (`VoiceMember`) over it. It needs Rust (rustup.rs); `ios/mls/rust-toolchain.toml` pins the version, which rustup installs on first use. `pnpm voice:mls` from `web/` builds the crate's driver and checks it against ts-mls in one group; `ios/mls/build-apple.sh` adds Rust's iOS targets and builds the XCFramework the Swift package links, whose tests then run on the Mac or in a simulator:

```sh
ios/mls/build-apple.sh
cd ios/mls/swift && swift test -Xswiftc -warnings-as-errors
xcodebuild test -scheme RiverMindMLS -destination 'platform=iOS Simulator,name=RiverMind Test'
```

**Native voice (P8.2).** [`ios/voice`](ios/voice/) is the app's native voice media: the prebuilt WebRTC M140 of mediasoup-client-swift 0.13.2, with libmediasoupclient and an Objective-C++ bridge (`ios/voice/bridge/`) compiled against that WebRTC's own headers, and the Swift package [`ios/voice/swift`](ios/voice/swift/) (`RiverMindMedia`) over it. `ios/voice/build-apple.sh` fetches every pinned source and the checksummed framework into `ios/voice/.deps/` (ignored; about 200 MB, once) and builds the two XCFrameworks into `ios/voice/swift/Frameworks/` in under a minute; no WebRTC is compiled. `ios/voice/frameworks.sh` runs it and the MLS member's `build-apple.sh` (both incremental); `ios/test.sh`, `ios/release.sh`, the cross-play scripts and `ios/voice/test.sh` run it first. `ios/voice/test.sh` starts a mediasoup Router with the site's SFrame listening at it (`web/voice/check/native-media-server.ts`, so `pnpm install` in `web/` first) and runs the package's tests in a simulator of its own (“RiverMind Media Test”), since WebRTC.xcframework has no Mac slice. Each device records a test tone instead of the microphone and measures what it plays (`RMMediaDevice(testToneHertz:)`), so the checks need neither a working microphone nor the Simulator's CoreAudio, which gave up starting the voice audio unit under a very heavy load; `RIVERMIND_NATIVE_ROOM_AUDIO=phone ios/voice/test.sh room` runs the room check on the app's own audio device instead (AVAudioEngine, the Simulator's speaker, a tone for the microphone). `ios/voice/notices.sh` writes the notices of what WebRTC builds in, for `licenses/native-voice.txt`; copy that file to `ios/RiverMind/third-party-notices.txt`, which the app ships. [docs/voice.md](docs/voice.md#native-voice-in-the-app-p82) has the design.

```sh
NICE=19 ios/voice/build-apple.sh
ios/voice/test.sh
```

The site's ts-mls 1.6.4 carries a patch (`web/patches/ts-mls@1.6.4.patch`) for the three places it departed from RFC 9420, which the check found ([docs/voice.md](docs/voice.md#mls-rs-and-ts-mls-in-one-group)); `pnpm install` applies it.

The app names itself to the server in a `RiverMind-Client: ios/<build>` header on every request and on the `/ws` handshake, and the server counts sessions, new guests, sockets and deletions by kind of client (`web/src/lib/server/api/clients.ts`) for P7.1. The header identifies nobody: every copy of a build sends the same value.

## CI

[The Test workflow](.github/workflows/test.yml) runs on every push and pull request, as jobs side by side (P6A.17):

| Job | What it runs | Runs when |
| --- | --- | --- |
| `changes` | [`.github/ci-changes.mjs`](.github/ci-changes.mjs) on the diff from the previous push, to say which of the others to run, then the tests of it, of `deploy/ci-status.mjs` and of `ios/appstore.mjs` (`node --test`, on the runner's own Node; P9.3c replaced their Python and pytest) | always |
| `web` | check, lint, Vitest with PostgreSQL, the engine and bot parity checks, the build: the quick job a deploy relies on | anything but the app's own files and prose |
| `e2e (<project>)` | Playwright in one of the six projects, each with its own build and PostgreSQL | the site in `web/` |
| `voice-check` | `pnpm voice:check` in all three browsers | voice's code, the voice service, the CSP, the lockfile |
| `voice-mls` | `pnpm voice:mls` | the MLS group, `ios/mls`, the ts-mls patch, the lockfile |
| `ios-package` | `ios/test.sh package` with PostgreSQL, on macOS | the kit, and the server and ported files it is tested against |
| `ios-ui` | `ios/test.sh app`, on macOS | the app's screens, UI tests, the kit's sources or native voice |
| `ios-mls` | `ios/mls` build and Swift tests, on macOS | `ios/mls/` |
| `rust` | rustfmt, clippy, `cargo test`, and the trainer, bundle reader, bots and evaluation against what Python recorded before it was deleted (P9.3, P9.3c) | `crates/` (`rule-hands.toml` included), `rules.json`, the registry, its page and reports, `champions.json` |

A push that changes only prose (`BUILD.md`, `AGENTS.md`, `README.md`, `CONTRIBUTING.md`, `docs/*.md` but `docs/models.md`, `licenses/`) runs `changes` alone. Every job runs for a new branch, a diff that cannot be read, or a change to the workflow or the script. A job left out has the previous push's result: its files are the same, and `deploy/ci-status.mjs` takes its result from there. So a file that a check reads from outside its own tree must be in the script's rules, or a change to it alone would leave the check out: Vitest reads the app's fixtures, its generated look and protocol and the Caddy site, and the Rust core's tests read `web/src/lib/champions.json` and `rules.json`. [`ci-changes.test.mjs`](.github/ci-changes.test.mjs) holds a case for each; add one with the rule.

## Deploy rivermindpoker.com

The site runs on the owner’s ubuntu-vm under the host's web platform contract (`/home/sawyer/github/ubuntu-vm-backup/docs/web-platform.md`). Caddy terminates HTTPS and proxies everything to `rivermind-poker-web.service`, the Node server running the current release from `/srv/rivermindpoker.com/current` on `127.0.0.1:4320` on Node 26 (`/opt/node-26/bin/node`): pages and assets, `/api/*` and the tables' `/ws`. Its tables are saved to PostgreSQL after every change and restored at start-up, so a restart or a deploy keeps every game, hands in progress included. After pushing `main`, update the live site with the following command.

```sh
ssh root@ubuntu-vm 'bash /home/sawyer/github/rivermind-poker/deploy/update.sh'
```

[The script](deploy/update.sh) deploys `origin/main` and fixes forward: there is no way back to an older release, so each release is checked as a candidate before it takes traffic. Outside the host's deploy lock, as sawyer, it archives the commit with `git archive` into `/home/sawyer/web-work/rivermindpoker.com-<commit>`, checks the champions on the host against the registry (`web/scripts/champions-verify.ts`, in Node since P9.3c), and runs the web suite from the frozen lockfile on the pinned Node and pnpm: check, lint, Vitest with the database tests on the test database, and the build, then builds the Rust addon that maps the champions' bundles (`pnpm native`, P9.3a) into `build/native/rivermind.node` with sawyer's rustup (Ubuntu's `rustup` package, Rust 1.99.1 from `crates/rust-toolchain.toml`, crates from `Cargo.lock`). The engine and bot parity checks are left to CI's `web` job, which runs them with the bundles mapped by the same addon. When GitHub's CI has already passed the commit's `web` job on `main` ([`deploy/ci-status.mjs`](deploy/ci-status.mjs), run with `node-26`, reads the public API, P6A.14), Vitest is not run again: the champions, check, lint and the build still are. `web` is CI's quick job (P6A.17): check, lint, Vitest with the database, the parity checks and the build, a few minutes after the push; the browsers, voice and the app are jobs of their own that the deploy does not wait for. A job the push left out ([CI](#ci) above) counts as the previous push's: the script goes back to the nearest earlier commit with a run and asks the same of it, provided the run's `changes` job passed. Anything but a clear pass (a job that failed, a run still going, GitHub out of reach) runs them as before, and the log's `suites:` line says which it did and why, and `1. build took` how long. The app's jobs (`ios-package`, `ios-ui`, `ios-mls`) do not decide it, since a deploy does not build the app. Deploys do not wait for CI: `RIVERMIND_DEPLOY_SUITES=always` runs the suites whatever CI says, and `RIVERMIND_CI_WAIT=1200` waits up to 20 minutes for a run still going, for a by-hand run only (pass either before `bash` in the ssh command). Without a token GitHub allows an address 60 requests an hour: a check makes two, three more for each earlier push it goes back to, and a wait asks again every 90 seconds; a used-up limit says so and runs the suites. Then, in one `with-deploy-lock` process as root, it

1. stages the release as `/srv/rivermindpoker.com/<UTC time>-<commit12>` (root-owned, read-only to the service) with `REVISION` (the full commit), `.node-version`, `package.json`, `build/`, `deploy/` and `drizzle/`;
2. dumps the database to `/var/backups/rivermindpoker.com/pre-migrate-<commit>.dump`, runs the release's `build/migrate.js` as the service's user with only `migration.env`, and checks Drizzle's journal has every migration of the release;
3. starts the release from its own directory under a copy of its unit, `rivermind-poker-web-candidate`, on a free port in 4400-4499 with `RIVERMIND_CANDIDATE=1`: it connects to the real database as the web role, loads the champion and checks every saved table can be restored, but never restores, deals or saves one, so it is safe beside the live server. [`deploy/smoke.sh`](deploy/smoke.sh) checks its `/healthz` (the commit, the database, the tables, the champion), the main pages, a 404 and the headers, and the candidate is stopped. Its `memory:` line gives the candidate's peak and splits what it holds into its own memory and page cache: the server hashes every bundle file as it starts, and a unit is charged for the page cache it is the first to read, so the candidate reads back whatever the host has dropped of the bundles' 3 GiB since they were last read, and its peak grows by that much (1,281 MiB at both deploys of 2026-12-09, 260 MiB of it its own and 896 MiB page cache, against 389 MiB the day before on the same server code; 3 GiB on 2026-12-06). The deploy's own build is enough to drop them: every bundle page was in the cache twelve minutes before the second of those deploys began. Only a rise in "its own" is the server using more memory. Then it derives the voice key from the session secret into root-only `/var/lib/rivermind-poker/voice-key` (as a dynamic user, from the release's `voice.js derive-key`) and checks the voice service the same way: `rivermind-poker-voice-candidate`, on loopback and two free ports in 4400-4499, must answer `/healthz` and refuse a socket from another origin (`update.sh voice-candidate RELEASE` runs this alone, inside `with-deploy-lock`);
4. installs the unit if it changed, switches `current` atomically and restarts the Node server;
5. waits for `/healthz` on the live port to report the commit, runs the smoke check there, and checks with `web-live` that the running process is the new release on `/opt/node-v26.13.1-linux-x64/bin/node`;
6. installs the voice unit if it changed, allows UDP and TCP 3478 in `ufw`, loads the cap on TCP connections to 3478 from one address ([`deploy/voice-firewall.nft`](deploy/voice-firewall.nft)) if it changed or is not loaded, and restarts `rivermind-poker-voice` only if its unit, its key or `build/voice/` changed or it is not running, so a deploy that does not touch voice leaves conversations alone; then checks its `/healthz` and `web-live`;
7. installs the [Caddy site](deploy/rivermindpoker.com.caddy) with `caddy-apply` if it changed;
8. logs `rivermindpoker.com <commit> live` and runs the smoke check on https://rivermindpoker.com, which also checks that the site offers voice and that `/voice` reaches the voice service.

Any failure stops the deploy and says which step failed. Before step 4 the previous release is still serving. After it, the new release is live: read `journalctl -u rivermind-poker-web` (or `rivermind-poker-voice`), fix it in a new commit and deploy again. The five newest releases are kept as evidence, and so is the one the voice service runs from. What is live is what `/healthz` and `sudo /home/sawyer/github/ubuntu-vm-backup/bin/web-live rivermind-poker-web.service` report, never the checkout.

**Deploying a champion** (under the standing approval to deploy, D-21). A champion reaches the site in three steps. Promote it on the training machine (`blueprint promote`, [docs/bots.md](docs/bots.md#promotion-and-the-registry-p55)), which records it in the registry and in `web/src/lib/champions.json`. Copy `artifacts/models/<name>` to `/srv/rivermind-poker/models/champions/` on ubuntu-vm and compare its hashes ([the commands](docs/bots.md#where-models-are-kept)); that is server setup (D-10) and changes nothing players see. Then, with the owner's approval, push and deploy as usual. `update.sh` runs `web/scripts/champions-verify.ts` against that directory and stops before the site changes if a file is missing or differs. The web unit sets `RIVERMIND_MODELS`, and after the restart the script warns if `/api/config` does not offer RiverMind Hard. A table playing the old champion's seat simply meets the new one in its next decision. To withdraw a champion, deploy a release whose registry does not name it; its tables then play on against RiverMind Easy.

The [voice unit](deploy/rivermind-poker-voice.service) runs `build/voice/voice.js` of the current release as another dynamic user, with the web unit's sandbox and more (`SystemCallFilter=@system-service`, `ProtectProc=invisible`, `ProcSubset=pid`, `PrivateUsers=yes`), `SocketBindAllow=` for exactly its three ports (TCP 4323, UDP and TCP 3478) and the platform's 256 MB and 512 MB limits. It reads the voice key as a credential, never the session secret, and announces the address `rivermindpoker.com` resolves to, looked up again every minute. It is the one RiverMind process that listens beyond loopback (D-15). Caddy carries `wss://rivermindpoker.com/voice` to its signalling port (P4C.9); the audio goes straight to 3478. Before it starts, the unit loads a small nftables table of its own, `inet rivermind_voice` ([`deploy/voice-firewall.nft`](deploy/voice-firewall.nft)), which refuses a 33rd TCP connection to 3478 from one address: mediasoup keeps an idle connection open, and nothing else could close it. `nft list table inet rivermind_voice` shows the table and counts its refusals.

The web unit runs as a dynamic user with no access to the checkout or to anyone's home, and owns no file on the host. It gets `DATABASE_URL` from `/etc/web-apps/rivermind_poker/web.env` and the session secret as a systemd credential (`LoadCredential=`) from root-only `/var/lib/rivermind-poker/secret`, the file the first table server made, so guests stay signed in. Its limits are 3 GB (`MemoryHigh`) and 4 GB (`MemoryMax`, D-17); with memory-mapped bundles (`rivermind.node`, P9.3a) the live process uses about 282 MiB RSS.

**Sign in with Google** (P11.1) is off until the unit finds a Google OAuth client in root-only `/etc/web-apps/rivermind_poker/google.env` (`RIVERMIND_GOOGLE_CLIENT_ID=…` and `RIVERMIND_GOOGLE_CLIENT_SECRET=…`, mode 0600; an optional `EnvironmentFile=-`, apart from `web.env`, which `setup-database.sh` rewrites). The client is a Google Cloud "Web application" client whose authorized redirect URI is `https://rivermindpoker.com/api/auth/google/callback`; the site asks only for the `openid` scope. Adding the file needs a restart of the web unit (or the next deploy); its log says `Sign in with Google is offered`. Locally and in the tests, `web/src/lib/server/api/oidc.testing.ts` is a stand-in provider, and `google.ts` names the variables that point the server at it.

**Push notifications** (P11.5, [`push.ts`](web/src/lib/server/api/push.ts)) are opt-in per browser on `/settings`: a turn about to run out (10 seconds before its final deadline) while every socket of the player at that table is gone or reports the page hidden (`visibility` messages), a friend request, and a friend's invite to a table; each can be turned off, with at most one of a kind per 20–30 seconds and 30 an hour per player. Web Push is sealed to each browser (RFC 8291) and signed with VAPID (RFC 8292) by [`push-crypto.ts`](web/src/lib/server/api/push-crypto.ts), on `node:crypto` alone and held to RFC 8291's example; it is offered only when the unit finds `RIVERMIND_VAPID_PUBLIC_KEY`, `RIVERMIND_VAPID_PRIVATE_KEY` and `RIVERMIND_VAPID_SUBJECT` in root-only `/etc/web-apps/rivermind_poker/push.env` (made once on the host with `node -e` on `newVapidKeys()`, mode 0600; replacing the keys orphans every subscription). Endpoints are accepted only at the browsers' push services (`PUSH_SERVICES`). The page's `src/service-worker.ts` only shows notifications, caches nothing, and is registered only when a player turns them on. The app's notifications (`ApnsSender`; `AppPush` in the kit, opt-in on the app's Settings sheet) are on since 2026-12-06: the unit reads the owner's APNs key (key `9VYX5BSQ85`, team `D9QMP3LP8H`, Sandbox & Production, team-scoped) from root-only `/etc/web-apps/rivermind_poker/apns.env` (`RIVERMIND_APNS_KEY_ID`, `_TEAM_ID`, `_BUNDLE_ID` and `_KEY_P8_BASE64`, the .p8's PEM in base64 on one line; `_KEY_FILE` names a .p8 file instead), and without it the app offers none. The app sends its device token with `sandbox: true` from a debug build, kept as kind `apns_dev` and sent to `api.sandbox.push.apple.com`; a release's goes to `api.push.apple.com`. A token is forgotten on a 410 or a 400 that names it bad (`BadDeviceToken`, `DeviceTokenNotForTopic`), never on a refusal that is the host's mistake. The app is signed with `aps-environment` (development in `ios/Config/RiverMind.entitlements`, production from the App Store profile, which `release.sh` checks); `push.spec.ts` holds the sender to fake HTTP/2 APNs servers. The app tells a table it is off screen (`visibility`) only while voice keeps its socket in the background; otherwise its socket closes there and the player counts as away.

The site database is set up once with [`deploy/setup-database.sh`](deploy/setup-database.sh), run as root on ubuntu-vm. It is safe to rerun and keeps existing passwords. It creates PostgreSQL roles for an owner, migrations, the web service and tests, plus the `rivermind_poker` and `rivermind_poker_test` databases, the site's `app` schema and the `drizzle` schema where `pnpm db:migrate` records migrations (both owned by the owner role), and pg_hba rules for 127.0.0.1. Credentials go in root-only `/etc/web-apps/rivermind_poker/web.env`, `migration.env` and `test.env`. `update.sh` runs the web suite's database tests against the test database with `test.env`, migrates the site database with `migration.env` before the candidate, and stops if an env file or the session secret is missing. The script edits `pg_hba.conf` itself, which predates the host's `bin/provision-app-database`; a new database on this host is provisioned with that instead.

**Backups and restore** (P7.2). The site's data is backed up by the host's own backups, in ubuntu-vm-backup (`docs/BACKUPS.md` there), not by anything of this repository's. Its daily job (07:30 UTC) dumps `rivermind_poker` with `pg_dump --format=custom --create` along with every other database, keeps the serving release and the units, Caddy fragment and root-only env files and secrets, uploads the data to the restic repository `ubuntu-vm-backup` in the owner's Backblaze B2 bucket (30 daily, 12 weekly and 24 monthly snapshots), then downloads that snapshot again, restores every database into a throwaway cluster and reads every table, and starts the recovered release's voice service, before it publishes. The champions and card tables under `/srv/rivermind-poker/models` (about 2.3 GB) have their own daily restic repository, `rivermind-models` (08:30 UTC, `docs/MEDIA-BACKUP.md` there), with `artifacts/models` on the training Mac as the first copy. Each deploy also leaves a dump of the database from before its migration in `/var/backups/rivermindpoker.com/`. [`deploy/restore-drill.sh`](deploy/restore-drill.sh) is the site's own check on top: as root on ubuntu-vm, inside `with-deploy-lock` (it takes it), it fetches `rivermind_poker.dump` from the latest off-site snapshot (checked against the manifest's SHA-256) or takes a dump file it is given, restores it onto a scratch database, checks that every migration is recorded and every player's ledger entries add up to their balance, prints each table's rows beside the live database's, has the serving release's `moderation.js` read it, and drops it. Putting the live database itself back to a dump is ubuntu-vm-backup's procedure (`docs/RESTORE.md` there, “Partial restores”), with `rivermind-poker-web` stopped; the open tables then come back as the dump saved them. A restart is quick: the server listens about 4 s after systemd starts it, 3 s of it checking the champions' bundles, and a page at a table is back on its hand about 7 s after the restart (`site.live.ts` prints it).

**Load test** (P7.3). [`deploy/load-test.sh`](deploy/load-test.sh), run by hand as root on ubuntu-vm inside `with-deploy-lock`, starts a staging copy of the current release (or one it is given) beside the live site: the live unit with port 4490, no voice, a session secret of its own and a fresh database, `rivermind_poker_test_r1_load`, which the test role's `pg_hba` line already admits and which it drops afterwards. It keeps the live unit's memory limits and serves the live champions. It then runs [`web/scripts/load-test.ts`](web/scripts/load-test.ts) against it, which needs only Node 26: 100 guests at 20 tables of six and nine seats with RiverMind Hard, Medium and Easy as the bots, thinking 0.5 to 2 s before each action, and after a minute P6A.5's burst, 300 guests who each start practice, play two hands and close the tab, 40 at a time, while 30 shared heads-up tables are made and joined. Each guest has its own session from its own address, sent as `X-Forwarded-For`, which the site trusts only from loopback, as behind Caddy, so no limit is lifted for the test; it is never run against the live site from outside, where every guest would share one address. It times every action from the moment it is sent to the view that shows it, reads the unit's memory every five seconds, and prints the percentiles, refusals, errors and memory (`--out` writes them as JSON; the script's header lists its options). To run it, copy `deploy/load-test.sh` and `web/scripts/load-test.ts` to the host with their folders (`COPYFILE_DISABLE=1`), then `with-deploy-lock bash deploy/load-test.sh -- --minutes 7`.

After a deploy, `pnpm e2e:live` from `web/` checks the site’s headers, plays a hand at 2, 6 and 9 seats, sits out, comes back and rebuys, and, where the site serves a champion, practises against RiverMind Hard, changes to RiverMind Easy and opens its evaluation, and takes the P5.9 journey as a new guest ([`journey.live.ts`](web/e2e/journey.live.ts): practice in one click, RiverMind Hard, a finished hand opened from its result, another hand, the wallet unchanged). Where the site offers table voice it also puts guests in voice ([`voice.live.ts`](web/e2e/voice.live.ts), P4C.9): two at a private table, at desktop and phone sizes, join with fake microphones through the site's `/voice` and the public media port, see one voice code, hear each other, and mute and unmute; then three people in Chromium, Firefox and WebKit share one table, and the two who stay move to a new code when the third leaves. Each person there is a browser of their own ([`e2e/voice.ts`](web/e2e/voice.ts)), and on a Mac the Chromium person only listens, since its fake microphone does not work there. With `LIVE_RESTART_COMMAND="ssh root@ubuntu-vm systemctl restart rivermind-poker-web"` it also restarts the server mid-hand and checks the hand continues. Set `LIVE_URL` to smoke-test another deployment.

For bot changes, record the rules, seat count, training settings, checkpoint and evaluation opponent along with results. For engine changes, add a reproducible hand or action sequence that exercises the rule. Run the full suite before proposing a change to `main`.

## Project history

RiverMind's first commit preserves the copied source, including the original research scripts and visualization experiments. The next commit establishes the active project layout. Historical experiments can be inspected without installing their dependencies. Run `git ls-tree --name-only 0cca63f` to browse the snapshot.
