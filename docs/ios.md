# The iPhone app

RiverMind Poker as a native iPhone app (D-19, Phase 5D in [BUILD.md](../BUILD.md#phase-5d--native-ios-app)). It is one more client of the same server: people in the app and in any browser share tables, invites and end-to-end encrypted table voice. This file is the design (P5D.1), kept as the app is built. CONTRIBUTING.md says how to build and test it, and AGENTS.md holds its conventions.

**Where it stands** (2026-11-29): the skeleton (P5D.1), the protocol (P5D.2), the server's part (P5D.11: old builds, deleting the guest, counts by client), the look (P5D.5: the site's tokens, deck, sprites and icon, drawn natively from what `pnpm art` writes, and a debug gallery) the lobby (P5D.6), the table (P5D.7), and the hands, the replayer, the bots and fairness (P5D.8), table voice over the site's own voice code (P5D.10), accessibility and the settings (P5D.13), and what the App Store asks for (P5D.15: the privacy policy, terms and support on the site, the privacy label, age rating and export answers below, the listing, its screenshots and a release archive). The app builds, launches in the iOS Simulator, makes or renews its guest with `POST /api/session`, keeps the session in the Keychain, and opens to the native lobby: one-click practice against each labelled bot, the wallet, the open tables with quick seat and the filters, sitting down and the waitlist, a new table of the guest's own, private tables shared through the share sheet, and a friend's invite; and the native table at 2 to 9 seats, with the action panel, the seat tools, reactions, the rebuy and the refill, the hand log and the seat menu's mute, block and report. RiverMindKit has every protocol v2 and voice signalling type, generated from the TypeScript, an API client for every route below, and the page's display logic (P5D.4): hand names and the evaluator, bet sizes and labels, the hand log's and the pots' lines, seat words, faces, replay steps and card names, each matching the page on a fixture the TypeScript writes, and the table connection (P5D.3), which follows a table, acts on its views and rejoins by itself after a drop, a restart of the server, a move between networks and a return from the background. The app also lists the guest's hands and replays any of them, reviews a finished hand over the felt without leaving the seat, and shows the bots with their published results and the rules and fair dealing. Voice joins, shows the voice code, mutes, leaves and ends cleanly in the background (P5D.10); what needs a real iPhone (AirPods, a call, NAT64) waits for P5D.16. Invite links that open the app need the Associated Domains entitlement, and the export for App Store Connect needs command-line Xcode to reach the developer account (P5D.15, CONTRIBUTING.md). A debug build launched with `-practice` sits at the practice table at once.

## What the app is made of

```text
ios/
  RiverMind.xcodeproj/      the app and its UI tests, with folder-synchronized groups
  RiverMind/                the app target: screens only (SwiftUI)
    Assets.xcassets/        the icon, the launch screen's colour and the accent, written by `pnpm art`
  RiverMindUITests/         XCUITest, against a local Node server
  RiverMindKit/             a Swift package: everything that is not a screen
    Sources/RiverMindKit/   protocol and API types, the API client, models, ported display logic,
                            and in Look/ the kit: its tokens and art (written by `pnpm art`) and components
    Tests/RiverMindKitTests/  Swift Testing, run by `swift test` on a Mac
    Fixtures/               what the TypeScript writes for the tests, the art's reference sheets,
                            and the kit's snapshots
  Config/Info.plist         what every build adds to the generated Info.plist (the launch screen)
  Config/Debug-Info.plist   the same for debug builds, with plain HTTP to a local server
  test.sh                   the app's checks, as CI runs them
```

- **The package holds the logic.** Protocol and API types, the API client, the table connection, the models behind each screen, voice and everything ported from the page live in `RiverMindKit`. `swift test` runs them on this Mac without a simulator, in a second or two. The app target holds SwiftUI views and nothing a test needs to reach.
- **The kit is in the package too.** The site's look as SwiftUI components (`Look/`: cards, buttons, frames, fields, the felt) is in `RiverMindKit` rather than the app, so its snapshot and parity tests reach it; the app's screens are built from it.
- **The app target holds the screens.** Its folders are synchronized groups (`PBXFileSystemSynchronizedRootGroup`), so adding, moving or deleting a Swift file changes no line of `project.pbxproj`. The project was made once with XcodeGen 2.48 and is now edited as Xcode edits it; no generator is needed to build it.
- **Swift 6 throughout,** with strict concurrency. The app target isolates to the main actor by default (`SWIFT_DEFAULT_ACTOR_ISOLATION`); the package states its isolation explicitly. Warnings are errors in both, and `ios/test.sh` also fails on a warning in the app's sources that the compiler keeps a warning whatever the flag (a concurrency diagnostic about an API imported with `@preconcurrency`, such as XCTest's).
- **Dependencies.** None yet. Each one added is pinned to an exact version through Swift Package Manager, with `Package.resolved` committed, and its license recorded in `licenses/` (Q-14). No analytics, crash-reporting, advertising or attribution SDK, ever (Q-6).
- **Which server.** A release build talks to https://rivermindpoker.com alone. A debug build talks to the server that `RIVERMIND_SERVER` names, an origin such as `http://127.0.0.1:4380`, and otherwise to the live site. The Simulator shares this Mac's loopback, so a debug build reaches `pnpm start` there, and only a debug build's Info.plist allows plain HTTP to a local address (`NSAllowsLocalNetworking`).
- **Identity** (D-20): the name RiverMind Poker, “RiverMind” under the icon, the bundle id `com.rivermindpoker.app` (UI tests `com.rivermindpoker.app.uitests`), version 1.0.0 (build 2 since P6.2's stats; build 1 was the first upload). The project names no development team, so CI and the Simulator need none; `ios/release.sh` signs with the owner's team, which Xcode's signed-in account gives (D-23).

## The oldest iOS: 26

The app supports iOS 26 and later. iOS 26 is the oldest version whose APIs the design needs:

- **Liquid Glass.** The native look the owner asked for is iOS 26's: its materials (`glassEffect`), toolbars and tab bars. An app for older versions would carry a second look of its own on them.
- **SwiftUI's own web view** (`WebView` and `WebPage`, iOS 26). P5D.9's second voice candidate runs the site's voice code in a hidden web view, and content pages a player opens to read may be web views; on iOS 26 neither needs UIKit.
- **Observation as a sequence** (`Observations`, iOS 26), which lets the socket and voice loops follow `@Observable` state without Combine.
- **Reach.** On 2026-11-27 iOS 27 is current and iOS 26 is the major version before it; the two cover the iPhones in use that get updates. iOS 26 runs on the iPhone 11 and later and the second-generation iPhone SE and later.

The package also builds for macOS 26, only so that `swift test` runs on a Mac. The app runs on an iPhone, upright or held sideways, and on an iPad in every orientation, split view and Stage Manager (`TARGETED_DEVICE_FAMILY` 1,2, P5D.12).

CI builds with Xcode 26.6 (Swift 6.2), the newest stable Xcode on GitHub's `macos-26` runner, and this Mac with Xcode 27.2 (Swift 6.4). The package's `swift-tools-version` is 6.2 for that reason, and code must build with both.

## What the app uses of the server

The app speaks exactly what a page speaks. Nothing on the server is for the app alone except what the App Store needs (the old-build check and deletion of a guest's data, P5D.11, and the site association file, P5D.8), and a browser sees no change.

**The HTTP API** (`/api/*`), with JSON bodies and no `Origin` header, which the server accepts from a client that is not a browser (`originAllowed`):

| Route | Used for | Step |
| --- | --- | --- |
| `GET /api/config` | protocol version, bots with their evaluations, seat counts, stakes, reactions, the practice stack, the oldest app build served | P5D.1, P5D.11 |
| `POST /api/session` | make or renew the guest, and its `rm_session` cookie | P5D.2 |
| `DELETE /api/guest` | delete the guest and their data | P5D.11 |
| `GET /api/wallet` | the play-chip balance and top-up rules | P5D.6 |
| `GET /api/tables`, `POST /api/tables` | the open tables, and a new one | P5D.6 |
| `POST`, `DELETE /api/tables/{id}/seat`, `/waitlist` | sitting down and waiting, and giving either up | P5D.6 |
| `POST /api/quick-seat`, `POST /api/practice` | quick seat and one-click practice | P5D.6 |
| `GET /api/invites/{code}` | a private table's invite | P5D.6, P5D.8 |
| `GET /api/hands`, `GET /api/hands/{id}` | “Your hands” and the replayer | P5D.8 |
| `GET /api/stats` | the stats on “Your hands” (from build 2) | P6.2 |
| `GET`, `PUT /api/relations`, `DELETE /api/relations/{ref}`, `POST /api/reports` | mutes, blocks and reports | P5D.7 |
| `GET /api/voice`, `POST /api/tables/{id}/voice` | whether voice is offered, and a voice token | P5D.10 |

Requests stay within the API's and Caddy's rate limits; P5D.2 checks each route the app uses against them.

**Protocol v2 on `/ws`**, a WebSocket that the session cookie authenticates at the handshake. The app sends `hello`, `join_table`, `leave_table`, `sit`, `sit_out`, `sit_in`, `rebuy`, `act`, `refresh` and `react`, and reads `welcome`, `table` (a view and its events), `left_table`, `table_closed`, `reaction` and `error`. `web/src/lib/protocol-v2.ts` is the source; P5D.2 generates the Swift types from it.

**Voice signalling v2 on `/voice`**, a second WebSocket, which a 60-second voice token from the API admits (D-15, [docs/voice.md](voice.md)): `hello`, `group.create`, `group.commit`, the transport, producer and consumer requests, `status`, the notices, and the close codes in `CLOSE`. `web/src/lib/voice/signalling.ts` is the source.

**The types are generated** (P5D.2). `pnpm protocol:swift` (`web/scripts/protocol-swift.ts`) reads `protocol-v2.ts` and `signalling.ts` with TypeScript's parser and writes `ProtocolV2.swift` and `VoiceSignalling.swift` into RiverMindKit's `Protocol/`:

- An interface or object type becomes a struct with explicit coding: a required `x: T | null` is written as null, and an optional `x?: T` is left out when nil. An optional field that may also be null (`x?: T | null`) is left out unless the struct's `nulls` names it; decoding fills `nulls` with the fields that came as null, so every message encodes back to what came. The server tells the two apart: a new table's missing `bots` means the default bot, a null one no bots.
- A union of strings becomes an open type: its known values are static members, `known` lists them, and any other value decodes as itself.
- A union of messages tagged by `type` or `notice` becomes an enum; `ServerMessage` and `VoiceNotice`, which the app reads, have an `unknown` case that keeps the message whole.
- A required literal (`type: 'act'`, `protocol: 2`) is a constant, written and not stored. A number is an `Int` unless the generator lists it as fractional (times, durations and rates). mediasoup's parameters are `JSONValue`, handed on as they came.
- Voice requests conform to `VoiceRequest`, which names their response; `VoiceEnvelope` adds the `id` and `type`, and `VoiceAnswer` gives the response of the request it answers, or a `VoiceRefusal`. These envelopes are written by hand, since an answer's shape depends on its request.

`ios/RiverMindKit/Fixtures/protocol.json`, written by `pnpm ios:fixtures`, holds every socket message and HTTP body of the two sessions recorded from the retired `serve-nl` (the table session's messages come from replaying it, checked against the recording's digests). The Swift tests decode each as its type and encode it back to the same JSON, compared parsed. Vitest fails while the Swift or the fixture is stale.

**Reading a newer server.** An app build stays on phones for weeks, so it must read what a newer server sends: unknown fields are ignored, and an unknown event kind, error code, reaction or bot kind decodes as itself and is shown generically (`Reaction` in `Config.swift` is the pattern).

**Old builds** (P5D.11). The server names the oldest build it serves in `GET /api/config` (`oldest_app_build`, from `OLDEST_APP_BUILD` in `site.ts`; pages ignore it). The app reads the config before it makes a guest, and a build older than that shows “Update RiverMind Poker” instead of the lobby (`LobbyModel.State.updateNeeded`; the App Store link comes with Q-13). The other half is the server's: every build still served has its session recorded in `web/src/lib/server/api/app-sessions/build-<n>.json` by `AppSessionRecordingTests.swift`, through the app's own client and connection, and `app-sessions.spec.ts` replays each against the server in Vitest, which the deploy runs. Each request must get the status the build got, and every answer and socket message must still hold each field the build always saw, with a JSON type it saw it take; new fields and new kinds of message are free. Planted changes, a config field renamed and a view's `time_bank` renamed, failed it. A build that changes what it sends gets a new `AppBuild.number` (its `CFBundleVersion`) and a recording of its own; raising `OLDEST_APP_BUILD` retires the recordings below it.

**Which client.** The app sends `RiverMind-Client: ios/<build>` with every request and on the `/ws` handshake, and the server counts new guests, sessions, sockets and deletions by kind of client (`clients.ts`), for the aggregate counts of P7.1 and P7.1a. The value is the same for every copy of a build, so it identifies nobody (Q-6).

## The guest's session

The site's guest is a signed `rm_session` cookie (`HttpOnly`, `SameSite=Lax`, 180 days, renewed when it is a day old). The app keeps it the same way a browser does, except that it keeps it in the **Keychain** rather than a cookie store:

- `APIClient` uses an ephemeral `URLSession` that stores no cookies, and handles `rm_session` itself: it sends `Cookie: rm_session=…` with each request and on the `/ws` handshake, and stores the value of every `Set-Cookie: rm_session=…` it is given, which is how a renewal arrives.
- The item is a generic password for the service `com.rivermindpoker.app` and the server's origin as its account, so a debug build's local guests never mix with the live one. It is `kSecAttrAccessibleAfterFirstUnlock`, so a table and voice in the background (Q-16) can reconnect with the screen locked, and not synchronizable, so it stays on this phone.
- It survives a relaunch and an update (a UI test relaunches the app and finds the same guest). Keychain items have also survived deleting and reinstalling an app, which keeps the guest's chips; that is iOS's behaviour, not a promise. In the iOS 27.2 Simulator on 2026-11-27 it did: after `simctl uninstall` and `install`, the app was the same guest with the same chips.
- A 401 means the session ended (it expired, or the server's secret changed): the client makes the guest again with `POST /api/session` and asks once more, as a page's reload does. A 429 is reported with its `Retry-After` and never retried. The client asks once for each thing a person does, as a page does, so it stays within the API's limit (a burst of 60 requests, then 2 a second, per guest) and Caddy's (30 new guests, tables and practice tables, and 60 seatings, a minute per address); a test walks every route against a local server in under 30 requests.
- The app's guest is not the browser's (Q-15): the app says so where a player would look for their chips.

## Deleting the guest

App Review's guideline 5.1.1(v) asks for a way to delete one's data, and the site offers the same (P5D.11): “Delete this guest” in the app's lobby and the “Your guest” page (`/guest`) on the site, each asking twice, call `DELETE /api/guest` with `{"confirm": true}`. The rule, in `Tables.deleteGuest` and `Site.erase`:

- **At once,** the guest is marked deleted (`players.deleted_at`), so no session or socket opens as them; the answer clears the cookie, and the app forgets its Keychain item and its table. Their open sockets are told `unauthorized` and closed, their practice table closes, they give up held seats and waitlist places, and they leave every seat.
- **A hand under way** keeps their seat until it ends, as any leaving player's does: they check or fold till then. Its chips come back to their wallet as every departure's do, so every ledger adds up throughout. The answer says `erased: false` then.
- **Once no table seats them,** their data goes: in the hands they played their seat becomes the player `deleted` named “Former guest”, the same for every deleted guest so their hands cannot be tied together, and the hands stay whole for the others dealt into them; the safety signals that name them go; and their row goes, taking by `ON DELETE CASCADE` their wallet and ledger together, their reports (made and received), mutes, blocks and voice suspension. Each part can be done again, so a restart part-way finishes the job (`Tables.start` reads the guests still marked).

`deletion.testing.ts` checks it in memory and on PostgreSQL, a guest in a hand under way included.

## The table connection

`TableConnection` (`RiverMindKit/Table/`, P5D.3) is the app's side of `/ws`, ported from what the page's `NlConnection` does on its socket, and held to it by tests that follow `connection.spec.ts`:

- **Hello, join, the newest view.** Following a table opens a socket with the session cookie and no `Origin`, says `hello` and `join_table`, and keeps the newest `table` view; the log keeps each event with the name in its seat when it happened (`whoWas`). The followed table is kept in `UserDefaults` per server, so a relaunch rejoins it, as a page keeps it in `localStorage`.
- **One action at a time, on the view's `seq`.** An action carries the view's `seq` and waits for the table's answer before another may go. A refused one is shown, and the connection asks for a fresh view (`refresh`) and never sends the action again: the guest decides on the new view. A flood (`rate_limited`) or `not_seated` asks for nothing. `unknown_table` and `table_closed` forget the table; `unauthorized` forgets the guest too.
- **Rejoining.** A dropped socket tries again after 1, 2, 4 and then 8 seconds, as the page does, and a view resets the wait. Frames go out one after another in the order they were sent.
- **The app's life (Q-16).** In the background, unless table voice keeps it (`keepsConnectedInBackground`, which 1.0 never sets: its web-view voice ends in the background, D-24, and native voice that keeps going is P8.2), the connection lets go of the socket and keeps the table; back in the foreground it rejoins at once. A passing `inactive` (Control Center, a call's banner) changes nothing. `NetworkWatcher` (`NWPathMonitor`) reports a move to a new usable path, such as Wi-Fi to cellular, and the connection rejoins at once on it rather than waiting for the old socket to time out; losing the network altogether is left to the backoff. The app wires both from SwiftUI's scene phase.

Three checks run it for real. `TableConnectionSessionTests.swift` plays the seeded practice table (`web/e2e/seeded-server.ts`, seed 27, which `ios/test.sh` starts) through a real `URLSession` socket: check or call at every turn, refill once out of chips, two more hands. It must see what a TypeScript client saw on the same site (`ios/RiverMindKit/Fixtures/session.json`, written by `pnpm ios:fixtures` from `web/src/lib/server/api/ios-session.spec.ts`, which plays two fresh sites and expects the same record from both), from the second hand on, since the first may be dealt before either client joins, and the guest's own seat must be connected in its first view (`Tables.join`). `TableConnectionRestartTests.swift` kills the server mid-hand, as a crash would, and starts it again on the same PostgreSQL database (`web/e2e/restart-server.ts`, which `ios/test.sh` starts when `RIVERMIND_TEST_DATABASE_URL` names a test database; CI's `ios` job starts a PostgreSQL 18 of its own for it, P6A.11): the connection rejoins by itself with the hand, its board, its pot, the guest's cards and the turn intact, and plays on. And a UI test sends the app to the background with the home button and back, and sees the table rejoin.

## Ported with parity, or drawn natively

The server is authoritative (D-2): the app decides nothing about cards, turns or chips. What it computes only to show is ported from the page and held to it by fixtures the TypeScript writes (`pnpm ios:fixtures`, P5D.4), as the engines are held to each other.

| Ported to Swift, with fixtures from the TypeScript | Drawn natively in SwiftUI |
| --- | --- |
| protocol v2, the API bodies and voice signalling: generated types (P5D.2) | every screen and control |
| `hand-name.ts` and the browser-safe evaluator in `src/lib/engine` (`HandName`, `Evaluator`) | the table at 2 to 9 seats, its seats, cards and bets placed by the ported layout (P5D.7) |
| `layout.ts`: the places of 2 to 9 seats on the tall and wide maps, the side each faces, where each bet goes, and the turn's clock (`TableLayout`, P5D.7) | the pods, the guest's seat and the clocks' bars |
| `table.ts`: who is named where, the lines in the dock and the join panel, what an empty seat offers, and when the rebuy, the refill and the review are offered (`TableWords`, P5D.7) | the zone, the sheets and the menus |
| `bet.ts`: bet and raise sizes, presets, button labels, the hand log's lines and the pots' lines (`Bet`) | the action panel, slider and haptics |
| `replay.ts`'s steps (`Replay`) | the replayer's controls |
| `faces.ts`: bot labels, pod names, avatars, chip colours, a seat's status word and spoken label, and the evaluation lines (`Faces`) | the cards and sprites, from the shapes `scripts/art/` draws (P5D.5; below) |
| `wording.ts`'s card names, `replay.ts`'s short cards and `safety.ts`'s reactions and report reasons (`Wording`, `Safety`) | animations, with Reduce Motion |
| what `connection.svelte.ts` does: hello, `seq`, errors, rejoining (`TableConnection`, P5D.3; above) | the voice panel (P5D.10) |
| `ActionPanel.svelte`'s amount: the minimum each turn, the lit preset (`ActionSizing`, P5D.7, with unit tests) | |
| the site's tokens, written into Swift by `pnpm art` from `theme.css` and `kit.css` (P5D.5; below) | the kit's components, from `kit.css` (P5D.5) |

**The display fixture** (P5D.4). `pnpm ios:fixtures` also writes `ios/RiverMindKit/Fixtures/display.json` (`web/src/lib/server/api/ios-display.spec.ts`), and `DisplayParityTests.swift` expects every Swift port to give exactly what the TypeScript gave. Its cases are seeded: random sets of two to seven cards until every class of hand is there at every size, a fixed list of rare hands and words with a rule of their own (the wheel, a royal flush, sixes, an eight-high), the hand log's line for every event the recorded sessions sent and for every kind of event, and fifty hands the engine plays from random stacks, read back as the `HandDetail` a viewer gets and kept so that between them they hold every kind of replay step and every kind of pot (side pots, splits, an uncalled bet, a stack nobody covered, all-in hands tabled before the board, antes). The bet cases are the legal actions at those hands' decisions. Where the page would print `undefined` (a field a newer server leaves out, an action this build does not know), the app says something plain instead; everywhere else the two say the same. Each `toFixed` and `toLocaleString` the page calls is ported to its rule: `Faces.toFixed` rounds the double's exact value, the larger on a tie, as JavaScript does, where `String(format:)` would round 0.25 to 0.2.

The wording the table's components wrote inline (the pots' lines under the table, a seat's status word and its label for assistive technology) moved into `bet.ts` and `faces.ts` at P5D.4, and what `NlTable.svelte` worked out inline from a view (the dock's line, the join panel's, the empty seats' words, the hand log's lines, when a rebuy or a review is offered) into `table.ts` at P5D.7, so the page and the app read it from one place; `pnpm visual` before and after that move matched in all 561 captures.

Small formatting rules that the page writes inline are ported where they are first needed and tested against the page's own output: P5D.1's `ConfigResponse.chips` matches `toLocaleString('en-US')`, and `ConfigResponse.blinds` the lobby's `small/big`.

## The look (P5D.5)

The app has the site's look (D-18), drawn natively from the site's own sources, so the two cannot drift. `pnpm art` writes all of it with `web/scripts/art/swift.js`, and `art.spec.ts` fails while a written file is stale:

- **Tokens** (`Look/Tokens.swift`): every palette colour of `theme.css` by its name (`Palette.gold`), the text sizes, radii and spacing step, the shadows, the edge, and each animation's length and curve (`Motion.drop`); and from `kit.css` the buttons' face, pressed face, label and edge (`ButtonPalette`) and the frames' surface, rings and shadows (`FramePalette`). The pairs of colours `theme.spec.ts` measures moved to `web/src/styles/contrast.ts`, which both read: `TokenTests` measures them on the Swift values (4.5:1 for text, 3:1 for controls), and the buttons' labels on their faces pressed or not. The system font is the site's font on Apple devices, so no font is written. The app is dark whatever the phone's appearance (Q-12): `kitPage()` puts the night behind every screen and the gold on the system's controls.
- **Art** (`Look/ArtLibrary.swift`): every card (52 faces, three backs and the slot) and every sprite (chips, the pot, the dealer button, the avatars, the mark, the mini cards and voice's glyphs). Rather than shipping SVG files, `swift.js` reads back each SVG the generators draw into its shapes, each a path, rect, circle or ellipse with its transform, fill and stroke as SVG works them out, and writes them as Swift data. `ArtView` draws them with a SwiftUI `Canvas`, `SVGPath` reads the path data (every SVG command, arcs included), and a rect or circle starts its outline where SVG starts it, so a dashed stroke falls in the same place. `CardView` shows a card at `k` points per card unit, as the site's `--k`; a card this build does not know shows face down.
- **Parity with the site.** `pnpm ios:fixtures` draws every card and sprite in Chromium from the site's SVG at 2 and 3 pixels a point (`web/src/lib/art/ios-art.spec.ts`, into `Fixtures/art@2x.png`, `art@3x.png` and their index `art.json`, which records each SVG's hash, so Vitest fails while the sheets are stale). `ArtParityTests` draws each piece with `ArtView` at the same scale and compares: a face's mean difference per channel must stay under 1.5 of 255 and under 1% of its pixels may differ by more than a quarter, a sprite's under 3 and 1.5%, since a sprite is small and its edges, where Skia and Core Graphics smooth differently, are more of it. On 2026-11-28 the faces came within 0.39 and the sprites within 2.62. The same test checks that the limits fail a face drawn for the next rank or suit, a back for the next back, a chip for the next chip and an avatar for the next.
- **The icon and the launch screen.** `Assets.xcassets/AppIcon.appiconset` holds the mark at 1024 in iOS's three styles, from `icons.js`'s rasteriser at 4 × 4 samples a pixel: gold on night, the mark alone on nothing for the dark style, and the mark in white on nothing for the tinted one, which the system tints by lightness. The launch screen is the colour `Night` (`Config/Info.plist`), the lobby without its content, as Apple asks, and `AccentColor` is the gold.
- **The kit** (`Look/Kit.swift`): the kit's buttons (`KitButtonFace`, `.buttonStyle(.kit(.gold))`, slate, red, blue, amber, green and gold, a chosen choice, small and wide, pressed and disabled; pressing darkens the face and never moves the label), its frames (`kitFrame(.panel)` and raised, inset, paper, gold, glow and danger), its field (`KitFieldStyle`) and the felt with its rail (`TableFelt`). Native controls take the gold where they fit the card room: the slider, toggles, segmented pickers and iOS 26's glass buttons.
- **The gallery** (`Look/Gallery.swift` and the app's `GalleryView`, debug builds only): every component in its states, the app's `/style`, under the lobby's toolbar or at launch with `-gallery`, with a live section of the controls. `KitSnapshotTests` draws each of its 29 items at 2 pixels a point and compares it with `Fixtures/snapshots/`; SwiftUI draws text a little differently from one macOS to the next, so the comparison runs on the macOS the snapshots were recorded on (`recorded-on.txt`, macOS 27 on 2026-11-28), and elsewhere, as in CI, each item must still draw at its size. `RIVERMIND_RECORD_SNAPSHOTS=1` records them again. The drawing tests run one at a time (`LookRendering`): together they held the main actor long enough to starve the table connection's two-second waits. `GalleryUITests` walks the gallery in the Simulator and keeps a screenshot of each screenful; it was reviewed on the iPhone SE (375 × 667), the iPhone 16e, the iPhone 17, the iPhone Air and the iPhone 17 Pro Max (440 × 956).

## The screens

| Screen | What it holds | Step |
| --- | --- | --- |
| Lobby | open tables with seat and blind filters, quick seat, new table, private tables and invites through the share sheet, waitlists, the wallet, one-click practice with each bot labelled and its evaluation | P5D.6 |
| Table | 2 to 9 seats in portrait, the action panel, the hand log, reactions, the seat menu's mute, block and report | P5D.7 |
| Voice | joining, the voice code, mute, deafen, push-to-talk, each player's volume, mute all, the quality lamp | P5D.10 |
| Your hands and the replayer | the hands the guest played, replayed step by step, “Review last hand” from the table | P5D.8 |
| Bots | each bot's label and its published evaluations, linking each report (D-7) | P5D.8 |
| Fairness | how dealing works (D-8) | P5D.8 |
| Settings | card backs, voice settings, haptics, sounds | P5D.13 |
| How to play, privacy, terms, support | content pages, native or in an in-app Safari view | P5D.8, P5D.15 |
| Gallery (debug builds only) | every component in its states, the app's `/style`, from the lobby's toolbar or `-gallery` | P5D.5 |

## The lobby (P5D.6)

The lobby is the site's (`NlLobby.svelte`, `LobbyTables.svelte`) as a native list, in the site's order since P6A.1 (the owner's request of 2026-11-29): whatever answers what the guest just did (a table that closed, an error, an invite), then “Start a table”, the largest button, with “Play with a friend” under it (the same form made private, P6.7a), then practice, the guest's chips, the tables and a pasted invite, with the play-money note last. `LobbyModel` (RiverMindKit) holds what it shows and sends one request for each thing the guest does, as a page does; the screens are `LobbyView.swift` and `NewTableView.swift`.

- **Its words are the page's.** Bot notes, the practice and wallet notes, a listed table's seats, pips and stakes, what its row offers the guest, the buy-ins a wallet covers, the invite's line and its link are in `web/src/lib/nl/lobby.ts`, which the page's components import, and `LobbyWords.swift` ports them; `pnpm ios:fixtures` writes them into `display.json` and `DisplayParityTests` matches them.
- **The table list** is read again every three seconds while the lobby shows, and an answer to filters that have changed since is dropped, as the page does. Quick seat uses the same filters.
- **Sitting down.** A seat taken from the list, quick seat or an invite is followed at once (`TableConnection.arrive`); a seat held while a bot finishes its hand is taken as soon as it is ready, with as much of the maximum buy-in as the wallet holds. A full table offers its waitlist.
- **The new-table form** keeps its choices to what is offered, as the page's effects do: a bot that does not play the chosen size gives way to RiverMind Easy, and a buy-in the wallet does not cover gives way to the largest it does. “No bots” is sent as `"bots": null`, since a missing `bots` is the server's default bot.
- **Invites.** A private table the guest has just made opens with its link in a sheet (`InviteSheet`: Copy and the share sheet), as the page opens its own (P6.7a), and the bar's “Invite” shares it again through the share sheet, as the site's link (`/?invite=`). A link the guest pastes into the lobby, or one that opens the app, shows the table it is for with “Take a seat”, or “Join the waitlist” when it is full; P5D.8 makes the site's links open the app. A link that opens the app at a table, a launch into a remembered one included, shows over the felt as the hand review does (`InviteCard`, P6A.3), so the zone and the turn's buttons stay usable: the invited table's stakes and seats, what leaving costs when the guest is in a hand (`InviteAtTable.leaveCost`: it folds, and what they put in stays in the pot), and “Leave and join” or “Stay here”. Joining takes the invited seat first and leaves the old table only once it has (`LobbyModel.leaveAndAcceptInvite`), and only once the old table's socket is open, since the leave goes over it; a refusal leaves the guest where they were, and a full table's line is joined the same way, leaving for the lobby, which shows the place in line. A debug build also opens `rivermind-test://open?invite=CODE` (`Config/Debug-Info.plist`), which `InviteUITests` uses because the Simulator cannot resolve a universal link to a local server.
- **The guest's chips** are the app guest's own (Q-15), which the wallet's section says.
- **The app rejoins its table.** Like a page's reload, a launch rejoins the table the guest last followed, so a UI test that ends at a table leaves the next launch there: the lobby's tests leave first.

## The table (P5D.7)

The table is the site's `NlTable.svelte` as a phone held upright shows it, drawn natively: `TableScreen.swift` (the bar and the zone), `TableArena.swift` (the felt, the seats, the board and the bets), `ActionPanelView.swift` and `SeatMenu.swift` (the seat menu, the hand log and the rebuy), over `TableConnection`'s newest view and `TableModel` (RiverMindKit), which makes the requests beside the socket: mute, block and report, holding an empty seat, and the practice opponent.

- **The first screen is the game.** The bar (leave, invite, the practice tag, the hand's number and street, the blinds, the hand log and the connection's lamp), the table, and at the foot a zone as tall as the action panel (`TableMetrics.zone`), which never change size. The seats sit on `layout.ts`'s tall map (`TableLayout`, held to the page by the display fixture), the guest's own at the bottom centre with larger cards, the others in compact pods of a fixed size, so nothing that comes and goes in a seat moves it. The lengths the page writes as CSS variables (`--pod-drop` and its kin) are the screen's own (`TableArena.length`). It fits nine seats on the iPhone SE (375 × 667) and the iPhone 17 Pro Max (440 × 956), clear of the Dynamic Island and the home indicator.
- **Nothing moves under a finger.** The seat tools (sit out or back, the practice opponent, react, rebuy) are one row at the top of the zone and the line about the hand under them; on the guest's turn the action panel covers the zone, Fold, Call and Raise in a row at its foot, where no other control ever stands: the refill and the join panel's buttons are near the top too. Where the panel covers the seat tools its sizing presets stand, which set an amount and send nothing. The hand log, the seat menu and the rebuy open as sheets and the reactions and the opponent as menus, over the table. `TablePlayUITests` compares the main buttons' frames at every turn and checks that no control seen between turns stands where they come up. “Review hand” stands beside the line about the hand once a hand the guest played has settled, and “Review last hand” is in the hand log's heading, as on the site; the review opens over the felt (P5D.8).
- **The amount.** The presets, a slider and an exact amount, as the page has them (`ActionSizing`); the keyboard covers the zone rather than moving the table (`ignoresSafeArea(.keyboard)`), and the amount being typed is shown above it.
- **Feel.** The guest's turn gives a haptic (`sensoryFeedback`); the board's cards and the bets come in with an animation, and Reduce Motion leaves them still. VoiceOver reads each seat as the page's label, the stack, its status, the cards it shows and what it won.
- **Debug launches.** A debug build reads `RIVERMIND_TABLE_SEATS` (with `RIVERMIND_TABLE_BOTS` and `RIVERMIND_TABLE_BUY_IN`, in big blinds) to sit at a new table of that size with bots, and `RIVERMIND_JOIN_TABLE` to take a seat at that table, leaving any table a launch rejoined; the UI tests and screenshots use them. `ios/crossplay.sh` seats people in Chromium and WebKit at a table with the app and checks that every hand ends the same on each screen (CONTRIBUTING.md). `ios/voice-crossplay.sh` puts people in Chromium, Firefox and WebKit in a table's voice with the app, through the voice service's keyless-listener build, and checks the voice codes, the vectors in the app's page and what the listener kept (with `unreachable`, that the app says why voice cannot connect and plays on; with `controls`, that it comes back after the media worker dies and that each control does to Firefox what it does on the site; with `network`, that it comes back after the audio's path is cut and returns from new addresses; with `full`, that it says voice is full); for it a debug build reads `RIVERMIND_VOICE_TONE` (a tone in Hz for the microphone, which the Simulator leaves silent), `RIVERMIND_VOICE_VECTORS=1` (RFC 9605's vectors in the voice page, shown on a line in the panel) and `RIVERMIND_VOICE_DIAGNOSTICS=1` (what the page hears of each stream, twice a second, on another line). A release build has none of them. `ios/test.sh` gives the app's UI tests a seeded site of their own (`RIVERMIND_SEEDED_SERVER`, port + 4), whose first table, the bust test's practice table, deals from seed 27.

## iPad and landscape (P5D.12)

The table's layout follows the size it is given, never the device, so a split view or Stage Manager window is laid out like a screen of its size.

- **Taller than wide** (a phone or tablet upright, a narrow split view): the phone's layout above, the zone at the foot. The felt takes `layout.ts`'s tall map, or the wide oval when the window is short enough that the felt is clearly wider than tall (more than 1.3 times).
- **Wider than tall, at least 700 points** (an iPad or a large window held sideways, an iPhone held sideways): the bar and the zone stand in a column at the right (`TableMetrics.side`: 340 points, 280 on a phone), the zone's foot at the foot of the screen, so Fold, Call and Raise stay in three fixed places and the felt has the whole height. A phone held sideways always takes the wide oval (`sideways`), whose seats, bets and pods shrink to no less than three quarters on a small felt (`TableArena.podScale`); its spots are inset by half a pod, since the wide map puts seats on the rail itself. The bets follow `layout.ts`'s wide rules (`betLeft`), with the lengths measured for the app's pods.
- **The keyboard.** A hardware keyboard steps a replay with the site's keys (Home, the arrows, End: each a shortcut of its button), and in voice M mutes and D deafens (shortcuts of hidden buttons at the table, only while in voice). The page's V held to talk is not in the app: a SwiftUI shortcut gives no key-up, and `onKeyPress` never received keys in the Simulator, since nothing at the table took the keyboard's focus. XCTest's `typeKey` did not reach the shortcuts either, so the keys are unchecked until someone tries them on an iPad with a keyboard.
- **Checked** by `LayoutUITests`: a nine-seat table of calling bots on the guest's turn, upright and sideways, and on an iPad in five windows (`RIVERMIND_WINDOW=WxH`, a debug build's window of that size: half and a third of a 13-inch iPad, and Stage Manager windows down to 600 × 480). Every seat, bet, the board and the main buttons are inside the screen or window, no two seats' plates overlap, and nothing is under Fold, Call or Raise. It runs with the app's other UI tests in `ios/test.sh`; on an iPad, name one with `RIVERMIND_SIMULATOR` and `RIVERMIND_DEVICE_TYPE`. The smallest window, 600 × 480, passes but is crowded: some bets lie on a seat's edge and the pot's line touches a top seat.

## Hands, replay, bots and fairness (P5D.8)

The site's `/hands`, `HandReplay.svelte`, `/bots` and `/fairness`, drawn natively: `HandsView.swift` (“Your hands”, a hand's detail, the bots, fairness and an in-app Safari view for a report) and `HandReplayView.swift`, over `HandsModel` and `HandReview` (RiverMindKit, `Hands.swift`).

- **Your hands** lists the guest's finished hands, newest first, a page at a time with “Older hands”, each with its table, number, time, cards and result; a practice hand is tagged. Opening one shows the replayer, the written history, and for a practice hand “Practice again”, which goes back to the practice table.
- **The replayer** is `Replay.steps`, already held to the page's `buildReplay` by the display fixture (P5D.4): First, Back, Next and Last, the stage and step, the pot, the step's lines in a space for three, the board's five places and every seat with its tags, cards (face down until shown) and bet or result. It opens on the result.
- **The review at the table** finds the hand as the page's `findHand` does (`HandFinder`, at most three pages) and lies over the felt, never in the zone, so the action panel and Fold, Call and Raise stay where they are and the next hand can be played with it open; its line says when it is the guest's turn. It covers the guest's own seat while open, which Close gives back.
- **The bots** show each bot labelled (D-7): the simple bots in the page's words, and for each trained bot and each model it plays, the model, its training, how it was measured (the page's words) and the gate's results for the strategy the site serves, from `GET /api/config`, with “The full report” opening the published report in Safari's own view, the model registry, and the site's page for the rest (results before rounding, the files' hashes).
- **Fairness** is the site's page for the app: how the cards are dealt (written for the app, which is sent only its own cards as a browser is), how bots play, the table rules and playing fair in the page's words (`content.ts`), and a link to “Your hands”. Voice's part of the page waits for voice in the app (P5D.9, P5D.10).
- **Content pages.** The site's privacy policy, terms and support page (P5D.15) open from the lobby in Safari's view (`SafariView`); how to play is P6.7's.
- **Invite links** open the app once it has the Associated Domains entitlement (P5D.8a): the live server names the app in its site association file (team `D9QMP3LP8H`, D-20), and the app already opens an invite URL it is given (`onOpenURL`).

