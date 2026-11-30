import { describe, expect, test } from 'vitest';
import { SHORTCUTS, ownKey, tableKey } from './shortcuts.ts';

const press = (
	target: unknown,
	mods: Partial<{ ctrlKey: boolean; metaKey: boolean; altKey: boolean }> = {}
) => ({
	target: target as EventTarget | null,
	ctrlKey: false,
	metaKey: false,
	altKey: false,
	...mods
});

describe('the table’s keys (P6.5)', () => {
	test('map F, C, R and 1 to 5, in either case', () => {
		expect(tableKey('f')).toBe('fold');
		expect(tableKey('F')).toBe('fold');
		expect(tableKey('c')).toBe('call');
		expect(tableKey('R')).toBe('raise');
		expect(tableKey('1')).toEqual({ size: 0 });
		expect(tableKey('5')).toEqual({ size: 4 });
		for (const key of ['0', '6', 'm', 'd', 'v', 'Enter', ' ', 'Escape'])
			expect(tableKey(key)).toBeNull();
	});

	test('leave a field’s keys and the browser’s to them', () => {
		expect(ownKey(press(null))).toBe(false);
		expect(ownKey(press({ tagName: 'BUTTON' }))).toBe(false);
		expect(ownKey(press({ tagName: 'INPUT', type: 'checkbox' }))).toBe(false);
		expect(ownKey(press({ tagName: 'INPUT', type: 'range' }))).toBe(false);
		expect(ownKey(press({ tagName: 'INPUT', type: 'number' }))).toBe(true);
		expect(ownKey(press({ tagName: 'INPUT', type: 'text' }))).toBe(true);
		expect(ownKey(press({ tagName: 'SELECT' }))).toBe(true);
		expect(ownKey(press({ tagName: 'DIV', isContentEditable: true }))).toBe(true);
		expect(ownKey(press({ tagName: 'BUTTON' }, { metaKey: true }))).toBe(true);
		expect(ownKey(press(null, { ctrlKey: true }))).toBe(true);
	});

	test('are listed with voice’s keys', () => {
		expect(SHORTCUTS.map((s) => s.keys)).toEqual(['F', 'C', 'R', '1 to 5', 'M', 'D', 'V']);
	});
});
