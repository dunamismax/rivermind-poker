// Hand History Studio on PostgreSQL (P15.1): projected summary columns written on hand
// end without replaying `hand_histories`, safe backfill of legacy rows via `fillSeatStats`,
// SQL filters, `hand_bookmarks` CRUD & erasure in `Site.erase`, and personal exports.
import { sql } from 'drizzle-orm';
import { afterAll, beforeAll, beforeEach, describe, expect, it } from 'vitest';
import { card } from '../../engine/cards.ts';
import { createDatabase, createPool, type Database } from '../db/index.ts';
import { migrate } from '../db/migrate.ts';
import { handBookmarks, handHistories, handPlayers, hands, pokerTables } from '../db/schema.ts';
import { resetDatabase, testDatabaseUrl } from '../db/testing.ts';
import { FORMAT as HISTORY_FORMAT, handRecord } from '../engine/history.ts';
import { Action, apply, handConfig, startHand } from '../engine/state.ts';
import { TableStore } from '../table/store.ts';
import { createApi } from './api.ts';
import { COOKIE_NAME, issueSession } from './auth.ts';
import {
	fillSeatStats,
	handProjection,
	seatRecords,
	type FinishedHand,
	type HandSummaryItem
} from './hands.ts';
import { UNLIMITED } from './safety.ts';
import { Site } from './site.ts';

const url = testDatabaseUrl();

function deckWith(cards: string[]): number[] {
	const prefix = cards.map(card);
	const used = new Set(prefix);
	const rest: number[] = [];
	for (let c = 0; c < 52; c++) if (!used.has(c)) rest.push(c);
	return [...prefix, ...rest];
}

function makeAllInShowdown(
	handNo: number,
	aliceId: string,
	aliceName: string,
	bobId: string,
	bobName: string
): FinishedHand {
	// Deal order starts left of button (seat 1 = BB, then seat 0 = BTN/SB).
	const deck = deckWith(['Kd', 'As', 'Kc', 'Ah', '2c', '7d', '9s', 'Jh', '3c']);
	let state = startHand(handConfig(50, 100), [2000, 2000], 0, { deck });
	state = apply(state, Action.of('raise', 2000));
	state = apply(state, Action.call());
	return {
		handNo,
		state,
		seats: [
			{ playerId: aliceId, name: aliceName, bot: null },
			{ playerId: bobId, name: bobName, bot: null }
		]
	};
}

function makeFoldHand(handNo: number, aliceId: string, aliceName: string): FinishedHand {
	const deck = deckWith(['Qs', '7h', 'Qc', '2d', 'Ac', 'Kd', '9h', '5s', '3d']);
	let state = startHand(handConfig(25, 50), [1000, 1000], 0, { deck });
	state = apply(state, Action.fold());
	return {
		handNo,
		state,
		seats: [
			{ playerId: aliceId, name: aliceName, bot: null },
			{ playerId: 'bot:heuristic', name: 'RiverMind Easy', bot: 'heuristic' }
		]
	};
}

