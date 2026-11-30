// Tables nobody uses, and the owner's close, across a restart on PostgreSQL
// (P6A.18): the time of a table's last use is saved with it, so its six hours
// run on in the next server, and a table the owner closed stays closed.
import { sql } from 'drizzle-orm';
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { ManualClock } from '../table/clock.ts';
import { TableStore } from '../table/store.ts';
import { IDLE_SWEEP_SECONDS, OWNER_CLOSED, TABLE_IDLE_SECONDS } from './tables.ts';
import { Player, TestServer, tick } from './tables.testing.ts';
import { STARTING_GRANT } from './wallet.ts';

const url = testDatabaseUrl();

describe.skipIf(!url)('tables nobody uses, across a restart (P6A.18)', () => {
	const database = url as string;
	let pool: ReturnType<typeof createPool>;
	let db: Database;
	const servers: TestServer[] = [];

	beforeAll(async () => {
		await resetDatabase(database);
		await migrate(database);
		pool = createPool(database, { max: 16 });
		db = createDatabase(pool);
	});

	afterAll(async () => {
		await pool?.end();
	});

	beforeEach(async () => {
		await db.execute(
			sql`TRUNCATE players, ledger_entries, player_reports, player_relations, safety_signals, poker_tables RESTART IDENTITY CASCADE`
		);
	});

	afterEach(async () => {
		while (servers.length) await servers.pop()!.stop();
	});

	async function serve(clock: ManualClock): Promise<TestServer> {
		const server = await new TestServer({
			site: { db },
			store: new TableStore(db),
			runner: { clock }
		}).start();
		servers.push(server);
		return server;
	}

	async function pass(server: TestServer, seconds: number): Promise<void> {
		server.clock.advance(seconds);
		await tick();
		await tick();
		await server.settle();
		await server.tables.settled();
	}

	async function stop(server: TestServer): Promise<void> {
		await server.stop();
		servers.splice(servers.indexOf(server), 1);
	}

	it('count six hours from the last use before the restart', async () => {
		const clock = new ManualClock();
		const first = await serve(clock);
		const alice = await Player.create(first);
		const tableId = await alice.newTable(3, 'calling_station');
		const socket = await alice.socket();
		await socket.join(tableId);
		await pass(first, 2 * 3600);
		socket.close();
		await first.settle();
		// A change saves the table, and its last use with it.
		const runner = first.runner(tableId);
		await runner.sitOut(alice.playerId);
		await pass(first, 600);
		const used = runner.humanAt;
		expect(used).toBeGreaterThan(1_000_000 + 2 * 3600 - IDLE_SWEEP_SECONDS);
		await stop(first);

		const second = await serve(clock);
		const restored = second.runner(tableId);
		expect(restored.humanAt).toBe(used);
		await pass(second, used + TABLE_IDLE_SECONDS - IDLE_SWEEP_SECONDS - clock.now());
		expect(second.tables.manager.get(tableId)).not.toBeNull();
		await pass(second, 2 * IDLE_SWEEP_SECONDS);
		expect(second.tables.manager.get(tableId)).toBeNull();
		// She was away and is paid back: her whole buy-in, less what the blinds took.
		expect(await alice.balance()).toBeGreaterThan(STARTING_GRANT - 1_000);
	});

	it('keep a table the owner closed mid-hand closed, everyone paid back', async () => {
		const clock = new ManualClock();
		const first = await serve(clock);
		const alice = await Player.create(first);
		const bob = await Player.create(first);
		const tableId = await alice.newTable(2, null);
		const sat = await bob.request('POST', `/api/tables/${tableId}/seat`, { seat: 1 });
		expect(sat.status, await sat.text()).toBe(200);
		await first.settle();
		expect(first.runner(tableId).table.handInProgress).toBe(true);
		await first.tables.close(tableId, OWNER_CLOSED);
		expect([await alice.balance(), await bob.balance()]).toEqual([STARTING_GRANT, STARTING_GRANT]);
		await stop(first);

		const second = await serve(clock);
		expect(second.tables.manager.get(tableId)).toBeNull();
		const stored = await db.execute(sql`SELECT status FROM poker_tables WHERE id = ${tableId}`);
		expect(stored.rows).toEqual([{ status: 'closed' }]);
		// The hands stay, so replays and stats do too.
		const hands = await db.execute(
			sql`SELECT count(*)::int AS n FROM hands WHERE table_id = ${tableId}`
		);
		expect(hands.rows[0].n).toBeGreaterThan(0);
	});
});
