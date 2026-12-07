// P15.3 coaching upgrades: feltprep-engine postflop EV & 13x13 range matrix wiring,
// graceful fallback without rivermind.node, POST /api/hands/:id/coach, live HU search
// in Practice Coach, and strictly ephemeral external hand import (Q-18).
import { copyFileSync, existsSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { afterAll, afterEach, beforeAll, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import {
	analyzeDecisionDeep,
	EPHEMERAL_IMPORT_NOTICE,
	SOLVER_CAVEATS,
	type DeepCoachAdvice,
	type EphemeralImportedHand
} from '../bots/coach.ts';
import {
	nativeCoachSolver,
	type NativeCoachSolver,
	type ParsedHandSummary,
	type PostflopCoachResponse
} from '../bots/native.ts';
import { card } from '../../engine/cards.ts';
import { Action, apply, handConfig, startHand } from '../engine/state.ts';
import { seatView } from '../engine/view.ts';
import { Player, TestServer, type TableMessage } from './tables.testing.ts';

function mockSolver(): NativeCoachSolver {
	const rangeMatrix = Array.from({ length: 169 }, (_, idx) => ({
		row: Math.floor(idx / 13),
		col: idx % 13,
		label: idx === 0 ? 'AA' : `C${idx}`,
		combo_count: 6,
		reach: 1.0,
		action_freqs: [0.3, 0.7],
		ev_chips: 220,
		ev_bb: 2.2,
		equity: 0.62
	}));
	return {
		async coachSolvePostflop(raw: string): Promise<string> {
			const req = JSON.parse(raw) as {
				board: string;
				starting_pot: number;
				effective_stack: number;
				big_blind?: number;
				hero_cards?: string | null;
				hero_action?: string | null;
			};
			const bb = req.big_blind ?? 100;
			const resp: PostflopCoachResponse = {
				street: req.board.split(' ').length === 5 ? 'river' : 'flop',
				board: req.board.split(' '),
				node_id: 0,
				line: '',
				line_matched: true,
				acting_player: 0,
				acting_position: 'OOP',
				pot: req.starting_pot,
				effective_stack: req.effective_stack,
				stacks: [req.effective_stack, req.effective_stack],
				big_blind: bb,
				payoff_unit: 'chips',
				iterations: 120,
				exploitability_pct_of_pot: 0.42,
				reached_target: true,
				timed_out: false,
				elapsed_ms: 18,
				range_equity: 0.54,
				opponent_range_equity: 0.46,
				range_ev_chips: 260,
				range_ev_bb: 2.6,
				range_eqr: 1.04,
				actions: [
					{
						index: 0,
						label: 'check',
						text: 'check',
						short_code: 'X',
						amount_to: null,
						percent_of_pot: null,
						range_frequency: 0.35,
						hero_frequency: 0.2,
						hero_ev_chips: 180,
						hero_ev_bb: 1.8,
						hero_ev_loss_bb: 1.4,
						hero_ev_loss_pct_of_pot: 28,
						grade: 'mistake'
					},
					{
						index: 1,
						label: 'bet',
						text: 'bet to 375',
						short_code: 'B75',
						amount_to: 375,
						percent_of_pot: 75,
						range_frequency: 0.65,
						hero_frequency: 0.8,
						hero_ev_chips: 320,
						hero_ev_bb: 3.2,
						hero_ev_loss_bb: 0,
						hero_ev_loss_pct_of_pot: 0,
						grade: 'best'
					}
				],
				hero: req.hero_cards
					? {
							cards: req.hero_cards,
							hand_class: 'AKs',
							reach: 1.0,
							equity: 0.71,
							eqr: 1.12,
							ev_chips: 320,
							ev_bb: 3.2,
							best_ev_chips: 320,
							best_ev_bb: 3.2,
							best_action_index: 1,
							made_hand: 'Top Pair',
							draws: [],
							chosen_action: req.hero_action
								? {
										action_index: req.hero_action === 'check' ? 0 : 1,
										label: req.hero_action,
										short_code: req.hero_action === 'check' ? 'X' : 'B75',
										frequency: req.hero_action === 'check' ? 0.2 : 0.8,
										ev_chips: req.hero_action === 'check' ? 180 : 320,
										ev_bb: req.hero_action === 'check' ? 1.8 : 3.2,
										ev_loss_bb: req.hero_action === 'check' ? 1.4 : 0,
										ev_loss_pct_of_pot: req.hero_action === 'check' ? 28 : 0,
										grade: req.hero_action === 'check' ? 'mistake' : 'best'
									}
								: null
						}
					: null,
				range_matrix: rangeMatrix
			};
			return JSON.stringify(resp);
		},
		async parseHandHistory(input: string): Promise<string> {
			if (!input.includes('variant') && !input.includes('PokerStars')) {
				throw new Error('unrecognized hand history format');
			}
			const parsed: ParsedHandSummary = {
				format: input.includes('variant') ? 'phh' : 'pokerstars',
				hand_id: 'ext-1',
				table_name: 'External Table',
				is_tournament: false,
				unit_kind: 'chips',
				currency: null,
				small_blind: 0.5,
				big_blind: 1,
				ante: 0,
				player_count: 2,
				hero_name: 'Hero',
				hero_cards: 'As Ks',
				pot_type: 'single_raised',
				board: ['Jh', '7d', '2c'],
				seats: [
					{
						seat_number: 1,
						name: 'Hero',
						position: 'BB',
						starting_stack: 100,
						hole_cards: 'As Ks',
						is_hero: true
					},
					{
						seat_number: 2,
						name: 'Villain',
						position: 'BTN/SB',
						starting_stack: 100,
						hole_cards: null,
						is_hero: false
					}
				],
				actions: [
					{ street: 'preflop', player: 'Villain', kind: 'raise', amount: 2.5, all_in: false },
					{ street: 'preflop', player: 'Hero', kind: 'call', amount: 1.5, all_in: false }
				],
				spots: [
					{
						street: 'flop',
						board: 'Jh 7d 2c',
						board_cards: ['Jh', '7d', '2c'],
						active_players: 2,
						solvable_heads_up: true,
						unsolvable_reason: null,
						oop_position: 'BB',
						ip_position: 'BTN/SB',
						oop_player: 'Hero',
						ip_player: 'Villain',
						starting_pot_raw: 5,
						effective_stack_raw: 97.5,
						starting_pot_bb: 5,
						effective_stack_bb: 97.5,
						pot_type: 'single_raised',
						preflop_aggressor: 'ip',
						suggested_ranges: { oop_range: '22+,A2s+', ip_range: '22+,A2s+' },
						street_summary: 'Flop Jh 7d 2c'
					}
				],
				warnings: []
			};
			return JSON.stringify(parsed);
		}
	};
}

const servers: TestServer[] = [];
afterEach(async () => {
	while (servers.length) await servers.pop()!.stop();
});

describe('P15.3 feltprep-engine coaching & ephemeral external hand import', () => {
	it('attaches exact postflop solver EV, 13x13 range matrix, sizing-aware verdict, and D-7 caveats, and falls back gracefully when absent', async () => {
		const deck = Array.from({ length: 52 }, (_, i) => i);
		const swap = (pos: number, c: number) => {
			const idx = deck.indexOf(c);
			[deck[pos], deck[idx]] = [deck[idx], deck[pos]];
		};
		// HU button=0: deal order [1, 0], seat 0 hole at [1, 3], flop at [5, 6, 7]
		swap(1, card('As'));
		swap(3, card('Ks'));
		swap(5, card('Kh'));
		swap(6, card('7d'));
		swap(7, card('2c'));

		let state = startHand(handConfig(50, 100), [10_000, 10_000], 0, { deck });
		state = apply(state, Action.raiseTo(250));
		state = apply(state, Action.call());
		state = apply(state, Action.check()); // BB checks flop -> Hero (seat 0) IP

		const view = seatView(state, 0);

		// 1. With solver loaded
		const withSolver = await analyzeDecisionDeep(view, null, {
			chosen: { action: 'check', amount: null },
			solver: mockSolver()
		});
		expect(withSolver.solver).not.toBeNull();
		expect(withSolver.solver!.engine).toBe('feltprep-engine');
		expect(withSolver.solver!.range_matrix).toHaveLength(169);
		expect(withSolver.solver!.actions).toHaveLength(2);
		expect(withSolver.solver!.caveats).toEqual(SOLVER_CAVEATS);
		expect(withSolver.verdict?.ev_loss_bb).toBe(1.4);
		expect(withSolver.verdict?.solver_grade).toBe('mistake');
		expect(withSolver.verdict?.rating).toBe('unusual');

		// 2. Graceful fallback when native addon is unavailable
		const withoutSolver = await analyzeDecisionDeep(view, null, {
			chosen: { action: 'check', amount: null },
			solver: null
		});
		expect(withoutSolver.solver).toBeNull();
		expect(withoutSolver.solver_note).toContain('not loaded');
		expect(withoutSolver.principles.length).toBeGreaterThan(0);
	});

	it('serves POST /api/hands/:id/coach, enriched POST /api/practice/coach, and ephemeral POST /api/practice/import-hand (Q-18)', async () => {
		const server = await new TestServer({ seed: 23, coachSolver: mockSolver() }).start();
		servers.push(server);
		const guest = await Player.create(server);

		// Play a river_bluff_catch drill to immediately hit a postflop HU spot
		const drill = await guest.json<p.PracticeResponse>('POST', '/api/practice/setup', {
			kind: 'drill',
			drill: 'river_bluff_catch',
			bot: 'heuristic'
		});
		await server.settle();
		const ws = await guest.socket();
		const joined = (await ws.join(drill.table_id)) as TableMessage;
		expect(joined.view.you.legal).not.toBeNull();

		// Practice coach enriches with feltprep-engine solver breakdown
		const hint = await guest.json<DeepCoachAdvice>('POST', '/api/practice/coach', {
			table_id: drill.table_id
		});
		expect(hint.solver).not.toBeNull();
		expect(hint.solver!.range_matrix).toHaveLength(169);
		expect(hint.solver!.caveats.length).toBeGreaterThan(0);

		// Finish the hand so we can test POST /api/hands/:id/coach
		ws.send({
			type: 'act',
			table_id: drill.table_id,
			seq: joined.view.seq,
			action: 'call'
		});
		await server.settle();
		const handsBeforeImport = await guest.json<p.HandListResponse>('GET', '/api/hands');
		expect(handsBeforeImport.hands.length).toBeGreaterThanOrEqual(1);
		const handId = handsBeforeImport.hands[0].hand_id;

		const postCoach = await guest.json<{
			hand_id: string;
			can_replay_from_here: boolean;
			decisions: DeepCoachAdvice[];
		}>('POST', `/api/hands/${handId}/coach`, { solve: true });
		expect(postCoach.hand_id).toBe(handId);
		expect(postCoach.decisions.length).toBeGreaterThan(0);
		expect(postCoach.decisions.some((d) => d.solver !== null && d.solver !== undefined)).toBe(true);

		// External hand import: strictly ephemeral (Q-18)
		const phh =
			'variant = "NT"\nblinds_or_straddles = [0.5, 1.0]\nstarting_stacks = [100.0, 100.0]\nplayers = ["Hero", "Villain"]\nactions = ["d dh p1 AsKs", "d dh p2 QdQc", "p2 cbr 2.5", "p1 cc", "d db Jh7d2c", "p1 cc", "p2 cc"]\n';
		const imported = await guest.json<EphemeralImportedHand>('POST', '/api/practice/import-hand', {
			text: phh,
			solve_spot: 0
		});
		expect(imported.ephemeral).toBe(true);
		expect(imported.notice).toBe(EPHEMERAL_IMPORT_NOTICE);
		expect(imported.parsed.format).toBe('phh');
		expect(imported.spots).toHaveLength(1);
		expect(imported.solved_spot_index).toBe(0);
		expect(imported.solved_spot?.range_matrix).toHaveLength(169);

		// Q-18: imported external hand MUST NEVER appear in hands or stats
		const handsAfterImport = await guest.json<p.HandListResponse>('GET', '/api/hands');
		expect(handsAfterImport.hands.map((h) => h.hand_id)).toEqual(
			handsBeforeImport.hands.map((h) => h.hand_id)
		);
		const statsAfterImport = await guest.json<p.StatsResponse>('GET', '/api/stats');
		expect(statsAfterImport.hands).toBe(0);
	});

	it('returns clean 503 when importing external hand without native addon loaded', async () => {
		const server = await new TestServer({ seed: 5, coachSolver: null }).start();
		servers.push(server);
		const guest = await Player.create(server);
		const res = await guest.request('POST', '/api/practice/import-hand', {
			text: 'variant = "NT"\n'
		});
		expect(res.status).toBe(503);
		expect(((await res.json()) as p.HttpError).detail).toContain('rivermind.node');
	});
});

// Real Rust N-API smoke test whenever `crates/target/release/librivermind_node.dylib` is built locally.
const dylibPath = resolve(
	import.meta.dirname,
	'../../../../../crates/target/release/librivermind_node.dylib'
);

describe.skipIf(!existsSync(dylibPath))(
	'Real Rust rivermind.node feltprep-engine integration (P15.3)',
	() => {
		let tmpDir: string;
		let addonPath: string;
		let realAddon: NativeCoachSolver | null = null;

		beforeAll(() => {
			tmpDir = mkdtempSync(join(tmpdir(), 'rivermind-native-coach-'));
			addonPath = join(tmpDir, 'rivermind.node');
			copyFileSync(dylibPath, addonPath);
			realAddon = nativeCoachSolver({ RIVERMIND_NATIVE: addonPath });
		});

		afterAll(() => rmSync(tmpDir, { recursive: true, force: true }));

		it('runs real coachSolvePostflop and parseHandHistory through rivermind.node', async () => {
			expect(realAddon).not.toBeNull();
			const server = await new TestServer({ seed: 29, coachSolver: realAddon }).start();
			servers.push(server);
			const guest = await Player.create(server);

			const phh =
				'variant = "NT"\nblinds_or_straddles = [0.5, 1.0]\nstarting_stacks = [100.0, 100.0]\nplayers = ["Alice", "Bob"]\nactions = ["d dh p1 AsKs", "d dh p2 QdQc", "p2 cbr 2.5", "p1 cc", "d db Kd7d2c", "p1 cc", "p2 cc", "d db 8h", "p1 cc", "p2 cc", "d db 3d", "p1 cc", "p2 cc"]\n';
			const res = await guest.request('POST', '/api/practice/import-hand', {
				text: phh,
				solve_spot: 2 // river spot solves in milliseconds
			});
			expect(res.status, await res.clone().text()).toBe(200);
			const imported = (await res.json()) as EphemeralImportedHand;
			expect(imported.ephemeral).toBe(true);
			expect(imported.parsed.format).toBe('phh');
			expect(imported.spots.length).toBeGreaterThanOrEqual(3);
			expect(imported.solved_spot).not.toBeNull();
			expect(imported.solved_spot!.engine).toBe('feltprep-engine');
			expect(imported.solved_spot!.range_matrix).toHaveLength(169);
			expect(imported.solved_spot!.actions.length).toBeGreaterThan(0);
			expect(imported.solved_spot!.range_equity).not.toBeNull();
		});
	}
);
