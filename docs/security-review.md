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

**Still to do for P7.5:** review the voice service, mediasoup, ts-mls and the SFrame code from P4C.8's findings ([docs/voice.md](voice.md)).
