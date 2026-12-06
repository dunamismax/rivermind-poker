// Multi-table tournaments on PostgreSQL (P11.6): a running MTT survives a restart, its
// coordinator taking its tables back, and pays each prize once in the save that ends it.
import { sql } from 'drizzle-orm';
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { TableStore } from '../table/store.ts';
import type { MttState } from './mtt.ts';
import { Player, TestServer, tick } from './tables.testing.ts';
import { STARTING_GRANT } from './wallet.ts';

const url = testDatabaseUrl();

async function until(done: () => boolean, what: string, seconds = 30): Promise<void> {
	const deadline = Date.now() + seconds * 1000;
	while (Date.now() < deadline) {
		if (done()) return;
		await tick();
	}
	throw new Error(`never: ${what}`);
}

describe.skipIf(!url)('multi-table tournaments on PostgreSQL', () => {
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
		await db.execute(sql`TRUNCATE players, ledger_entries, poker_tables, tournaments CASCADE`);
	});

	afterEach(async () => {
		while (servers.length) await servers.pop()!.stop();
	});

	async function serve(seed: number): Promise<TestServer> {
		const server = await new TestServer({
			seed,
			site: { db },
			store: new TableStore(db),
			tables: { idleSeconds: 1e9 }
		}).start();
		servers.push(server);
		return server;
	}

	it('carries on across a restart and pays once', async () => {
		const first = await serve(41);
		const alice = await Player.create(first);
		const made = await alice.json<p.NewTableResponse>('POST', '/api/tournaments', {
			kind: 'mtt',
			field: 12,
			seats: 6,
			buy_in: 1000,
			bots: 'calling_station'
		});
		const id = made.table_id;
		// Registering is saved: a restart before the start keeps the entry.
		const saved = await db.execute<{ status: string }>(
			sql`SELECT status FROM tournaments WHERE id = ${id}`
		);
		expect(saved.rows).toEqual([{ status: 'registering' }]);
		expect((await alice.request('POST', `/api/tournaments/${id}/start`)).status).toBe(204);
		const before = first.tables.mtts.states.get(id) as MttState;
		const at = before.tables.find((t) => first.runner(t).table.seatOf(alice.playerId) !== null)!;
		await first.runner(at).sitOut(alice.playerId);
		await first.stop();
		servers.splice(servers.indexOf(first), 1);

		const second = await serve(42);
		const state = second.tables.mtts.states.get(id) as MttState;
		expect(state.status).toBe('running');
		expect(state.tables).toEqual(before.tables);
		for (const t of state.tables) expect(second.runner(t).table.tournament).toBe(true);
		// Restored MTT humans are marked disconnected until they rejoin via /ws (P12.1).
		const at2 = state.tables.find((t) => second.runner(t).table.seatOf(alice.playerId) !== null)!;
		const aliceSeat = second.runner(at2).table.seatOf(alice.playerId)!;
		expect(second.runner(at2).table.seats[aliceSeat]!.connected).toBe(false);
		// MTT tables are marked `tournament = true, practice = false` (P12.1).
		const tableFlags = await db.execute<{ practice: boolean; tournament: boolean }>(
			sql`SELECT practice, tournament FROM poker_tables WHERE id = ${at2}`
		);
		expect(tableFlags.rows).toEqual([{ practice: false, tournament: true }]);
		// Alice leaves her table: once no person is left, the bots are placed by chips.
		await second.runner(at2).leave(alice.playerId);
		await until(() => state.status === 'finished', 'the MTT finished');
		const mine = state.places.find((x) => x.player_id === alice.playerId)!;
		expect(await Player.from(second, alice).balance()).toBe(STARTING_GRANT - 1000 + mine.prize);
		const results = await db.execute(
			sql`SELECT place, entrants FROM tournament_results WHERE table_id = ${id}`
		);
		expect(results.rows).toEqual([{ place: mine.place, entrants: 12 }]);
		const row = await db.execute(sql`SELECT status FROM tournaments WHERE id = ${id}`);
		expect(row.rows).toEqual([{ status: 'finished' }]);
		await second.stop();
		servers.splice(servers.indexOf(second), 1);

		// Restored finished, it pays nothing again.
		const third = await serve(43);
		expect(third.tables.mtts.states.get(id)?.status).toBe('finished');
		const prizes = await db.execute(
			sql`SELECT count(*)::int AS n FROM ledger_entries WHERE kind = 'tourney_prize'`
		);
		expect(prizes.rows).toEqual([{ n: mine.prize > 0 ? 1 : 0 }]);
	}, 60_000);
});