## Table voice (P5D.10)

The site's own voice code in a web view the person never sees, chosen at P5D.9 (D-24): the app hands it the table and each tap over a bridge and draws what it says natively. [docs/voice.md](voice.md#voice-in-the-app-as-built-p5d10) describes it as built: the page (`web/voice/app/`, built into `Voice.bundle` by `pnpm voice:bundle`), its scheme and origin, the screens, the audio session, and leaving voice in the background and on a call, with one tap to join again on return (Q-16). RiverMindKit holds the bridge's model (`AppVoice`, `VoiceState`, `VoiceCommand`) and its tests; the app target holds the web view (`VoicePage.swift`) and the screens (`VoiceViews.swift`).

## Accessibility and settings (P5D.13)

- **VoiceOver** reads every control by its name, each seat as the page's label, and the cards by their names. At the table it announces what happens as it happens, as one announcement per batch of events: the hand log's lines, the board's new cards (“Flop: 10 of clubs, 4 of spades, Ace of diamonds”) and each pot once a hand is settled; and the guest's turn ahead of anything it is reading (“Your turn: 100 to call, 9,900 in your stack.”). The words are `spokenEvent` and `turnText` in `web/src/lib/nl/table.ts`, for the site's P6.6, ported as `TableWords.spokenEvent` and `turnText` and held to them by the display fixture. What was in the log when the table opened is not read out.
- **Dynamic Type.** Every screen outside the table follows it to the largest accessibility size: the kit's sizes go through `kitFont` (`Kit.swift`), which scales them as body text scales, and the kit's buttons grow with it there and wrap at the accessibility sizes rather than being cut. The table keeps its layout (P5D.7): its buttons and words keep their size (`kitFixedType`), since nothing there may move under a finger; its sheets (the hand log, the seat menu, voice, the settings) follow Dynamic Type.
- **Reduce Motion** leaves the board's cards and the bets still (P5D.7); what else fades only fades. **Increase Contrast** draws secondary text in the brighter colour above it (`RGB.text`, `raised`: haze, mist and dusk as paper-shade, paper-deep and paper-shade as paper), at 7:1 or more on every ground.
- **Large text is low priority** (owner, 2026-11-29: “no one is using this app at max text size”). The audit leaves out text clipping as well as Dynamic Type and contrast, and the largest-size walk (`testTheScreensAtTheLargestTextSize`) runs only when asked for, with `TEST_RUNNER_RIVERMIND_A11Y_LARGE_TEXT=1 ios/test.sh app`. Neither blocks the suite or a session's step; don't chase a large-text report unless the owner asks.
- **The audit.** `AccessibilityUITests` passes XCUITest's audit on every screen, except for reports it judged wrong and does not count, each written beside the check: Dynamic Type's (it reports system text in forms as unable to grow when it grows; the largest-size run checks it instead, with a screenshot of each screen); contrast (read from screenshots, it reported text the palette puts at 6.8:1 to 8.7:1, text under a bar's scroll-edge blur and disabled controls; `ContrastTests` holds every text colour to 4.5:1 on each ground from the palette, as `theme.spec.ts` does for the site); text with no element (the blur of text passing under a bar); a bar's own title and buttons; and at the table, whose layout is fixed, clipping at larger sizes, the hit area of labels nobody taps (a bet, the stakes, the lamp), and the hand log's rows, which the screenshot at the largest size shows whole. An audit that XCTest stops for taking too long (code -56, which CI's macOS runner hit now and then) is tried once more and, timed out again, noted in the result bundle rather than failed: it found nothing, and the audit is low priority.
- **Settings** (`SettingsView.swift`, from the lobby's toolbar, and at the table from the hand log's, since the table's bar has no room for it on an iPhone SE): the card back (the site's three lattices, burgundy first; face-down cards show it), haptics on the guest's turn, and the table's sounds with their mute: a chime on the guest's turn and another on winning a pot, drawn in code (`TableSounds.swift`) and played in the ambient category out of voice, so the silent switch mutes them. The choices stay on the phone (`Preferences`, in the app's defaults). Voice's settings (ask each time, push to talk, noise suppression, quality, voices from their seats) are the voice page's own, kept in its storage as a browser keeps them: the settings read and change them through the table's voice page, or a page of their own from the lobby. The site's settings (P6.5: `/settings`, and the table bar's “Settings”) use the same back names (`lattice-burgundy`, `lattice-navy`, `lattice-green`), and a phone's pods draw their hidden hands in the chosen back (`mini-cards-navy`, `mini-cards-green` beside `mini-cards`).
- **Measured** in the iOS 27.2 Simulator, debug build, on 2026-11-29 (load 3 to 6): a warm launch reaches the app's own code 1.05 to 1.10 s after the process starts (the Simulator spawning a debug build) and a ready lobby, its config and guest loaded, 0.21 to 0.27 s after that (`LOBBY-READY` 1.23 to 1.37 s). At a table of five calling bots dealing hands for 100 s, the display link ran 300 of 300 frames in almost every five-second window, the worst late frame 85 ms; the first second at the table had one stall of about 0.4 s. A release build on the owner's iPhone is measured at P5D.16.
- **The first second at a table** (P6A.9, 2026-11-30, the Simulator on an iPhone 17 Pro, debug build, load 5 to 15; `RIVERMIND_FRAME_TIMING=1` prints each frame more than 100 ms late in the first three seconds as `LATE-FRAME`). P5D.13's stall was not the voice page, as guessed: with the page left out it was as long (0.42 to 0.66 s), only earlier, on the table's first frame. A sample of the main thread found three costs. (1) The table's sounds: `TableSounds.shared` was made on the first turn, on the main thread, and its `AVAudioPlayer`'s `prepareToPlay` waited about 0.2 s for the audio engine, with `setCategory` besides; the players are now made in the background when a table appears (`TableSounds.prepare`), and a cue asked for before they are ready is skipped. (2) The voice page: a `WKWebView`'s start cost 0.1 to 0.5 s of late frames where it was made; it is now made only at a table that is not practice, a second after the table appeared, and the settings make their own when the table has none. (3) The table's first frame, 0.13 to 0.35 s late with neither: SwiftUI building the table's view types for the first time, most of it the Swift runtime's protocol-conformance lookups through the Simulator's `dyld_sim` (`swift_conformsToProtocol`, `DynamicPropertyCache.fields`), with no app code on the path; an optimized build (`SWIFT_OPTIMIZATION_LEVEL=-O`) is about the same. Before: late frames of 0.45 to 0.98 s in the first second. After, at a shared table of five calling bots: the first frame 0.16 to 0.35 s late and nothing else late in the first second (one run of eight had a 0.15 s frame at 0.23 s), the page's start then at about 1.2 s (0.10 to 0.22 s late in three runs of eight); at a practice table, no page at all, its first second 0.16 s and 0.11 s late. How a device's own `dyld` closure does with the first frame is measured on the owner's iPhone at P5D.16.

## The App Store's requirements

| Requirement | How the app meets it | Step |
| --- | --- | --- |
| 4.2, minimum functionality: not a web site in a frame | native SwiftUI screens; a web view only where P5D.9 measures that the site's voice code is the better choice, and for content pages | every step |
| 1.2, user-generated content: people talking to strangers | reporting and blocking at the table and in voice, as the site has them (P4.5, P4C.8); a support page that reaches the operator, with how reports are handled and how fast in the terms | P5D.7, P5D.10, P5D.15 |
| 5.1.1(v), account deletion: a way to delete one's data | a guest deletes themself and their data from the app and the site | P5D.11 |
| 5.3, gaming: simulated gambling | play money only, never bought, sold or cashed out (D-1); no purchase of any kind and no ads; the age rating answered for frequent simulated gambling and unrestricted talk | P5D.15 |
| IPv6-only networks with NAT64, where App Review tests | `URLSession` and its WebSockets use the system's NAT64 synthesis, so the site's IPv4-only address (it has no AAAA record on 2026-11-27) works. Voice's media address is an IPv4 literal in ICE candidates, which is the risk: P5D.10 checks it on a NAT64 network from macOS's Internet Sharing, and the table keeps playing if voice cannot connect | P5D.3, P5D.10 |
| The privacy label | drawn from what the app actually sends, listed in this file when the app sends it; no tracking, so no tracking prompt | P5D.15 |
| Export compliance | voice's encryption (SFrame under MLS, D-15) and HTTPS; the answers recorded here | P5D.15 |
| The microphone's usage description | says voice is opt-in and end-to-end encrypted, and asked for only when a person joins voice | P5D.10 |
| Licensing (Q-14) | the app holds only code the owner wrote and permissively licensed libraries; its source is GPL-3.0-or-later with the owner's additional permission, under section 7, to distribute it through the App Store, in wording the owner confirms | P5D.15 |

## What the app sends, and the App Store's questions (P5D.15)

App Store Connect asks for a privacy label, an age rating and the app's use of encryption before the first upload. The answers are drawn from what the app actually sends, listed here, and agents give them under D-23. The site's own [privacy policy](https://rivermindpoker.com/privacy), [terms](https://rivermindpoker.com/terms) and [support page](https://rivermindpoker.com/support) (`web/src/routes/`, with their facts in `web/src/lib/nl/policies.ts`, held to the code by `policies.spec.ts`) are the listing's privacy and support URLs, and the lobby opens each in Safari's own view (`PoliciesSection` in `LobbyView.swift`, at the end of the lobby).

**What leaves the phone.** Only requests to the server the build talks to (https://rivermindpoker.com for a release build), and in voice the sealed audio to the voice service:

| What | Sent | Kept by the server |
| --- | --- | --- |
| The session cookie, `rm_session` | with every request and handshake | signed, not stored; it names the guest |
| `RiverMind-Client: ios/<build>` | with every request and handshake | counted by kind in memory (`clients.ts`); the same for every copy of a build |
| What a person does at a table and in the lobby (seat, act, react, rebuy, quick seat, practice) | over `/ws` and the API | the guest's balance and ledger, and the hands it played |
| Mutes, blocks and reports (a reason from a fixed list, no free text, Q-4) | the API | the relation or report, and with a report a keyed hash of the network address |
| “Delete this guest” | `DELETE /api/guest` | erases the guest and its data (P5D.11) |
| Voice: MLS handshakes, mediasoup's requests and each Opus frame sealed with SFrame | `/voice` and the media port | nothing: the service relays frames it cannot open and logs counts, durations and errors |
| The network address, with every request | by the connection itself | Caddy's access log, deleted after seven days; keyed hashes in safety signals and reports |

The app holds no other identifier: no advertising identifier, no device identifier, no contacts, location, photos, health or payment data, no analytics or crash-reporting SDK (Q-6). Crash reports reach the developer only through Apple, for people who share them with developers in Settings, which App Store Connect does not count as the developer's collection.

**The privacy label** (App Store Connect → App Privacy). Tracking: **no**, so the app shows no tracking prompt and declares no tracking domains. Data collected, none of it used for tracking, advertising or anything but running the game:

| Data type | Linked to the person | Purpose | Why |
| --- | --- | --- | --- |
| Identifiers → User ID | yes | App Functionality | the guest's random id and the name the site gives it |
| User Content → Gameplay Content | yes | App Functionality | the hands, the balance and its ledger |
| User Content → Other User Content | yes | App Functionality | mutes, blocks and reports (reasons from a fixed list) |
| Other Data → Other Data Types | yes | App Functionality | keyed hashes of the network address in safety signals and reports, against collusion and abuse |
| Usage Data → Other Usage Data | no | Analytics | the build number, counted in aggregate by kind of client |

Not collected: contact info, health, financial info, location, sensitive info, contacts, browsing and search history, purchases, diagnostics (Apple's own), and **audio**: voice is end-to-end encrypted and nothing said is kept (D-15), so no one but the people at the table can read it. The privacy policy URL is `https://rivermindpoker.com/privacy`.

**The age rating** (App Store Connect → Age Rating, Apple's questionnaire of 2025):

| Question | Answer |
| --- | --- |
| Simulated gambling | **Frequent**: the app is poker for play chips |
| User-generated content; messaging and chat | **Yes**: table voice between people seated together, unrestricted in what they say (Q-10). There is no text chat (Q-4); reactions are presets |
| Contests, real gambling, loot boxes, in-app purchases, advertising | No (D-1) |
| Unrestricted web access | No: Safari's view opens the site's own pages and the published reports |
| Violence, sexual content, profanity, horror, drugs, medical, mature themes | None in the app's own content |
| Age assurance or parental controls in the app | No |

Frequent simulated gambling rates the app **18+**, which matches voice's 18+ (Q-10) and the terms.

**Export compliance** (the questions App Store Connect asks at each upload). The app uses encryption: HTTPS through `URLSession` and WebKit, which are the operating system's, and table voice's end-to-end encryption (SFrame under MLS, D-15), whose code runs in the app's web view. SFrame's AES-GCM, and most of MLS's work, go through WebKit's WebCrypto, but ts-mls and its HPKE library are cryptographic code the app carries, so the honest answers are:

| Question | Answer |
| --- | --- |
| Does the app use encryption? | Yes |
| Proprietary or non-standard algorithms? | No: AES-128-GCM, SHA-256, HKDF, X25519 and Ed25519 (MLS ciphersuite 0x0001, SFrame 0x0004), all published standards (RFC 9420, RFC 9605) |
| Standard algorithms instead of, or in addition to, Apple's? | Yes: the MLS and SFrame code in the voice page |
| Exemption | Mass market (EAR 740.17(b)(1), ECCN 5D992.c): a free game whose encryption protects its own players' voice. Since 2021 this needs no classification request and no annual self-classification report |
| Available in France? | No: France asks the publisher of such an app for a declaration of encryption, and the owner chose to leave France out of the release rather than file one (Q-19, owner, 2026-11-29). Untick France in the app's availability |

With standard algorithms only and no French store, App Store Connect needs no documentation: its API allows an encryption declaration only for proprietary algorithms or a French release, and a build that needs none is marked as using no non-exempt encryption. Build 1 was answered that way through the API (P5D.16, 2026-11-29), and `ITSAppUsesNonExemptEncryption` is `false` in `Config/Info.plist` (and the debug one) to match, so later uploads skip the questions; `ios/release.sh` fails a release without it. Adding proprietary cryptography, or offering the app in France, changes the answers and needs a declaration first.

**The listing** is in `ios/AppStore/`, laid out as App Store Connect's fields: `metadata/en-US/` holds the name, subtitle, description, keywords, promotional text and the support, privacy and marketing URLs, `metadata/review/` the notes for App Review (how to try voice, which needs two people), and `screenshots/` what `ios/screenshots.sh` makes. The category is Games → Card (with Board as the second), the price free, and the age rating above.

**Screenshots** are made by `ios/screenshots.sh`, which runs `ScreenshotUITests` against the seeded site (`web/e2e/seeded-server.ts`), so the same cards and bots come up every run, at the sizes App Store Connect requires: the 6.9-inch iPhone's 1320 × 2868, in an iPhone 17 Pro Max simulator of the script's own, and, since the app runs on an iPad (P5D.12), the 13-inch iPad's 2064 × 2752 in an iPad Pro 13-inch one (`screenshots/en-US/ipad/`); App Store Connect scales them for the smaller devices. Run it again after a change to a screen.

**The release build** is made by `ios/release.sh` (CONTRIBUTING.md says how): an archive signed with the owner's team, which Xcode's signed-in account names (D-23), exported for App Store Connect, and checked: a release configuration, no plain-HTTP exception, the microphone's usage description, the version and build, and `Voice.bundle` inside.

## Licensing

Everything under `ios/` is written for this project, for the owner, and is GPL-3.0-or-later like the rest of the repository. Nothing from the original Poker AI project or any other GPL author goes into the app (Q-14's default): the code the app ports from `web/` was written for RiverMind, and a port of a file whose history reaches back to the Poker AI project (the Deuces-derived evaluator is MIT) records where it came from in `licenses/` before it is ported. The additional permission for the App Store is the owner's to word, at P5D.15.

## Checking the app

`ios/test.sh` runs RiverMindKit's tests with `swift test`, then the app's UI tests with `xcodebuild test` in a simulator of its own (“RiverMind Test”, an iPhone 17 on the newest iOS runtime, made if missing), both against a Node server it starts from `web/build` on 127.0.0.1:4380 with no database. CI's `ios` job runs the same script on `macos-26` with Xcode 26.6. The package's tests that need a server are skipped when `RIVERMIND_SERVER` is not set; the script always sets it. CONTRIBUTING.md has the commands.

The Simulator's microphone gives no audio on this Mac, so voice checks use a tone, as the voice check page does. A real iPhone and cellular data need the owner (D-16, P5D.16); agents upload to TestFlight and release on the App Store themselves (D-23).
