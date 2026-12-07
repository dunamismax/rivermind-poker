import { afterEach, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { checkDeal } from '../../deal.ts';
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

describe('P14.1 private home-game setup, host controls, Run It Twice & Rabbit Hunting', () => {
	const servers: TestServer[] = [];
	const startServer = async (options?: ConstructorParameters<typeof TestServer>[0]) => {
		const server = new TestServer(options);
		servers.push(server);
		return server.start();
	};
	afterEach(async () => {
		while (servers.length) await servers.pop()!.stop();
	});

	it('creates custom private tables with profanity filter, custom clocks/blinds/antes, per-seat bot mix, and rejects house rules on public tables', async () => {
		const server = await startServer({ seed: 31 });
		const host = await createGuest(server, 50_000);

		// Reject house rules & private-only options on public tables (D-41).
		for (const badBody of [
			{ seats: 6, bots: null, big_blind: 100, private: false, allow_run_it_twice: true },
			{ seats: 6, bots: null, big_blind: 100, private: false, allow_rabbit_hunt: true },
			{ seats: 6, bots: null, big_blind: 100, private: false, name: 'Public Named' },
			{ seats: 6, bots: null, big_blind: 100, private: false, action_seconds: 45 },
			{ seats: 6, bots: null, big_blind: 100, private: false, time_bank_seconds: 60 },
			{ seats: 6, bots: null, big_blind: 100, private: false, seat_bots: [null, 'easy'] }
		]) {
			const res = await host.request('POST', '/api/tables', badBody);
			expect(res.status).toBe(400);
		}

		// Profanity-filtered custom name rejected.
		const badName = await host.request('POST', '/api/tables', {
			seats: 6,
			bots: null,
			big_blind: 100,
			private: true,
			name: 'Fuck Night Poker'
		});
		expect(badName.status).toBe(400);

		// Valid custom private home game.
		const okRes = await host.request('POST', '/api/tables', {
			seats: 6,
			bots: null,
			big_blind: 25,
			small_blind: 10,
			ante: 5,
			max_buy_in_bb: 160,
			buy_in: 4_000,
			action_seconds: 45,
			time_bank_seconds: 60,
			private: true,
			name: 'Friday Night Poker',
			seat_bots: [null, 'easy', 'calling_station', null, 'random', null],
			allow_run_it_twice: true,
			allow_rabbit_hunt: true
		});
		expect(okRes.status).toBe(201);
		const { table_id: tableId, invite } = (await okRes.json()) as p.NewTableResponse;
		expect(invite).toBeTruthy();
		await server.settle();

		const runner = server.tables.manager.get(tableId)!;
		expect(runner.name).toBe('Friday Night Poker');
		expect(runner.hostId).toBe(host.playerId);
		expect(runner.table.config.smallBlind).toBe(10);
		expect(runner.table.config.bigBlind).toBe(25);
		expect(runner.table.config.ante).toBe(5);
		expect(runner.table.config.maxBuyIn).toBe(4_000);
		expect(runner.table.config.actionSeconds).toBe(45);
		expect(runner.table.config.timeBankSeconds).toBe(60);
		expect(runner.table.allowRunItTwice).toBe(true);
		expect(runner.table.allowRabbitHunt).toBe(true);
		expect(runner.table.seats[0]?.playerId).toBe(host.playerId);
		expect(runner.table.seats[1]?.bot).toBe('heuristic');
		expect(runner.table.seats[2]?.bot).toBe('calling_station');
		expect(runner.table.seats[3]).toBeNull();
		expect(runner.table.seats[4]?.bot).toBe('random');
		expect(runner.table.seats[5]).toBeNull();

		const sHost = await host.socket();
		sHost.send({ type: 'join_table', table_id: tableId });
		await server.settle();
		const view = latestView(sHost, tableId);
		expect(view.you.host).toBe(true);
		expect(view.seats[0]?.host).toBe(true);
		expect(view.settings.allow_run_it_twice).toBe(true);
		expect(view.settings.allow_rabbit_hunt).toBe(true);

		// Snapshot round-trip preserves house rules.
		const restored = tableFromDict(tableToDict(runner.table));
		expect(restored.allowRunItTwice).toBe(true);
		expect(restored.allowRabbitHunt).toBe(true);
	});

	it('supports live host pause/resume, add/swap/remove bots, kick with safe chip refund, and automatic host transfer', async () => {
		const server = await startServer({ seed: 37 });
		const host = await createGuest(server, 30_000);
		const guest = await createGuest(server, 30_000);

		const created = await host.request('POST', '/api/tables', {
			seats: 4,
			bots: null,
			big_blind: 100,
			buy_in: 10_000,
			private: true,
			name: 'Home Game'
		});
		const { table_id: tableId, invite } = (await created.json()) as p.NewTableResponse;
		const sHost = await host.socket();
		const sGuest = await guest.socket();
		sHost.send({ type: 'join_table', table_id: tableId });
		await server.settle();

		const runner = server.tables.manager.get(tableId)!;

		// Pause dealing before second player arrives.
		sHost.send({ type: 'host_pause', table_id: tableId, paused: true });
		await server.settle();
		expect(runner.hostPaused).toBe(true);
		expect(latestView(sHost, tableId).paused).toBe(true);

		// Seat guest while paused -> NO hand should deal!
		await guest.request('POST', `/api/tables/${tableId}/seat`, {
			seat: 1,
			buy_in: 10_000,
			invite
		});
		sGuest.send({ type: 'join_table', table_id: tableId });
		await server.settle();
		expect(runner.table.handNo).toBe(0);

		// Non-host cannot pause/resume or manage bots.
		const nonHostPause = await guest.request('POST', `/api/tables/${tableId}/host/pause`, {
			paused: false
		});
		expect(nonHostPause.status).toBe(403);

		// Host adds a bot in seat 2, swaps it to calling_station, then removes it.
		sHost.send({ type: 'host_bot', table_id: tableId, seat: 2, bot: 'easy' });
		await server.settle();
		expect(runner.table.seats[2]?.bot).toBe('heuristic');

		const swapRes = await host.request('POST', `/api/tables/${tableId}/host/bot`, {
			seat: 2,
			bot: 'calling_station'
		});
		expect(swapRes.status).toBe(204);
		expect(runner.table.seats[2]?.bot).toBe('calling_station');

		sHost.send({ type: 'host_bot', table_id: tableId, seat: 2, bot: null });
		await server.settle();
		expect(runner.table.seats[2]).toBeNull();

		// Host resumes dealing -> hand 1 starts immediately!
		sHost.send({ type: 'host_pause', table_id: tableId, paused: false });
		await server.settle();
		expect(runner.hostPaused).toBe(false);
		expect(runner.table.handNo).toBe(1);

		// Host kicks guest mid-hand -> guest is marked leaving, unfollowed, hand settles and chips return!
		const guestWalletBefore = await server.site.wallet.balance(guest.playerId);
		sGuest.drain();
		sHost.send({ type: 'host_kick', table_id: tableId, seat: 1 });
		await server.settle();
		if (runner.table.handInProgress && runner.table.toAct === 0) {
			sHost.send({
				type: 'act',
				table_id: tableId,
				seq: runner.table.seq,
				action: runner.table.view(0)!.legal!.canCheck ? 'check' : 'fold'
			});
			await server.settle();
		}
		expect(runner.table.seatOf(guest.playerId)).toBeNull();
		const guestMsgs = sGuest.drain();
		expect(guestMsgs.some((m) => m.type === 'left_table' && m.table_id === tableId)).toBe(true);
		const guestWalletAfter = await server.site.wallet.balance(guest.playerId);
		expect(guestWalletAfter).toBeGreaterThan(guestWalletBefore);

		// Guest re-sits, then host leaves -> host automatically transfers to guest!
		await guest.request('POST', `/api/tables/${tableId}/seat`, {
			seat: 1,
			buy_in: 10_000,
			invite
		});
		sGuest.send({ type: 'join_table', table_id: tableId });
		await server.settle();

		sHost.send({ type: 'leave_table', table_id: tableId });
		await server.settle();
		if (runner.table.handInProgress && runner.table.toAct === 1) {
			sGuest.send({
				type: 'act',
				table_id: tableId,
				seq: runner.table.seq,
				action: runner.table.view(1)!.legal!.canCheck ? 'check' : 'fold'
			});
			await server.settle();
		}
		expect(runner.hostId).toBe(guest.playerId);
		expect(latestView(sGuest, tableId).you.host).toBe(true);

		// New host can now pause the table!
		sGuest.send({ type: 'host_pause', table_id: tableId, paused: true });
		await server.settle();
		expect(runner.hostPaused).toBe(true);
	});

	it('runs opt-in Run It Twice on unanimous all-in consent, declines on vote no or timeout, preserves deal proof, and excludes from leaderboards', async () => {
		const clock = new ManualClock(1_800_000_000);
		const server = await startServer({ seed: 41, runner: { clock } });
		const alice = await createGuest(server, 50_000);
		const bob = await createGuest(server, 50_000);

		const created = await alice.request('POST', '/api/tables', {
			seats: 2,
			bots: null,
			big_blind: 100,
			buy_in: 10_000,
			private: true,
			allow_run_it_twice: true
		});
		const { table_id: tableId, invite } = (await created.json()) as p.NewTableResponse;
		await bob.request('POST', `/api/tables/${tableId}/seat`, {
			seat: 1,
			buy_in: 10_000,
			invite
		});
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
		// Pause between hands so we can inspect the finished hand cleanly before hand 2 deals!
		sA.send({ type: 'host_pause', table_id: tableId, paused: true });
		await server.settle();

		// Both players go all-in preflop -> RIT vote prompt begins!
		const firstSeat = runner.table.toAct!;
		const firstSock = sockets.get(runner.table.seats[firstSeat]!.playerId)!;
		const legalFirst = runner.table.view(firstSeat)!.legal!;
		firstSock.send({
			type: 'act',
			table_id: tableId,
			seq: runner.table.seq,
			action: legalFirst.raiseKind!,
			amount: legalFirst.maxTo
		});
		await server.settle();

		const secondSeat = runner.table.toAct!;
		const secondSock = sockets.get(runner.table.seats[secondSeat]!.playerId)!;
		secondSock.send({
			type: 'act',
			table_id: tableId,
			seq: runner.table.seq,
			action: 'call'
		});
		await server.settle();

		expect(runner.table.runItTwiceVote).not.toBeNull();
		const viewA = latestView(sA, tableId);
		expect(viewA.hand!.run_it_twice_vote).toMatchObject({
			seats: [0, 1],
			accepted: [],
			can_vote: true
		});
		// Opponent hole cards stay hidden while vote is pending (D-2).
		expect(viewA.seats[1]?.cards).toBeNull();

		// Both vote accept: true -> deals two independent boards!
		sA.send({ type: 'run_it_twice_vote', table_id: tableId, accept: true });
		await server.settle();
		expect(runner.table.runItTwiceVote).not.toBeNull(); // still waiting for Bob
		sB.send({ type: 'run_it_twice_vote', table_id: tableId, accept: true });
		await server.settle();

		expect(runner.table.runItTwiceVote).toBeNull();
		const finishedView = latestView(sA, tableId);
		expect(finishedView.hand!.board).toHaveLength(5);
		expect(finishedView.hand!.second_board).toHaveLength(5);
		expect(finishedView.hand!.result!.runs).toHaveLength(2);
		expect((finishedView.seats[0]?.stack ?? 0) + (finishedView.seats[1]?.stack ?? 0)).toBe(20_000);

		// Hand detail includes second_board, runs, and a valid D-8 deal proof covering both boards.
		const handsList = await alice.json<p.HandListResponse>('GET', '/api/hands');
		const handId = handsList.hands[0].hand_id;
		const detail = await alice.json<p.HandDetail>('GET', `/api/hands/${handId}`);
		expect(detail.second_board).toHaveLength(5);
		expect(detail.runs).toHaveLength(2);
		expect(detail.deal).toBeTruthy();
		expect((await checkDeal(detail.deal!, [])).ok).toBe(true);
		// Proof must open 4 hole cards + 10 distinct preflop RIT board cards = 14 places!
		expect(detail.deal!.opened.length).toBe(14);

		// D-41: Run It Twice / private house-rule hands NEVER count on public leaderboards!
		const totals = await server.site.hands.totals(null);
		expect(totals).toEqual([]);

		// Test timeout decline on next all-in hand.
		if (runner.table.seats[0]!.stack === 0) {
			sA.send({ type: 'rebuy', table_id: tableId, amount: 10_000 });
		}
		if (runner.table.seats[1]!.stack === 0) {
			sB.send({ type: 'rebuy', table_id: tableId, amount: 10_000 });
		}
		await server.settle();
		sA.send({ type: 'host_pause', table_id: tableId, paused: false });
		await server.settle();
		sA.send({ type: 'host_pause', table_id: tableId, paused: true });
		await server.settle();

		const f2 = runner.table.toAct!;
		const l2 = runner.table.view(f2)!.legal!;
		sockets.get(runner.table.seats[f2]!.playerId)!.send({
			type: 'act',
			table_id: tableId,
			seq: runner.table.seq,
			action: l2.raiseKind!,
			amount: l2.maxTo
		});
		await server.settle();
		const s2 = runner.table.toAct!;
		sockets.get(runner.table.seats[s2]!.playerId)!.send({
			type: 'act',
			table_id: tableId,
			seq: runner.table.seq,
			action: 'call'
		});
		await server.settle();
		expect(runner.table.runItTwiceVote).not.toBeNull();

		// Advance clock past 8s deadline -> resolves as single board!
		clock.advance(10);
		await server.settle();
		expect(runner.table.runItTwiceVote).toBeNull();
		const timedOutView = latestView(sA, tableId);
		expect(timedOutView.hand!.second_board).toBeUndefined();
		expect(timedOutView.hand!.result!.runs).toBeUndefined();

		// Explicit decline (`accept: false`) immediately resolves as single board without waiting!
		if (runner.table.seats[0]!.stack === 0) {
			sA.send({ type: 'rebuy', table_id: tableId, amount: 10_000 });
		}
		if (runner.table.seats[1]!.stack === 0) {
			sB.send({ type: 'rebuy', table_id: tableId, amount: 10_000 });
		}
		await server.settle();
		sA.send({ type: 'host_pause', table_id: tableId, paused: false });
		await server.settle();
		sA.send({ type: 'host_pause', table_id: tableId, paused: true });
		await server.settle();

		const f3 = runner.table.toAct!;
		const l3 = runner.table.view(f3)!.legal!;
		sockets.get(runner.table.seats[f3]!.playerId)!.send({
			type: 'act',
			table_id: tableId,
			seq: runner.table.seq,
			action: l3.raiseKind!,
			amount: l3.maxTo
		});
		await server.settle();
		const s3 = runner.table.toAct!;
		sockets.get(runner.table.seats[s3]!.playerId)!.send({
			type: 'act',
			table_id: tableId,
			seq: runner.table.seq,
			action: 'call'
		});
		await server.settle();
		expect(runner.table.runItTwiceVote).not.toBeNull();
		sB.send({ type: 'run_it_twice_vote', table_id: tableId, accept: false });
		await server.settle();
		expect(runner.table.runItTwiceVote).toBeNull();
		const declinedView = latestView(sA, tableId);
		expect(declinedView.hand!.second_board).toBeUndefined();
		expect(declinedView.hand!.result!.runs).toBeUndefined();
	});

	it('supports opt-in Rabbit Hunting after uncontested pre-river fold without mutating pot or leaking folded cards', async () => {
		const server = await startServer({ seed: 47 });
		const alice = await createGuest(server, 20_000);
		const bob = await createGuest(server, 20_000);

		const created = await alice.request('POST', '/api/tables', {
			seats: 2,
			bots: null,
			big_blind: 100,
			buy_in: 10_000,
			private: true,
			allow_rabbit_hunt: true
		});
		const { table_id: tableId, invite } = (await created.json()) as p.NewTableResponse;
		await bob.request('POST', `/api/tables/${tableId}/seat`, {
			seat: 1,
			buy_in: 10_000,
			invite
		});
		await server.settle();

		const sA = await alice.socket();
		const sB = await bob.socket();
		sA.send({ type: 'join_table', table_id: tableId });
		sB.send({ type: 'join_table', table_id: tableId });
		sA.send({ type: 'host_pause', table_id: tableId, paused: true });
		await server.settle();

		const runner = server.tables.manager.get(tableId)!;
		const actor = runner.table.toAct!;
		const actorSock = actor === 0 ? sA : sB;
		actorSock.send({
			type: 'act',
			table_id: tableId,
			seq: runner.table.seq,
			action: 'fold'
		});
		await server.settle();

		const stacksBefore = [runner.table.seats[0]!.stack, runner.table.seats[1]!.stack];
		const viewBefore = latestView(sA, tableId);
		expect(viewBefore.you.can_rabbit_hunt).toBe(true);
		expect(viewBefore.hand!.board).toHaveLength(0);

		sA.send({ type: 'rabbit_hunt', table_id: tableId });
		await server.settle();

		const viewAfter = latestView(sA, tableId);
		expect(viewAfter.hand!.rabbit_hunt).toBeTruthy();
		expect(viewAfter.hand!.rabbit_hunt!.street).toBe('flop');
		expect(viewAfter.hand!.rabbit_hunt!.cards).toHaveLength(3);
		expect(viewAfter.you.can_rabbit_hunt).toBeUndefined();
		// Stacks and pot completely untouched.
		expect([runner.table.seats[0]!.stack, runner.table.seats[1]!.stack]).toEqual(stacksBefore);

		// Second rabbit_hunt refused.
		sA.drain();
		sA.send({ type: 'rabbit_hunt', table_id: tableId });
		await server.settle();
		expect(sA.drain().some((m) => m.type === 'error' && m.code === 'illegal_action')).toBe(true);

		// Deal proof verifies & opens viewer's 2 cards + 3 rabbit-hunted flop cards (5 total, NEVER folded hole cards!).
		const handsList = await alice.json<p.HandListResponse>('GET', '/api/hands');
		const detail = await alice.json<p.HandDetail>(
			'GET',
			`/api/hands/${handsList.hands[0].hand_id}`
		);
		expect(detail.deal).toBeTruthy();
		expect((await checkDeal(detail.deal!, [])).ok).toBe(true);
		expect(detail.deal!.opened.length).toBe(5);
	});
});
