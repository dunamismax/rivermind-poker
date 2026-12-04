import { describe, expect, test } from 'vitest';
import { CARD_BACKS } from '../card-assets.ts';
import {
	DEFAULT_PREFERENCES,
	PREFERENCES_KEY,
	loadPreferences,
	motionFactor,
	parsePreferences,
	savePreferences,
	serializePreferences
} from './preferences.ts';

describe('table settings (P6.5)', () => {
	test('start at the site defaults: the burgundy lattice, normal speed, sounds, keys on, and 2D table', () => {
		expect(parsePreferences(null)).toEqual({
			back: 'lattice-burgundy',
			speed: 'normal',
			sound: true,
			shortcuts: true,
			tableMode: '2d'
		});
		expect(DEFAULT_PREFERENCES.back).toBe(CARD_BACKS[0]);
		expect(DEFAULT_PREFERENCES.tableMode).toBe('2d');
	});

	test('read each stored choice and fall back on anything malformed', () => {
		const stored = {
			back: 'lattice-navy' as const,
			speed: 'fast' as const,
			sound: false,
			shortcuts: false,
			tableMode: '3d' as const
		};
		expect(parsePreferences(JSON.stringify(stored))).toEqual(stored);
		expect(parsePreferences(serializePreferences(stored))).toEqual(stored);
		for (const text of [
			'{',
			'[]',
			'"x"',
			'null',
			'{"back":"pixel","speed":"slow","sound":1,"tableMode":"vr"}'
		])
			expect(parsePreferences(text)).toEqual(DEFAULT_PREFERENCES);
		expect(parsePreferences('{"back":"lattice-green","extra":true}')).toEqual({
			...DEFAULT_PREFERENCES,
			back: 'lattice-green'
		});
	});

	test('keep to storage, and to the page alone when storage refuses', () => {
		const items = new Map<string, string>();
		const storage = {
			getItem: (key: string) => items.get(key) ?? null,
			setItem: (key: string, value: string) => void items.set(key, value)
		} as Storage;
		savePreferences(storage, { ...DEFAULT_PREFERENCES, speed: 'off' });
		expect(JSON.parse(items.get(PREFERENCES_KEY)!)).toMatchObject({ speed: 'off' });
		expect(loadPreferences(storage).speed).toBe('off');
		const refusing = {
			getItem: () => {
				throw new Error('blocked');
			},
			setItem: () => {
				throw new Error('blocked');
			}
		} as unknown as Storage;
		expect(loadPreferences(refusing)).toEqual(DEFAULT_PREFERENCES);
		expect(() => savePreferences(refusing, DEFAULT_PREFERENCES)).not.toThrow();
		expect(loadPreferences(null)).toEqual(DEFAULT_PREFERENCES);
	});

	test('scale the table’s motion by the speed', () => {
		expect(motionFactor('normal')).toBe(1);
		expect(motionFactor('fast')).toBe(0.5);
		expect(motionFactor('off')).toBe(0);
	});
});
