// The owner's way into the live server (P6A.18): plain HTTP on a Unix socket, which
// `moderation tables` and `moderation close TABLE_ID` speak to on ubuntu-vm.
//
// The tables live in this process's memory, so the owner's commands must reach it,
// and no guest may. A Unix socket does both without a secret: nothing on the network
// can connect to it, Caddy never routes to it, and the file is the server's own
// (0600, under the unit's RuntimeDirectory), which only root and the server's user
// may open. A release candidate never opens one (server/index.ts).
//
//   GET  /tables                    the open tables (`Tables.ownerList`)
//   POST /tables/TABLE_ID/close     close one as every close does, paying its people back
//   GET  /counts                    the owner's counts (P7.1, `SiteCounts`): numbers, never who
//   POST /players/PLAYER_ID/forget  drop a player's cached record after `moderation rename` (P12.3)

import { chmodSync, existsSync, lstatSync, unlinkSync } from 'node:fs';
import { createServer, type IncomingMessage, type Server, type ServerResponse } from 'node:http';
import type { SiteCounts } from '../src/lib/server/api/counts.ts';
import { OWNER_CLOSED, type Tables } from '../src/lib/server/api/tables.ts';

export type AdminTables = Pick<Tables, 'ownerList' | 'close' | 'manager'>;

/** What the admin socket counts with: the runtime's `counts` (P7.1). */
export type AdminCounts = () => Promise<SiteCounts>;

export interface AdminOptions {
	/** Drop a renamed player's cached record from `Site.known` (P12.3). */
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
			const forget = /^\/players\/([^/]+)\/forget$/.exec(path);
			if (forget && options?.forgetPlayer) {
				if (request.method !== 'POST') return send(response, 405, { detail: 'Use POST.' });
				const playerId = decodeURIComponent(forget[1]);
				options.forgetPlayer(playerId);
				return send(response, 200, { forgotten: playerId });
			}
			send(response, 404, { detail: 'Not found.' });
		} catch (error) {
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
