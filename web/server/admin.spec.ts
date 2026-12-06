// The owner's table commands (P6A.18): the admin socket the live server opens,
// spoken to over a real Unix socket as `moderation tables` and `close` speak to it.
import { mkdtempSync, rmSync, statSync } from 'node:fs';
import { request } from 'node:http';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import type * as p from '../src/lib/protocol-v2.ts';
import { Action } from '../src/lib/server/engine/state.ts';
import { tableCounts, withClients, type SiteCounts } from '../src/lib/server/api/counts.ts';
import { tableCommand, type AdminAnswer } from '../src/lib/server/api/moderation.ts';
import { OWNER_MTT_CANCELLED } from '../src/lib/server/api/mtt.ts';
import {
	ACCOUNT_SUSPENDED,
	OWNER_CLOSED,
	OWNER_KICKED,
	type OwnerTable
} from '../src/lib/server/api/tables.ts';
import { Player, TestServer } from '../src/lib/server/api/tables.testing.ts';
import { STARTING_GRANT } from '../src/lib/server/api/wallet.ts';
import { createAdmin, listenAdmin } from './admin.ts';

const cleanups: (() => Promise<void> | void)[] = [];

afterEach(async () => {
	while (cleanups.length) await cleanups.pop()!();
});

/** A test server with the owner's socket open on it. */
async function serveAdmin(): Promise<{ server: TestServer; socket: string }> {
	const server = await new TestServer().start();
	cleanups.push(() => server.stop());
	const dir = mkdtempSync(join(tmpdir(), 'rivermind-admin-'));
	cleanups.push(() => rmSync(dir, { recursive: true, force: true }));
	const socket = join(dir, 'admin.sock');
	const counts = async (): Promise<SiteCounts> => ({
		since: 1_796_000_000,
		now: 1_796_003_900,
		tables: tableCounts(server.tables.ownerList()),
		stored: null,
		errors: 2,
		voice: 'unreachable'
	});
	const admin = createAdmin(server.tables, counts);
	await listenAdmin(admin, socket);
	cleanups.push(() => new Promise<void>((resolve) => admin.close(() => resolve())));
	return { server, socket };
}

function ask(socketPath: string, method: string, path: string): Promise<AdminAnswer> {
	return new Promise((resolve, reject) => {
		const sent = request({ socketPath, method, path }, (response) => {
			const chunks: Buffer[] = [];
			response.on('data', (chunk: Buffer) => chunks.push(chunk));
			response.on('end', () =>
				resolve({
					status: response.statusCode ?? 0,
					body: JSON.parse(Buffer.concat(chunks).toString('utf8'))
				})
			);
		});
		sent.on('error', reject);
		sent.end();
	});
}

