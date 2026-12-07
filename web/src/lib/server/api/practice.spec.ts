// One-click practice at any balance (P6.0b), ported from
// test/server/test_practice.py (P4B.5b). A guest, even one with no chips,
// starts a heads-up hand against the labelled RiverMind Easy bot with one
// request. The practice table belongs to that guest alone, is not listed,
// returns the same table when asked again, never touches the wallet or its
// ledger, refills a guest who ran out and marks its hands as practice. An
// abandoned one closes when the server needs room.
import { afterEach, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { CallingStationPolicy, HeuristicPolicy } from '../bots/champions.ts';
import { PRACTICE_STACK, Site } from './site.ts';
import { PRACTICE_FULL, PRACTICE_IDLE_SECONDS, TABLES_FULL } from './tables.ts';
import {
	Player,
	SECRET,
	TestServer,
	waitFor,
	type ServerOptions,
	type TableMessage
} from './tables.testing.ts';

const servers: TestServer[] = [];

async function serve(options: ServerOptions = {}): Promise<TestServer> {
	const server = await new TestServer(options).start();
	servers.push(server);
	return server;
}

afterEach(async () => {
	while (servers.length) await servers.pop()!.stop();
});

async function practice(player: Player): Promise<p.PracticeResponse> {
	const response = await player.request('POST', '/api/practice');
	expect(response.status, await response.clone().text()).toBe(200);
	return (await response.json()) as p.PracticeResponse;
}

const wallet = (player: Player) => player.json<p.WalletResponse>('GET', '/api/wallet');
const handNo = (message: TableMessage): number => message.view.hand?.hand_no ?? 0;

describe('practice', () => {
	it('seats a new guest heads-up against Easy without touching the wallet', async () => {
		const server = await serve({ seed: 3 });
		const alice = await Player.create(server);
		const before = await wallet(alice);
		const started = await practice(alice);
		expect(started).toMatchObject({
			created: true,
			seat: 0,
			bot: 'heuristic',
			stack: PRACTICE_STACK
		});
		const tableId = started.table_id;
		const runner = server.runner(tableId);
		expect(runner.practice).toBe(alice.playerId);
		expect(runner.private).toBe(true);
		expect(runner.invite).toBeNull();
		// The first hand is dealt at once: the bot acts on the button and waits for the guest.
		await server.settle();
		const a = await alice.socket();
		const view = (await a.join(tableId)).view;
		expect(view.practice).toBe(true);
		expect(view.settings.seat_count).toBe(2);
		expect(view.name).toBe('Practice vs RiverMind Easy');
		const [you, bot] = view.seats;
		expect(you).toMatchObject({ kind: 'human', stack: PRACTICE_STACK - 100, bet: 100 });
		expect(view.hand!.hand_no).toBe(1);
		expect(bot).toMatchObject({ kind: 'bot', bot: 'heuristic' });
		expect(bot!.name).toMatch(/^RiverMind Easy/);
		// The first hand is dealt at once: no buy-in, no other step.
		await a.playUntil(tableId, (m) => handNo(m) >= 1);
		await a.playUntil(tableId, (m) => handNo(m) > 3);
		expect(await wallet(alice)).toEqual(before);
		a.send({ type: 'leave_table', table_id: tableId });
		await a.until((m) => m.type === 'left_table' || m.type === 'table_closed');
		await waitFor(() => server.tables.manager.get(tableId) === null);
		await server.tables.settled();
		// Practice chips stay at the table: leaving pays nothing into the wallet.
		expect(await wallet(alice)).toEqual(before);
		expect(before.entries.map((e) => e.kind)).toEqual(['grant']);
		const played = (await alice.json<p.HandListResponse>('GET', '/api/hands')).hands;
		expect(played.length).toBeGreaterThanOrEqual(3);
		expect(played.every((hand) => hand.practice)).toBe(true);
		// Practice hands leave the stats (P6.2) empty, and are only counted as practice.
		expect(await alice.json<p.StatsResponse>('GET', '/api/stats')).toEqual({
			hands: 0,
			net: 0,
			vpip: null,
			pfr: null,
			bb_per_100: null,
			practice_hands: played.length
		});
		expect(server.tables.practice.size).toBe(0);
	});

	it('lets a guest with no chips practise', async () => {
		const server = await serve();
		const alice = await Player.create(server);
		await server.site.wallet.debit(alice.playerId, await alice.balance(), 'buy_in', null);
		expect(await alice.balance()).toBe(0);
		// A wallet-backed table refuses them until their next top-up.
		expect((await alice.request('POST', '/api/quick-seat', {})).status).toBe(400);
		const tableId = (await practice(alice)).table_id;
		const a = await alice.socket();
		await a.join(tableId);
		await a.playUntil(tableId, (m) => handNo(m) > 1);
		expect(await alice.balance()).toBe(0);
	});

	it('returns the same table when asked again, or twice at once', async () => {
		const server = await serve();
		const alice = await Player.create(server);
		const first = await practice(alice);
		const again = await practice(alice);
		expect(again).toMatchObject({ table_id: first.table_id, created: false });

		const bob = await Player.create(server);
		const record = (await server.site.player(bob.playerId))!;
		const [one, two] = await Promise.all([
			server.tables.startPractice(record),
			server.tables.startPractice(record)
		]);
		expect(one.table_id).toBe(two.table_id);
		expect([one.created, two.created].sort()).toEqual([false, true]);
		const guests = [...server.tables.manager.tables.values()].flatMap((r) => r.practice ?? []);
		expect(guests.sort()).toEqual([alice.playerId, bob.playerId].sort());
	});

	it('shows a practice table to its guest alone', async () => {
		const server = await serve();
		const alice = await Player.create(server);
		const mallory = await Player.create(server);
		const tableId = (await practice(alice)).table_id;
		for (const player of [alice, mallory]) {
			expect((await player.json<p.TableListResponse>('GET', '/api/tables')).tables).toEqual([]);
		}
		expect((await mallory.request('POST', `/api/tables/${tableId}/seat`, {})).status).toBe(404);
		expect((await mallory.request('POST', `/api/tables/${tableId}/waitlist`, {})).status).toBe(404);
		// Not even its own guest can buy into it with wallet chips.
		expect((await alice.request('POST', `/api/tables/${tableId}/seat`, {})).status).toBe(400);
		const m = await mallory.socket();
		m.send({ type: 'join_table', table_id: tableId });
		expect((await m.error()).code).toBe('unknown_table');
		// Quick seat never sends anyone to a practice table, its guest included.
		const seat = await alice.json<p.SeatResponse>('POST', '/api/quick-seat', { seats: 2 });
		expect(seat.table_id).not.toBe(tableId);
		const a = await alice.socket();
		await a.join(tableId);
		a.send({ type: 'sit', table_id: tableId, seat: 1, buy_in: 4_000 });
		expect((await a.error()).code).toBe('bad_request');
	});

	it('gives a guest who busts a fresh practice stack', async () => {
		// A practice bot that calls every shove, so the guest busts within a few hands.
		const server = await serve({ tables: { bots: { heuristic: new CallingStationPolicy() } } });
		const alice = await Player.create(server);
		const before = await wallet(alice);
		const tableId = (await practice(alice)).table_id;
		const a = await alice.socket();
		await a.join(tableId);
		// Refilling with chips left is refused.
		a.send({ type: 'rebuy', table_id: tableId, amount: PRACTICE_STACK });
		expect((await a.error()).code).toBe('bad_request');
		const busted = (m: TableMessage) =>
			m.view.seats[0]!.stack === 0 && (m.view.hand === null || m.view.hand.result !== null);
		let steps = 0;
		for (; steps < 200; steps++) {
			const latest = a.latest.get(tableId)!;
			if (busted(latest)) break;
			if (a.isNewTurn(latest, tableId)) {
				const legal = latest.view.you.legal!;
				if (legal.raise_kind !== null) a.act(tableId, latest, legal.raise_kind, legal.max_to);
				else a.act(tableId, latest, 'call');
			}
			await a.receive();
		}
		expect(steps).toBeLessThan(200); // the guest busted
		const bust = handNo(a.latest.get(tableId)!);
		a.send({ type: 'rebuy', table_id: tableId, amount: 1 });
		const refilled = await a.table((m) => m.view.seats[0]!.stack > 0);
		expect(refilled.view.seats[0]!.stack).toBe(PRACTICE_STACK);
		await a.playUntil(tableId, (m) => handNo(m) > bust);
		expect(await wallet(alice)).toEqual(before);
	});

	it('closes an abandoned practice table when the server needs room', async () => {
		const server = await serve();
		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const old = (await practice(alice)).table_id;
		const runner = server.runner(old);
		const guest = runner.table.seats[0]!;
		expect(guest.bot).toBeNull();
		const quiet = () => guest.sittingOut && !runner.table.handInProgress;
		const guestsTurn = () => {
			const turn = runner.table.turn;
			return turn !== null && turn.seat === 0 && turn.final > server.clock.now();
		};
		// Nobody follows the table: the guest times out until they are sat out, and then it
		// goes quiet. Each step waits for the guest's own turn before moving the clock.
		let steps = 0;
		for (; steps < 50; steps++) {
			await waitFor(() => quiet() || guestsTurn());
			if (quiet()) break;
			server.clock.advance(60);
		}
		expect(steps).toBeLessThan(50); // the absent guest was sat out
		server.clock.advance(PRACTICE_IDLE_SECONDS + 1);
		await practice(bob);
		await waitFor(() => server.tables.manager.get(old) === null);
		await server.tables.settled();
		const again = await practice(alice);
		expect(again.created).toBe(true);
		expect(again.table_id).not.toBe(old);
	});

	it('falls back to a bot the server runs', async () => {
		const server = await serve({ tables: { bots: { easy: new HeuristicPolicy() } } });
		const alice = await Player.create(server);
		expect((await practice(alice)).bot).toBe('easy');
	});

	it('takes its stack from a server setting', async () => {
		const server = await serve({ site: { practiceStack: 1_000 } });
		const config = (await (await server.request('GET', '/api/config')).json()) as p.ConfigResponse;
		expect(config.practice_stack).toBe(1_000);
		const alice = await Player.create(server);
		const started = await practice(alice);
		expect(started.stack).toBe(1_000);
		const settings = server.runner(started.table_id).table.config;
		expect([settings.minBuyIn, settings.maxBuyIn]).toEqual([1_000, 1_000]);
		for (const bad of [0, 99, 1.5]) {
			expect(() => new Site({ secret: SECRET, practiceStack: bad })).toThrow(RangeError);
		}
	});
});

// Practice tables cannot fill the site (P6A.5): two hundred visitors who each
// started practice and closed the tab once filled every table for an hour.
describe('room for tables', () => {
	async function shared(player: Player): Promise<Response> {
		return player.request('POST', '/api/tables', { seats: 2, bots: null });
	}

	it('counts only open tables, so the request whose eviction made room gets its table', async () => {
		const server = await serve({ tables: { maxTables: 3, idleSeconds: 100 } });
		const hosts = await Promise.all([1, 2, 3].map(() => Player.create(server)));
		const idle: string[] = [];
		for (const host of hosts) {
			const response = await shared(host);
			expect(response.status).toBe(201);
			idle.push(((await response.json()) as p.NewTableResponse).table_id);
		}
		const carol = await Player.create(server);
		expect((await shared(carol)).status).toBe(503);
		server.clock.advance(101);
		// Nobody follows the three tables and each has been idle too long: they close, and
		// this request, which closed them, is the one that gets a table.
		const response = await shared(carol);
		expect(response.status, await response.clone().text()).toBe(201);
		await server.tables.settled();
		for (const tableId of idle) expect(server.tables.manager.get(tableId)).toBeNull();
		for (const host of hosts) expect(await host.balance()).toBe(20_000); // paid back
		expect(server.tables.openCount(false)).toBe(1);
	});

	it('keeps practice tables apart from the tables people share', async () => {
		const server = await serve({ tables: { maxTables: 1, maxPractice: 1 } });
		const [alice, bob, carol] = await Promise.all([1, 2, 3].map(() => Player.create(server)));
		const table = (await (await shared(alice)).json()) as p.NewTableResponse;
		// Every shared table is in use, and practice still starts.
		const full = await shared(carol);
		expect(full.status).toBe(503);
		expect(await full.json()).toEqual({ detail: TABLES_FULL });
		const bobs = await practice(bob);
		const b = await bob.socket();
		await b.join(bobs.table_id);
		// Practice is full and its one table is followed: practice is refused, and that
		// changes nothing for shared tables, which are still full but no fuller.
		const refused = await carol.request('POST', '/api/practice');
		expect(refused.status).toBe(503);
		expect(await refused.json()).toEqual({ detail: PRACTICE_FULL });
		expect(server.tables.manager.get(bobs.table_id)).not.toBeNull();
		// Alice's table closes, and a shared table can be made again.
		await server.tables.close(table.table_id, 'The table closed after being idle.');
		expect((await shared(carol)).status).toBe(201);
		expect(server.tables.manager.get(bobs.table_id)).not.toBeNull();
	});

	it('closes the practice table idle longest that nobody follows to make room', async () => {
		const server = await serve({ tables: { maxPractice: 2 } });
		const [bob, carol, dave, erin] = await Promise.all(
			[1, 2, 3, 4].map(() => Player.create(server))
		);
		const before = await wallet(bob);
		const bobs = (await practice(bob)).table_id;
		await server.settle();
		server.clock.advance(5);
		const carols = (await practice(carol)).table_id;
		await server.settle();
		const runner = server.runner(bobs);
		expect(runner.lastActive).toBeLessThan(server.runner(carols).lastActive);
		// Carol follows hers; Bob closed his tab. Practice is full, so Dave's request
		// closes Bob's table at once, the one nobody follows, and gets its own.
		const c = await carol.socket();
		await c.join(carols);
		const daves = await practice(dave);
		expect(daves.created).toBe(true);
		await server.tables.settled();
		expect(server.tables.manager.get(bobs)).toBeNull();
		expect(server.tables.manager.get(carols)).not.toBeNull();
		expect(server.tables.openCount(true)).toBe(2);
		// Bob comes back: one request starts a new table, and no chips moved either way.
		const b = await bob.socket();
		b.send({ type: 'join_table', table_id: bobs });
		const gone = await b.until((m) => m.type === 'error');
		expect(gone).toMatchObject({ code: 'unknown_table' });
		const again = await practice(bob);
		expect(again).toMatchObject({ created: true, seat: 0 });
		expect(again.table_id).not.toBe(bobs);
		expect(await wallet(bob)).toEqual(before);
		// That closed Dave's table, which nobody followed, and told nobody: he had no socket.
		await server.tables.settled();
		expect(server.tables.manager.get(daves.table_id)).toBeNull();
		await b.join(again.table_id);
		// Both practice tables are followed now, so neither is taken: Erin is refused.
		const refused = await erin.request('POST', '/api/practice');
		expect(refused.status).toBe(503);
		expect(await refused.json()).toEqual({ detail: PRACTICE_FULL });
		expect(server.tables.openCount(true)).toBe(2);
	});
});
