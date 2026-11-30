// The owner's counts on PostgreSQL (P7.1): guests and stored hands, in all and in the
// last 24 hours, and the guests who played and came back on another day (P7.7), with
// deleted guests and the stand-in for them left out.
import { sql } from 'drizzle-orm';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { storedCounts } from './counts.ts';
import { DELETED_PLAYER } from './hands.ts';

const url = testDatabaseUrl();

describe.skipIf(!url)("the owner's stored counts, on PostgreSQL", () => {
	const database = url as string;
	let pool: ReturnType<typeof createPool>;
	let db: Database;

	beforeAll(async () => {
		await resetDatabase(database);
		await migrate(database);
		pool = createPool(database, { max: 2 });
		db = createDatabase(pool);
	});

	afterAll(async () => {
		await pool?.end();
	});

	it('counts guests and hands, in all and in the last day', async () => {
		expect(await storedCounts(db)).toEqual({
			guests: 0,
			guests_new_day: 0,
			guests_seen_day: 0,
			hands: 0,
			hands_day: 0,
			guests_played: 0,
			guests_returned: 0
		});
		const old = sql`now() - interval '3 days'`;
		await db.execute(sql`
			INSERT INTO players (id, handle, created_at, last_seen_at, deleted_at) VALUES
				('p_new', 'New', now(), now(), NULL),
				('p_old_seen', 'Old seen', ${old}, now(), NULL),
				('p_old', 'Old', ${old}, ${old}, NULL),
				('p_gone', 'Gone', now(), now(), now()),
				(${DELETED_PLAYER}, 'Former guest', ${old}, ${old}, NULL)
		`);
		await db.execute(sql`
			INSERT INTO poker_tables (id, name, seat_count, small_blind, big_blind, min_buy_in, max_buy_in)
			VALUES ('t1', 'Table', 2, 50, 100, 2000, 20000)
		`);
		await db.execute(sql`
			INSERT INTO hands (table_id, hand_no, button, started_at, ended_at) VALUES
				('t1', 1, 0, ${old}, ${old}),
				('t1', 2, 1, now() - interval '2 hours', now() - interval '2 hours'),
				('t1', 3, 0, now(), NULL)
		`);
		// Who was dealt in: a guest on two days, one on one day, one today, a deleted guest
		// and the stand-in for deleted guests on two days, and a bot.
		const hand = (no: number) => sql`(SELECT id FROM hands WHERE hand_no = ${no})`;
		await db.execute(sql`
			INSERT INTO hand_players (hand_id, seat_no, player_id, display_name, bot_kind, net) VALUES
				(${hand(1)}, 0, 'p_old_seen', 'Old seen', NULL, 0),
				(${hand(1)}, 1, 'p_old', 'Old', NULL, 0),
				(${hand(1)}, 2, 'p_gone', 'Gone', NULL, 0),
				(${hand(1)}, 3, ${DELETED_PLAYER}, 'Former guest', NULL, 0),
				(${hand(1)}, 4, NULL, 'Bot', 'calling_station', 0),
				(${hand(2)}, 0, 'p_old_seen', 'Old seen', NULL, 0),
				(${hand(3)}, 0, 'p_new', 'New', NULL, 0),
				(${hand(3)}, 1, 'p_gone', 'Gone', NULL, 0),
				(${hand(3)}, 2, ${DELETED_PLAYER}, 'Former guest', NULL, 0)
		`);
		expect(await storedCounts(db)).toEqual({
			guests: 3,
			guests_new_day: 1,
			guests_seen_day: 2,
			hands: 3,
			hands_day: 1,
			guests_played: 3,
			guests_returned: 1
		});
	});
});
