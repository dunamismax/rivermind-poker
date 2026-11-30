// Tables nobody uses close after six hours (P6A.18): the sweep on the table clock,
// what counts as a person using a table, and what bots' play does not.
import { afterEach, describe, expect, it } from 'vitest';
import type { TableRunner } from '../table/runner.ts';
import { IDLE_SWEEP_SECONDS, PRACTICE_IDLE_SECONDS, TABLE_IDLE_SECONDS } from './tables.ts';
import {
	Player,
	SECRET,
	TestServer,
	quietLog,
	tick,
	type ServerOptions
} from './tables.testing.ts';
import { Voice } from './voice.ts';
import { STARTING_GRANT } from './wallet.ts';

const servers: TestServer[] = [];

async function serve(options: ServerOptions = {}): Promise<TestServer> {
	const server = await new TestServer(options).start();
	servers.push(server);
	return server;
}

afterEach(async () => {
	while (servers.length) await servers.pop()!.stop();
});

/** Move the table clock on and let the sweep, the tables and any close finish. */
async function pass(server: TestServer, seconds: number): Promise<void> {
	server.clock.advance(seconds);
	await tick();
	await tick();
	await server.settle();
	await server.tables.settled();
}

/** Move the clock to `at`, which must not be in its past. */
async function passTo(server: TestServer, at: number): Promise<void> {
	expect(at).toBeGreaterThanOrEqual(server.clock.now());
	await pass(server, at - server.clock.now());
}

const open = (server: TestServer, tableId: string) => server.tables.manager.get(tableId) !== null;

/** A person seated at a table of calling stations who has sat out and is away, the hand over. */
async function awayAtBots(server: TestServer): Promise<{ playerId: string; runner: TableRunner }> {
	const record = await server.site.players.create();
	await server.site.wallet.visit(record.playerId, 0);
	const { tableId } = await server.tables.createTable(record, {
		seats: 3,
		bots: 'calling_station',
		big_blind: 100,
		buy_in: 4_000,
		private: false
	});
	const runner = server.runner(tableId);
	await runner.sitOut(record.playerId);
	// The hand under way waits for the person, who is away: their clock runs out.
	for (let i = 0; i < 20 && runner.table.handInProgress; i++) await pass(server, 60);
	expect(runner.table.handInProgress).toBe(false);
	return { playerId: record.playerId, runner };
}

describe('tables nobody uses (P6A.18)', () => {
	it('close six hours after a person last used them, and not before, paying the person back', async () => {
		const server = await serve();
		const { playerId, runner } = await awayAtBots(server);
		const tableId = runner.tableId;
		const stack = runner.table.stackOf(runner.table.seatOf(playerId)!);
		const used = runner.humanAt;
		// Each sweep a minute apart: the last one before six hours leaves it open.
		await passTo(server, used + TABLE_IDLE_SECONDS - IDLE_SWEEP_SECONDS / 2);
		expect(open(server, tableId)).toBe(true);
		await pass(server, IDLE_SWEEP_SECONDS);
		expect(open(server, tableId)).toBe(false);
		const wallet = server.site.wallet;
		expect(await wallet.balance(playerId)).toBe(STARTING_GRANT - 4_000 + stack);
		expect((await wallet.entries(playerId))[0].kind).toBe('cash_out');
	});

	it("never count bots' play as use", async () => {
		const server = await serve();
		const alice = await Player.create(server);
		const tableId = await alice.newTable(3, 'calling_station');
		const runner = server.runner(tableId);
		const used = runner.humanAt;
		// Bots playing on change the table (here a bot's seat filled again), never its use.
		await runner.seatBot(2, 'calling_station').catch(() => {});
		await pass(server, 3_600);
		expect(runner.lastActive).toBeGreaterThanOrEqual(used);
		expect(runner.humanAt).toBe(used);
	});

	it('stay open while a person follows them, and count from when they stopped', async () => {
		const server = await serve();
		const alice = await Player.create(server);
		const tableId = await alice.newTable(2, 'calling_station');
		const socket = await alice.socket();
		await socket.join(tableId);
		await pass(server, TABLE_IDLE_SECONDS + 3_600);
		expect(open(server, tableId)).toBe(true);
		socket.close();
		await server.settle();
		const runner = server.runner(tableId);
		// The last sweep while she followed is the last use.
		expect(server.clock.now() - runner.humanAt).toBeLessThanOrEqual(IDLE_SWEEP_SECONDS);
		await passTo(server, runner.humanAt + TABLE_IDLE_SECONDS - IDLE_SWEEP_SECONDS);
		expect(open(server, tableId)).toBe(true);
		await pass(server, 2 * IDLE_SWEEP_SECONDS);
		expect(open(server, tableId)).toBe(false);
	});

	it("move the time on with a person's request at the table", async () => {
		const server = await serve();
		const alice = await Player.create(server);
		const tableId = await alice.newTable(3, 'calling_station');
		const runner = server.runner(tableId);
		await pass(server, TABLE_IDLE_SECONDS - 600);
		// Someone else takes a bot's seat: a person used it.
		const bob = await Player.create(server);
		const asked = await bob.request('POST', `/api/tables/${tableId}/seat`, {});
		expect(asked.status, await asked.text()).toBe(200);
		expect(runner.humanAt).toBe(server.clock.now());
		await pass(server, 1_200);
		expect(open(server, tableId)).toBe(true);
	});

	it("move the time on when a person asks to join the table's voice", async () => {
		const voice = new Voice({
			secret: SECRET,
			link: { send: async () => {} },
			blocksOf: async () => new Set<string>(),
			now: () => 1_000,
			log: quietLog()
		});
		const server = await serve({ tables: { voice } });
		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const tableId = await alice.newTable(2, null);
		const sat = await bob.request('POST', `/api/tables/${tableId}/seat`, { seat: 1 });
		expect(sat.status, await sat.text()).toBe(200);
		const runner = server.runner(tableId);
		await pass(server, 3_600);
		expect(runner.voiceAt).toBeNull();
		const asked = await alice.request('POST', `/api/tables/${tableId}/voice`);
		expect(asked.status, await asked.text()).toBe(200);
		expect(runner.humanAt).toBe(server.clock.now());
		expect(runner.voiceAt).toBe(server.clock.now());
	});

	it('close an unused practice table after its hour', async () => {
		const server = await serve();
		const alice = await Player.create(server);
		const started = await alice.request('POST', '/api/practice', {});
		expect(started.status, await started.text()).toBe(200);
		const tableId = server.tables.practice.get(alice.playerId)!;
		const runner = server.runner(tableId);
		await passTo(server, runner.humanAt + PRACTICE_IDLE_SECONDS - IDLE_SWEEP_SECONDS);
		expect(open(server, tableId)).toBe(true);
		await pass(server, 2 * IDLE_SWEEP_SECONDS);
		expect(open(server, tableId)).toBe(false);
	});
});
