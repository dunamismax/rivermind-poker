// The server outlives a database restart (P6A.6). node-postgres emits `error` on a
// pool whose idle connection breaks, as every one does when PostgreSQL restarts;
// without a listener that is uncaught and the web service exits. Here the pool's
// idle connections are ended from another session, as a restart ends them, and the
// database is taken away and brought back behind a proxy while /healthz is asked.
import { createServer, connect, type AddressInfo, type Socket } from 'node:net';
import pg from 'pg';
import { afterEach, describe, expect, it } from 'vitest';
import { createApp } from '../../../../server/app.ts';
import { createPool, lostConnection } from './index.ts';
import { testDatabaseUrl } from './testing.ts';

const url = testDatabaseUrl();

const cleanups: (() => Promise<void>)[] = [];

afterEach(async () => {
	while (cleanups.length) await cleanups.pop()!();
});

/** Wait until `predicate` holds, for up to ten seconds. */
async function until(predicate: () => boolean | Promise<boolean>): Promise<void> {
	const deadline = Date.now() + 10_000;
	while (Date.now() < deadline) {
		if (await predicate()) return;
		await new Promise((r) => setTimeout(r, 25));
	}
	throw new Error('never happened');
}

/** A TCP proxy to the database that can be taken down, cutting every connection, and brought back. */
class Proxy {
	#server: ReturnType<typeof createServer> | null = null;
	readonly #sockets = new Set<Socket>();
	port = 0;

	constructor(
		readonly host: string,
		readonly targetPort: number
	) {}

	async up(): Promise<void> {
		const server = createServer((client) => {
			const upstream = connect(this.targetPort, this.host);
			for (const socket of [client, upstream]) {
				this.#sockets.add(socket);
				socket.on('close', () => this.#sockets.delete(socket));
				socket.on('error', () => {});
			}
			client.pipe(upstream).pipe(client);
		});
		this.#server = server;
		await new Promise<void>((resolve) => server.listen(this.port, '127.0.0.1', resolve));
		this.port = (server.address() as AddressInfo).port;
	}

	async down(): Promise<void> {
		const server = this.#server;
		this.#server = null;
		for (const socket of this.#sockets) socket.destroy();
		if (server) await new Promise<void>((resolve) => server.close(() => resolve()));
	}
}

describe.skipIf(!url)('the database pool', () => {
	const database = url as string;

	it('lives through its idle connections being ended, and the next query opens another', async () => {
		const lines: string[] = [];
		const pool = createPool(database, { max: 3, log: (line) => lines.push(line) });
		cleanups.push(() => pool.end());
		// Three connections at once, then idle in the pool.
		const pids = await Promise.all(
			[1, 2, 3].map(async () => {
				const client = await pool.connect();
				try {
					return (await client.query<{ pid: number }>('select pg_backend_pid() as pid')).rows[0]!
						.pid;
				} finally {
					setTimeout(() => client.release(), 50);
				}
			})
		);
		await until(() => pool.idleCount === 3);
		// Another session ends them, as a restart of PostgreSQL does.
		const admin = new pg.Client({ connectionString: database });
		await admin.connect();
		cleanups.push(() => admin.end());
		await admin.query('select pg_terminate_backend(pid) from unnest($1::int[]) as pid', [pids]);
		await until(() => lines.length === 3);
		expect(pool.idleCount).toBe(0);
		// The log names the error's code and nothing of the database's address or credentials.
		const host = new URL(database).hostname;
		for (const line of lines) {
			expect(line).toMatch(/^A database connection was lost \((57P01|no code)\)/);
			expect(line).not.toContain(host);
		}
		expect((await pool.query<{ ok: number }>('select 1 as ok')).rows[0]!.ok).toBe(1);
		expect(lostConnection({ code: 'ECONNREFUSED', message: 'connect 10.0.0.1:5432' })).toBe(
			'A database connection was lost (ECONNREFUSED); the pool opens another when it needs one'
		);
		expect(lostConnection(null)).toContain('(no code)');
	});

	it('answers /healthz with 503 while the database is away and 200 once it is back', async () => {
		const target = new URL(database);
		const proxy = new Proxy(target.hostname || 'localhost', Number(target.port || 5432));
		await proxy.up();
		cleanups.push(() => proxy.down());
		const through = new URL(database);
		through.hostname = '127.0.0.1';
		through.port = String(proxy.port);
		const lines: string[] = [];
		const pool = createPool(through.href, { max: 2, log: (line) => lines.push(line) });
		cleanups.push(() => pool.end().catch(() => {}));
		const app = createApp({
			handler: (_req, res) => res.end(),
			revision: 'test',
			checks: { database: async () => (await pool.query('select 1 as ok')).rows[0]?.ok === 1 }
		});
		await new Promise<void>((resolve) => app.server.listen(0, '127.0.0.1', resolve));
		cleanups.push(() => app.close());
		const health = async () => {
			const port = (app.server.address() as AddressInfo).port;
			const response = await fetch(`http://127.0.0.1:${port}/healthz`);
			return { status: response.status, body: (await response.json()) as Record<string, string> };
		};
		expect(await health()).toEqual({
			status: 200,
			body: { status: 'ok', revision: 'test', database: 'ok' }
		});
		// The database goes away: its connections are cut and nothing answers.
		await proxy.down();
		await until(() => lines.length >= 1);
		expect(await health()).toEqual({
			status: 503,
			body: { status: 'error', revision: 'test', database: 'error' }
		});
		// It comes back on the same address, and the server, which never stopped, sees it.
		await proxy.up();
		await until(async () => (await health()).status === 200);
		expect((await health()).body.database).toBe('ok');
	});
});
