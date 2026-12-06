// The owner's way into the live server (P6A.18, P12.3): plain HTTP on a Unix socket,
// which `moderation tables`, `close`, `kick`, `cancel-mtt`, `counts` and cache/suspension
// hooks speak to on ubuntu-vm.
//
// The tables live in this process's memory, so the owner's commands must reach it,
// and no guest may. A Unix socket does both without a secret: nothing on the network
// can connect to it, Caddy never routes to it, and the file is the server's own
// (0600, under the unit's RuntimeDirectory), which only root and the server's user
// may open. A release candidate never opens one (server/index.ts).
//
//   GET  /tables                           the open tables (`Tables.ownerList`)
//   POST /tables/TABLE_ID/close            close one as every close does, paying its people back
//   POST /tables/TABLE_ID/kick/SEAT        kick a seated player (0-based seat), preserving chips
//   POST /mtts/MTT_ID/cancel               cancel a registering or running MTT, refunding entries
//   GET  /counts                           the owner's counts (P7.1, `SiteCounts`): numbers, never who
//   POST /players/PLAYER_ID/forget         drop a player's cached record after rename/unsuspend (P12.3)
//   POST /players/PLAYER_ID/suspend        evict cache and disconnect a suspended player (P12.3)
//   POST /players/PLAYER_ID/voice-refresh  refresh voice seat lists after voice-suspend/lift (P12.3)

import { chmodSync, existsSync, lstatSync, unlinkSync } from 'node:fs';
import { createServer, type IncomingMessage, type Server, type ServerResponse } from 'node:http';
import type { SiteCounts } from '../src/lib/server/api/counts.ts';
import { HttpError } from '../src/lib/server/api/errors.ts';
import { OWNER_MTT_CANCELLED } from '../src/lib/server/api/mtt.ts';
import { OWNER_CLOSED, type Tables } from '../src/lib/server/api/tables.ts';

export type AdminTables = Pick<Tables, 'ownerList' | 'close' | 'manager'> &
	Partial<Pick<Tables, 'kick' | 'disconnectSuspended' | 'voiceRefresh' | 'mtts'>>;

/** What the admin socket counts with: the runtime's `counts` (P7.1). */
export type AdminCounts = () => Promise<SiteCounts>;

export interface AdminOptions {
	/** Drop a player's cached record from `Site.known` (P12.3). */
	forgetPlayer?: (playerId: string) => void;
}

function send(response: ServerResponse, status: number, body: unknown): void {
	const text = JSON.stringify(body);
	response.writeHead(status, {
		'content-type': 'application/json',
		'content-length': Buffer.byteLength(text)
	});
	response.end(text);
}

