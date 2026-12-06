import { describe, expect, test } from 'vitest';
import type { TableEvent } from '../protocol-v2.ts';
import { CUES, clampVolume, cueForEvents, type Cue } from './sounds.ts';

describe('table soundscape (P13.2)', () => {
	test('defines distinct valid note sequences for every cue', () => {
		const expected: Cue[] = [
			'turn',
			'win',
			'deal',
			'check',
			'chip',
			'fold',
			'all_in',
			'tick',
			'level_up'
		];
		expect(Object.keys(CUES).sort()).toEqual(expected.sort());
		const signatures = new Set<string>();
		for (const cue of expected) {
			const spec = CUES[cue];
			expect(spec.notes.length, cue).toBeGreaterThan(0);
			expect(spec.level, cue).toBeGreaterThan(0);
			expect(spec.level, cue).toBeLessThanOrEqual(0.3);
			for (const [hz, seconds] of spec.notes) {
				expect(hz).toBeGreaterThan(80);
				expect(seconds).toBeGreaterThan(0);
			}
			signatures.add(JSON.stringify(spec.notes));
		}
		// Every cue has a distinct musical contour.
		expect(signatures.size).toBe(expected.length);
	});

	test('clamps continuous volume cleanly into [0, 1]', () => {
		expect(clampVolume(0)).toBe(0);
		expect(clampVolume(0.5)).toBe(0.5);
		expect(clampVolume(1)).toBe(1);
		expect(clampVolume(-0.2)).toBe(0);
		expect(clampVolume(2.5)).toBe(1);
		expect(clampVolume(Number.NaN)).toBe(1);
	});

	test('selects the single highest-priority cue from a batch of table events', () => {
		const ev = (fields: Partial<TableEvent>): TableEvent => ({
			seq: 1,
			kind: 'action',
			...fields
		});
		expect(cueForEvents([])).toBeNull();
		expect(cueForEvents([ev({ kind: 'turn', seat: 0 })])).toBeNull();
		expect(cueForEvents([ev({ action: 'fold' })])).toBe('fold');
		expect(cueForEvents([ev({ action: 'check' })])).toBe('check');
		expect(cueForEvents([ev({ action: 'call', amount: 100 })])).toBe('chip');
		expect(cueForEvents([ev({ action: 'bet', amount: 200 })])).toBe('chip');
		expect(cueForEvents([ev({ action: 'raise', amount: 400 })])).toBe('chip');
		expect(cueForEvents([ev({ action: 'raise', amount: 1000, all_in: true })])).toBe('all_in');
		expect(cueForEvents([ev({ kind: 'hand_started', hand_no: 2 })])).toBe('deal');
		expect(cueForEvents([ev({ kind: 'board', street: 'flop' })])).toBe('deal');
		expect(cueForEvents([ev({ kind: 'level', amount: 200, added: 100 })])).toBe('level_up');
		// Priority ordering: level_up > all_in > deal > chip > check > fold.
		expect(
			cueForEvents([
				ev({ action: 'fold' }),
				ev({ action: 'check' }),
				ev({ action: 'call', amount: 100 })
			])
		).toBe('chip');
		expect(
			cueForEvents([ev({ action: 'call', amount: 100 }), ev({ kind: 'board', street: 'turn' })])
		).toBe('deal');
		expect(
			cueForEvents([
				ev({ kind: 'board', street: 'river' }),
				ev({ action: 'bet', amount: 2000, all_in: true })
			])
		).toBe('all_in');
		expect(
			cueForEvents([
				ev({ action: 'bet', amount: 2000, all_in: true }),
				ev({ kind: 'level', amount: 400, added: 200 })
			])
		).toBe('level_up');
	});
});
