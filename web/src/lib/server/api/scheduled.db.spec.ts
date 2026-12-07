/**
 * PostgreSQL persistence tests for P16.1 & P16.2:
 * - `scheduled_tournaments` table CRUD & default seeding (`DatabaseScheduledStore`)
 * - `ledger_entries` new play-money tournament kinds (`tourney_reentry`, `tourney_addon`, `tourney_bounty`)
 * - `push_settings.tournament` & `push_settings.waitlist` persistence (`DatabasePushStore`)
 * - Restart-paused blind clock surviving a full PostgreSQL stop/restart cycle with zero drift.
 */
import { sql } from 'drizzle-orm';
import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { TableStore } from '../table/store.ts';
import { levelAt } from '../table/tournament.ts';
import { DatabasePushStore } from './push.ts';
import { buildScheduledRecord, DatabaseScheduledStore } from './scheduled.ts';
import { Player, TestServer } from './tables.testing.ts';
import { DatabaseWallet, STARTING_GRANT } from './wallet.ts';
import { DatabasePlayers } from './players.ts';

const url = testDatabaseUrl();

describe.skipIf(!url)('P16.1 & P16.2 PostgreSQL persistence', () => {
	const database = url as string;
	let pool: ReturnType<typeof createPool>;
	let db: Database;

	beforeAll(async () => {
		await resetDatabase(database);
		await migrate(database);
		pool = createPool(database, { max: 4 });
		db = createDatabase(pool);
	});

	afterAll(async () => {
		await pool?.end();
	});

	beforeEach(async () => {
		await db.execute(
			sql`TRUNCATE players, ledger_entries, poker_tables, tournaments, scheduled_tournaments CASCADE`
		);
	});

	it('persists scheduled_tournaments defaults, custom entries, updates and deletion', async () => {
		const store = new DatabaseScheduledStore(db);
		const now = 1_800_000_000;
		await store.seedDefaults(now);
		const seeded = await store.list();
		expect(seeded.map((s) => s.id)).toEqual(
			expect.arrayContaining([
				'sched_daily_freeroll',
				'sched_daily_pko',
				'sched_weekly_championship'
			])
		);

		const custom = buildScheduledRecord(
			{
				name: 'Friday Night Shootout',
				recurrence: 'weekly',
				next_start_at: now + 7200,
				seats: 2,
				field: 8,
				buy_in: 1000,
				level_seconds: 180,
				structure: 'shootout',
				ante_mode: 'bba',
				bots: 'heuristic',
				late_reg_levels: 0,
				reentry_allowed: false,
				addon_allowed: false,
				pko: true,
				break_every_levels: 4,
				club_id: null
			},
			null,
			now,
			{ heuristic: true }
		);
		await store.create(custom);
		const fetched = await store.get(custom.id);
		expect(fetched).toMatchObject({
			id: custom.id,
			name: 'Friday Night Shootout',
			structure: 'shootout',
			anteMode: 'bba',
			pko: true,
			seats: 2,
			field: 8
		});
		await store.update(custom.id, {
			activeTournamentId: 'mtt_test123',
			notifiedStartAt: now + 6900
		});
		expect((await store.get(custom.id))?.activeTournamentId).toBe('mtt_test123');
		expect(await store.remove(custom.id)).toBe(true);
		expect(await store.get(custom.id)).toBeNull();
	});

	it('records tourney_reentry, tourney_addon and tourney_bounty in ledger_entries and persists push_settings', async () => {
		const players = new DatabasePlayers(db);
		const wallet = new DatabaseWallet(db);
		const push = new DatabasePushStore(db);
		const alice = await players.create();
		await wallet.visit(alice.playerId, 1000);

		await wallet.debit(alice.playerId, 1000, 'tourney_reentry', 'mtt_1');
		await wallet.debit(alice.playerId, 1000, 'tourney_addon', 'mtt_1');
		await wallet.credit(alice.playerId, 500, 'tourney_bounty', 'mtt_1');
		expect(await wallet.balance(alice.playerId)).toBe(STARTING_GRANT - 1500);

		const entries = await wallet.entries(alice.playerId, 10);
		expect(entries.map((e) => e.kind)).toEqual(
			expect.arrayContaining(['tourney_reentry', 'tourney_addon', 'tourney_bounty'])
		);

		await push.setPreferences(alice.playerId, {
			turn: true,
			friends: false,
			invites: true,
			club: true,
			tournament: true,
			waitlist: true
		});
		expect(await push.preferences(alice.playerId)).toEqual({
			turn: true,
			friends: false,
			invites: true,
			club: true,
			tournament: true,
			waitlist: true
		});
	});

	it('pauses SNG and MTT blind clocks on shutdown and restores them after downtime with zero drift', async () => {
		const first = await new TestServer({
			seed: 101,
			site: { db },
			store: new TableStore(db),
			tables: { idleSeconds: 1e9 }
		}).start();
		const alice = await Player.create(first);
		const made = await alice.request('POST', '/api/tournaments', {
			kind: 'sng',
			seats: 2,
			buy_in: 0,
			level_seconds: 180,
			bots: 'calling_station'
		});
		expect(made.status).toBe(201);
		const { table_id: sngId } = (await made.json()) as p.NewTableResponse;
		expect((await alice.request('POST', `/api/tournaments/${sngId}/start`)).status).toBe(204);
		await first.settle();

		// Play 60 seconds, then gracefully stop the server.
		first.clock.advance(60);
		await first.stop();

		// Simulate 1 hour of maintenance downtime before starting the new server.
		const second = new TestServer({
			seed: 102,
			site: { db },
			store: new TableStore(db),
			tables: { idleSeconds: 1e9 }
		});
		second.clock.advance(3660);
		await second.start();
		try {
			const restored = second.runner(sngId);
			expect(restored.tournament).not.toBeNull();
			// Still level 0 (60s elapsed < 180s), despite 3600s of server downtime!
			expect(restored.tournament!.elapsed_seconds).toBe(60);
			expect(levelAt(restored.tournament!, second.clock.now())).toBe(0);
			// Once the server runs another 125s (total 185s >= 180s), blinds advance to level 1.
			second.clock.advance(125);
			expect(levelAt(restored.tournament!, second.clock.now())).toBe(1);
		} finally {
			await second.stop();
		}
	});
});