/** The owner's HTTP handler over `tables`. */
export function adminHandler(tables: AdminTables, counts?: AdminCounts, options?: AdminOptions) {
	return async (request: IncomingMessage, response: ServerResponse): Promise<void> => {
		// Nothing here takes a body: a request that sends one is not the owner's command.
		request.resume();
		const path = new URL(request.url ?? '/', 'http://admin').pathname;
		try {
			if (path === '/counts' && counts) {
				if (request.method !== 'GET') return send(response, 405, { detail: 'Use GET.' });
				return send(response, 200, await counts());
			}
			if (path === '/tables') {
				if (request.method !== 'GET') return send(response, 405, { detail: 'Use GET.' });
				return send(response, 200, { tables: tables.ownerList() });
			}
			const close = /^\/tables\/([^/]+)\/close$/.exec(path);
			if (close) {
				if (request.method !== 'POST') return send(response, 405, { detail: 'Use POST.' });
				const tableId = decodeURIComponent(close[1]);
				if (tables.manager.get(tableId) === null) {
					return send(response, 404, { detail: `No open table ${tableId}.` });
				}
				await tables.close(tableId, OWNER_CLOSED);
				return send(response, 200, { closed: tableId });
			}
			const kick = /^\/tables\/([^/]+)\/kick\/([^/]+)$/.exec(path);
			if (kick && tables.kick) {
				if (request.method !== 'POST') return send(response, 405, { detail: 'Use POST.' });
				const tableId = decodeURIComponent(kick[1]);
				const rawSeat = decodeURIComponent(kick[2]);
				const seat = /^[0-9]+$/.test(rawSeat) ? Number(rawSeat) : NaN;
				if (!Number.isInteger(seat)) {
					return send(response, 400, { detail: `Invalid seat ${rawSeat}.` });
				}
				const kicked = await tables.kick(tableId, seat);
				return send(response, 200, {
					table_id: kicked.tableId,
					seat: kicked.seat,
					player_id: kicked.playerId,
					name: kicked.name,
					deferred: kicked.deferred
				});
			}
			const cancelMtt = /^\/mtts\/([^/]+)\/cancel$/.exec(path);
			if (cancelMtt && tables.mtts) {
				if (request.method !== 'POST') return send(response, 405, { detail: 'Use POST.' });
				const mttId = decodeURIComponent(cancelMtt[1]);
				const state = tables.mtts.states.get(mttId);
				if (state === undefined || state.status === 'cancelled') {
					return send(response, 404, { detail: `No open multi-table tournament ${mttId}.` });
				}
				if (state.status === 'finished') {
					return send(response, 409, { detail: `Tournament ${mttId} has already finished.` });
				}
				const result = await tables.mtts.cancel(mttId, OWNER_MTT_CANCELLED);
				return send(response, 200, {
					cancelled: mttId,
					refunded: result.refunded,
					tables_closed: result.tablesClosed
				});
			}
			const forget = /^\/players\/([^/]+)\/forget$/.exec(path);
			if (forget && options?.forgetPlayer) {
				if (request.method !== 'POST') return send(response, 405, { detail: 'Use POST.' });
				const playerId = decodeURIComponent(forget[1]);
				options.forgetPlayer(playerId);
				return send(response, 200, { forgotten: playerId });
			}
			const suspend = /^\/players\/([^/]+)\/suspend$/.exec(path);
			if (suspend && (options?.forgetPlayer || tables.disconnectSuspended)) {
				if (request.method !== 'POST') return send(response, 405, { detail: 'Use POST.' });
				const playerId = decodeURIComponent(suspend[1]);
				options?.forgetPlayer?.(playerId);
				await tables.disconnectSuspended?.(playerId);
				return send(response, 200, { suspended: playerId });
			}
			const voiceRefresh = /^\/players\/([^/]+)\/voice-refresh$/.exec(path);
			if (voiceRefresh && tables.voiceRefresh) {
				if (request.method !== 'POST') return send(response, 405, { detail: 'Use POST.' });
				const playerId = decodeURIComponent(voiceRefresh[1]);
				await tables.voiceRefresh(playerId);
				return send(response, 200, { refreshed: playerId });
			}
			send(response, 404, { detail: 'Not found.' });
		} catch (error) {
			if (error instanceof HttpError) {
				return send(response, error.status, { detail: error.message });
			}
			console.error('The owner’s request failed', error);
			send(response, 500, { detail: 'The request failed; the server log says why.' });
		}
	};
}

export function createAdmin(
	tables: AdminTables,
	counts?: AdminCounts,
	options?: AdminOptions
): Server {
	const handler = adminHandler(tables, counts, options);
	return createServer((request, response) => void handler(request, response));
}

/**
 * Listen on the socket at `path`, readable and writable by this process's user alone
 * (root may open it anyway). A socket file left by a server that stopped is removed
 * first; anything else at the path is left alone and the listen fails.
 */
export async function listenAdmin(server: Server, path: string): Promise<void> {
	if (existsSync(path) && lstatSync(path).isSocket()) unlinkSync(path);
	await new Promise<void>((resolve, reject) => {
		server.once('error', reject);
		server.listen(path, () => {
			server.off('error', reject);
			resolve();
		});
	});
	chmodSync(path, 0o600);
}
