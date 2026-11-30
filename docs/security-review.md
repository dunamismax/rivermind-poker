# Security review (P7.5)

The 1.0 security review, against [AGENTS.md's baseline](../AGENTS.md#11-security-baseline). Each pass records what was checked, how, and what it found; a finding is fixed or written down here with the owner's approval.

## 2026-11-30 · Dependencies, headers, cookies, origins and rate limits

**Dependencies.**

| Tree | Tool | Result |
| --- | --- | --- |
| `web/` (pnpm) | `pnpm audit` | One moderate: `esbuild` ≤ 0.24.2 (GHSA-67mh-4wv8-2f99, a dev server answering other origins), reached only through `drizzle-kit` → `@esbuild-kit/esm-loader`. `drizzle-kit` is a development tool that generates migrations; nothing it runs is in a release, and it never starts esbuild's server. Left as it is until drizzle-kit drops `@esbuild-kit`. |
| Python (`uv.lock`) | `pip-audit` 2.10.0 on `uv export --locked` (20 packages) | No known vulnerabilities. |
| `ios/mls` (Cargo) | `cargo audit` 0.22.2 (116 crates) | RUSTSEC-2026-0620, `curve25519-dalek` 5.0.0: a wrong result in the AVX-512 backend, which only x86-64 builds with that backend use (the app's member builds for arm64). Moved to 5.1.0 anyway, with the yanked `sha2` 0.11.2 to 0.11.3. Clean after. |
| `ios/RiverMindKit` | — | No third-party Swift packages. |

**Headers on the live site** (`curl -D -` on `/`): a strict `Content-Security-Policy` (`default-src 'self'`; `script-src 'self' 'wasm-unsafe-eval'` and one hash for SvelteKit's start script; `style-src 'self'`; `object-src 'none'`; `frame-ancestors 'none'`; `base-uri` and `form-action 'self'`; `connect-src 'self' wss://rivermindpoker.com`), `Strict-Transport-Security: max-age=31536000`, `X-Content-Type-Options: nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: strict-origin-when-cross-origin` and `Permissions-Policy: camera=(), microphone=(self), geolocation=()`. Nothing third-party; `'wasm-unsafe-eval'` is the one approved addition (D-15, Q-11).

**The session cookie** (`POST /api/session`): `rm_session=s1.<player>.<expiry>.<HMAC-SHA256>; HttpOnly; Secure; SameSite=Lax; Path=/; Max-Age=15552000` (180 days), as the baseline asks.

**Other origins.** From `Origin: https://evil.example`, `POST /api/session` and the WebSocket handshakes on `/ws` and `/voice` are each refused with 403. `api.spec.ts` (“refuses unsafe requests from other sites, and allows reads”) and `auth.spec.ts` hold the rules.

**Rate limits.** Both layers are in place: Caddy's zones (`deploy/rivermindpoker.com.caddy`: new tables and guests, seating, safety, voice, reads) and the app's own per player and per address (`safety.ts`, the socket's message rate in `tables.spec.ts`). Checked live: 33 quick `POST /api/reports` from one address answered 400 thirty times, then 429.

**Authorization, as the suite already tests it.**

- No one sees another seat's cards: `engine/view.spec.ts` (“reveals only shown hands”) for every seat view, and `tables.spec.ts` (“show two people their own hands and only the cards shown”) for stored hands, which are listed only to the players dealt into them.
- No one acts for another player: `races.spec.ts` (“let nobody act for another player”) sends fold, call and check for the player whose turn it is from a seated rival and from a watcher, each refused `not_seated` or `not_your_turn` with the table unchanged, and no one may act in a bot's seat.
- No one alters a balance: no route takes a player or an amount to pay from the client; buy-ins, rebuys and cash-outs move chips only between a guest's own wallet and their own seat, and `tables.db.spec.ts` (“balances every ledger through random play”) and `races.spec.ts` check every ledger balances.

## 2026-11-30 · Table voice: the voice service, mediasoup, ts-mls and SFrame

A second pass over table voice, starting from P4C.8's review ([docs/voice.md](voice.md#review-of-the-voice-service-for-p75)) and the [threat model](voice.md#threat-model): the server and its operator must never hear what is said, a page must never play a frame as someone it is not from, and nothing on the internet-facing service may let a stranger in or hold it up. It read `web/voice/server.ts`, `web/src/lib/server/voice/` (the service, tokens, seat lists, origins, limits, media), `web/src/lib/server/api/voice.ts`, and on the page's side `sframe.ts`, `sframe-transform.ts`, the worker, `group.ts`, `delivery.ts`, `group-keys.ts`, `voice-code.ts` and `room.ts`'s consumers; it checked the host's units, ports and firewall over SSH and the live site with curl.

**P4C.8's findings, as they stand on the host today.**

| P4C.8 finding | Checked 2026-11-30 |
| --- | --- |
| A silent TCP connection to 3478 held open for good | `nft list table inet rivermind_voice` shows both rules (32 an IPv4 address, 32 an IPv6 /64, `reject with tcp reset`), hooked ahead of `ufw` |
| The voice unit's sandbox | `systemd-analyze security rivermind-poker-voice` 1.3 (the web unit 3.0); `SystemCallFilter=@system-service`, `ProtectProc=invisible`, `ProcSubset=pid`, `PrivateUsers=yes`, `DynamicUser=yes`, `NoNewPrivileges=yes` all set |
| `Permissions-Policy` from Caddy | `camera=(), microphone=(self), geolocation=()` on `/` |
| Exposure | Signalling on 127.0.0.1:4323 only (`ss -ltnp`; a connection to 4323 from outside is refused); the media worker on 0.0.0.0:3478 UDP and TCP; `VOICE_ORIGINS` is `https://rivermindpoker.com,rivermind-voice://app`; the voice key reaches the unit as a systemd credential from a root-only file, and the unit never sees the site secret |
| Other origins | A `/voice` handshake from `Origin: https://evil.example` is answered 403 by the voice service; `GET /api/voice` is `{"offered":true}`; `/voice-files.json` is served |

**Dependencies.** mediasoup 3.32.2 and mediasoup-client 3.26.0 are the latest releases; GitHub's advisories name none for either at these versions (mediasoup's one advisory, an SCTP cookie, is for 3.20.0 to 3.20.5, and voice opens no data channel). ts-mls 1.6.4 and `@sapphi-red/web-noise-suppressor` 0.4.1 have no advisories. ws 8.23.0 is past every ws advisory (the last fixed in 8.21.0); 8.23.1, out since, is a hardening release (stricter `Sec-WebSocket-Version` and window-bits parsing) with no advisory, behind Caddy here, and is left for the next dependency refresh rather than restarting every voice conversation for it. The patch to ts-mls (`web/patches/ts-mls@1.6.4.patch`) changes only how three RFC 9420 fields are encoded, to agree with mls-rs; it relaxes no check, and the MLS working group's vectors and `pnpm voice:mls` hold it.

**The voice service.**

- *Who gets in.* A hello needs a voice token: HMAC-SHA256 under the voice key over a `voice:v1:` prefix, compared in constant time, naming the table the socket asked for, at most 65 s ahead of the service's clock and admitted once (`TokenLedger`). It names the player's public reference, never the player id. The table server issues one only to a person seated at a table that has voice, and sends the table's signed seat list before the token, so even a voice service that has just started knows who is seated; the service then refuses anyone the list does not name (`not-seated`) and takes out whoever a later list drops. Seat lists are signed with the same key over a `voice-seats:v1:` prefix, refused 30 s off the clock, and ignored when older than one applied, so a replayed list changes nothing.
- *What a member may do.* One socket a seat; a send and a receive transport each; one producer, of audio, only once the page holds a leaf of the group, never while suspended, and never with the audio-level header extension (which the service also leaves out of the capabilities it hands out); consumers only of another person's producer in the same room, never across a block, at most nine. mediasoup validates the WebRTC parameters themselves.
- *What the delivery service accepts* (`delivery.ts`). It holds no group secret, so it checks what is public: one commit an epoch, a GroupInfo signed by a member of its own tree naming the service as the only external sender, a newcomer adding exactly their own leaf, and a member removing only leaves the service asked to remove. It must take the committer's GroupInfo on trust for what the commit did; a member who lied in it could only break the room for newcomers, because every page checks the commit itself: `group.ts`'s policy rejects any commit carrying more than removals from the external sender (or, from a newcomer, its external init), and `EpochKeys.seats` holds sending while the group holds anyone not seated.
- *Holding it up.* Messages are capped in size (`maxPayload`) and rate per socket and per player, hellos per player, sockets per address (by a keyed hash of the network, never the address), a socket that says no hello is closed after 10 s and one that misses a ping after 15 to 30 s, rooms and people are capped (8 and 72 live), and TCP connections to 3478 by the firewall above. `/seats`, `/healthz` and `/counts` are on loopback only, and the last two hold counts alone.
- *What it logs and keeps.* Counts, durations and errors, never a table, a player, a handle, a token or an address (`log.ts`'s redaction, `service.spec.ts`), and nothing once a room empties.

**SFrame and the keys** (`sframe.ts`, the worker, `sframe-transform.ts`). AES-128-GCM with SHA-256 (cipher suite 0x0004), held to RFC 9605's appendix C vectors byte for byte. Each epoch's base key is a non-extractable `CryptoKey`; each key id's AES key is derived inside WebCrypto for one direction only, so a page cannot open with a sealing key or the reverse. A sender's counter only goes up and an epoch is never sent under twice, so no nonce repeats. A receiver opens a frame only under an epoch it holds and has not retired, refuses its own key id, refuses a key id whose sender is not the leaf the stream belongs to (`wrong-sender`, so the server cannot pass one person's frames off as another's), counts a counter only after the tag verifies, and refuses anything older than a 128-frame window or already seen. No path enqueues a frame untouched: a frame that cannot be sealed is not sent, and one that does not open never reaches the decoder. A page consumes a stream only once it knows the producer's leaf, and names the speaker from its own MLS roster for that leaf, not from what the server says.

**What remains, by design, and is written down rather than fixed.**

- *A member can speak as another member.* SFrame's keys are the group's, so anyone in an epoch can derive anyone's sending key and seal a frame under their key id. RFC 9605 says as much (it authenticates the group, not the sender); signing every frame would cost each frame a signature. A member is someone seated at the table, who could as easily play a recording into their own microphone, so this is the same trust the threat model already places in the people at the table.
- *A server that split a table* into two groups would pass the seat check; the table voice code, four words from the stretched epoch authenticator, is what people compare to catch it (D-15, `voice-code.ts`).
- *The token ledger lives in memory*, so for the 60 s after the voice service restarts a token used before it could be used again. It is a secret sent only to its holder over TLS, and it still has to name a seat the table's list names; nothing to change.
- *Metadata*: who is in voice at which table, their address, and when and how much they send. The threat model and the privacy page already say so.

**Findings.** None in the code. One on the host, not voice: `/var/lib/rivermind-poker/tables.sqlite3` (with its WAL, about 800 KB, root-only, last written 2026-11-19) is the retired Python table server's store, which nothing reads since P4B.8. It is left in place for P7.2's backup work to keep or remove with the owner's word, since removing it cannot be undone.

**Authorization tests, run for this pass.** `engine/view.spec.ts`, `api/tables.spec.ts`, `api/races.spec.ts`, `api/tables.db.spec.ts` (with `RIVERMIND_TEST_DATABASE_URL`), `api/api.spec.ts`, `api/auth.spec.ts` and every file under `server/voice/`: 14 files, 221 tests, all passed, none skipped.

**Waiting on the owner:** an OK to leave the dev-only `esbuild` advisory (above) documented as it is. D-16 already accepted it at P4C.8, when the owner left Phase 4C's open items to the session's judgment.
