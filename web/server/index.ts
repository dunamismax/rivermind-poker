// Start the RiverMind Poker web server: `node build/start.js` (`pnpm start`) after
// `pnpm build`, which bundles this file there, or `node server/index.ts`.
//
// Environment:
//   PORT, HOST              where to listen (3000 and 127.0.0.1 by default)
//   RIVERMIND_BUILD_DIR     the adapter-node build (the bundle's own directory,
//                           or web/build from the source)
//   RIVERMIND_API=1         answer /api/* and /ws with the TypeScript API and
//                           table server (P4B.5a, P4B.5b), set up as
//                           src/lib/server/api/runtime.ts says
//                           (RIVERMIND_SECRET_FILE, DATABASE_URL, ...).
//                           The live unit sets it.
//   RIVERMIND_CANDIDATE=1   run as a release candidate (deploy/update.sh): with
//                           RIVERMIND_API=1 it connects to the database, loads
//                           the champions and checks that every saved table can
//                           be restored, but never restores, deals or saves a
//                           table, and leaves /api/* and /ws unanswered, so it can
//                           start beside the live server on the same database.
//                           /healthz reports `database`, `tables` and `champions`.
//   RIVERMIND_ADMIN_SOCKET  a Unix socket for the owner's table commands (P6A.18,
//                           server/admin.ts): `moderation tables`, `close` and
//                           `counts` (P7.1). The
//                           live unit names one in its RuntimeDirectory; a candidate
//                           never opens it.
//   RIVERMIND_VOICE_PROXY   the voice service, such as http://127.0.0.1:4323, to
//                           pass /voice handshakes on to (P4C.6): for development
//                           and the browser tests. Never on the live unit, where
//                           Caddy routes /voice (P4C.9).
//   SHUTDOWN_TIMEOUT        seconds a SIGTERM waits for open requests (10)
//   ORIGIN, PROTOCOL_HEADER, HOST_HEADER, ADDRESS_HEADER, XFF_DEPTH and
//   BODY_SIZE_LIMIT are read by SvelteKit's handler, as documented for adapter-node.
//
// /healthz reports the release's commit from REVISION beside build/ (written by
// deploy/update.sh), or null when there is none.

