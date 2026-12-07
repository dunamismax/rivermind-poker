// What a guest chose in the table's settings (P6.5): the back of a face-down card,
// how fast the table moves, its sounds and their mute, and whether the keys play.
// They stay in this browser, as the iPhone app keeps its own in its defaults
// (`Preferences.swift`); nothing here is sent anywhere. Voice's settings are
// voice's own (`voice/settings.ts`), and the settings show them beside these.
//
// Storage may be missing or refuse (a private window, blocked site data), so every
// read and write is guarded and a guest without it gets the defaults.
import { CARD_BACKS, DEFAULT_BACK, type CardBack } from '../card-assets.ts';
import { PERSON_AVATARS } from './faces.ts';

/** How fast the table moves: as drawn, twice as fast, or not at all. */
export const SPEEDS = ['normal', 'fast', 'off'] as const;
export type Speed = (typeof SPEEDS)[number];

/** Suit colour scheme for card faces (P13.2, D-41): four-colour default or classic two-colour. */
export const DECK_COLORS = ['four', 'two'] as const;
export type DeckColors = (typeof DECK_COLORS)[number];

/** Clean-2D felt palettes (P13.2, D-41), all passing theme.spec.ts WCAG AA contrast. */
export const FELTS = ['emerald', 'navy', 'slate', 'burgundy'] as const;
export type FeltPalette = (typeof FELTS)[number];

/** Default preflop open-raise presets in big blinds (P13.1). */
export const DEFAULT_PREFLOP_PRESETS: readonly number[] = [2, 2.5, 3, 4];

/** Default postflop bet/raise presets as pot percentages (P13.1). */
export const DEFAULT_POSTFLOP_PRESETS: readonly number[] = [33, 50, 75, 100, 125];

export type Preferences = {
	back: CardBack;
	/** Four-colour (default) or classic two-colour card faces (P13.2). */
	deck: DeckColors;
	/** Table felt palette (P13.2). */
	felt: FeltPalette;
	/** Selected hand-drawn avatar index (0..5), or null for automatic name-based pick (P13.2). */
	avatar: number | null;
	speed: Speed;
	/** The table's chimes and cues. Off is their mute. */
	sound: boolean;
	/** Continuous sound volume from 0 to 1 (P13.2). */
	soundVolume: number;
	/** The table's keys and voice's: off leaves every key to the browser. */
	shortcuts: boolean;
	/** Auto-muck losing hands at non-all-in showdowns (P8.1). */
	autoMuckLosing: boolean;
	/** Show table stacks, bets, pots, blinds and action buttons in big blinds (P13.1). */
	displayInBb: boolean;
	/** Custom preflop open-raise preset multiples of big blind (P13.1). */
	preflopPresets: number[];
	/** Custom postflop bet/raise preset percentages of pot (P13.1). */
	postflopPresets: number[];
};

export const DEFAULT_PREFERENCES: Preferences = {
	back: DEFAULT_BACK,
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
};

export const PREFERENCES_KEY = 'rivermind.settings';

/** The words for each choice, as the settings show them. */
export const BACK_TEXT: Record<CardBack, string> = {
	'lattice-burgundy': 'Burgundy lattice',
	'lattice-navy': 'Navy lattice',
	'lattice-green': 'Green lattice'
};

export const DECK_TEXT: Record<DeckColors, string> = {
	four: 'Four-colour',
	two: 'Two-colour'
};

export const FELT_TEXT: Record<FeltPalette, string> = {
	emerald: 'Classic Emerald',
	navy: 'Midnight Navy',
	slate: 'Slate Charcoal',
	burgundy: 'Cardroom Burgundy'
};

export const SPEED_TEXT: Record<Speed, string> = {
	normal: 'Normal',
	fast: 'Fast',
	off: 'Off'
};

export const SPEED_HINT =
	'How quickly cards are dealt and chips move. Off leaves them still, as a system that asks for reduced motion does.';

export const AUTO_MUCK_HINT =
	'Hide losing hands automatically at showdown (you can still choose Show cards before the next hand). Winning hands and all-in showdowns are always shown.';

export const DISPLAY_BB_HINT =
	'Display stacks, bets, pots, blinds and action labels in big blinds (for example, 42.5 BB) instead of raw chips.';

