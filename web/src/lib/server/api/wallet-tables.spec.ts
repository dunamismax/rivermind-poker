// Play-chip wallets at running tables (P4.2), ported from the table-dependent
// tests of test/server/test_wallet.py (P4B.5b).
import { afterEach, describe, expect, it } from 'vitest';
import { checkOutcome, randomPlay } from './random-play.testing.ts';
import { checkLedgersOf } from './stores.testing.ts';
import type * as p from '../../protocol-v2.ts';
import { Player, TestServer } from './tables.testing.ts';
import { DAILY_BONUS, STARTING_GRANT } from './wallet.ts';

const servers: TestServer[] = [];

async function serve(seed: number): Promise<TestServer> {
	const server = await new TestServer({
		seed: seed * 10,
		tables: { maxTables: 50, idleSeconds: 1e9 }
	}).start();
	servers.push(server);
	return server;
}

afterEach(async () => {
	while (servers.length) await servers.pop()!.stop();
});

describe('wallets at the tables', () => {
	it('reload over HTTP, and count the chips at tables before a bust reload (P11.2)', async () => {
		const server = await serve(0);
		const alice = await Player.create(server);
		const wallet = await alice.json<p.WalletResponse>('GET', '/api/wallet');
		expect(wallet.bankroll).toEqual({
			chips_in_play: 0,
			starting_grant: STARTING_GRANT,
			reload_count: 0,
			reloaded: 0,
			net: 0
		});
		expect(wallet.reloads).toEqual([
			{
				kind: 'daily',
				available: true,
				amount: DAILY_BONUS,
				reason: null,
				next_at: null,
				left: null
			},
			{
				kind: 'bust',
				available: false,
				amount: 0,
				reason: 'A reload is for a player with less than 2,000 chips, at tables included.',
				next_at: null,
				left: 3
			}
		]);

		const claimed = await alice.json<p.WalletResponse>('POST', '/api/wallet/reload', {
			kind: 'daily'
		});
		expect(claimed.balance).toBe(STARTING_GRANT + DAILY_BONUS);
		expect(claimed.entries[0]).toMatchObject({ kind: 'reload_daily', amount: DAILY_BONUS });
		expect(claimed.bankroll).toMatchObject({ reload_count: 1, reloaded: DAILY_BONUS, net: 0 });
		expect(claimed.reloads![0].available).toBe(false);
		const due = server.site.clock() + 24 * 3600;
		expect(Math.abs(claimed.reloads![0].next_at! - due)).toBeLessThan(2);
		const again = await alice.request('POST', '/api/wallet/reload', { kind: 'daily' });
		expect(again.status).toBe(409);
		expect(await again.json()).toMatchObject({ detail: 'You have had today’s bonus.' });
		expect((await alice.request('POST', '/api/wallet/reload', { kind: 'gift' })).status).toBe(400);

		// Every chip on two tables: not bust, since the chips there still count.
		const tables = [
			await alice.newTable(2, 'calling_station', { big_blind: 200, buy_in: 20_000 }),
			await alice.newTable(2, 'calling_station', { big_blind: 50, buy_in: DAILY_BONUS })
		];
		await server.settle();
		const seated = await alice.json<p.WalletResponse>('GET', '/api/wallet');
		expect(seated.balance).toBe(0);
		expect(seated.bankroll!.chips_in_play).toBe(STARTING_GRANT + DAILY_BONUS);
		expect(seated.bankroll!.net).toBe(0);
		expect(seated.reloads![1].available).toBe(false);
		expect((await alice.request('POST', '/api/wallet/reload', { kind: 'bust' })).status).toBe(409);
		for (const tableId of tables) await server.tables.close(tableId, 'Closed for the test.');
		await checkLedgersOf(server.site.wallet, [alice.playerId]);
	});

	it('counts locked SNG and MTT buy-ins in chips_in_play to block the bust-reload exploit (P12.1)', async () => {
		const server = await serve(4);
		const alice = await Player.create(server);
		// Park all 20,000 chips in a registering 10,000-chip SNG and a registering 10,000-chip MTT.
		const sng = await alice.json<p.NewTableResponse>('POST', '/api/tournaments', {
			seats: 2,
			buy_in: 10_000,
			bots: 'calling_station'
		});
		const mtt = await alice.json<p.NewTableResponse>('POST', '/api/tournaments', {
			kind: 'mtt',
			field: 12,
			seats: 6,
			buy_in: 10_000,
			bots: 'calling_station'
		});
		expect(await alice.balance()).toBe(0);
		const parked = await alice.json<p.WalletResponse>('GET', '/api/wallet');
		expect(parked.bankroll!.chips_in_play).toBe(20_000);
		expect(parked.bankroll!.net).toBe(0);
		expect(parked.reloads![1].available).toBe(false);
		expect((await alice.request('POST', '/api/wallet/reload', { kind: 'bust' })).status).toBe(409);

		// Start the MTT: active MTT buy-in still counts while Alice is in the field.
		expect((await alice.request('POST', `/api/tournaments/${mtt.table_id}/start`)).status).toBe(
			204
		);
		const running = await alice.json<p.WalletResponse>('GET', '/api/wallet');
		expect(running.bankroll!.chips_in_play).toBe(20_000);
		expect(running.reloads![1].available).toBe(false);
		expect((await alice.request('POST', '/api/wallet/reload', { kind: 'bust' })).status).toBe(409);

		// Unregister from the SNG: 10,000 returns to balance, 10,000 stays locked in running MTT.
		expect(
			(await alice.request('POST', `/api/tournaments/${sng.table_id}/unregister`)).status
		).toBe(204);
		const half = await alice.json<p.WalletResponse>('GET', '/api/wallet');
		expect(half.balance).toBe(10_000);
		expect(half.bankroll!.chips_in_play).toBe(10_000);
		expect(half.bankroll!.net).toBe(0);
		await server.tables.mtts.cancel(mtt.table_id);
		await checkLedgersOf(server.site.wallet, [alice.playerId]);
	});

	it.each([0, 1, 2])('balance every ledger through random play (seed %i)', async (seed) => {
		const server = await serve(seed);
		const outcome = await randomPlay(server, seed, 600, (ids) =>
			checkLedgersOf(server.site.wallet, ids)
		);
		checkOutcome(outcome);
	});

	it('pay back the people still seated when an idle table closes', async () => {
		const server = await serve(0);
		const record = await server.site.players.create();
		const wallet = server.site.wallet;
		await wallet.visit(record.playerId, 0);
		const { tableId } = await server.tables.createTable(record, {
			seats: 2,
			bots: 'calling_station',
			big_blind: 100,
			buy_in: 4_000,
			private: false
		});
		expect(await wallet.balance(record.playerId)).toBe(STARTING_GRANT - 4_000);
		const runner = server.runner(tableId);
		await runner.sitOut(record.playerId);
		// The hand under way waits for the person, who is away: their clock runs out.
		for (let i = 0; i < 20 && runner.table.handInProgress; i++) {
			server.clock.advance(60);
			await server.settle();
		}
		expect(runner.table.handInProgress).toBe(false);
		const stack = runner.table.stackOf(runner.table.seatOf(record.playerId)!);
		await server.tables.close(tableId, 'The table closed after being idle.');
		expect(server.tables.manager.get(tableId)).toBeNull();
		expect(await wallet.balance(record.playerId)).toBe(STARTING_GRANT - 4_000 + stack);
		expect((await wallet.entries(record.playerId))[0].kind).toBe('cash_out');
	});

	it('pay back what was put into a hand that a closing table cuts short', async () => {
		// A hand is never idle, so only a close by hand meets one; it paid back the stacks
		// and kept the pot until P4C.9's session fixed it.
		const server = await serve(0);
		const [alice, bob] = [await server.site.players.create(), await server.site.players.create()];
		const wallet = server.site.wallet;
		for (const one of [alice, bob]) await wallet.visit(one.playerId, 0);
		const table = { seats: 2, bots: null, big_blind: 100, buy_in: 4_000, private: false };
		const { tableId } = await server.tables.createTable(alice, table);
		const runner = server.runner(tableId);
		await server.tables.takeSeat(bob, runner, null, 4_000, false);
		await server.settle();
		expect(runner.table.handInProgress).toBe(true);
		// The blinds are posted: 150 of their chips are in the pot, not in a stack.
		const seats = [alice, bob].map((one) => runner.table.seatOf(one.playerId)!);
		expect(seats.map((seat) => runner.table.inPotOf(seat)).sort((a, b) => a - b)).toEqual([
			50, 100
		]);
		expect(seats.reduce((sum, seat) => sum + runner.table.stackOf(seat), 0)).toBe(8_000 - 150);
		await server.tables.close(tableId, 'Closed for the test.');
		for (const one of [alice, bob]) {
			expect(await wallet.balance(one.playerId)).toBe(STARTING_GRANT);
			expect((await wallet.entries(one.playerId))[0]).toMatchObject({
				kind: 'cash_out',
				amount: 4_000
			});
		}
	});

	it('evict a table nobody follows once it has been idle too long', async () => {
		const server = await new TestServer({ tables: { idleSeconds: 100 } }).start();
		servers.push(server);
		const record = await server.site.players.create();
		const other = await server.site.players.create();
		const wallet = server.site.wallet;
		await wallet.visit(record.playerId, 0);
		await wallet.visit(other.playerId, 0);
		const table = { seats: 2, bots: null, big_blind: 100, buy_in: 4_000, private: false };
		const { tableId } = await server.tables.createTable(record, table);
		server.clock.advance(99);
		await server.tables.createTable(other, table);
		await server.tables.settled();
		expect(server.tables.manager.get(tableId)).not.toBeNull(); // not yet
		server.clock.advance(2);
		await server.tables.startPractice(other); // the server makes room when it needs a table
		await server.tables.settled();
		expect(server.tables.manager.get(tableId)).toBeNull();
		expect(await wallet.balance(record.playerId)).toBe(STARTING_GRANT); // seated chips came home
	});
});
