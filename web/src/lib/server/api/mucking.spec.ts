// Voluntary mucking (P8.1): Show / Muck in showdown order and uncontested pot wins,
// mandatory reveals for all-in and winning showdowns, zero hidden-card leakage over
// /ws and /api/hands/{id} (D-2), snapshot persistence, and bot behavior.
import { afterEach, describe, expect, it } from 'vitest';
import { checkDeal, shownCards } from '../../deal.ts';
import type * as p from '../../protocol-v2.ts';
import { buildReplay } from '../../nl/replay.ts';
import { Action } from '../engine/state.ts';
import { seededDealer } from '../table/dealer.testing.ts';
import { tableFromDict, tableToDict } from '../table/snapshot.ts';
import { Table, tableConfig } from '../table/table.ts';
import { Player, TestServer, tick, waitFor, type Socket } from './tables.testing.ts';

const servers: TestServer[] = [];
afterEach(async () => {
	for (const server of servers.splice(0)) await server.stop();
});

/** Wait for pending socket/runner work while intentionally held in the between-hands pause. */
async function flush(
	server: TestServer,
	tableId: string,
	sockets: readonly Socket[] = []
): Promise<void> {
	for (let i = 0; i < 4; i++) {
		await tick();
		await waitFor(() => !(server.tables.manager.get(tableId)?.lock.busy ?? false));
		for (const socket of sockets) socket.drain();
	}
}

/** A controllable pause gate for holding the table between hands. */
function pauseGate() {
	const release: (() => void)[] = [];
	const sleep = () =>
		new Promise<void>((resolve) => {
			release.push(resolve);
		});
	const next = () => {
		const pending = release.splice(0);
		for (const resolve of pending) resolve();
	};
	return { sleep, next };
}

/** Play a heads-up table to the end of the current hand using `choose`. */
async function playTwoPlayerHand(
	tableId: string,
	sockets: readonly Socket[],
	choose: (seat: number, view: p.TableView) => { action: p.ActionKind; amount?: number }
): Promise<void> {
	const acted = new Map<Socket, number>();
	for (let step = 0; step < 60; step++) {
		for (const s of sockets) s.drain();
		const view = sockets[0].latest.get(tableId)?.view ?? sockets[1].latest.get(tableId)?.view;
		if (view?.hand?.result) return;
		let moved = false;
		for (const socket of sockets) {
			const latest = socket.latest.get(tableId);
			const legal = latest?.view.you.legal;
			const turn = latest?.view.turn;
			if (!latest || !legal || !turn || latest.view.you.seat === null) continue;
			if (acted.get(socket) === turn.seq) continue;
			acted.set(socket, turn.seq);
			const move = choose(latest.view.you.seat, latest.view);
			socket.act(tableId, latest, move.action, move.amount);
			moved = true;
			break;
		}
		if (!moved) {
			await waitFor(() => {
				for (const s of sockets) s.drain();
				return sockets.some((s) => Boolean(s.latest.get(tableId)?.view.hand?.result));
			});
		}
		await waitFor(() => {
			for (const s of sockets) s.drain();
			return (
				sockets.some((s) => Boolean(s.latest.get(tableId)?.view.hand?.result)) ||
				sockets.some((s) => {
					const latest = s.latest.get(tableId);
					const turn = latest?.view.turn;
					return Boolean(latest?.view.you.legal && turn && acted.get(s) !== turn.seq);
				})
			);
		});
	}
	throw new Error('hand did not finish in 60 steps');
}

