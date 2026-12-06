// Play-money Sit-and-Go tournaments (P11.6, D-1): the pure rules in tournament.ts, the
// table's tournament mode, and whole tournaments through the API, wallets included.
import { afterEach, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { seededDealer } from '../table/dealer.testing.ts';
import { tableFromDict, tableToDict } from '../table/snapshot.ts';
import { Table, tableConfig } from '../table/table.ts';
import {
	BUY_INS,
	eliminate,
	finishTournament,
	LEVELS,
	levelAt,
	newTournament,
	nextLevelAt,
	payoutsFor,
	prizeFor,
	startTournament,
	START_STACK,
	tournamentFromJson,
	type TournamentState
} from '../table/tournament.ts';
import { Player, TestServer } from './tables.testing.ts';
import { STARTING_GRANT } from './wallet.ts';

function table(seats: number, stacks: number[] = []): Table {
	let now = 1000;
	const t = new Table(
		tableConfig({
			seatCount: seats,
			smallBlind: 10,
			bigBlind: 20,
			minBuyIn: START_STACK,
			maxBuyIn: START_STACK
		}),
		() => now
	);
	for (let seat = 0; seat < seats; seat++) {
		t.sit(seat, `p${seat}`, `P${seat}`, START_STACK, seat === 0 ? null : 'heuristic');
		if (stacks[seat] !== undefined) (t.seats[seat] as { stack: number }).stack = stacks[seat];
	}
	t.drainEvents();
	void now;
	now += 0;
	return t;
}

function started(seats: number, buyIn = 1000): { state: TournamentState; table: Table } {
	const t = table(seats);
	const state = newTournament({ buyIn, levelSeconds: 180, host: 'p0', fill: null });
	startTournament(state, t, 1000);
	return { state, table: t };
}

describe('the rules (tournament.ts)', () => {
	it('pays the top places of the pool, every chip of it', () => {
		expect(payoutsFor(2)).toEqual([100]);
		expect(payoutsFor(6)).toEqual([65, 35]);
		expect(payoutsFor(9)).toEqual([50, 30, 20]);
		for (const seats of [2, 3, 5, 7, 9]) {
			const { state } = started(seats, 1000);
			expect(state.pool).toBe(1000 * seats);
			const paid = state.payouts.map((_, i) => prizeFor(state, i + 1));
			expect(paid.reduce((a, b) => a + b, 0)).toBe(state.pool);
			expect(prizeFor(state, state.payouts.length + 1)).toBe(0);
		}
		const free = started(6, 0).state;
		expect(free.pool).toBe(0);
		expect(prizeFor(free, 1)).toBe(0);
		expect(BUY_INS[0]).toBe(0);
	});

	it('raises the blinds every level from the start, and stops at the last', () => {
		const { state, table: t } = started(3);
		expect(t.tournament).toBe(true);
		expect([t.config.smallBlind, t.config.bigBlind, t.config.ante]).toEqual([...LEVELS[0]]);
		expect(levelAt(state, 1000 + 179)).toBe(0);
		expect(levelAt(state, 1000 + 180)).toBe(1);
		expect(nextLevelAt(state)).toBe(1180);
		expect(levelAt(state, 1000 + 180 * 1000)).toBe(LEVELS.length - 1);
	});

	it('places those who go out from the bottom, and the rest by chips at the finish', () => {
		const { state, table: t } = started(4);
		const out = (id: string) => ({ playerId: id, seat: 0, chips: 0, left: true, bot: false });
		expect(eliminate(state, [out('p3')]).map((x) => x.place)).toEqual([4]);
		expect(eliminate(state, [out('p3'), out('nobody')])).toEqual([]);
		(t.seats[1] as { stack: number }).stack = 4000;
		(t.seats[2] as { stack: number }).stack = 500;
		finishTournament(state, t, 2000);
		const order = [...state.places].sort((a, b) => a.place - b.place).map((x) => x.player_id);
		expect(order).toEqual(['p1', 'p0', 'p2', 'p3']);
		// A bot's place pays nothing; the person in second takes their 35%.
		expect(state.places.find((x) => x.player_id === 'p1')!.prize).toBe(0);
		expect(state.places.find((x) => x.player_id === 'p0')!.prize).toBe(prizeFor(state, 2));
		expect(state.status).toBe('finished');
	});

	it('reads back what it saves, and refuses a malformed save', () => {
		const { state } = started(3);
		expect(tournamentFromJson(JSON.parse(JSON.stringify(state)))).toEqual(state);
		expect(() => tournamentFromJson({ ...state, format: 2 })).toThrow(RangeError);
		expect(() => tournamentFromJson({ ...state, pool: -1 })).toThrow(RangeError);
		expect(() => tournamentFromJson({ ...state, entrants: [{ name: 'x' }] })).toThrow(RangeError);
	});
});

describe("the table's tournament mode", () => {
	it('deals in a player sitting out and folds for them at once', () => {
		const t = table(3);
		t.tournament = true;
		t.sitOut('p0');
		expect(t.dealtInNext()).toEqual([0, 1, 2]);
		t.startHand(seededDealer(3));
		expect(t.hand!.dealtIn[0]).toBe(true);
		expect(t.toAct).not.toBe(0);
		expect(() => t.rebuy('p1', 100)).toThrow(/no rebuys/);
	});

	it('eliminates the players out of chips, fewest chips at the start first', () => {
		const t = table(3, [100, 40, 1500]);
		t.tournament = true;
		t.setStakes(100, 200, 0);
		const events = t.drainEvents();
		expect(events.map((e) => e.kind)).toEqual(['level']);
		t.startHand(seededDealer(1));
		// Every seat is all in on its blinds or plays it out by timing out.
		while (t.handInProgress) t.timeOut();
		const gone = t.drainDepartures();
		const eliminated = t.drainEvents().filter((e) => e.kind === 'eliminated');
		expect(eliminated.map((e) => e.data.reason)).toEqual(gone.map(() => 'busted'));
		const starting = t.finished[0].state.startingStacks;
		for (let i = 1; i < gone.length; i++) {
			expect(starting[gone[i - 1].seat]!).toBeLessThanOrEqual(starting[gone[i].seat]!);
		}
		for (const d of gone) expect(t.seats[d.seat]).toBeNull();
	});

	it('keeps its tournament mode and blinds across a snapshot', () => {
		const t = table(2);
		t.tournament = true;
		t.setStakes(50, 100, 10);
		t.drainEvents();
		const back = tableFromDict(JSON.parse(JSON.stringify(tableToDict(t))));
		expect(back.tournament).toBe(true);
		expect([back.config.smallBlind, back.config.bigBlind, back.config.ante]).toEqual([50, 100, 10]);
		const cash = table(2);
		expect(tableFromDict(tableToDict(cash)).tournament).toBe(false);
		// A player taken out to move to another table is saved with the chips they carry.
		const moving = table(3);
		moving.tournament = true;
		expect(moving.takeOut('p1')).toBe(START_STACK);
		moving.drainEvents();
		const again = tableFromDict(JSON.parse(JSON.stringify(tableToDict(moving))));
		expect(again.movedOut).toEqual([
			{ playerId: 'p1', name: 'P1', bot: 'heuristic', chips: START_STACK, away: false }
		]);
		expect(again.seatOf('p1')).toBeNull();
	});
});

const servers: TestServer[] = [];

async function serve(seed: number): Promise<TestServer> {
	const server = await new TestServer({ seed, tables: { idleSeconds: 1e9 } }).start();
	servers.push(server);
	return server;
}

afterEach(async () => {
	while (servers.length) await servers.pop()!.stop();
});

describe('Sit-and-Go tournaments over the API', () => {
	it('registers, starts when full, plays to a winner and pays the pool once', async () => {
		const server = await serve(11);
		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const made = await alice.request('POST', '/api/tournaments', {
			seats: 2,
			buy_in: 1000,
			bots: null
		});
		expect(made.status, await made.clone().text()).toBe(201);
		const { table_id: tableId } = (await made.json()) as p.NewTableResponse;
		expect(await alice.balance()).toBe(STARTING_GRANT - 1000);

		// Listed for others while it registers, and never among the cash tables.
		const list = await bob.json<p.TournamentListResponse>('GET', '/api/tournaments');
		expect(list.tournaments.map((t) => t.table_id)).toEqual([tableId]);
		expect(list.tournaments[0].tournament).toMatchObject({
			status: 'registering',
			buy_in: 1000,
			entrants: 1,
			seats: 2,
			host: false
		});
		const cash = await bob.json<p.TableListResponse>('GET', '/api/tables');
		expect(cash.tables).toEqual([]);
		// The cash-table ways in are refused: a held seat and the waitlist.
		const held = await bob.request('POST', `/api/tables/${tableId}/seat`, { hold_only: true });
		expect(held.status).toBe(400);
		expect((await bob.request('POST', `/api/tables/${tableId}/waitlist`, {})).status).toBe(400);

		const joined = await bob.request('POST', `/api/tournaments/${tableId}/register`, {});
		expect(joined.status, await joined.clone().text()).toBe(200);
		expect(await bob.balance()).toBe(STARTING_GRANT - 1000);
		const runner = server.runner(tableId);
		expect(runner.tournament!.status).toBe('running');
		expect(runner.tournament!.pool).toBe(2000);

		// An hour on, the blinds are past both stacks: the next hand decides it.
		server.clock.advance(3600);
		await server.settle();
		await runner.waitUntil(() => runner.tournament!.status === 'finished', 30);
		await server.settle();
		const state = runner.tournament!;
		const winner = state.places.find((x) => x.place === 1)!;
		const [won, lost] = winner.player_id === alice.playerId ? [alice, bob] : [bob, alice];
		expect(winner.prize).toBe(2000);
		expect(await won.balance()).toBe(STARTING_GRANT + 1000);
		expect(await lost.balance()).toBe(STARTING_GRANT - 1000);
		const ledger = await won.json<p.WalletResponse>('GET', '/api/wallet');
		expect(ledger.entries.map((e) => e.kind)).toEqual(
			expect.arrayContaining(['tourney_entry', 'tourney_prize'])
		);
		// Tournament chips never count as chips at tables.
		expect(ledger.bankroll!.chips_in_play).toBe(0);

		const history = await won.json<p.TournamentHistoryResponse>('GET', '/api/tournaments/history');
		expect(history.results).toHaveLength(1);
		expect(history.results[0]).toMatchObject({ place: 1, entrants: 2, buy_in: 1000, prize: 2000 });
		expect(history.trophies).toEqual({ played: 1, wins: 1, cashes: 1, prizes: 2000, net: 1000 });
		const theirs = await lost.json<p.TournamentHistoryResponse>('GET', '/api/tournaments/history');
		expect(theirs.trophies).toEqual({ played: 1, wins: 0, cashes: 0, prizes: 0, net: -1000 });

		// Guests have no usernames: the board lists nobody, and says the asker cannot be listed.
		const board = await won.json<p.TournamentBoardResponse>(
			'GET',
			'/api/tournaments/leaderboard?period=all'
		);
		expect(board).toEqual({ period: 'all', entries: [], listed: false });

		// Tournament hands are never marked Practice and stay out of both cash and practice stats (P12.1).
		const played = await won.json<p.HandListResponse>('GET', '/api/hands');
		expect(played.hands.length).toBeGreaterThan(0);
		expect(played.hands.every((h) => h.practice === false)).toBe(true);
		const stats = await won.json<p.StatsResponse>('GET', '/api/stats');
		expect(stats.hands).toBe(0);
		expect(stats.practice_hands).toBe(0);
		const analytics = await won.json<p.AnalyticsResponse>('GET', '/api/analytics');
		expect(analytics.stats.hands).toBe(0);
		expect(analytics.stats.practice_hands).toBe(0);

		// The finished table stays for its results, then closes paying nothing more.
		server.clock.advance(400);
		await server.settle();
		await server.tables.settled();
		expect(server.tables.manager.get(tableId)).toBeNull();
		expect(await won.balance()).toBe(STARTING_GRANT + 1000);
	});

	it('gives back the entry of a person who leaves before the start, and starts early with bots', async () => {
		const server = await serve(12);
		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const made = await alice.json<p.NewTableResponse>('POST', '/api/tournaments', {
			seats: 4,
			buy_in: 5000,
			bots: 'calling_station'
		});
		const tableId = made.table_id;
		expect((await bob.request('POST', `/api/tournaments/${tableId}/register`, {})).status).toBe(
			200
		);
		expect(await bob.balance()).toBe(STARTING_GRANT - 5000);
		expect((await bob.request('POST', `/api/tournaments/${tableId}/unregister`)).status).toBe(204);
		await server.settle();
		expect(await bob.balance()).toBe(STARTING_GRANT);

		// Only the host starts early.
		expect((await bob.request('POST', `/api/tournaments/${tableId}/start`)).status).toBe(409);
		expect((await bob.request('POST', `/api/tournaments/${tableId}/register`, {})).status).toBe(
			200
		);
		expect((await bob.request('POST', `/api/tournaments/${tableId}/start`)).status).toBe(409);
		expect((await alice.request('POST', `/api/tournaments/${tableId}/start`)).status).toBe(204);
		const runner = server.runner(tableId);
		expect(runner.tournament!.status).toBe('running');
		expect(runner.tournament!.entrants.map((e) => e.bot)).toEqual(
			expect.arrayContaining(['calling_station', 'calling_station', null, null])
		);
		expect(runner.tournament!.pool).toBe(20_000);
		// No more registering, and no rebuys.
		const carol = await Player.create(server);
		expect((await carol.request('POST', `/api/tournaments/${tableId}/register`, {})).status).toBe(
			409
		);

		// The owner closing it part-way gives every person their entry back.
		await server.tables.close(tableId, 'closed');
		expect(await alice.balance()).toBe(STARTING_GRANT);
		expect(await bob.balance()).toBe(STARTING_GRANT);
	});

	it('seats an invited friend in a private one as a registration, from any client', async () => {
		const server = await serve(14);
		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const made = await alice.json<p.NewTableResponse>('POST', '/api/tournaments', {
			seats: 3,
			buy_in: 1000,
			private: true
		});
		expect(made.invite).toEqual(expect.any(String));
		// Unlisted to others, and no seat without the code.
		expect(
			(await bob.json<p.TournamentListResponse>('GET', '/api/tournaments')).tournaments
		).toEqual([]);
		expect((await bob.request('POST', `/api/tables/${made.table_id}/seat`, {})).status).toBe(404);
		// The invite's ordinary seat request, as an older app sends it, registers.
		const sat = await bob.json<p.SeatResponse>('POST', `/api/tables/${made.table_id}/seat`, {
			invite: made.invite
		});
		expect(sat).toMatchObject({ table_id: made.table_id, seated: true, hold: null });
		expect(await bob.balance()).toBe(STARTING_GRANT - 1000);
		expect(server.runner(made.table_id).table.players()).toHaveLength(2);
	});

	it('refuses bad requests and an empty wallet', async () => {
		const server = await serve(13);
		const alice = await Player.create(server);
		for (const bad of [{ seats: 1 }, { buy_in: 7 }, { level_seconds: 5 }, { bots: 'nobody' }]) {
			expect((await alice.request('POST', '/api/tournaments', bad)).status).toBe(400);
		}
		const config = await alice.json<p.ConfigResponse>('GET', '/api/config');
		expect(config.tournament_buy_ins).toEqual([...BUY_INS]);
		expect(await alice.balance()).toBe(STARTING_GRANT);
	});
});
