import { afterEach, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { ManualClock } from '../table/clock.ts';
import { tableFromDict, tableToDict } from '../table/snapshot.ts';
import { Player, TestServer, type Socket, type TableMessage } from './tables.testing.ts';

function latestView(socket: Socket, tableId?: string): p.TableView {
	const views: p.TableView[] = [];
	for (const m of socket.drain()) {
		if (m.type === 'table' && (!tableId || m.table_id === tableId)) {
			views.push((m as unknown as TableMessage).view);
		}
	}
	if (views.length) return views[views.length - 1];
	const cached = tableId ? socket.latest.get(tableId)?.view : undefined;
	if (cached) return cached;
	throw new Error('expected a table view');
}

async function createGuest(server: TestServer, extraChips = 0): Promise<Player> {
	const player = await Player.create(server);
	if (extraChips > 0) {
		await server.site.wallet.credit(player.playerId, extraChips, 'top_up', null);
	}
	return player;
}

async function foldCurrentHand(
	server: TestServer,
	tableId: string,
	players: Map<string, Socket>
): Promise<void> {
	const runner = server.tables.manager.get(tableId)!;
	const startHand = runner.table.handNo;
	for (
		let step = 0;
		step < 30 && runner.table.handInProgress && runner.table.handNo === startHand;
		step++
	) {
		const seat = runner.table.toAct;
		if (seat === null) break;
		const occupant = runner.table.seats[seat];
		if (!occupant || occupant.bot !== null) {
			await server.settle();
			continue;
		}
		const sock = players.get(occupant.playerId)!;
		const legal = runner.table.view(seat)!.legal!;
		sock.send({
			type: 'act',
			table_id: tableId,
			seq: runner.table.seq,
			action: legal.canFold ? 'fold' : 'check'
		});
		await server.settle();
	}
}

describe('P13.1 sit_out_next_bb & P13.3 cash ergonomics', () => {
	const servers: TestServer[] = [];
	const startServer = async (options?: ConstructorParameters<typeof TestServer>[0]) => {
		const server = new TestServer(options);
		servers.push(server);
		return server.start();
	};
	afterEach(async () => {
		while (servers.length) await servers.pop()!.stop();
	});

	it('sit_out_next_bb lets a cash player play free orbit hands and sits out right before posting BB', async () => {
		const server = await startServer({ seed: 7 });
		const alice = await createGuest(server, 20_000);
		const bob = await createGuest(server, 20_000);
		const carol = await createGuest(server, 20_000);

		const created = await alice.request('POST', '/api/tables', {
			seats: 3,
			bots: null,
			big_blind: 100,
			buy_in: 10_000
		});
		expect(created.status).toBe(201);
		const { table_id: tableId } = (await created.json()) as p.NewTableResponse;

		await bob.request('POST', `/api/tables/${tableId}/seat`, { seat: 1, buy_in: 10_000 });
		await carol.request('POST', `/api/tables/${tableId}/seat`, { seat: 2, buy_in: 10_000 });
		await server.settle();

		const sA = await alice.socket();
		const sB = await bob.socket();
		const sC = await carol.socket();
		const sockets = new Map([
			[alice.playerId, sA],
			[bob.playerId, sB],
			[carol.playerId, sC]
		]);
		for (const s of sockets.values()) s.send({ type: 'join_table', table_id: tableId });
		await server.settle();

		const runner = server.tables.manager.get(tableId)!;
		expect(runner.table.handInProgress).toBe(true);
		// Hand 1 started heads-up before Carol took seat 2; finish Hand 1 so Hand 2 is 3-handed.
		if (runner.table.hand!.dealtIn.filter(Boolean).length < 3) {
			await foldCurrentHand(server, tableId, sockets);
			await server.settle();
		}
		expect(runner.table.hand!.dealtIn.filter(Boolean).length).toBe(3);
		const startHandNo = runner.table.handNo;
		const sbSeat = runner.table.hand!.smallBlindSeat;
		const sbPlayer = runner.table.seats[sbSeat]!;
		const sbSocket = sockets.get(sbPlayer.playerId)!;

		// SB toggles sit_out_next_bb during 3-handed hand: next hand SB becomes Button (free),
		// and the hand after that SB would become BB -> must sit out right before posting BB!
		sbSocket.send({ type: 'sit_out_next_bb', table_id: tableId, enabled: true });
		await server.settle();

		const viewQueued = latestView(sbSocket, tableId);
		expect(viewQueued.you.sit_out_next_bb).toBe(true);
		expect(viewQueued.seats[sbSeat]?.sit_out_next_bb).toBe(true);

		// Snapshot round-trip preserves sit_out_next_bb cleanly.
		const snap = tableToDict(runner.table);
		const restored = tableFromDict(snap);
		expect(restored.seats[sbSeat]?.sitOutNextBb).toBe(true);

		// Finish current 3-handed hand -> next hand starts with sbSeat STILL dealt in (on the Button, free!).
		await foldCurrentHand(server, tableId, sockets);
		await server.settle();
		expect(runner.table.handNo).toBe(startHandNo + 1);
		expect(runner.table.hand!.dealtIn[sbSeat]).toBe(true);
		expect(runner.table.hand!.button).toBe(sbSeat);
		expect(runner.table.seats[sbSeat]!.sittingOut).toBe(false);
		expect(runner.table.seats[sbSeat]!.sitOutNextBb).toBe(true);

		// Finish free Button hand -> right before the next hand (where sbSeat would post BB), sbSeat sits out!
		await foldCurrentHand(server, tableId, sockets);
		await server.settle();
		expect(runner.table.seats[sbSeat]!.sittingOut).toBe(true);
		expect(runner.table.seats[sbSeat]!.sitOutNextBb).toBe(false);
		if (runner.table.handInProgress) {
			expect(runner.table.hand!.dealtIn[sbSeat]).toBe(false);
		}
	});

	it('sit_out_next_bb can be toggled off before BB arrives and is refused on tournaments', async () => {
		const server = await startServer({ seed: 11 });
		const alice = await createGuest(server, 20_000);
		const bob = await createGuest(server, 20_000);

		const created = await alice.request('POST', '/api/tables', {
			seats: 2,
			bots: null,
			big_blind: 100,
			buy_in: 10_000
		});
		const { table_id: tableId } = (await created.json()) as p.NewTableResponse;
		await bob.request('POST', `/api/tables/${tableId}/seat`, { seat: 1, buy_in: 10_000 });
		await server.settle();

		const sA = await alice.socket();
		sA.send({ type: 'join_table', table_id: tableId });
		await server.settle();
		sA.send({ type: 'sit_out_next_bb', table_id: tableId, enabled: true });
		await server.settle();
		expect(latestView(sA, tableId).you.sit_out_next_bb).toBe(true);
		sA.send({ type: 'sit_out_next_bb', table_id: tableId, enabled: false });
		await server.settle();
		expect(latestView(sA, tableId).you.sit_out_next_bb).toBeUndefined();

		// Tournament refuses sit_out_next_bb.
		const sngRes = await alice.request('POST', '/api/tournaments', {
			seats: 2,
			buy_in: 0,
			level_seconds: 180,
			bots: 'heuristic'
		});
		const { table_id: sngId } = (await sngRes.json()) as p.NewTableResponse;
		sA.send({ type: 'join_table', table_id: sngId });
		await server.settle();
		sA.drain();
		sA.send({ type: 'sit_out_next_bb', table_id: sngId, enabled: true });
		await server.settle();
		const msgs = sA.drain();
		expect(msgs.some((m) => m.type === 'error' && m.code === 'bad_request')).toBe(true);
	});

	it('auto-top-up tops up full_stack & below_threshold from wallet, respects balance, persists in snapshot, and refuses practice', async () => {
		const server = await startServer({ seed: 13 });
		const alice = await createGuest(server, 30_000);
		const bob = await createGuest(server, 30_000);

		const created = await alice.request('POST', '/api/tables', {
			seats: 2,
			bots: null,
			big_blind: 100,
			buy_in: 6_000
		});
		const { table_id: tableId } = (await created.json()) as p.NewTableResponse;
		await bob.request('POST', `/api/tables/${tableId}/seat`, { seat: 1, buy_in: 10_000 });
		await server.settle();

		const sA = await alice.socket();
		const sB = await bob.socket();
		const sockets = new Map([
			[alice.playerId, sA],
			[bob.playerId, sB]
		]);
		sA.send({ type: 'join_table', table_id: tableId });
		sB.send({ type: 'join_table', table_id: tableId });
		await server.settle();

		const runner = server.tables.manager.get(tableId)!;
		const walletBefore = await server.site.wallet.balance(alice.playerId);

		// Enable full_stack auto-rebuy to 10,000 mid-hand.
		sA.send({
			type: 'set_auto_rebuy',
			table_id: tableId,
			mode: 'full_stack',
			target: 10_000
		});
		await server.settle();
		const viewWithAuto = latestView(sA, tableId);
		expect(viewWithAuto.you.auto_rebuy).toEqual({
			mode: 'full_stack',
			target: 10_000,
			threshold: 10_000
		});

		// Snapshot round-trip preserves auto_rebuy cleanly.
		const restored = tableFromDict(tableToDict(runner.table));
		expect(restored.seats[0]?.autoRebuy).toEqual({
			mode: 'full_stack',
			target: 10_000,
			threshold: 10_000
		});

		// Finish hand 1 -> before hand 2 deals, Alice is topped up automatically to 10,000 from wallet!
		await foldCurrentHand(server, tableId, sockets);
		await server.settle();

		expect(runner.table.handNo).toBe(2);
		expect(runner.table.hand!.startingStacks[0]).toBe(10_000);
		const walletAfter = await server.site.wallet.balance(alice.playerId);
		expect(walletAfter).toBeLessThan(walletBefore);

		// Verify ledger recorded a `rebuy` entry.
		const ledger = await server.site.wallet.entries(alice.playerId, 10);
		expect(ledger.some((e) => e.kind === 'rebuy' && e.tableId === tableId)).toBe(true);

		// Switch Alice to below_threshold (threshold: 8000, target: 10000): since stack after
		// hand 2 is > 8000, she should NOT auto-rebuy after hand 2.
		sA.send({
			type: 'set_auto_rebuy',
			table_id: tableId,
			mode: 'below_threshold',
			threshold: 8_000,
			target: 10_000
		});
		await server.settle();
		const walletBeforeHand2End = await server.site.wallet.balance(alice.playerId);
		await foldCurrentHand(server, tableId, sockets);
		await server.settle();
		expect(await server.site.wallet.balance(alice.playerId)).toBe(walletBeforeHand2End);

		// Partial wallet balance test: leave exactly 500 chips in Carol's wallet while she buys in
		// for 8,500 with full_stack target 10,000 -> tops up by 500 (to ~9,000) leaving wallet at 0!
		const carol = await createGuest(server);
		const t2Res = await carol.request('POST', '/api/tables', {
			seats: 2,
			bots: null,
			big_blind: 100,
			buy_in: 8_500
		});
		const { table_id: t2Id } = (await t2Res.json()) as p.NewTableResponse;
		const carolExtra = (await server.site.wallet.balance(carol.playerId)) - 500;
		if (carolExtra > 0) {
			await server.site.wallet.debit(carol.playerId, carolExtra, 'buy_in', null);
		}
		expect(await server.site.wallet.balance(carol.playerId)).toBe(500);
		const dave = await createGuest(server, 10_000);
		await dave.request('POST', `/api/tables/${t2Id}/seat`, { seat: 1, buy_in: 10_000 });
		await server.settle();
		const sC = await carol.socket();
		const sD = await dave.socket();
		sC.send({ type: 'join_table', table_id: t2Id });
		sD.send({ type: 'join_table', table_id: t2Id });
		await server.settle();
		sC.send({ type: 'set_auto_rebuy', table_id: t2Id, mode: 'full_stack', target: 10_000 });
		await server.settle();
		await foldCurrentHand(
			server,
			t2Id,
			new Map([
				[carol.playerId, sC],
				[dave.playerId, sD]
			])
		);
		await server.settle();
		expect(await server.site.wallet.balance(carol.playerId)).toBe(0);
		const t2Runner = server.tables.manager.get(t2Id)!;
		expect(t2Runner.table.hand!.startingStacks[0]).toBeGreaterThanOrEqual(8_950);
		expect(t2Runner.table.hand!.startingStacks[0]).toBeLessThanOrEqual(9_050);

		// Refused on practice table.
		const prac = await alice.request('POST', '/api/practice', {});
		const { table_id: pracId } = (await prac.json()) as p.PracticeResponse;
		sA.send({ type: 'join_table', table_id: pracId });
		await server.settle();
		sA.drain();
		sA.send({ type: 'set_auto_rebuy', table_id: pracId, mode: 'full_stack' });
		await server.settle();
		expect(sA.drain().some((m) => m.type === 'error' && m.code === 'bad_request')).toBe(true);
	});

	it('exposes 200 BB deep-stack cash tables, optional cash antes, and lobby filters', async () => {
		const server = await startServer({ seed: 19 });
		const alice = await createGuest(server, 50_000);

		// Standard 100 BB table (no ante)
		const stdRes = await alice.request('POST', '/api/tables', {
			seats: 6,
			bots: null,
			big_blind: 100,
			buy_in: 10_000
		});
		expect(stdRes.status).toBe(201);
		const std = (await stdRes.json()) as p.NewTableResponse;

		// 200 BB deep-stack table with cash ante 10
		const deepRes = await alice.request('POST', '/api/tables', {
			seats: 6,
			bots: 'heuristic',
			big_blind: 100,
			max_buy_in_bb: 200,
			ante: 10,
			buy_in: 20_000
		});
		expect(deepRes.status).toBe(201);
		const deep = (await deepRes.json()) as p.NewTableResponse;
		await server.settle();

		// Invalid public max_buy_in_bb (150) rejected
		const badDepth = await alice.request('POST', '/api/tables', {
			seats: 6,
			bots: null,
			big_blind: 100,
			max_buy_in_bb: 150
		});
		expect(badDepth.status).toBe(400);

		// Verify deep runner settings & dealt ante posts
		const deepRunner = server.tables.manager.get(deep.table_id)!;
		expect(deepRunner.table.config.minBuyIn).toBe(4_000);
		expect(deepRunner.table.config.maxBuyIn).toBe(20_000);
		expect(deepRunner.table.config.ante).toBe(10);
		expect(
			deepRunner.table.hand!.posts.some((post) => post.kind === 'ante' && post.amount === 10)
		).toBe(true);

		// Lobby filters: max_buy_in_bb=200, ante=true, ante=false
		const deepList = await alice.json<p.TableListResponse>('GET', '/api/tables?max_buy_in_bb=200');
		expect(deepList.tables.map((t) => t.table_id)).toEqual([deep.table_id]);
		expect(deepList.tables[0].ante).toBe(10);
		expect(deepList.tables[0].max_buy_in).toBe(20_000);

		const anteOnly = await alice.json<p.TableListResponse>('GET', '/api/tables?ante=true');
		expect(anteOnly.tables.map((t) => t.table_id)).toEqual([deep.table_id]);

		const noAnte = await alice.json<p.TableListResponse>('GET', '/api/tables?ante=false');
		expect(noAnte.tables.map((t) => t.table_id)).toEqual([std.table_id]);
		expect(noAnte.tables[0].ante).toBeUndefined();
	});

	it('enforces the 30-minute public cash rat-holing guard and never applies it to private tables (D-41)', async () => {
		const clock = new ManualClock(1_800_000_000);
		const server = await startServer({ seed: 23, runner: { clock } });
		const alice = await createGuest(server, 30_000);
		const bob = await createGuest(server, 30_000);

		// Public 50/100 cash table (4,000 - 10,000)
		const pubRes = await alice.request('POST', '/api/tables', {
			seats: 3,
			bots: null,
			big_blind: 100,
			buy_in: 10_000
		});
		const { table_id: pubId } = (await pubRes.json()) as p.NewTableResponse;
		await bob.request('POST', `/api/tables/${pubId}/seat`, { seat: 1, buy_in: 8_500 });
		await server.settle();

		const sA = await alice.socket();
		const sB = await bob.socket();
		sA.send({ type: 'join_table', table_id: pubId });
		sB.send({ type: 'join_table', table_id: pubId });
		await server.settle();

		// Bob leaves (and Alice stays so table stays open). Fold current hand so Bob exits.
		sB.send({ type: 'leave_table', table_id: pubId });
		await server.settle();
		const runner = server.tables.manager.get(pubId)!;
		if (runner.table.handInProgress) {
			await foldCurrentHand(
				server,
				pubId,
				new Map([
					[alice.playerId, sA],
					[bob.playerId, sB]
				])
			);
			await server.settle();
		}
		expect(runner.table.seatOf(bob.playerId)).toBeNull();
		const minNeeded = server.tables.minimumBuyInFor(bob.playerId, runner);
		expect(minNeeded).toBeGreaterThanOrEqual(8_400);

		// Trying to re-sit within 30 minutes with 4,000 is refused!
		const shortSeat = await bob.request('POST', `/api/tables/${pubId}/seat`, {
			seat: 1,
			buy_in: 4_000
		});
		expect(shortSeat.status).toBe(400);

		// WS `sit` with 4,000 is also refused, and view advertises `min_buy_in_for_you`.
		sB.send({ type: 'join_table', table_id: pubId });
		await server.settle();
		const viewForBob = latestView(sB, pubId);
		expect(viewForBob.you.min_buy_in_for_you).toBe(minNeeded);
		sB.drain();
		sB.send({ type: 'sit', table_id: pubId, seat: 1, buy_in: 4_000 });
		await server.settle();
		expect(sB.drain().some((m) => m.type === 'error' && m.code === 'bad_buy_in')).toBe(true);

		// Re-sitting with `minNeeded` succeeds!
		const okSeat = await bob.request('POST', `/api/tables/${pubId}/seat`, {
			seat: 1,
			buy_in: minNeeded
		});
		expect(okSeat.status).toBe(200);

		// Leave again, then advance clock 30 minutes -> guard expires, 4,000 buy-in succeeds!
		sB.send({ type: 'leave_table', table_id: pubId });
		await server.settle();
		if (runner.table.handInProgress) {
			await foldCurrentHand(server, pubId, new Map([[alice.playerId, sA]]));
			await server.settle();
		}
		clock.advance(30 * 60);
		const afterExpiry = await bob.request('POST', `/api/tables/${pubId}/seat`, {
			seat: 1,
			buy_in: 4_000
		});
		expect(afterExpiry.status).toBe(200);

		// Private table: NEVER applies rat-holing guard!
		const privRes = await alice.request('POST', '/api/tables', {
			seats: 3,
			bots: null,
			big_blind: 100,
			buy_in: 10_000,
			private: true
		});
		const { table_id: privId, invite } = (await privRes.json()) as p.NewTableResponse;
		await bob.request('POST', `/api/tables/${privId}/seat`, {
			seat: 1,
			buy_in: 8_500,
			invite
		});
		await server.settle();
		sA.send({ type: 'join_table', table_id: privId });
		sB.send({ type: 'join_table', table_id: privId });
		await server.settle();
		sB.send({ type: 'leave_table', table_id: privId });
		await server.settle();
		const privRunner = server.tables.manager.get(privId)!;
		if (privRunner.table.handInProgress) {
			await foldCurrentHand(server, privId, new Map([[alice.playerId, sA]]));
			await server.settle();
		}
		const privResit = await bob.request('POST', `/api/tables/${privId}/seat`, {
			seat: 1,
			buy_in: 4_000,
			invite
		});
		expect(privResit.status).toBe(200);
	});
});