import { existsSync, readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import type pg from 'pg';
import {
	countErrors,
	errorCount,
	tableCounts,
	voiceTally,
	withClients
} from '../src/lib/server/api/counts.ts';
import { DatabasePushStore } from '../src/lib/server/api/push.ts';
import { createRuntime } from '../src/lib/server/api/runtime.ts';
import type { BotPolicy } from '../src/lib/server/table/runner.ts';
import type { VoiceTally } from '../src/lib/server/voice/service.ts';
import { createAdmin, listenAdmin } from './admin.ts';
import { appIdsFrom, createApp, type Handler } from './app.ts';
import {
	instrumentBots,
	instrumentPool,
	WebMetrics,
	writeJsonLog,
	type DbPoolStats
} from './metrics.ts';

// Bundled as build/start.js the handler sits beside this file; run from the source
// (node server/index.ts) it is in ../build.
const here = import.meta.dirname;
const build = resolve(
	process.env.RIVERMIND_BUILD_DIR ??
		(existsSync(resolve(here, 'handler.js')) ? here : resolve(here, '..', 'build'))
);
const { handler } = (await import(pathToFileURL(resolve(build, 'handler.js')).href)) as {
	handler: Handler;
};

function readRevision(file: string): string | null {
	if (!existsSync(file)) return null;
	const revision = readFileSync(file, 'utf8').split('\n')[0].trim();
	return /^[0-9a-f]{40}$/.test(revision) ? revision : null;
}

const port = Number(process.env.PORT ?? 3000);
const host = process.env.HOST ?? '127.0.0.1';
const candidate = process.env.RIVERMIND_CANDIDATE === '1';
const SERVICE_NAME = 'rivermind-poker-web';
const log = (
	level: 'info' | 'warn' | 'error',
	event: string,
	fields?: Record<string, string | number | boolean | null | undefined>
) => writeJsonLog(SERVICE_NAME, level, event, fields);

// The owner's counts include the errors this server logs (P7.1).
if (!candidate) countErrors();
const runtime = process.env.RIVERMIND_API === '1' ? createRuntime() : null;

// Self-hosted OpenMetrics collector (P12.3): loopback-only GET /metrics with zero PII.
let readPoolStats: (() => DbPoolStats | null) | undefined;
let voiceCache: { at: number; tally: VoiceTally | 'unreachable' } | null = null;
const voiceUrl = process.env.RIVERMIND_VOICE_URL || null;
const metrics = !candidate
	? new WebMetrics({
			tables: runtime ? () => tableCounts(runtime.tables.ownerList()) : undefined,
			clients: runtime ? () => runtime.site.counts.snapshot() : undefined,
			dbPool: () => readPoolStats?.() ?? null,
			errors: errorCount,
			voice: voiceUrl
				? async () => {
						const now = Date.now();
						if (voiceCache && now - voiceCache.at < 5_000) return voiceCache.tally;
						const tally = await voiceTally(voiceUrl);
						voiceCache = { at: now, tally };
						return tally;
					}
				: undefined
		})
	: null;

if (runtime && metrics) {
	instrumentBots(runtime.tables.bots as Record<string, BotPolicy>, metrics);
	if (runtime.site.push.store instanceof DatabasePushStore) {
		const client = (runtime.site.push.store.db as { $client?: pg.Pool }).$client;
		if (client && typeof client.query === 'function' && typeof client.connect === 'function') {
			readPoolStats = instrumentPool(client, metrics);
		}
	}
}

// Restore the open tables before taking a request, so nobody finds theirs missing.
// A candidate never does: the live server owns them.
if (!candidate) await runtime?.start();
const app = createApp({
	handler,
	revision: readRevision(resolve(build, '..', 'REVISION')),
	checks: runtime ? (candidate ? runtime.candidateChecks : runtime.checks) : {},
	shutdownTimeoutMs: Number(process.env.SHUTDOWN_TIMEOUT ?? 10) * 1000,
	api: candidate ? null : (runtime?.api ?? null),
	sockets: candidate ? null : (runtime?.sockets ?? null),
	origin: process.env.ORIGIN ? new URL(process.env.ORIGIN) : null,
	voiceProxy:
		!candidate && process.env.RIVERMIND_VOICE_PROXY
			? new URL(process.env.RIVERMIND_VOICE_PROXY)
			: null,
	voiceFiles: existsSync(resolve(build, 'client', 'voice-files.json'))
		? readFileSync(resolve(build, 'client', 'voice-files.json'), 'utf8')
		: null,
	appIds: appIdsFrom(process.env.RIVERMIND_APPLE_APP_IDS),
	metrics,
	log
});

app.server.listen(port, host, () => {
	log('info', 'server_listen', {
		port,
		candidate,
		api: Boolean(runtime && !candidate)
	});
});

// The owner's commands reach the tables here, and only here (P6A.18).
const adminSocket = process.env.RIVERMIND_ADMIN_SOCKET;
const adminCounts = runtime
	? async () => withClients(await runtime.counts(), runtime.site.counts.snapshot())
	: undefined;
const admin =
	!candidate && runtime && adminSocket
		? createAdmin(runtime.tables, adminCounts, {
				forgetPlayer: (playerId) => runtime.site.forget(playerId)
			})
		: null;
if (admin && adminSocket) {
	await listenAdmin(admin, adminSocket);
	log('info', 'admin_listen', { socket: 'configured' });
}

for (const signal of ['SIGTERM', 'SIGINT'] as const) {
	process.once(signal, () => {
		log('info', 'server_shutdown', { signal });
		admin?.close();
		app
			.close()
			.then(() => runtime?.close())
			.then(
				() => process.exit(0),
				(error: unknown) => {
					log('error', 'server_shutdown_failed', {
						error: error instanceof Error ? error.name : 'Error',
						message: error instanceof Error ? error.message : String(error)
					});
					process.exit(1);
				}
			);
	});
}
