// Multi-format practice, 10 strategy drill packs, multi-seat replay setup,
// and spaced-repetition drill mastery tracking (P15.3).
import { afterEach, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { isOver } from '../engine/state.ts';
import { seededDealer } from '../table/dealer.testing.ts';
import {
	ALL_DRILL_IDS,
	buildMultiDrillSetup,
	buildMultiReplaySetup,
	DRILL_CATALOG,
	materializeMultiSetupHand,
	type DrillProgressResponse
} from './drills.ts';
import { Player, TestServer, type TableMessage } from './tables.testing.ts';

const servers: TestServer[] = [];
afterEach(async () => {
	while (servers.length) await servers.pop()!.stop();
});

async function serve(now?: () => number): Promise<TestServer> {
	const server = await new TestServer({ seed: 31, now }).start();
	servers.push(server);
	return server;
}

describe('All 10 strategy drill packs (P15.3)', () => {
	it('materializes playable, seat-0 decision hands across all 10 drills and supported seat counts', () => {
		expect(ALL_DRILL_IDS).toHaveLength(10);
		expect(DRILL_CATALOG).toHaveLength(10);
		for (const pack of DRILL_CATALOG) {
			for (const seats of pack.supported_seats) {
				for (let seed = 1; seed <= 5; seed++) {
					const spec = buildMultiDrillSetup(pack.id, seededDealer(seed), { seats });
					const state = materializeMultiSetupHand(spec);
					expect(state.toAct).toBe(0);
					expect(isOver(state)).toBe(false);
					expect(spec.startingStacks).toHaveLength(seats);
					expect(spec.setup.kind).toBe('drill');
					expect((spec.setup as { drill?: string }).drill).toBe(pack.id);
					if (pack.id === 'cbet_ip' || pack.id === 'facing_cbet') {
						expect(state.board).toHaveLength(3);
					} else if (pack.id === 'turn_barrel') {
						expect(state.board).toHaveLength(4);
					} else if (pack.id === 'river_bluff_catch') {
						expect(state.board).toHaveLength(5);
					} else if (pack.id === 'icm_short_stack') {
						expect(state.config.ante).toBeGreaterThan(0);
					}
				}
			}
		}
	});
});

describe('Multi-format practice, multi-seat replay setup & drill progress API (P15.3)', () => {
	it('launches 2, 6, and 9-seat practice tables with selectable 20/40/100/200 BB stacks without touching wallet', async () => {
		const server = await serve();
		const guest = await Player.create(server);
		const before = (await guest.json<p.WalletResponse>('GET', '/api/wallet')).balance;

		// Default remains 2 seats / 100 BB
		const hu = await guest.json<p.PracticeResponse>('POST', '/api/practice', {});
		expect(hu.created).toBe(true);
		expect(hu.stack).toBe(10_000);
		expect(server.runner(hu.table_id).table.config.seatCount).toBe(2);

		// Switch to 6-seat, 200 BB
		const six = await guest.json<p.PracticeResponse>('POST', '/api/practice', {
			seats: 6,
			stack_bb: 200,
			bot: 'heuristic'
		});
		expect(six.created).toBe(true);
		expect(six.table_id).not.toBe(hu.table_id);
		expect(six.stack).toBe(20_000);
		const sixRunner = server.runner(six.table_id);
		expect(sixRunner.table.config.seatCount).toBe(6);
		expect(sixRunner.table.players()).toHaveLength(6);

		// Switch to 9-seat, 20 BB
		const nine = await guest.json<p.PracticeResponse>('POST', '/api/practice', {
			seats: 9,
			stack_bb: 20,
			bot: 'heuristic'
		});
		expect(nine.created).toBe(true);
		expect(nine.stack).toBe(2_000);
		expect(server.runner(nine.table_id).table.config.seatCount).toBe(9);
		expect(server.runner(nine.table_id).table.players()).toHaveLength(9);

		// Invalid seats / stack_bb are refused with 400
		expect((await guest.request('POST', '/api/practice', { seats: 4 })).status).toBe(400);
		expect((await guest.request('POST', '/api/practice', { stack_bb: 75 })).status).toBe(400);

		// Wallet untouched
		const after = (await guest.json<p.WalletResponse>('GET', '/api/wallet')).balance;
		expect(after).toBe(before);
	});

	it('replays a decision from a 6-seat finished hand preserving viewer cards/board and dealing fresh opponent cards', async () => {
		const server = await serve();
		const guest = await Player.create(server);
		const six = await guest.json<p.PracticeResponse>('POST', '/api/practice', {
			seats: 6,
			stack_bb: 100,
			bot: 'heuristic'
		});
		await server.settle();
		const ws = await guest.socket();
		await ws.join(six.table_id);
		await ws.playUntil(six.table_id, (m) => (m.view.hand?.hand_no ?? 0) >= 2);
		await server.settle();

		const list = await guest.json<p.HandListResponse>('GET', '/api/hands');
		let targetHandId: string | null = null;
		let targetActionIndex: number | null = null;
		for (const h of list.hands) {
			const coach = await guest.json<p.HandCoachResponse>('GET', `/api/hands/${h.hand_id}/coach`);
			if (coach.decisions.length > 0 && coach.decisions[0].action_index !== null) {
				expect(coach.can_replay_from_here).toBe(true);
				targetHandId = h.hand_id;
				targetActionIndex = coach.decisions[0].action_index;
				break;
			}
		}
		expect(targetHandId).not.toBeNull();
		const played = (await server.site.hands.get(targetHandId!))!;
		const viewerSeat = played.seats.find((s) => s.playerId === guest.playerId)!.seat;

		// Verify fresh opponent hole cards across seeds
		const oppSets = new Set<string>();
		for (let seed = 1; seed <= 8; seed++) {
			const spec = buildMultiReplaySetup(
				targetHandId!,
				played.record,
				viewerSeat,
				targetActionIndex!,
				seededDealer(seed)
			);
			const state = materializeMultiSetupHand(spec);
			expect(state.toAct).toBe(0);
			expect(spec.startingStacks).toHaveLength(6);
			oppSets.add(JSON.stringify(state.holeCards.slice(1)));
		}
		expect(oppSets.size).toBeGreaterThan(4);

		// Launch via HTTP POST /api/practice/setup
		const setupRes = await guest.json<p.PracticeResponse>('POST', '/api/practice/setup', {
			kind: 'replay',
			bot: 'heuristic',
			hand_id: targetHandId,
			action_index: targetActionIndex
		});
		expect(setupRes.setup?.kind).toBe('replay');
		await server.settle();
		const ws2 = await guest.socket();
		const msg = await ws2.join(setupRes.table_id);
		expect(msg.view.seats).toHaveLength(6);
		expect(msg.view.you.legal).not.toBeNull();
	});

	it('launches new drills via POST /api/practice/setup and tracks spaced-repetition progress', async () => {
		let now = 1_700_000_000;
		const server = await serve(() => now);
		const guest = await Player.create(server);

		// Launch 6-max squeeze_spot drill
		const drill = await guest.json<p.PracticeResponse>('POST', '/api/practice/setup', {
			kind: 'drill',
			drill: 'squeeze_spot',
			seats: 6,
			bot: 'heuristic'
		});
		expect(drill.setup?.kind).toBe('drill');
		expect((drill.setup as { drill?: string }).drill).toBe('squeeze_spot');
		await server.settle();
		const ws = await guest.socket();
		const joined = (await ws.join(drill.table_id)) as TableMessage;
		expect(joined.view.seats).toHaveLength(6);
		expect(joined.view.you.legal).not.toBeNull();

		// Initial progress: all 10 drills present, 0 attempts, all due
		const initial = await guest.json<DrillProgressResponse>('GET', '/api/drills/progress');
		expect(initial.drills).toHaveLength(10);
		expect(initial.summary.total_attempts).toBe(0);
		expect(initial.summary.due_count).toBe(10);

		// Record solid attempts -> streak & interval increase, drill becomes not due
		const first = await guest.json<
			DrillProgressResponse & {
				recorded: { streak: number; interval_days: number; mastery_score: number };
			}
		>('POST', '/api/drills/progress', {
			drill_id: 'squeeze_spot',
			rating: 'solid',
			ev_loss_bb: 0.02
		});
		expect(first.recorded.streak).toBe(1);
		expect(first.recorded.interval_days).toBe(1);
		expect(first.recorded.mastery_score).toBeGreaterThan(0);
		expect(first.summary.due_count).toBe(9);

		// Second solid attempt increases interval to 3 days
		now += 86_400 + 10;
		const second = await guest.json<
			DrillProgressResponse & {
				recorded: { streak: number; best_streak: number; interval_days: number };
			}
		>('POST', '/api/drills/progress', {
			drill_id: 'squeeze_spot',
			rating: 'solid',
			ev_loss_bb: 0.0
		});
		expect(second.recorded.streak).toBe(2);
		expect(second.recorded.best_streak).toBe(2);
		expect(second.recorded.interval_days).toBe(3);

		// Unusual attempt resets streak and shrinks interval to 0.5 days
		const miss = await guest.json<
			DrillProgressResponse & {
				recorded: { streak: number; best_streak: number; interval_days: number };
			}
		>('POST', '/api/drills/progress', {
			drill_id: 'squeeze_spot',
			rating: 'unusual',
			ev_loss_bb: 2.4
		});
		expect(miss.recorded.streak).toBe(0);
		expect(miss.recorded.best_streak).toBe(2);
		expect(miss.recorded.interval_days).toBe(0.5);

		// Deleting guest erases drill progress cleanly
		await guest.request('DELETE', '/api/guest', { confirm: true });
		expect((await server.site.drills.list(guest.playerId, now)).size).toBe(0);
	});
});
