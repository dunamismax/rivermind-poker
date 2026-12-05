// The friend store (P11.4) on PostgreSQL: one friendship per pair, requests both ways at
// once, accept, remove, and a deleted player's friendships gone with them.
import { sql } from 'drizzle-orm';
import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { DatabaseFriends } from './friends.ts';
import { DatabasePlayers } from './players.ts';

const url = testDatabaseUrl();

describe.skipIf(!url)('friends in PostgreSQL', () => {
	let pool: ReturnType<typeof createPool>;
	let db: Database;
	let friends: DatabaseFriends;
	let players: DatabasePlayers;

	beforeAll(async () => {
		await resetDatabase(url as string);
		await migrate(url as string);
		pool = createPool(url as string);
		db = createDatabase(pool);
		friends = new DatabaseFriends(db);
		players = new DatabasePlayers(db);
	});

	afterAll(async () => {
		await pool?.end();
	});

	beforeEach(async () => {
		await db.execute(sql`TRUNCATE players RESTART IDENTITY CASCADE`);
		for (const id of ['p_a', 'p_b', 'p_c']) await players.claim(id);
	});

	it('asks, accepts and removes, one row per pair', async () => {
		expect(await friends.request('p_a', 'p_b', 100)).toBe('sent');
		expect(await friends.request('p_a', 'p_b', 101)).toBe('already');
		expect(await friends.between('p_b', 'p_a')).toBe('incoming');
		expect(await friends.links('p_a')).toEqual([
			{ otherId: 'p_b', status: 'outgoing', since: 100 }
		]);
		expect(await friends.accept('p_a', 'p_b', 102)).toBe(false);
		expect(await friends.request('p_b', 'p_a', 103)).toBe('accepted');
		expect(await friends.links('p_b')).toEqual([{ otherId: 'p_a', status: 'friends', since: 103 }]);
		const rows = await db.execute(sql`SELECT count(*)::int AS n FROM friendships`);
		expect(rows.rows[0].n).toBe(1);
		expect(await friends.remove('p_b', 'p_a')).toBe(true);
		expect(await friends.remove('p_b', 'p_a')).toBe(false);
		expect(await friends.links('p_a')).toEqual([]);
	});

	it('keeps one of two requests made at once, and accepts with the other', async () => {
		const both = await Promise.all([
			friends.request('p_a', 'p_c', 200),
			friends.request('p_c', 'p_a', 200)
		]);
		expect(both.sort()).toEqual(['accepted', 'sent']);
		expect(await friends.between('p_a', 'p_c')).toBe('friends');
	});

	it('goes with a player who is erased', async () => {
		await friends.request('p_a', 'p_b', 1);
		await friends.request('p_c', 'p_a', 1);
		await players.markDeleted('p_a');
		await players.erase('p_a');
		const rows = await db.execute(sql`SELECT count(*)::int AS n FROM friendships`);
		expect(rows.rows[0].n).toBe(0);
	});
});