/** Validate and sort preflop open-raise BB multiples (1 to 5 entries, 2..25 BB in 0.5 BB steps). */
export function normalizePreflopPresets(raw: unknown): number[] {
	if (!Array.isArray(raw)) return [...DEFAULT_PREFLOP_PRESETS];
	const unique = new Set<number>();
	for (const item of raw) {
		if (typeof item !== 'number' || !Number.isFinite(item)) continue;
		const snapped = Math.round(Math.max(2, Math.min(25, item)) * 2) / 2;
		unique.add(snapped);
	}
	const sorted = [...unique].sort((a, b) => a - b).slice(0, 5);
	return sorted.length > 0 ? sorted : [...DEFAULT_PREFLOP_PRESETS];
}

/** Validate and sort postflop pot-percentage presets (1 to 5 entries, 10%..500% in integer steps). */
export function normalizePostflopPresets(raw: unknown): number[] {
	if (!Array.isArray(raw)) return [...DEFAULT_POSTFLOP_PRESETS];
	const unique = new Set<number>();
	for (const item of raw) {
		if (typeof item !== 'number' || !Number.isFinite(item)) continue;
		const snapped = Math.round(Math.max(10, Math.min(500, item)));
		unique.add(snapped);
	}
	const sorted = [...unique].sort((a, b) => a - b).slice(0, 5);
	return sorted.length > 0 ? sorted : [...DEFAULT_POSTFLOP_PRESETS];
}

/** Each duration of the table's motion is multiplied by this; at zero nothing moves. */
export function motionFactor(speed: Speed): number {
	return speed === 'normal' ? 1 : speed === 'fast' ? 0.5 : 0;
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
	typeof value === 'object' && value !== null && !Array.isArray(value);

/** Preferences as stored, with anything missing or malformed at its default. */
export function parsePreferences(text: string | null): Preferences {
	const prefs: Preferences = {
		...DEFAULT_PREFERENCES,
		preflopPresets: [...DEFAULT_PREFLOP_PRESETS],
		postflopPresets: [...DEFAULT_POSTFLOP_PRESETS]
	};
	if (text === null) return prefs;
	let stored: unknown;
	try {
		stored = JSON.parse(text);
	} catch {
		return prefs;
	}
	if (!isRecord(stored)) return prefs;
	if (CARD_BACKS.includes(stored.back as CardBack)) prefs.back = stored.back as CardBack;
	if (DECK_COLORS.includes(stored.deck as DeckColors)) prefs.deck = stored.deck as DeckColors;
	if (FELTS.includes(stored.felt as FeltPalette)) prefs.felt = stored.felt as FeltPalette;
	if (
		stored.avatar === null ||
		(typeof stored.avatar === 'number' &&
			Number.isInteger(stored.avatar) &&
			stored.avatar >= 0 &&
			stored.avatar < PERSON_AVATARS)
	) {
		prefs.avatar = stored.avatar;
	}
	if (SPEEDS.includes(stored.speed as Speed)) prefs.speed = stored.speed as Speed;
	if (typeof stored.sound === 'boolean') prefs.sound = stored.sound;
	if (typeof stored.soundVolume === 'number' && Number.isFinite(stored.soundVolume)) {
		prefs.soundVolume = Math.max(0, Math.min(1, stored.soundVolume));
	}
	if (typeof stored.shortcuts === 'boolean') prefs.shortcuts = stored.shortcuts;
	if (typeof stored.autoMuckLosing === 'boolean') prefs.autoMuckLosing = stored.autoMuckLosing;
	if (typeof stored.displayInBb === 'boolean') prefs.displayInBb = stored.displayInBb;
	if (Array.isArray(stored.preflopPresets)) {
		prefs.preflopPresets = normalizePreflopPresets(stored.preflopPresets);
	}
	if (Array.isArray(stored.postflopPresets)) {
		prefs.postflopPresets = normalizePostflopPresets(stored.postflopPresets);
	}
	return prefs;
}

export function serializePreferences(prefs: Preferences): string {
	return JSON.stringify({
		back: prefs.back,
		deck: prefs.deck,
		felt: prefs.felt,
		avatar: prefs.avatar,
		speed: prefs.speed,
		sound: prefs.sound,
		soundVolume: prefs.soundVolume,
		shortcuts: prefs.shortcuts,
		autoMuckLosing: prefs.autoMuckLosing,
		displayInBb: prefs.displayInBb,
		preflopPresets: prefs.preflopPresets,
		postflopPresets: prefs.postflopPresets
	});
}

export function loadPreferences(storage: Storage | null): Preferences {
	try {
		return parsePreferences(storage?.getItem(PREFERENCES_KEY) ?? null);
	} catch {
		return parsePreferences(null);
	}
}

export function savePreferences(storage: Storage | null, prefs: Preferences): void {
	try {
		storage?.setItem(PREFERENCES_KEY, serializePreferences(prefs));
	} catch {
		// The choices last as long as the page does.
	}
}
