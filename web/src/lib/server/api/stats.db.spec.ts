// The stats (P6A.4) from the columns the table store writes with each hand, against
// the replay of every hand they replaced: the same figures over fuzzed hands with
// practice hands mixed in, the window over wallet hands alone, a deleted guest's hands
// left out, and the fill of rows stored before the columns.
import { sql } from 'drizzle-orm';
import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { playRandomHand } from '../engine/fuzz.ts';
import { handRecord } from '../engine/history.ts';
import { shuffle, type Random } from '../engine/random.ts';
import { seededRandom } from '../engine/random.testing.ts';
import { TableStore, type FinishedHand } from '../table/store.ts';
import { DatabaseHands, DELETED_PLAYER, fillSeatStats, seatRecords } from './hands.ts';
import { playerStats } from './stats.ts';

const url = testDatabaseUrl();

const PEOPLE = ['p_ann', 'p_bo', 'p_cy'];

describe.skipIf(!url)('stats from stored columns', () => {
	const database = url as string;
	let pool: ReturnType<typeof createPool>;
	let db: Database;
	let store: TableStore;
	let hands: DatabaseHands;
	let rng: Random;
	const handNos = new Map<string, number>();

	beforeAll(async () => {
		await resetDatabase(database);
		await migrate(database);
		pool = createPool(database);
		db = createDatabase(pool);
		store = new TableStore(db);
		hands = new DatabaseHands(db);
	});

	afterAll(async () => {
		await pool?.end();
	});

	beforeEach(async () => {
		await db.execute(sql`TRUNCATE players, poker_tables RESTART IDENTITY CASCADE`);
		handNos.clear();
		rng = seededRandom(64);
	});

	/** Store `count` fuzzed hands at a table, each seating the people in random seats. */
	async function storeHands(tableId: string, practice: boolean, count: number): Promise<void> {
		const finished: FinishedHand[] = [];
		for (let n = 0; n < count; n++) {
			const state = playRandomHand(2 + rng.below(8), rng, { checkIllegal: false });
			const dealt = state.stacks.map((_, seat) => seat).filter((seat) => state.dealtIn[seat]);
			const people = shuffle([...PEOPLE], rng);
			const seats = state.stacks.map((_, seat) => {
				if (!dealt.includes(seat)) return null;
				const playerId = rng.below(4) ? people.pop() : undefined;
				return playerId
					? { playerId, name: playerId, bot: null }
					: { playerId: `bot-${seat}`, name: 'Bot', bot: 'calling' };
			});
			const handNo = (handNos.get(tableId) ?? 0) + 1;
			handNos.set(tableId, handNo);
			finished.push({
				handNo,
				button: state.button,
				record: handRecord(state),
				seats: seatRecords({ handNo, state, seats })
			});
		}
		await store.save({
			tableId,
			name: tableId,
			state: {
				config: {
					seat_count: 9,
					small_blind: 1,
					big_blind: 2,
					ante: 0,
					min_buy_in: 40,
					max_buy_in: 200
				},
				lobby: practice ? { practice: PEOPLE[0] } : {}
			},
			seats: [],
			current: null,
			finished
		});
	}

	/** The stats as P6.2 worked them out, replaying every stored hand. */
	async function replayed(playerId: string, limit?: number) {
		return playerStats(await hands.played(playerId, 1_000_000), playerId, limit);
	}

	it('answers what the replay does, over fuzzed hands with practice hands mixed in', async () => {
		await storeHands('wallet-1', false, 120);
		await storeHands('practice-1', true, 40);
		await storeHands('wallet-2', false, 120);
		await storeHands('practice-2', true, 30);
		for (const id of PEOPLE) {
			const stats = await hands.stats(id);
			expect(stats.hands, id).toBeGreaterThan(50);
			expect(stats.practice_hands, id).toBeGreaterThan(10);
			expect(stats, id).toEqual(await replayed(id));
		}
		// Every seat's row was written with its columns, the bots' among them.
		const empty = await db.execute(
			sql`SELECT count(*)::int AS n FROM hand_players WHERE big_blind IS NULL OR vpip IS NULL OR pfr IS NULL`
		);
		expect(empty.rows[0].n).toBe(0);
	});

	it('counts the newest wallet hands, which no number of practice hands can push out', async () => {
		await storeHands('wallet-1', false, 60);
		const before = Object.fromEntries(
			await Promise.all(PEOPLE.map(async (id) => [id, await hands.stats(id, 20)] as const))
		);
		for (const [n, extra] of [1, 9, 40].entries()) {
			await storeHands(`practice-${n}`, true, extra);
			for (const id of PEOPLE) {
				const stats = await hands.stats(id, 20);
				expect(stats, id).toEqual(await replayed(id, 20));
				const { practice_hands, ...competitive } = stats;
				const { practice_hands: was, ...then } = before[id];
				expect(competitive, id).toEqual(then);
				expect(practice_hands, id).toBeGreaterThan(was);
				expect(competitive.hands, id).toBe(20);
			}
		}
	});

	it('leaves a deleted guest’s hands out', async () => {
		await storeHands('wallet-1', false, 80);
		const others = await hands.stats(PEOPLE[1]);
		await hands.anonymize(PEOPLE[0]);
		expect((await hands.stats(PEOPLE[0])).hands).toBe(0);
		expect(await hands.stats(PEOPLE[1])).toEqual(others);
		const deleted = await db.execute(
			sql`SELECT count(*)::int AS n FROM hand_players WHERE player_id = ${DELETED_PLAYER}`
		);
		expect(deleted.rows[0].n).toBeGreaterThan(0);
	});

	it('fills the columns of hands stored before them, as the store writes them', async () => {
		await storeHands('wallet-1', false, 90);
		await storeHands('practice-1', true, 20);
		const columns = sql`SELECT hand_id, seat_no, big_blind, vpip, pfr FROM hand_players ORDER BY hand_id, seat_no`;
		const written = (await db.execute(columns)).rows;
		const stats = await Promise.all(PEOPLE.map((id) => hands.stats(id)));
		await db.execute(sql`UPDATE hand_players SET big_blind = NULL, vpip = NULL, pfr = NULL`);
		expect((await hands.stats(PEOPLE[0])).hands).toBe(0);
		expect(await fillSeatStats(db, { batch: 7 })).toBe(110);
		expect((await db.execute(columns)).rows).toEqual(written);
		expect(await Promise.all(PEOPLE.map((id) => hands.stats(id)))).toEqual(stats);
		expect(await fillSeatStats(db)).toBe(0);
	});
});
