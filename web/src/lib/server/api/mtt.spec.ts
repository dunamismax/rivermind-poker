// Multi-table tournaments (P11.6, D-1): the coordinator's pure rules, and whole MTTs
// through the API: registered people and labelled bots dealt at several tables, players
// moved to keep the tables even, tables broken down to a final table, and the pool paid.
import { afterEach, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { balancePlan, tableSizes, type MttState } from './mtt.ts';
import { Player, TestServer, tick } from './tables.testing.ts';
import { STARTING_GRANT } from './wallet.ts';

describe('the rules (mtt.ts)', () => {
	it('seats a field over the fewest tables, as evenly as can be', () => {
		expect(tableSizes(12, 6)).toEqual([6, 6]);
		expect(tableSizes(13, 6)).toEqual([5, 4, 4]);
		expect(tableSizes(18, 9)).toEqual([9, 9]);
		expect(tableSizes(27, 9)).toEqual([9, 9, 9]);
		expect(tableSizes(5, 9)).toEqual([5]);
	});

	it('breaks a table the others can seat, else moves one player to even them up', () => {
		const plan = (counts: Record<string, number>, seats = 6) =>
			balancePlan(new Map(Object.entries(counts)), seats);
		expect(plan({ a: 6, b: 6 })).toBeNull();
		expect(plan({ a: 6, b: 4 })).toEqual({ kind: 'move', from: 'a', to: 'b' });
		expect(plan({ a: 5, b: 4 })).toBeNull();
		// Seven left fit two tables of six: the smallest of three breaks.
		expect(plan({ a: 3, b: 2, c: 2 })).toEqual({ kind: 'break', table: 'b' });
		expect(plan({ a: 3, b: 3 })).toEqual({ kind: 'break', table: 'a' });
		expect(plan({ a: 6 })).toBeNull();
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

/** Wait, yielding to the tables, until `done` holds (bots play on at an MTT's tables). */
async function until(done: () => boolean, what: string, seconds = 20): Promise<void> {
	const deadline = Date.now() + seconds * 1000;
	while (Date.now() < deadline) {
		if (done()) return;
		await tick();
	}
	throw new Error(`never: ${what}`);
}

/** What an MTT's tables hold, for a test that failed. */
function dump(server: TestServer, state: MttState): string {
	return JSON.stringify({
		status: state.status,
		moving: state.tables.flatMap((t) => server.tables.manager.get(t)?.table.movedOut ?? []),
		left: state.entrants.length - state.places.length,
		places: state.places.map((x) => `${x.place}:${x.name}`),
		tables: state.tables.map((t) => {
			const r = server.tables.manager.get(t);
			return r === null
				? { t, gone: true }
				: {
						t,
						closed: r.closed,
						hand: r.table.handInProgress,
						toAct: r.table.toAct,
						players: r.table.players().map(([seat, x]) => [seat, x.name, x.stack, x.sittingOut])
					};
		})
	});
}

describe('multi-table tournaments over the API', () => {
	it('deals a field at two tables, breaks to a final table and pays the pool once', async () => {
		const server = await serve(31);
		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const made = await alice.request('POST', '/api/tournaments', {
			kind: 'mtt',
			field: 12,
			seats: 6,
			buy_in: 1000,
			bots: 'calling_station'
		});
		expect(made.status, await made.clone().text()).toBe(201);
		const { table_id: id } = (await made.json()) as p.NewTableResponse;
		expect(id.startsWith('mtt_')).toBe(true);
		expect((await bob.request('POST', `/api/tournaments/${id}/register`, {})).status).toBe(200);
		expect(await bob.balance()).toBe(STARTING_GRANT - 1000);

		const listed = await bob.json<p.TournamentListResponse>('GET', '/api/tournaments');
		expect(listed.tournaments[0]).toMatchObject({
			table_id: id,
			seated: true,
			tournament: { kind: 'mtt', status: 'registering', entrants: 2, field: 12, pool: 12_000 }
		});
		expect((await bob.request('POST', `/api/tournaments/${id}/start`)).status).toBe(409);
		// Bots start with 30 chips and people with 200,000: the bots go out in a few hands,
		// and the tables break down to one while both people are still in.
		server.tables.mtts.stackFor = (_state, e) => (e.bot === null ? 200_000 : 30);
		expect((await alice.request('POST', `/api/tournaments/${id}/start`)).status).toBe(204);

		const state = server.tables.mtts.states.get(id) as MttState;
		expect(state.status).toBe('running');
		expect(state.tables).toHaveLength(2);
		let moved = 0;
		for (const t of state.tables) {
			server.runner(t).listeners.push((_r, events) => {
				moved += events.filter((e) => e.kind === 'left' && e.data.reason === 'moved').length;
			});
		}
		expect(state.entrants).toHaveLength(12);
		expect(state.pool).toBe(12_000);
		// Each person can find their table, from the lobby or from any of its tables.
		const mine = await alice.json<p.TournamentListResponse>('GET', '/api/tournaments');
		const yourTable = mine.tournaments[0].tournament!.your_table!;
		expect(state.tables).toContain(yourTable);
		const runner = server.runner(yourTable);
		expect(runner.table.seatOf(alice.playerId)).not.toBeNull();
		// The people sit out (their turns fold at once) and the bots play on.
		for (const person of [alice, bob]) {
			const at = state.tables.find((t) => server.runner(t).table.seatOf(person.playerId) !== null)!;
			await server.runner(at).sitOut(person.playerId);
		}

		await until(() => state.tables.length === 1, 'a final table').catch((error: unknown) => {
			throw new Error(`${String(error)} ${dump(server, state)}`);
		});
		// At the final table Bob leaves, then Alice: leaving a tournament under way forfeits,
		// and once no person is left the bots still in are placed by their chips.
		expect(state.places.every((x) => x.bot !== null)).toBe(true);
		const final = server.runner(state.tables[0]);
		await final.leave(bob.playerId);
		await until(() => state.places.some((x) => x.player_id === bob.playerId), 'Bob placed');
		await final.leave(alice.playerId);
		await until(() => state.status === 'finished', 'the MTT finished').catch((error: unknown) => {
			throw new Error(`${String(error)} ${dump(server, state)}`);
		});
		// The two tables became one before the end, by moving players between hands.
		expect(moved).toBeGreaterThan(0);
		expect(state.places.map((x) => x.place).sort((a, b) => a - b)).toEqual(
			Array.from({ length: 12 }, (_, i) => i + 1)
		);
		for (const t of state.tables)
			expect(server.tables.manager.get(t)?.table.movedOut ?? []).toEqual([]);
		const paid = state.places.filter((x) => x.prize > 0);
		const people = state.places.filter((x) => x.bot === null);
		expect(people).toHaveLength(2);
		// Every prize a person won is in their wallet, once; a bot's pays nothing.
		for (const person of [alice, bob]) {
			const place = people.find((x) => x.player_id === person.playerId)!;
			expect(await person.balance()).toBe(STARTING_GRANT - 1000 + place.prize);
		}
		expect(paid.every((x) => x.place <= 5)).toBe(true);
		// Twelve entrants pay five places (40, 25, 15, 12 and 8 per cent of 12,000); Bob left
		// first, so placed below Alice, both at the final table of at most six.
		const alicePlace = people.find((x) => x.player_id === alice.playerId)!;
		const bobPlace = people.find((x) => x.player_id === bob.playerId)!;
		expect(bobPlace.place).toBeGreaterThan(alicePlace.place);
		expect(alicePlace.place).toBeLessThanOrEqual(6);
		const history = await alice.json<p.TournamentHistoryResponse>(
			'GET',
			'/api/tournaments/history'
		);
		expect(history.results[0]).toMatchObject({ table_id: id, entrants: 12, buy_in: 1000 });
		// The tables close once the results have been up a while.
		server.clock.advance(400);
		await until(
			() => state.tables.every((t) => server.tables.manager.get(t) === null),
			'the tables closed'
		);
	}, 60_000);

	it(
		'moves a player at the end of their hand, carrying their chips, and places nobody',
		{ timeout: 60_000 },
		async () => {
			const server = await serve(33);
			const alice = await Player.create(server);
			const made = await alice.json<p.NewTableResponse>('POST', '/api/tournaments', {
				kind: 'mtt',
				field: 12,
				seats: 6,
				bots: 'calling_station'
			});
			// A deep stack keeps the person in while the test works.
			server.tables.mtts.stackFor = (st, e) => (e.bot === null ? 100_000 : st.start_stack);
			expect((await alice.request('POST', `/api/tournaments/${made.table_id}/start`)).status).toBe(
				204
			);
			const state = server.tables.mtts.states.get(made.table_id) as MttState;
			const at = state.tables.find((t) => server.runner(t).table.seatOf(alice.playerId) !== null)!;
			await server.runner(at).sitOut(alice.playerId);
			const from = server.runner(state.tables.find((t) => t !== at) ?? at);
			const [, bot] = from.table.players().find(([, x]) => x.bot !== null)!;
			const before = { places: state.places.length };
			// Asked to move, it goes now between hands or when its hand ends, into the table's
			// saved list with its chips, and the coordinator seats it at another table.
			await from.takeOut(bot.playerId);
			await until(
				() =>
					from.table.seatOf(bot.playerId) === null &&
					from.table.movedOut.length === 0 &&
					state.tables.some(
						(t) => server.tables.manager.get(t)?.table.seatOf(bot.playerId) !== null
					),
				'the move finished'
			).catch((error: unknown) => {
				throw new Error(`${String(error)} ${dump(server, state)}`);
			});
			expect(state.places.some((x) => x.player_id === bot.playerId)).toBe(false);
			expect(state.places.length).toBeGreaterThanOrEqual(before.places);
		}
	);

	it('gives entries back to those who leave before the start', async () => {
		const server = await serve(32);
		const alice = await Player.create(server);
		const made = await alice.json<p.NewTableResponse>('POST', '/api/tournaments', {
			kind: 'mtt',
			field: 18,
			seats: 9,
			buy_in: 5000,
			bots: null
		});
		expect(await alice.balance()).toBe(STARTING_GRANT - 5000);
		// Without bots, one person cannot start it.
		expect((await alice.request('POST', `/api/tournaments/${made.table_id}/start`)).status).toBe(
			409
		);
		expect(
			(await alice.request('POST', `/api/tournaments/${made.table_id}/unregister`)).status
		).toBe(204);
		expect(await alice.balance()).toBe(STARTING_GRANT);
		expect(
			(await alice.json<p.TournamentListResponse>('GET', '/api/tournaments')).tournaments
		).toEqual([]);
		for (const bad of [
			{ kind: 'mtt', field: 7 },
			{ kind: 'mtt', seats: 4 },
			{ kind: 'mtt', bots: 'lifelike' }
		]) {
			expect((await alice.request('POST', '/api/tournaments', bad)).status).toBe(400);
		}
	});
});
