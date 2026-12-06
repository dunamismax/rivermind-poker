// Tournaments on PostgreSQL (P11.6): a Sit-and-Go saved with its table survives a
// restart part-way, finishes on the next server, pays its prize once in the save that
// ended it, and stores each person's finish; a finished one restored pays nothing more.
import { sql } from 'drizzle-orm';
import { afterAll, afterEach, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { TableStore } from '../table/store.ts';
import { Player, TestServer } from './tables.testing.ts';
import { STARTING_GRANT } from './wallet.ts';

const url = testDatabaseUrl();

describe.skipIf(!url)('tournaments on PostgreSQL', () => {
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
		await db.execute(sql`TRUNCATE players, ledger_entries, poker_tables CASCADE`);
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

	it('survives a restart part-way and pays its prize once', async () => {
		const first = await serve(21);
		const alice = await Player.create(first);
		const bob = await Player.create(first);
		const made = await alice.json<p.NewTableResponse>('POST', '/api/tournaments', {
			seats: 2,
			buy_in: 1000,
			bots: null
		});
		const tableId = made.table_id;
		expect((await bob.request('POST', `/api/tournaments/${tableId}/register`, {})).status).toBe(
			200
		);
		await first.settle();
		const before = first.runner(tableId).tournament!;
		expect(before.status).toBe('running');
		const saved = await db.execute<{ practice: boolean; tournament: boolean; status: string }>(
			sql`SELECT practice, tournament, state->'lobby'->'tournament'->>'status' AS status FROM poker_tables WHERE id = ${tableId}`
		);
		// Tournament tables are flagged `tournament`, never `practice`, so hands stay out of cash stats without inflating practice_hands (P12.1).
		expect(saved.rows[0]).toEqual({ practice: false, tournament: true, status: 'running' });
		await first.stop();
		servers.splice(servers.indexOf(first), 1);

		const second = await serve(22);
		const runner = second.runner(tableId);
		expect(runner.tournament).toMatchObject({
			status: 'running',
			pool: 2000,
			entrants: before.entrants
		});
		expect(runner.table.tournament).toBe(true);
		second.clock.advance(3600);
		await second.settle();
		await runner.waitUntil(() => runner.tournament!.status === 'finished', 30);
		await second.settle();
		const winner = runner.tournament!.places.find((x) => x.place === 1)!;
		const [won, lost] = winner.player_id === alice.playerId ? [alice, bob] : [bob, alice];
		const balances = async () => [
			await Player.from(second, won).balance(),
			await Player.from(second, lost).balance()
		];
		expect(await balances()).toEqual([STARTING_GRANT + 1000, STARTING_GRANT - 1000]);
		const results = await db.execute(
			sql`SELECT player_id, place, prize::int AS prize, entrants FROM tournament_results ORDER BY place`
		);
		expect(results.rows).toEqual([
			{ player_id: won.playerId, place: 1, prize: 2000, entrants: 2 },
			{ player_id: lost.playerId, place: 2, prize: 0, entrants: 2 }
		]);
		await second.stop();
		servers.splice(servers.indexOf(second), 1);

		// Restored finished, it pays nothing again and closes once its results have been up.
		const third = await serve(23);
		expect(third.runner(tableId).tournament!.status).toBe('finished');
		third.clock.advance(4000); // past the second server's finish (each test clock starts at the same time)
		await third.settle();
		await third.tables.settled();
		expect(third.tables.manager.get(tableId)).toBeNull();
		expect([
			await Player.from(third, won).balance(),
			await Player.from(third, lost).balance()
		]).toEqual([STARTING_GRANT + 1000, STARTING_GRANT - 1000]);
		const prizes = await db.execute(
			sql`SELECT count(*)::int AS n FROM ledger_entries WHERE kind = 'tourney_prize'`
		);
		expect(prizes.rows[0]).toEqual({ n: 1 });
		const history = await Player.from(third, won).json<p.TournamentHistoryResponse>(
			'GET',
			'/api/tournaments/history'
		);
		expect(history.trophies).toEqual({ played: 1, wins: 1, cashes: 1, prizes: 2000, net: 1000 });
		// Tournament hands appear in /hands without the Practice label and do not count in cash or practice stats (P12.1).
		const wonPlayer = Player.from(third, won);
		const handsList = await wonPlayer.json<p.HandListResponse>('GET', '/api/hands');
		expect(handsList.hands.length).toBeGreaterThan(0);
		expect(handsList.hands.every((h) => h.practice === false)).toBe(true);
		const stats = await wonPlayer.json<p.StatsResponse>('GET', '/api/stats');
		expect(stats.hands).toBe(0);
		expect(stats.practice_hands).toBe(0);
		const analytics = await wonPlayer.json<p.AnalyticsResponse>('GET', '/api/analytics');
		expect(analytics.stats.hands).toBe(0);
		expect(analytics.stats.practice_hands).toBe(0);
	});
});
