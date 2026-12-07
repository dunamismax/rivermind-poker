// Push subscriptions and preferences on PostgreSQL (P11.5): one row per device, the
// oldest dropped past the limit, preferences kept, and everything gone with the player.
import { sql } from 'drizzle-orm';
import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { DatabasePushStore, DEFAULT_PREFERENCES, MAX_SUBSCRIPTIONS } from './push.ts';

const url = testDatabaseUrl();

describe.skipIf(!url)('push subscriptions on PostgreSQL', () => {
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
		await db.execute(sql`TRUNCATE players CASCADE`);
		await db.execute(sql`INSERT INTO players (id, handle) VALUES ('p1', 'Ann'), ('p2', 'Bob')`);
	});

	it('keeps devices and choices, and drops them with the player', async () => {
		const store = new DatabasePushStore(db);
		const web = (n: number, playerId = 'p1') => ({
			playerId,
			kind: 'web' as const,
			endpoint: `https://push.test/${n}`,
			p256dh: 'k',
			auth: 'a'
		});
		for (let n = 0; n <= MAX_SUBSCRIPTIONS; n++) await store.add(web(n));
		const mine = await store.subscriptions('p1');
		expect(mine).toHaveLength(MAX_SUBSCRIPTIONS);
		expect(mine[0].endpoint).toBe('https://push.test/1');
		// One endpoint is one device: it moves to whoever subscribed it last.
		await store.add(web(5, 'p2'));
		expect((await store.subscriptions('p2')).map((s) => s.endpoint)).toEqual([
			'https://push.test/5'
		]);
		expect(await store.remove('p1', 'https://push.test/2')).toBe(true);
		expect(await store.remove('p1', 'https://push.test/2')).toBe(false);
		expect(await store.preferences('p1')).toEqual(DEFAULT_PREFERENCES);
		await store.setPreferences('p1', { turn: false, friends: true, invites: false });
		expect(await store.preferences('p1')).toEqual({
			turn: false,
			friends: true,
			invites: false,
			club: false,
			tournament: false,
			waitlist: false
		});
		await store.setPreferences('p1', { turn: false, friends: true, invites: false, club: true });
		expect(await store.preferences('p1')).toEqual({
			turn: false,
			friends: true,
			invites: false,
			club: true,
			tournament: false,
			waitlist: false
		});
		// Legacy update omitting `club`, `tournament`, `waitlist` preserves opt-in flags.
		await store.setPreferences('p1', { turn: true, friends: true, invites: false });
		expect(await store.preferences('p1')).toEqual({
			turn: true,
			friends: true,
			invites: false,
			club: true,
			tournament: false,
			waitlist: false
		});
		await db.execute(sql`DELETE FROM players WHERE id = 'p1'`);
		expect(await store.subscriptions('p1')).toEqual([]);
		expect(await store.preferences('p1')).toEqual(DEFAULT_PREFERENCES);
	});
});
