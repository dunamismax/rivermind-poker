import { describe, expect, it } from 'vitest';
import type { HandRunResult, TableSummary, TableView } from '../protocol-v2.ts';
import {
	affordableBuyInsForDepth,
	anteChoicesFor,
	anteOptionLabel,
	autoRebuyBadge,
	buyInOptionsForDepth,
	effectiveMinBuyIn,
	isDeepStackTable,
	isRatHoled,
	rabbitStreetLabel,
	ratHoleNotice,
	runItTwiceLines
} from './cash-home.ts';

function sampleView(over: Partial<TableView> = {}): TableView {
	return {
		table_id: 't1',
		name: 'Table',
		seq: 1,
		server_time: 1000,
		settings: {
			seat_count: 6,
			small_blind: 50,
			big_blind: 100,
			ante: 0,
			min_buy_in: 4000,
			max_buy_in: 10000,
			action_seconds: 20,
			time_bank_seconds: 30
		},
		seats: [null, null, null, null, null, null],
		hand: null,
		turn: null,
		you: {
			player_id: 'p_1',
			seat: null,
			hold: null,
			waitlist_position: null,
			legal: null,
			time_bank: null,
			pending_rebuy: 0,
			sitting_out: false,
			sitting_out_next: false
		},
		private: false,
		invite: null,
		holds: [],
		waitlist: 0,
		...over
	};
}

describe('cash-home helpers (P13.1, P13.3, P14.1)', () => {
	it('computes buy-in choices and affordability for standard 100 BB, deep 200 BB and custom private depths', () => {
		expect(buyInOptionsForDepth(100)).toEqual([40, 70, 100]);
		expect(buyInOptionsForDepth(200)).toEqual([40, 70, 100, 150, 200]);
		expect(buyInOptionsForDepth(160)).toEqual([40, 70, 100, 150, 160]);
		expect(affordableBuyInsForDepth(100, 200, 16_000)).toEqual([40, 70, 100, 150]);
		expect(affordableBuyInsForDepth(100, 200, null)).toEqual([40, 70, 100, 150, 200]);
	});

	it('produces deduplicated ante presets and detects 200 BB deep tables', () => {
		expect(anteChoicesFor(100)).toEqual([0, 10, 20, 25]);
		expect(anteChoicesFor(2)).toEqual([0, 1]);
		expect(anteOptionLabel(0, 100)).toBe('None');
		expect(anteOptionLabel(10, 100)).toBe('10 (10% BB)');
		expect(isDeepStackTable({ big_blind: 100, max_buy_in: 20_000 } as TableSummary)).toBe(true);
		expect(isDeepStackTable({ big_blind: 100, max_buy_in: 10_000 } as TableSummary)).toBe(false);
	});

	it('formats active auto-top-up badges', () => {
		expect(autoRebuyBadge(null)).toBeNull();
		expect(autoRebuyBadge({ mode: 'off' })).toBeNull();
		expect(autoRebuyBadge({ mode: 'full_stack', target: 10_000 })).toBe('Full (10,000)');
		expect(autoRebuyBadge({ mode: 'below_threshold', threshold: 6_000, target: 10_000 })).toBe(
			'Below 6,000'
		);
	});

	it('detects public 30-min rat-holing floors and never flags private/practice tables', () => {
		const base = sampleView();
		expect(effectiveMinBuyIn(base)).toBe(4000);
		expect(isRatHoled(base)).toBe(false);
		expect(ratHoleNotice(base)).toBeNull();

		const guarded = sampleView({
			you: { ...base.you, min_buy_in_for_you: 8500 }
		});
		expect(effectiveMinBuyIn(guarded)).toBe(8500);
		expect(isRatHoled(guarded)).toBe(true);
		expect(ratHoleNotice(guarded)).toContain('30-minute public table rule');
		expect(ratHoleNotice(guarded)).toContain('8,500');

		const priv = sampleView({
			private: true,
			you: { ...base.you, min_buy_in_for_you: 8500 }
		});
		expect(isRatHoled(priv)).toBe(false);
		expect(ratHoleNotice(priv)).toBeNull();
	});

	it('formats Run It Twice split lines and Rabbit Hunt street labels', () => {
		const runs: HandRunResult[] = [
			{
				board: [],
				pots: [{ amount: 5000, eligible: [0, 1], winners: [0], shares: [5000] }],
				winnings: [5000, 0]
			},
			{
				board: [],
				pots: [{ amount: 5000, eligible: [0, 1], winners: [1], shares: [5000] }],
				winnings: [0, 5000]
			}
		];
		const lines = runItTwiceLines(runs, (s) => (s === 0 ? 'Ann' : 'Bob'));
		expect(lines).toEqual([
			{ run: 1, text: 'Run 1: Ann wins 5,000' },
			{ run: 2, text: 'Run 2: Bob wins 5,000' }
		]);
		expect(rabbitStreetLabel('flop')).toBe('Flop');
		expect(rabbitStreetLabel('turn')).toBe('Turn');
		expect(rabbitStreetLabel('river')).toBe('River');
	});
});
