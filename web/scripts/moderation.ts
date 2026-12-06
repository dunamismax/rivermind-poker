// The moderator's commands against DATABASE_URL (P4.5, P4B.8a): the newest
// reports and collusion signals, and a new random handle for a player. Three more,
// `tables` and `close TABLE_ID` (P6A.18) and `counts` (P7.1), reach the running
// server through its admin socket, RIVERMIND_ADMIN_SOCKET (server/admin.ts), and
// need no database.
//
//   DATABASE_URL=postgresql://localhost/rivermind pnpm moderation reports
//   pnpm moderation signals --limit 20
//   pnpm moderation rename p_0123abcd
//
// `pnpm build` also bundles it as build/moderation.js, which plain Node runs
// from a release with no node_modules. On ubuntu-vm, as root, with the web
// service's environment:
//
//   set -a; . /etc/web-apps/rivermind_poker/web.env; set +a
//   /opt/node-26/bin/node /srv/rivermindpoker.com/current/build/moderation.js reports
//
// and, as root, for the live tables (the socket is the web service's own):
//
//   /opt/node-26/bin/node /srv/rivermindpoker.com/current/build/moderation.js tables
//   /opt/node-26/bin/node /srv/rivermindpoker.com/current/build/moderation.js close TABLE_ID
//
// Exits 2 for a command it does not understand and 1 for one that failed.

import { request } from 'node:http';
import {
	ADMIN_SOCKET,
	moderate,
	ModerationError,
	TABLE_COMMANDS,
	tableCommand,
	USAGE,
	type AdminAnswer
} from '../src/lib/server/api/moderation.ts';
import { DatabasePlayers } from '../src/lib/server/api/players.ts';
import { DatabaseSafety } from '../src/lib/server/api/safety.ts';
import { createDatabase, createPool, databaseUrl } from '../src/lib/server/db/index.ts';

/** One request to the server's admin socket. */
function admin(socketPath: string) {
	return (method: string, path: string): Promise<AdminAnswer> =>
		new Promise((resolve, reject) => {
			const sent = request({ socketPath, method, path, timeout: 30_000 }, (response) => {
				const chunks: Buffer[] = [];
				response.on('data', (chunk: Buffer) => chunks.push(chunk));
				response.on('end', () => {
					const text = Buffer.concat(chunks).toString('utf8');
					let body: unknown;
					try {
						body = JSON.parse(text);
					} catch {
						body = { detail: text };
					}
					resolve({ status: response.statusCode ?? 0, body });
				});
			});
			sent.on('timeout', () => sent.destroy(new Error('The server did not answer in 30 s.')));
			sent.on('error', (error: NodeJS.ErrnoException) =>
				reject(
					new ModerationError(
						error.code === 'ENOENT' || error.code === 'ECONNREFUSED'
							? `No server listens on ${socketPath}: is rivermind-poker-web running?`
							: error.code === 'EACCES'
								? `${socketPath} is the web service's own: run this as root.`
								: error.message
					)
				)
			);
			sent.end();
		});
}

const args = process.argv.slice(2);
if (args.length === 0 || args[0] === '--help' || args[0] === '-h' || args[0] === 'help') {
	console.log(USAGE);
	process.exitCode = args.length === 0 ? 2 : 0;
} else if (TABLE_COMMANDS.includes(args[0])) {
	try {
		const lines = await tableCommand(
			args,
			admin(process.env.RIVERMIND_ADMIN_SOCKET || ADMIN_SOCKET)
		);
		for (const line of lines) console.log(line);
	} catch (error) {
		console.error(error instanceof Error ? error.message : error);
		process.exitCode = error instanceof ModerationError && error.message === USAGE ? 2 : 1;
	}
} else {
	let pool: ReturnType<typeof createPool> | undefined;
	try {
		pool = createPool(databaseUrl(), { max: 1 });
		const db = createDatabase(pool);
		const socketPath = process.env.RIVERMIND_ADMIN_SOCKET || ADMIN_SOCKET;
		const sendAdmin = admin(socketPath);
		const notifyAdmin = async (path: string, action: string) => {
			try {
				const answer = await sendAdmin('POST', path);
				if (answer.status !== 200) {
					console.error(
						`Warning: ${action} saved in database, but live server answered ${answer.status}.`
					);
				}
			} catch {
				// Live server not running or admin socket not reachable from this context.
			}
		};
		const lines = await moderate(args, {
			players: new DatabasePlayers(db),
			safety: new DatabaseSafety(db),
			forget: (playerId) =>
				notifyAdmin(`/players/${encodeURIComponent(playerId)}/forget`, 'player update'),
			onSuspend: (playerId) =>
				notifyAdmin(`/players/${encodeURIComponent(playerId)}/suspend`, 'account suspension'),
			refreshVoice: (playerId) =>
				notifyAdmin(`/players/${encodeURIComponent(playerId)}/voice-refresh`, 'voice suspension')
		});
		for (const line of lines) console.log(line);
	} catch (error) {
		console.error(error instanceof Error ? error.message : error);
		process.exitCode = error instanceof ModerationError && error.message === USAGE ? 2 : 1;
	} finally {
		await pool?.end();
	}
}
