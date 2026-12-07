import { describe, expect, test } from 'vitest';
import { CARD_BACKS } from '../card-assets.ts';
import {
	DEFAULT_POSTFLOP_PRESETS,
	DEFAULT_PREFERENCES,
	DEFAULT_PREFLOP_PRESETS,
	PREFERENCES_KEY,
	loadPreferences,
	motionFactor,
	normalizePostflopPresets,
	normalizePreflopPresets,
	parsePreferences,
	savePreferences,
	serializePreferences
} from './preferences.ts';

describe('table settings (P6.5, P13.1, P13.2)', () => {
	test('start at the site defaults: burgundy lattice, four-colour deck, emerald felt, auto avatar, normal speed, sounds, keys, auto-muck on and chips mode', () => {
		expect(parsePreferences(null)).toEqual({
			back: 'lattice-burgundy',
			deck: 'four',
			felt: 'emerald',
			avatar: null,
			speed: 'normal',
			sound: true,
			soundVolume: 1,
			shortcuts: true,
			autoMuckLosing: true,
			displayInBb: false,
			preflopPresets: [...DEFAULT_PREFLOP_PRESETS],
			postflopPresets: [...DEFAULT_POSTFLOP_PRESETS]
		});
		expect(DEFAULT_PREFERENCES.back).toBe(CARD_BACKS[0]);
	});

	test('read each stored choice and fall back on anything malformed', () => {
		const stored = {
			back: 'lattice-navy',
			deck: 'two',
			felt: 'burgundy',
			avatar: 3,
			speed: 'fast',
			sound: false,
			soundVolume: 0.45,
			shortcuts: false,
			autoMuckLosing: false,
			displayInBb: true,
			preflopPresets: [2, 3, 5],
			postflopPresets: [25, 67, 100, 150]
		};
		expect(parsePreferences(JSON.stringify(stored))).toEqual(stored);
		expect(parsePreferences(serializePreferences(stored as never))).toEqual(stored);
		for (const text of [
			'{',
			'[]',
			'"x"',
			'null',
			'{"back":"pixel","deck":"eight","felt":"neon","avatar":9,"speed":"slow","sound":1,"soundVolume":"loud","displayInBb":"yes","preflopPresets":"bad","postflopPresets":42}'
		])
			expect(parsePreferences(text)).toEqual(DEFAULT_PREFERENCES);
		expect(parsePreferences('{"back":"lattice-green","soundVolume":2.5,"extra":true}')).toEqual({
			...DEFAULT_PREFERENCES,
			back: 'lattice-green',
			soundVolume: 1
		});
		expect(parsePreferences('{"soundVolume":-0.5,"avatar":-1}')).toEqual({
			...DEFAULT_PREFERENCES,
			soundVolume: 0,
			avatar: null
		});
	});

	test('normalizes custom preflop and postflop bet presets cleanly', () => {
		expect(normalizePreflopPresets([3.1, 2, 2, 1, 30, 2.4])).toEqual([2, 2.5, 3, 25]);
		expect(normalizePreflopPresets([])).toEqual([...DEFAULT_PREFLOP_PRESETS]);
		expect(normalizePostflopPresets([100, 33.2, 33, 5, 999, 75])).toEqual([10, 33, 75, 100, 500]);
		expect(normalizePostflopPresets(['bad'])).toEqual([...DEFAULT_POSTFLOP_PRESETS]);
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