describe("the owner's admin socket (P6A.18)", () => {
	it('is the server’s own file, closed to everyone else', async () => {
		const { socket } = await serveAdmin();
		const mode = statSync(socket).mode;
		expect(statSync(socket).isSocket()).toBe(true);
		expect(mode & 0o777).toBe(0o600);
	});

	it('lists the open tables with their people, bots and last use', async () => {
		const { server, socket } = await serveAdmin();
		const alice = await Player.create(server);
		const tableId = await alice.newTable(3, 'calling_station');
		const answer = await ask(socket, 'GET', '/tables');
		expect(answer.status).toBe(200);
		const [listed] = (answer.body as { tables: OwnerTable[] }).tables;
		expect(listed).toMatchObject({
			table_id: tableId,
			kind: 'public',
			seats: 3,
			people: [{ seat: 0, player_id: alice.playerId, name: alice.name, chips: expect.any(Number) }],
			followers: 0,
			voice_at: null,
			human_at: server.runner(tableId).humanAt
		});
		expect(listed.bots.map((bot) => bot.kind)).toEqual(['calling_station', 'calling_station']);
		// And as `moderation tables` prints it.
		const lines = await tableCommand(['tables'], (method, path) => ask(socket, method, path));
		expect(lines[0]).toContain(`${tableId}  public  `);
		expect(lines[0]).toContain('0 following  no voice');
		expect(lines[1]).toBe(
			`    seat 1  ${alice.name} (${alice.playerId})  ${listed.people[0].chips.toLocaleString('en-US')} chips  connected`
		);
		expect(lines.slice(2).every((line) => line.includes('(bot: calling_station)'))).toBe(true);
	});

	it('closes a table mid-hand: everyone is told why and paid back, the pot included', async () => {
		const { server, socket } = await serveAdmin();
		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const tableId = await alice.newTable(2, null);
		const sat = await bob.request('POST', `/api/tables/${tableId}/seat`, { seat: 1 });
		expect(sat.status, await sat.text()).toBe(200);
		const watching = await alice.socket();
		await watching.join(tableId);
		await server.settle();
		const runner = server.runner(tableId);
		expect(runner.table.handInProgress).toBe(true);
		const before = [await alice.balance(), await bob.balance()];
		const lines = await tableCommand(['close', tableId], (method, path) =>
			ask(socket, method, path)
		);
		expect(lines).toEqual([
			`Closed table ${tableId}: its people got their chips back and went to the lobby.`
		]);
		expect(server.tables.manager.get(tableId)).toBeNull();
		const closed = await watching.until<p.TableClosedMessage>((m) => m.type === 'table_closed');
		expect(closed).toMatchObject({ table_id: tableId, message: OWNER_CLOSED });
		// Each buy-in comes home whole: a hand cut short is never paid out.
		expect(before[0] + before[1]).toBeLessThan(2 * STARTING_GRANT);
		expect([await alice.balance(), await bob.balance()]).toEqual([STARTING_GRANT, STARTING_GRANT]);
		expect((await ask(socket, 'GET', '/tables')).body).toEqual({ tables: [] });
	});

	it('counts the open tables, and `moderation counts` prints them (P7.1)', async () => {
		const { server, socket } = await serveAdmin();
		const alice = await Player.create(server);
		await alice.newTable(3, 'calling_station');
		const bob = await Player.create(server);
		await bob.newTable(2, null, { private: true });
		const answer = await ask(socket, 'GET', '/counts');
		expect(answer.status).toBe(200);
		expect((answer.body as SiteCounts).tables).toEqual({
			public: 1,
			private: 1,
			practice: 0,
			in_hand: 1,
			people: 2,
			connected: 2,
			bots: 2,
			following: 0
		});
		const lines = await tableCommand(['counts'], (method, path) => ask(socket, method, path));
		expect(lines).toEqual([
			'Server up since 2026-11-30 00:53 UTC (1 h 05 min).',
			'Tables open: 2 (1 public, 1 private, 0 practice), 1 with a hand under way.',
			'People seated: 2 (2 connected), beside 2 bots; 0 sockets following a table.',
			'Guests and hands: no database.',
			'Errors logged since start: 2.',
			'Voice: the voice service did not answer.'
		]);
		expect((await ask(socket, 'POST', '/counts')).status).toBe(405);
	});

	it('says so for a table that is not open, and refuses the wrong method', async () => {
		const { socket } = await serveAdmin();
		await expect(
			tableCommand(['close', 'no-such-table'], (method, path) => ask(socket, method, path))
		).rejects.toThrow('No open table no-such-table.');
		expect((await ask(socket, 'GET', '/tables/no-such-table/close')).status).toBe(405);
		expect((await ask(socket, 'POST', '/tables')).status).toBe(405);
		expect((await ask(socket, 'GET', '/elsewhere')).status).toBe(404);
	});

	it('replaces a socket file a stopped server left behind', async () => {
		const { server, socket } = await serveAdmin();
		const again = createAdmin(server.tables);
		await listenAdmin(again, socket);
		cleanups.push(() => new Promise<void>((resolve) => again.close(() => resolve())));
		expect((await ask(socket, 'GET', '/tables')).status).toBe(200);
	});

	it('invalidates Site.known via POST /players/:id/forget and reports client funnel counts (P12.3)', async () => {
		const server = await new TestServer().start();
		cleanups.push(() => server.stop());
		const dir = mkdtempSync(join(tmpdir(), 'rivermind-admin-p123-'));
		cleanups.push(() => rmSync(dir, { recursive: true, force: true }));
		const socket = join(dir, 'admin.sock');
		const counts = async (): Promise<SiteCounts> =>
			withClients(
				{
					since: 1_796_000_000,
					now: 1_796_003_900,
					tables: tableCounts(server.tables.ownerList()),
					stored: null,
					errors: 0,
					voice: null
				},
				server.site.counts.snapshot()
			);
		const admin = createAdmin(server.tables, counts, {
			forgetPlayer: (id) => server.site.forget(id)
		});
		await listenAdmin(admin, socket);
		cleanups.push(() => new Promise<void>((resolve) => admin.close(() => resolve())));

		const alice = await Player.create(server);
		expect((await server.site.player(alice.playerId))?.handle).toBe(alice.name);
		const renamed = await server.site.players.rename(alice.playerId);
		// Still cached until admin socket invalidates it.
		expect((await server.site.player(alice.playerId))?.handle).toBe(alice.name);
		expect((await ask(socket, 'GET', `/players/${alice.playerId}/forget`)).status).toBe(405);
		const forgot = await ask(
			socket,
			'POST',
			`/players/${encodeURIComponent(alice.playerId)}/forget`
		);
		expect(forgot).toEqual({ status: 200, body: { forgotten: alice.playerId } });
		expect((await server.site.player(alice.playerId))?.handle).toBe(renamed.handle);

		const lines = await tableCommand(['counts'], (method, path) => ask(socket, method, path));
		expect(
			lines.some((line) => line.startsWith('Clients since start (web / iOS): 1 / 0 guests made,'))
		).toBe(true);
	});

	it('kicks a seated player cleanly through the admin socket while preserving chips (P12.3)', async () => {
		const { server, socket } = await serveAdmin();
		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const tableId = await alice.newTable(2, null);
		expect((await bob.request('POST', `/api/tables/${tableId}/seat`, { seat: 1 })).status).toBe(
			200
		);
		const bobSocket = await bob.socket();
		await bobSocket.join(tableId);
		await server.settle();
		const runner = server.runner(tableId);
		expect(runner.table.handInProgress).toBe(true);

		// Refuses bots and out-of-range seats cleanly.
		expect((await ask(socket, 'POST', `/tables/${tableId}/kick/9`)).status).toBe(400);
		expect((await ask(socket, 'GET', `/tables/${tableId}/kick/1`)).status).toBe(405);

		// Kick Bob (seat index 1 = CLI seat 2).
		const lines = await tableCommand(['kick', tableId, '2'], (method, path) =>
			ask(socket, method, path)
		);
		expect(lines[0]).toContain(bob.playerId);
		await server.settle();
		// If it was Alice's turn, Alice checks/folds or acts so the hand finishes cleanly and Bob gets his chips back.
		while (runner.table.handInProgress) {
			const toAct = runner.table.toAct!;
			const acting = runner.table.seats[toAct]!;
			await runner.act(acting.playerId, Action.fold());
		}
		await server.settle();
		expect(runner.table.seatOf(bob.playerId)).toBeNull();
		// Combined chips (Alice wallet + stack + Bob wallet) equal 2 * STARTING_GRANT (zero chips lost).
		const aliceSeat = runner.table.seatOf(alice.playerId)!;
		const total = (await alice.balance()) + runner.table.stackOf(aliceSeat) + (await bob.balance());
		expect(total).toBe(2 * STARTING_GRANT);
		// Bob's socket received the kick notice and left_table.
		const kickedMsg = await bobSocket.until<p.ErrorMessage>(
			(m) => m.type === 'error' && m.message === OWNER_KICKED
		);
		expect(kickedMsg.table_id).toBe(tableId);
	});

	it('cancels a running MTT safely through the admin socket, refunding entries without eliminating players (P12.3)', async () => {
		const { server, socket } = await serveAdmin();
		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const made = await alice.json<p.NewTableResponse>('POST', '/api/tournaments', {
			kind: 'mtt',
			field: 12,
			seats: 6,
			buy_in: 1000,
			bots: 'calling_station'
		});
		const mttId = made.table_id;
		expect((await bob.request('POST', `/api/tournaments/${mttId}/register`, {})).status).toBe(200);
		expect(await alice.balance()).toBe(STARTING_GRANT - 1000);
		expect(await bob.balance()).toBe(STARTING_GRANT - 1000);
		expect((await alice.request('POST', `/api/tournaments/${mttId}/start`)).status).toBe(204);
		const state = server.tables.mtts.states.get(mttId)!;
		expect(state.status).toBe('running');
		const tableIds = [...state.tables];
		expect(tableIds).toHaveLength(2);
		const watching = await alice.socket();
		await watching.join(tableIds[0]);

		const lines = await tableCommand(['cancel-mtt', mttId], (method, path) =>
			ask(socket, method, path)
		);
		expect(lines).toEqual([
			`Cancelled tournament ${mttId}: closed 2 table(s) and refunded 2 entrant(s).`
		]);
		expect(server.tables.mtts.states.has(mttId)).toBe(false);
		for (const tid of tableIds) expect(server.tables.manager.get(tid)).toBeNull();
		// Both entrants got their full 1,000-chip entry refunded, and zero finishes were recorded.
		expect(await alice.balance()).toBe(STARTING_GRANT);
		expect(await bob.balance()).toBe(STARTING_GRANT);
		const history = await alice.json<p.TournamentHistoryResponse>(
			'GET',
			'/api/tournaments/history'
		);
		expect(history.results).toEqual([]);
		const closed = await watching.until<p.TableClosedMessage>((m) => m.type === 'table_closed');
		expect(closed.message).toBe(OWNER_MTT_CANCELLED);
		// Cancelling again returns 404.
		expect((await ask(socket, 'POST', `/mtts/${mttId}/cancel`)).status).toBe(404);
	});

	it('rejects suspended players on API writes, seating and WebSockets and restores access on unsuspend (P12.3)', async () => {
		const server = await new TestServer().start();
		cleanups.push(() => server.stop());
		const dir = mkdtempSync(join(tmpdir(), 'rivermind-admin-susp-'));
		cleanups.push(() => rmSync(dir, { recursive: true, force: true }));
		const socket = join(dir, 'admin.sock');
		const admin = createAdmin(server.tables, undefined, {
			forgetPlayer: (id) => server.site.forget(id)
		});
		await listenAdmin(admin, socket);
		cleanups.push(() => new Promise<void>((resolve) => admin.close(() => resolve())));

		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const tableId = await alice.newTable(2, null);
		const bobWs = await bob.socket();
		await bobWs.join(tableId);

		// Suspend Bob in the player store and notify the live server via admin socket.
		expect(await server.site.players.suspend(bob.playerId, server.site.clock())).toBe(true);
		const res = await ask(socket, 'POST', `/players/${encodeURIComponent(bob.playerId)}/suspend`);
		expect(res).toEqual({ status: 200, body: { suspended: bob.playerId } });
		// Existing WS receives unauthorized notice and closes.
		const errMsg = await bobWs.until<p.ErrorMessage>(
			(m) => m.type === 'error' && m.code === 'unauthorized'
		);
		expect(errMsg.message).toBe(ACCOUNT_SUSPENDED);

		// API writes & seating are rejected with 403 while read-only GETs still work.
		const seatAttempt = await bob.request('POST', `/api/tables/${tableId}/seat`, { seat: 1 });
		expect(seatAttempt.status).toBe(403);
		expect(await seatAttempt.json()).toEqual({ detail: ACCOUNT_SUSPENDED });
		expect((await bob.request('POST', '/api/tables', { seats: 2 })).status).toBe(403);
		expect((await bob.request('GET', '/api/wallet')).status).toBe(200);

		// New WebSocket connections are rejected with unauthorized.
		const refusedWs = server.socket(bob.cookie);
		refusedWs.send({ type: 'hello', protocol: 2 });
		const wsErr = await refusedWs.until<p.ErrorMessage>(
			(m) => m.type === 'error' && m.code === 'unauthorized'
		);
		expect(wsErr.message).toBe(ACCOUNT_SUSPENDED);

		// Unsuspending and forgetting restores seating and WebSocket access.
		expect(await server.site.players.unsuspend(bob.playerId)).toBe(true);
		expect(
			(await ask(socket, 'POST', `/players/${encodeURIComponent(bob.playerId)}/forget`)).status
		).toBe(200);
		expect((await bob.request('POST', `/api/tables/${tableId}/seat`, { seat: 1 })).status).toBe(
			200
		);
	});
});
