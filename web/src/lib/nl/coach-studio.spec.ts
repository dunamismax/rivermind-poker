import { describe, expect, it } from 'vitest';
import {
	ALL_DRILL_IDS,
	ALL_DRILLS,
	DRILL_PACK_BY_ID,
	PRACTICE_SEAT_COUNTS,
	PRACTICE_STACK_BBS,
	categorizeSolverAction,
	dominantMatrixAction,
	formatEvLossBb,
	formatLeakBaseline,
	formatLeakValue,
	formatSignedBb,
	formatSignedChips,
	importedSpotToCoachAdvice,
	importedToHandDetail,
	isAllDrillId,
	masteryStatus,
	matrixCellSummary,
	matrixCellTone,
	parseCardList,
	parseCardToken,
	solverGradeClass,
	solverGradeLabel,
	type CoachActionSummary,
	type CoachSolverBreakdown,
	type DrillProgressRecord,
	type EphemeralImportedHand,
	type RangeMatrixCell
} from './coach-studio.ts';
import { parseStartingStacks } from './hand-studio.ts';
import { buildReplay } from './replay.ts';

describe('coach-studio catalog & formatting (P15.3)', () => {
	it('exposes all 10 drill packs, 2/6/9 seat counts and 20/40/100/200 BB depths', () => {
		expect(PRACTICE_SEAT_COUNTS).toEqual([2, 6, 9]);
		expect(PRACTICE_STACK_BBS).toEqual([20, 40, 100, 200]);
		expect(ALL_DRILL_IDS).toHaveLength(10);
		expect(ALL_DRILLS).toHaveLength(10);
		for (const id of ALL_DRILL_IDS) {
			expect(isAllDrillId(id)).toBe(true);
			expect(DRILL_PACK_BY_ID[id].id).toBe(id);
			expect(DRILL_PACK_BY_ID[id].supported_seats.length).toBeGreaterThan(0);
		}
		expect(isAllDrillId('not_a_drill')).toBe(false);
	});

	it('formats EV, EV-loss, solver grades and leak values cleanly', () => {
		expect(formatSignedBb(3.2)).toBe('+3.20 BB');
		expect(formatSignedBb(-0.45)).toBe('-0.45 BB');
		expect(formatSignedBb(0)).toBe('0.00 BB');
		expect(formatSignedChips(250)).toBe('+250');
		expect(formatSignedChips(-12.5)).toBe('-12.5');
		expect(formatEvLossBb(0)).toBe('0.00 BB');
		expect(formatEvLossBb(1.375)).toBe('-1.38 BB');
		expect(solverGradeLabel('best')).toBe('Best');
		expect(solverGradeLabel('inaccuracy')).toBe('Inaccuracy');
		expect(solverGradeClass('best')).toContain('bg-green-deep');
		expect(solverGradeClass('blunder')).toContain('bg-red-deep');
		expect(formatLeakValue(42.5, '%')).toBe('42.5%');
		expect(formatLeakBaseline(17, 32, '%')).toBe('17–32%');
	});

	it('classifies SM-2 drill mastery states accurately', () => {
		const base: DrillProgressRecord = {
			drill_id: 'cbet_ip',
			attempts: 0,
			solid_count: 0,
			mixed_count: 0,
			unusual_count: 0,
			streak: 0,
			best_streak: 0,
			mastery_score: 0,
			ease_factor: 2.5,
			interval_days: 0,
			next_review_at: null,
			last_practiced_at: null,
			due: true
		};
		expect(masteryStatus(base).label).toBe('New');
		expect(masteryStatus({ ...base, attempts: 3, mastery_score: 52, due: true }).label).toBe('Due');
		expect(masteryStatus({ ...base, attempts: 3, mastery_score: 52, due: false }).label).toBe(
			'Practised'
		);
		expect(masteryStatus({ ...base, attempts: 8, mastery_score: 88, due: false }).label).toBe(
			'Mastered'
		);
	});
});

