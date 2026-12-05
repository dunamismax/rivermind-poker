// The analytics (P11.3) from the columns the table store writes with each hand, against
// the replay of every hand: the same figures over fuzzed hands with practice hands mixed
// in, the fill of people's rows stored before the columns, and the leaderboards' sums:
// wallet hands only, listed accounts only, and a window by when hands ended.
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
import { playerAnalytics } from './analytics.ts';
import { DatabaseHands, fillSeatStats, seatRecords } from './hands.ts';
import { DatabasePlayers } from './players.ts';

const url = testDatabaseUrl();

const PEOPLE = ['p_ann', 'p_bo', 'p_cy'];

describe.skipIf(!url)('analytics and leaderboards from stored columns', () => {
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

	it('answers what the replay does, over fuzzed hands with practice hands mixed in', async () => {
		await storeHands('wallet-1', false, 150);
		await storeHands('practice-1', true, 40);
		await storeHands('wallet-2', false, 150);
		for (const id of PEOPLE) {
			const analytics = await hands.analytics(id);
			expect(analytics.stats.hands, id).toBeGreaterThan(80);
			const played = await hands.played(id, 1_000_000);
			expect(analytics, id).toEqual(playerAnalytics(played, id, await hands.stats(id)));
			// The figures hang together.
			const positions = analytics.positions.reduce((n, p) => n + p.hands, 0);
			expect(positions, id).toBe(analytics.stats.hands);
			expect(
				analytics.positions.reduce((n, p) => n + p.net, 0),
				id
			).toBe(analytics.stats.net);
			expect(analytics.graph.at(-1), id).toMatchObject({
				hand: analytics.stats.hands,
				net: analytics.stats.net
			});
		}
		const empty = await db.execute(
			sql`SELECT count(*)::int AS n FROM hand_players WHERE street_seen IS NULL OR position IS NULL OR pot IS NULL`
		);
		expect(empty.rows[0].n).toBe(0);
	});

	it('fills the analytics columns of people’s rows stored before them', async () => {
		await storeHands('wallet-1', false, 90);
		await storeHands('practice-1', true, 20);
		const columns = sql`SELECT hand_id, seat_no, position, three_bet_chance, three_bet, street_seen,
			showdown, showdown_won, pot, flop_bets, flop_calls, turn_bets, turn_calls, river_bets,
			river_calls FROM hand_players WHERE player_id IS NOT NULL ORDER BY hand_id, seat_no`;
		const written = (await db.execute(columns)).rows;
		const before = await Promise.all(PEOPLE.map((id) => hands.analytics(id)));
		await db.execute(sql`UPDATE hand_players SET position = NULL, three_bet_chance = NULL,
			three_bet = NULL, street_seen = NULL, showdown = NULL, showdown_won = NULL, pot = NULL,
			flop_bets = NULL, flop_calls = NULL, turn_bets = NULL, turn_calls = NULL,
			river_bets = NULL, river_calls = NULL`);
		expect((await hands.analytics(PEOPLE[0])).graph).toEqual([{ hand: 0, net: 0, bb: 0 }]);
		const filled = await fillSeatStats(db, { batch: 7 });
		expect(filled).toBeGreaterThan(80);
		expect(filled).toBeLessThanOrEqual(110);
		expect((await db.execute(columns)).rows).toEqual(written);
		expect(await Promise.all(PEOPLE.map((id) => hands.analytics(id)))).toEqual(before);
		expect(await fillSeatStats(db)).toBe(0);
		// Bots' rows stay empty: no figure reads them.
		const bots = await db.execute(
			sql`SELECT count(*)::int AS n FROM hand_players WHERE player_id IS NULL AND street_seen IS NOT NULL`
		);
		expect(bots.rows[0].n).toBe(0);
	});

	it('sums wallet hands for the leaderboards, of listed accounts alone', async () => {
		const players = new DatabasePlayers(db);
		for (const id of PEOPLE) await players.claim(id);
		await storeHands('wallet-1', false, 120);
		await storeHands('practice-1', true, 40);
		// Nobody has a username yet: nobody may be listed, but each has their own sums.
		expect(await hands.totals(null)).toEqual([]);
		for (const id of PEOPLE) {
			const mine = await hands.totals(null, id);
			const stats = await hands.stats(id);
			expect(
				mine.reduce((n, g) => n + g.hands, 0),
				id
			).toBe(stats.hands);
			expect(
				mine.reduce((n, g) => n + g.net, 0),
				id
			).toBe(stats.net);
		}
		await players.setUsername(PEOPLE[0], 'Ann', 1);
		await players.setUsername(PEOPLE[1], 'Bo_1', 1);
		await players.setListed(PEOPLE[1], false);
		const listed = await hands.totals(null);
		expect(new Set(listed.map((g) => g.playerId))).toEqual(new Set([PEOPLE[0]]));
		expect(listed.every((g) => g.name === 'Ann')).toBe(true);
		// A window by when the hands ended: none ended in the future.
		const later = Math.floor(Date.now() / 1000) + 3600;
		expect(await hands.totals(later, PEOPLE[0])).toEqual([]);
		expect(await players.byUsername('ann')).toMatchObject({ playerId: PEOPLE[0] });
		expect(await players.byUsername('bo_1')).toMatchObject({ playerId: PEOPLE[1], listed: false });
	});
});