describe.skipIf(!url)('P15.1 Hand History Studio on PostgreSQL', () => {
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
			sql`TRUNCATE players, poker_tables, hands, hand_players, hand_histories, hand_bookmarks CASCADE`
		);
	});

	it('projects summary columns on write, lists without replaying history, filters and handles bookmarks & erasure', async () => {
		const site = new Site({ secret: Buffer.from('pg-studio-secret'), db, limits: UNLIMITED });
		const store = new TableStore(db);
		const api = createApi(site);
		const alice = await site.players.create();
		const bob = await site.players.create();

		const call = (playerId: string, method: string, path: string, body?: unknown) =>
			api(
				new Request(`http://localhost${path}`, {
					method,
					headers: {
						cookie: `${COOKIE_NAME}=${issueSession(site.secret, playerId, site.clock())}`,
						...(body !== undefined ? { 'content-type': 'application/json' } : {})
					},
					body: body !== undefined ? JSON.stringify(body) : undefined
				}),
				{ peer: '127.0.0.1' }
			);

		const cashHand = makeAllInShowdown(1, alice.playerId, alice.handle, bob.playerId, bob.handle);
		const pracHand = makeFoldHand(1, alice.playerId, alice.handle);
		const tourneyHand = makeAllInShowdown(
			1,
			alice.playerId,
			alice.handle,
			bob.playerId,
			'Tourney Rival'
		);

		await store.save({
			tableId: 't_cash',
			name: 'Cash 50/100',
			state: {
				config: {
					seat_count: 2,
					small_blind: 50,
					big_blind: 100,
					ante: 0,
					min_buy_in: 4000,
					max_buy_in: 10000
				},
				lobby: {}
			},
			seats: [],
			current: null,
			finished: [
				{
					handNo: 1,
					button: cashHand.state.button,
					record: handRecord(cashHand.state),
					seats: seatRecords(cashHand),
					projection: handProjection(cashHand.state)
				}
			]
		});
		await store.save({
			tableId: 't_prac',
			name: 'Practice',
			state: {
				config: {
					seat_count: 2,
					small_blind: 25,
					big_blind: 50,
					ante: 0,
					min_buy_in: 1000,
					max_buy_in: 1000
				},
				lobby: { practice: alice.playerId }
			},
			seats: [],
			current: null,
			finished: [
				{
					handNo: 1,
					button: pracHand.state.button,
					record: handRecord(pracHand.state),
					seats: seatRecords(pracHand),
					projection: handProjection(pracHand.state)
				}
			]
		});
		await store.save({
			tableId: 't_tourney',
			name: 'SNG Table',
			state: {
				config: {
					seat_count: 2,
					small_blind: 50,
					big_blind: 100,
					ante: 0,
					min_buy_in: 2000,
					max_buy_in: 2000
				},
				lobby: { tournament: { format: 1, kind: 'sng', status: 'running' } }
			},
			seats: [],
			current: null,
			finished: [
				{
					handNo: 1,
					button: tourneyHand.state.button,
					record: handRecord(tourneyHand.state),
					seats: seatRecords(tourneyHand),
					projection: handProjection(tourneyHand.state)
				}
			]
		});

		// Verify projected columns were persisted directly on write.
		const projectedRows = await db
			.select({
				tableId: hands.tableId,
				seatCount: hands.seatCount,
				smallBlind: hands.smallBlind,
				boardCards: hands.boardCards,
				showdown: hands.showdown,
				formatKind: hands.formatKind,
				pot: hands.pot
			})
			.from(hands);
		expect(projectedRows).toEqual(
			expect.arrayContaining([
				expect.objectContaining({
					tableId: 't_cash',
					seatCount: 2,
					smallBlind: 50,
					boardCards: '7d 9s Jh 2d 2s',
					showdown: true,
					formatKind: 'cash',
					pot: 4000
				}),
				expect.objectContaining({
					tableId: 't_prac',
					seatCount: 2,
					smallBlind: 25,
					boardCards: '',
					showdown: false,
					formatKind: 'practice',
					pot: 50
				}),
				expect.objectContaining({
					tableId: 't_tourney',
					seatCount: 2,
					smallBlind: 50,
					showdown: true,
					formatKind: 'tournament',
					pot: 4000
				})
			])
		);

		// Prove GET /api/hands serves projected summaries WITHOUT reading or replaying hand_histories:
		// overwrite hand_histories.record with an unreplayable stub on t_prac and confirm listing still works.
		const [pracRow] = await db
			.select({ id: hands.id })
			.from(hands)
			.where(sql`table_id = 't_prac'`);
		await db
			.update(handHistories)
			.set({ record: { broken: true } })
			.where(sql`hand_id = ${pracRow.id}`);

		const pracList = await call(alice.playerId, 'GET', '/api/hands?kind=practice');
		expect(pracList.status).toBe(200);
		const pracBody = (await pracList.json()) as { hands: HandSummaryItem[] };
		expect(pracBody.hands).toHaveLength(1);
		expect(pracBody.hands[0]).toMatchObject({
			table_id: 't_prac',
			seat_count: 2,
			small_blind: 25,
			big_blind: 50,
			cards: [
				{ rank: 7, suit: 'hearts' },
				{ rank: 2, suit: 'diamonds' }
			],
			board: [],
			pot: 50,
			net: -25,
			showdown: false,
			practice: true
		});

		// SQL filters: kind, stakes, result, showdown, opponent, position, bookmarks & tags.
		const [cashRow] = await db
			.select({ id: hands.id })
			.from(hands)
			.where(sql`table_id = 't_cash'`);
		const bmRes = await call(alice.playerId, 'POST', `/api/hands/${cashRow.id}/bookmark`, {
			tags: ['Cooler', 'Review'],
			note: 'Check sizing on flop.'
		});
		expect(bmRes.status).toBe(200);

		const byTag = (await (
			await call(alice.playerId, 'GET', '/api/hands?kind=cash&result=big&showdown=true&tag=cooler')
		).json()) as { hands: HandSummaryItem[] };
		expect(byTag.hands).toHaveLength(1);
		expect(byTag.hands[0].table_id).toBe('t_cash');
		expect(byTag.hands[0].bookmark).toEqual({
			tags: ['Cooler', 'Review'],
			note: 'Check sizing on flop.'
		});

		const byOpp = (await (
			await call(alice.playerId, 'GET', '/api/hands?kind=tournament&opponent=rival')
		).json()) as { hands: HandSummaryItem[] };
		expect(byOpp.hands).toHaveLength(1);
		expect(byOpp.hands[0].table_id).toBe('t_tourney');
		expect(byOpp.hands[0].tournament).toBe(true);

		// Personal exports over PostgreSQL (single + filtered batch).
		const expPs = await call(
			alice.playerId,
			'GET',
			`/api/hands/${cashRow.id}/export?format=pokerstars`
		);
		expect(expPs.status).toBe(200);
		expect(await expPs.text()).toContain('PokerStars Hand #');

		const expBatch = await call(
			alice.playerId,
			'GET',
			'/api/hands/export?format=phh&kind=cash&bookmarked=true'
		);
		expect(expBatch.status).toBe(200);
		expect(await expBatch.text()).toContain(`[hand_${cashRow.id}]`);

		// Site.erase cleans up hand_bookmarks completely.
		expect(await db.select().from(handBookmarks)).toHaveLength(1);
		await site.markDeleted(alice.playerId);
		await site.erase(alice.playerId);
		expect(await db.select().from(handBookmarks)).toHaveLength(0);
	});

	it('backfills legacy unprojected rows safely via fillSeatStats', async () => {
		const site = new Site({ secret: Buffer.from('pg-backfill-secret'), db, limits: UNLIMITED });
		const alice = await site.players.create();
		const bob = await site.players.create();
		const cashHand = makeAllInShowdown(1, alice.playerId, alice.handle, bob.playerId, bob.handle);

		// Insert a legacy row as stored before P15.1 (all summary projection columns NULL).
		await db.insert(pokerTables).values({
			id: 't_legacy',
			name: 'Legacy Table',
			seatCount: 2,
			smallBlind: 50,
			bigBlind: 100,
			minBuyIn: 2000,
			maxBuyIn: 10000,
			practice: false,
			tournament: false
		});
		const [{ id: handId }] = await db
			.insert(hands)
			.values({ tableId: 't_legacy', handNo: 1, button: 0, endedAt: sql`now()` })
			.returning({ id: hands.id });
		await db.insert(handHistories).values({
			handId,
			format: HISTORY_FORMAT,
			record: handRecord(cashHand.state)
		});
		await db.insert(handPlayers).values(
			seatRecords(cashHand).map((s) => ({
				handId,
				seatNo: s.seat,
				playerId: s.playerId,
				displayName: s.name,
				botKind: s.bot,
				net: s.net
			}))
		);

		// Before backfill, fallback still returns the exact summary.
		const before = await site.hands.summaries(alice.playerId, { limit: 10 });
		expect(before.items).toHaveLength(1);
		expect(before.items[0]).toMatchObject({
			hand_id: String(handId),
			seat_count: 2,
			small_blind: 50,
			big_blind: 100,
			pot: 4000,
			showdown: true
		});

		// Backfill populates hands + hand_players.hole_cards, then is idempotent (0 remaining).
		expect(await fillSeatStats(db)).toBeGreaterThan(0);
		expect(await fillSeatStats(db)).toBe(0);

		const [filledHand] = await db
			.select({
				seatCount: hands.seatCount,
				smallBlind: hands.smallBlind,
				boardCards: hands.boardCards,
				showdown: hands.showdown,
				formatKind: hands.formatKind,
				pot: hands.pot
			})
			.from(hands)
			.where(sql`id = ${handId}`);
		expect(filledHand).toEqual({
			seatCount: 2,
			smallBlind: 50,
			boardCards: '7d 9s Jh 2d 2s',
			showdown: true,
			formatKind: 'cash',
			pot: 4000
		});
		const filledSeats = await db
			.select({ seatNo: handPlayers.seatNo, holeCards: handPlayers.holeCards })
			.from(handPlayers)
			.where(sql`hand_id = ${handId}`);
		expect(filledSeats).toEqual(
			expect.arrayContaining([
				{ seatNo: 0, holeCards: 'As Ah' },
				{ seatNo: 1, holeCards: 'Kd Kc' }
			])
		);
	});
});