describe('13x13 range matrix helpers (P15.3)', () => {
	const actions: CoachActionSummary[] = [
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
	];

	it('maps dominant action and WCAG AA palette classes without opacity or inline styles', () => {
		expect(categorizeSolverAction(actions[0])).toBe('check');
		expect(categorizeSolverAction(actions[1])).toBe('bet');

		const aaCell: RangeMatrixCell = {
			row: 0,
			col: 0,
			label: 'AA',
			combo_count: 6,
			reach: 1.0,
			action_freqs: [0.2, 0.8],
			ev_chips: 320,
			ev_bb: 3.2,
			equity: 0.82
		};
		const dom = dominantMatrixAction(aaCell, actions);
		expect(dom.category).toBe('bet');
		expect(dom.frequency).toBe(0.8);
		const tone = matrixCellTone(dom.category);
		expect(tone).toContain('bg-amber-deep');
		expect(tone).toContain('text-gold-light');
		expect(tone).not.toContain('opacity-');

		const summary = matrixCellSummary(aaCell, actions);
		expect(summary).toContain('AA (6 combos)');
		expect(summary).toContain('B75 80%');
		expect(summary).toContain('+3.20 BB');
		expect(summary).toContain('Eq 82%');

		const outCell: RangeMatrixCell = { ...aaCell, label: '72o', reach: 0, combo_count: 0 };
		expect(dominantMatrixAction(outCell, actions).category).toBe('out');
		expect(matrixCellSummary(outCell, actions)).toBe('72o: not in active range');
	});
});

describe('ephemeral external hand adapters (P15.3, Q-18)', () => {
	it('parses card tokens and adapts imported hand into replayable HandDetail + CoachAdvice', () => {
		expect(parseCardToken('As')).toEqual({ rank: 14, suit: 'spades' });
		expect(parseCardToken('10h')).toEqual({ rank: 10, suit: 'hearts' });
		expect(parseCardToken('Td')).toEqual({ rank: 10, suit: 'diamonds' });
		expect(parseCardList('AsKs')).toHaveLength(2);
		expect(parseCardList('Jh 7d 2c')).toHaveLength(3);

		const solver: CoachSolverBreakdown = {
			engine: 'rivermind-solver',
			street: 'flop',
			board: ['Jh', '7d', '2c'],
			line: '',
			line_matched: true,
			acting_position: 'OOP',
			pot: 5,
			effective_stack: 97.5,
			big_blind: 1,
			oop_range: '22+,A2s+',
			ip_range: '22+,A2s+',
			iterations: 100,
			exploitability_pct_of_pot: 0.4,
			reached_target: true,
			timed_out: false,
			elapsed_ms: 15,
			range_equity: 52.1,
			opponent_range_equity: 47.9,
			range_ev_chips: 2.6,
			range_ev_bb: 2.6,
			range_eqr: 1.02,
			actions: [],
			hero: null,
			range_matrix: [],
			caveats: ['Bounded HU subgame caveat.']
		};

		const imported: EphemeralImportedHand = {
			ephemeral: true,
			notice: 'Parsed in memory only (Q-18).',
			parsed: {
				format: 'pokerstars',
				hand_id: 'ext-42',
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
			},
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
			solved_spot_index: 0,
			solved_spot: solver,
			caveats: solver.caveats
		};

		const detail = importedToHandDetail(imported.parsed);
		expect(detail.hand.hand_id).toBe('ephemeral:ext-42');
		expect(detail.seats).toHaveLength(2);
		expect(detail.seats[0].cards).toHaveLength(2);
		expect(detail.hand.board).toHaveLength(3);
		expect(detail.text).toContain('Hero:');
		expect(parseStartingStacks(detail).get(0)).toBe(10000);
		const steps = buildReplay(detail);
		expect(steps.length).toBeGreaterThanOrEqual(3);

		const advice = importedSpotToCoachAdvice(imported, 0);
		expect(advice.solver?.engine).toBe('rivermind-solver');
		expect(advice.effective_bb).toBe(97.5);
		expect(advice.principles[0]).toContain('Q-18');
	});
});