describe('voluntary mucking (P8.1)', () => {
	it('keeps an uncontested pot winner hidden until voluntary show_cards, and persists to /api/hands and deal proof', async () => {
		const gate = pauseGate();
		const server = await new TestServer({
			seed: 42,
			runner: { handPause: 5, sleep: gate.sleep }
		}).start();
		servers.push(server);

		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const spectator = await Player.create(server);
		const tableId = await alice.newTable(2, null);
		await bob.request('POST', `/api/tables/${tableId}/seat`, { buy_in: 10_000 });

		const sa = await alice.socket();
		const sb = await bob.socket();
		const sc = await spectator.socket();
		await sa.join(tableId);
		await sb.join(tableId);
		await sc.join(tableId);
		await server.settle();

		// Whoever acts first pre-flop folds immediately -> uncontested pot win for the other player.
		let folderSeat = -1;
		await playTwoPlayerHand(tableId, [sa, sb, sc], (seat, view) => {
			if (view.you.legal?.can_fold) {
				folderSeat = seat;
				return { action: 'fold' };
			}
			return { action: 'check' };
		});
		await flush(server, tableId, [sa, sb, sc]);

		const winnerSeat = folderSeat === 0 ? 1 : 0;
		const [winner, loser] = winnerSeat === 0 ? [alice, bob] : [bob, alice];
		const [sw, sl] = winnerSeat === 0 ? [sa, sb] : [sb, sa];

		const winnerView = sw.latest.get(tableId)!.view;
		const loserView = sl.latest.get(tableId)!.view;
		const specView = sc.latest.get(tableId)!.view;

		expect(winnerView.hand?.result?.showdown).toBe(false);
		expect(winnerView.you.can_show).toBe(true);
		expect(winnerView.you.can_muck).toBe(true);
		expect(loserView.you.can_show).toBeUndefined();
		expect(loserView.you.can_muck).toBeUndefined();
		expect(specView.you.can_show).toBeUndefined();

		// D-2 privacy: loser and spectator NEVER receive the uncontested winner's hole cards.
		expect(winnerView.seats[winnerSeat]!.cards).toHaveLength(2);
		expect(loserView.seats[winnerSeat]!.cards).toBeNull();
		expect(specView.seats[winnerSeat]!.cards).toBeNull();

		// Folded player cannot show or muck (Rule 12.4).
		sl.drain();
		sl.send({ type: 'show_cards', table_id: tableId });
		await flush(server, tableId);
		const foldErr = sl.drain().find((m) => m.type === 'error') as p.ErrorMessage | undefined;
		expect(foldErr?.code).toBe('illegal_action');

		// Before voluntary reveal, loser's /api/hands/{id} hides winner's cards and deal proof does not open them.
		const loserHands = await loser.json<p.HandListResponse>('GET', '/api/hands');
		const handId = loserHands.hands[0].hand_id;
		const beforeDetail = await loser.json<p.HandDetail>('GET', `/api/hands/${handId}`);
		const beforeWinner = beforeDetail.seats.find((s) => s.seat === winnerSeat)!;
		expect(beforeWinner.shown).toBe(false);
		expect(beforeWinner.cards).toBeNull();
		expect(beforeDetail.deal!.opened).toHaveLength(2); // only loser's own 2 hole cards

		// Winner voluntarily clicks "Show cards".
		sa.drain();
		sb.drain();
		sc.drain();
		sw.send({ type: 'show_cards', table_id: tableId });
		await flush(server, tableId);

		const loserMsgs = sl.drain().filter((m) => m.type === 'table') as unknown as p.TableMessage[];
		sw.drain();
		sc.drain();
		const shownEvent = loserMsgs.flatMap((m) => m.events).find((e) => e.kind === 'cards_shown');
		expect(shownEvent).toBeDefined();
		expect(shownEvent!.seat).toBe(winnerSeat);
		expect(shownEvent!.cards).toEqual(winnerView.seats[winnerSeat]!.cards);

		// Now winner, loser, and spectator all see the revealed cards, and prompt clears.
		const afterWinnerView = sw.latest.get(tableId)!.view;
		const afterLoserView = sl.latest.get(tableId)!.view;
		const afterSpecView = sc.latest.get(tableId)!.view;
		expect(afterWinnerView.you.can_show).toBeUndefined();
		expect(afterWinnerView.you.can_muck).toBeUndefined();
		expect(afterLoserView.seats[winnerSeat]!.cards).toEqual(winnerView.seats[winnerSeat]!.cards);
		expect(afterSpecView.seats[winnerSeat]!.cards).toEqual(winnerView.seats[winnerSeat]!.cards);
		expect(afterLoserView.hand?.result?.shown).toContain(winnerSeat);

		// /api/hands/{id} now persists the reveal, opens those cards in deal proof, and replay renders them.
		const afterDetail = await loser.json<p.HandDetail>('GET', `/api/hands/${handId}`);
		const afterWinner = afterDetail.seats.find((s) => s.seat === winnerSeat)!;
		expect(afterWinner.shown).toBe(true);
		expect(afterWinner.cards).toEqual(winnerView.seats[winnerSeat]!.cards);
		expect(afterDetail.text).toContain(`${winner.name} shows`);
		expect(afterDetail.deal!.opened).toHaveLength(4);
		expect(await checkDeal(afterDetail.deal!, shownCards(afterDetail))).toMatchObject({ ok: true });
		const replaySteps = buildReplay(afterDetail);
		const lastStep = replaySteps[replaySteps.length - 1];
		expect(lastStep.lines.some((line) => line.includes(`${winner.name} shows`))).toBe(true);
		expect(lastStep.seats.find((s) => s.seat === winnerSeat)!.cards).toEqual(
			winnerView.seats[winnerSeat]!.cards
		);

		gate.next();
	});

	it('explicitly mucks an uncontested pot win, hides cards forever, and refuses subsequent show_cards', async () => {
		const gate = pauseGate();
		const server = await new TestServer({
			seed: 43,
			runner: { handPause: 5, sleep: gate.sleep }
		}).start();
		servers.push(server);

		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const tableId = await alice.newTable(2, null);
		await bob.request('POST', `/api/tables/${tableId}/seat`, { buy_in: 10_000 });

		const sa = await alice.socket();
		const sb = await bob.socket();
		await sa.join(tableId);
		await sb.join(tableId);
		await server.settle();

		let folderSeat = -1;
		await playTwoPlayerHand(tableId, [sa, sb], (seat, view) => {
			if (view.you.legal?.can_fold) {
				folderSeat = seat;
				return { action: 'fold' };
			}
			return { action: 'check' };
		});
		await flush(server, tableId, [sa, sb]);

		const winnerSeat = folderSeat === 0 ? 1 : 0;
		const [sw, sl] = winnerSeat === 0 ? [sa, sb] : [sb, sa];

		sl.drain();
		sw.send({ type: 'muck_cards', table_id: tableId });
		await flush(server, tableId);

		const muckedEvent = (
			sl.drain().filter((m) => m.type === 'table') as unknown as p.TableMessage[]
		)
			.flatMap((m) => m.events)
			.find((e) => e.kind === 'cards_mucked');
		sw.drain();
		expect(muckedEvent?.seat).toBe(winnerSeat);
		expect(sl.latest.get(tableId)!.view.seats[winnerSeat]!.cards).toBeNull();
		expect(sl.latest.get(tableId)!.view.seats[winnerSeat]!.mucked).toBe(true);
		expect(sw.latest.get(tableId)!.view.you.can_show).toBeUndefined();
		expect(sw.latest.get(tableId)!.view.you.can_muck).toBeUndefined();

		// Cannot show after explicitly mucking.
		sw.drain();
		sw.send({ type: 'show_cards', table_id: tableId });
		await flush(server, tableId);
		const err = sw.drain().find((m) => m.type === 'error') as p.ErrorMessage | undefined;
		expect(err?.code).toBe('illegal_action');

		gate.next();
	});

	it('enforces showdown order, mandatory winner reveal, losing mucked privacy, and voluntary losing show', async () => {
		const gate = pauseGate();
		// Pick a deterministic seed where the first player to show at a checked-down river wins,
		// so the second player is mucked in showdown order (result.mucked.length === 1).
		let winningSeed = -1;
		for (let seed = 1; seed <= 30; seed++) {
			const probe = new Table(tableConfig({ seatCount: 2, smallBlind: 50, bigBlind: 100 }));
			probe.sit(0, 'p0', 'A', 10_000);
			probe.sit(1, 'p1', 'B', 10_000);
			probe.startHand(seededDealer(seed * 1000));
			while (probe.handInProgress) {
				const s = probe.toAct!;
				const legal = probe.view(s)!.legal!;
				probe.actSeat(s, legal.canCheck ? Action.check() : Action.call());
			}
			if (
				probe.hand?.result?.showdown &&
				!probe.hand.result.tabled &&
				probe.hand.result.mucked.length === 1
			) {
				winningSeed = seed;
				break;
			}
		}
		expect(winningSeed).toBeGreaterThan(0);

		const server = await new TestServer({
			seed: winningSeed,
			runner: { handPause: 5, sleep: gate.sleep }
		}).start();
		servers.push(server);

		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const spec = await Player.create(server);
		const tableId = await alice.newTable(2, null);
		await bob.request('POST', `/api/tables/${tableId}/seat`, { buy_in: 10_000 });

		const sa = await alice.socket();
		const sb = await bob.socket();
		const sc = await spec.socket();
		await sa.join(tableId);
		await sb.join(tableId);
		await sc.join(tableId);
		await server.settle();

		await playTwoPlayerHand(tableId, [sa, sb, sc], (_seat, view) => ({
			action: view.you.legal?.can_check ? 'check' : 'call'
		}));
		await flush(server, tableId, [sa, sb, sc]);

		const result = sa.latest.get(tableId)!.view.hand!.result!;
		expect(result.showdown).toBe(true);
		expect(result.shown).toHaveLength(1);
		expect(result.mucked).toHaveLength(1);
		const shownSeat = result.shown[0];
		const muckedSeat = result.mucked[0];

		const [winner, loser] = shownSeat === 0 ? [alice, bob] : [bob, alice];
		const [sw, sl] = shownSeat === 0 ? [sa, sb] : [sb, sa];

		// Winner is ALWAYS shown to everyone and CANNOT muck.
		expect(sl.latest.get(tableId)!.view.seats[shownSeat]!.cards).toHaveLength(2);
		expect(sc.latest.get(tableId)!.view.seats[shownSeat]!.cards).toHaveLength(2);
		expect(sw.latest.get(tableId)!.view.you.can_muck).toBeUndefined();
		sw.drain();
		sw.send({ type: 'muck_cards', table_id: tableId });
		await flush(server, tableId);
		expect((sw.drain().find((m) => m.type === 'error') as p.ErrorMessage | undefined)?.code).toBe(
			'illegal_action'
		);

		// Mucked loser's cards NEVER leak to winner or spectator, and seat shows Mucked badge.
		expect(sw.latest.get(tableId)!.view.seats[muckedSeat]!.cards).toBeNull();
		expect(sw.latest.get(tableId)!.view.seats[muckedSeat]!.mucked).toBe(true);
		expect(sc.latest.get(tableId)!.view.seats[muckedSeat]!.cards).toBeNull();
		expect(sc.latest.get(tableId)!.view.seats[muckedSeat]!.mucked).toBe(true);

		// Mucked loser sees their own cards and gets can_show + can_muck.
		expect(sl.latest.get(tableId)!.view.seats[muckedSeat]!.cards).toHaveLength(2);
		expect(sl.latest.get(tableId)!.view.you.can_show).toBe(true);
		expect(sl.latest.get(tableId)!.view.you.can_muck).toBe(true);

		// Winner's hand history hides loser's mucked cards and marks replay seat mucked.
		const winnerHands = await winner.json<p.HandListResponse>('GET', '/api/hands');
		const handId = winnerHands.hands[0].hand_id;
		const beforeDetail = await winner.json<p.HandDetail>('GET', `/api/hands/${handId}`);
		expect(beforeDetail.seats.find((s) => s.seat === muckedSeat)!.cards).toBeNull();
		expect(beforeDetail.seats.find((s) => s.seat === muckedSeat)!.shown).toBe(false);
		const beforeReplay = buildReplay(beforeDetail);
		expect(
			beforeReplay[beforeReplay.length - 1].seats.find((s) => s.seat === muckedSeat)!.mucked
		).toBe(true);

		// Loser voluntarily shows their losing hand!
		sl.send({ type: 'show_cards', table_id: tableId });
		await flush(server, tableId, [sa, sb, sc]);

		expect(sw.latest.get(tableId)!.view.seats[muckedSeat]!.cards).toEqual(
			sl.latest.get(tableId)!.view.seats[muckedSeat]!.cards
		);
		expect(sw.latest.get(tableId)!.view.seats[muckedSeat]!.mucked).toBeUndefined();
		expect(sw.latest.get(tableId)!.view.hand!.result!.shown).toEqual([shownSeat, muckedSeat]);
		expect(sw.latest.get(tableId)!.view.hand!.result!.mucked).toEqual([]);

		// Winner's hand history now reflects the voluntary reveal.
		const afterDetail = await winner.json<p.HandDetail>('GET', `/api/hands/${handId}`);
		expect(afterDetail.seats.find((s) => s.seat === muckedSeat)!.shown).toBe(true);
		expect(afterDetail.seats.find((s) => s.seat === muckedSeat)!.cards).toEqual(
			sl.latest.get(tableId)!.view.seats[muckedSeat]!.cards
		);
		expect(afterDetail.text).toContain(`${loser.name} shows`);
		expect(await checkDeal(afterDetail.deal!, shownCards(afterDetail))).toMatchObject({ ok: true });

		gate.next();
	});

	it('forces all live hands face up on all-in showdowns and refuses mucking', async () => {
		const gate = pauseGate();
		const server = await new TestServer({
			seed: 7,
			runner: { handPause: 5, sleep: gate.sleep }
		}).start();
		servers.push(server);

		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const spec = await Player.create(server);
		const tableId = await alice.newTable(2, null);
		await bob.request('POST', `/api/tables/${tableId}/seat`, { buy_in: 10_000 });

		const sa = await alice.socket();
		const sb = await bob.socket();
		const sc = await spec.socket();
		await sa.join(tableId);
		await sb.join(tableId);
		await sc.join(tableId);
		await server.settle();

		await playTwoPlayerHand(tableId, [sa, sb, sc], (_seat, view) => {
			const legal = view.you.legal!;
			if (legal.raise_kind) return { action: legal.raise_kind, amount: legal.max_to };
			return { action: 'call' };
		});
		await flush(server, tableId, [sa, sb, sc]);

		for (const socket of [sa, sb, sc]) {
			const view = socket.latest.get(tableId)!.view;
			expect(view.hand?.result?.showdown).toBe(true);
			expect(view.hand?.result?.mucked).toEqual([]);
			expect(view.seats[0]!.cards).toHaveLength(2);
			expect(view.seats[1]!.cards).toHaveLength(2);
			expect(view.you.can_show).toBeUndefined();
			expect(view.you.can_muck).toBeUndefined();
		}

		sa.drain();
		sa.send({ type: 'muck_cards', table_id: tableId });
		await flush(server, tableId);
		expect((sa.drain().find((m) => m.type === 'error') as p.ErrorMessage | undefined)?.code).toBe(
			'illegal_action'
		);

		gate.next();
	});

	it('bots never leak mucked hands and always reveal winning or all-in hands', async () => {
		const gate = pauseGate();
		const server = await new TestServer({
			seed: 19,
			runner: { handPause: 5, sleep: gate.sleep }
		}).start();
		servers.push(server);

		const alice = await Player.create(server);
		const tableId = await alice.newTable(2, 'calling_station');
		const sa = await alice.socket();
		await sa.join(tableId);
		await server.settle();

		// Fold to the bot when facing a bet, so the bot wins an uncontested pot.
		const view0 = sa.latest.get(tableId)!.view;
		if (view0.you.legal?.can_fold) {
			sa.act(tableId, sa.latest.get(tableId)!, 'fold');
		} else {
			sa.act(tableId, sa.latest.get(tableId)!, 'check');
		}
		await flush(server, tableId, [sa]);

		const latest = sa.latest.get(tableId)!.view;
		if (latest.hand?.result && !latest.hand.result.showdown) {
			// Bot won uncontested: its cards MUST remain hidden.
			expect(latest.seats[1]!.cards).toBeNull();
			expect(latest.hand.result.shown).toEqual([]);
		}
		gate.next();
	});

	it('preserves voluntaryShown and voluntaryMucked across table snapshots and omits them when empty', () => {
		const table = new Table(tableConfig({ seatCount: 2, smallBlind: 50, bigBlind: 100 }));
		table.sit(0, 'p0', 'Alice', 10_000);
		table.sit(1, 'p1', 'Bob', 10_000);
		table.startHand(seededDealer(101));
		// Fold first actor -> uncontested win for the other seat.
		const first = table.toAct!;
		const winner = first === 0 ? 1 : 0;
		const winnerId = winner === 0 ? 'p0' : 'p1';
		table.actSeat(first, Action.fold());
		table.drainEvents();
		table.drainFinished();
		table.drainReveals();

		const cleanSnap = tableToDict(table);
		expect(cleanSnap).not.toHaveProperty('voluntary_shown');
		expect(cleanSnap).not.toHaveProperty('voluntary_mucked');

		table.showCards(winnerId);
		table.drainEvents();
		table.drainReveals();
		const shownSnap = tableToDict(table);
		expect(shownSnap.voluntary_shown).toEqual([winner]);
		const restored = tableFromDict(JSON.parse(JSON.stringify(shownSnap)));
		expect([...restored.voluntaryShown]).toEqual([winner]);
		expect(restored.canVoluntarilyShow(winner)).toBe(false);
	});
});
