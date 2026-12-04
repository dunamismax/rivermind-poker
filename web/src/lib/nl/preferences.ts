// What a guest chose in the table's settings (P6.5): the back of a face-down card,
// how fast the table moves, its sounds and their mute, and whether the keys play.
// They stay in this browser, as the iPhone app keeps its own in its defaults
// (`Preferences.swift`); nothing here is sent anywhere. Voice's settings are
// voice's own (`voice/settings.ts`), and the settings show them beside these.
//
// Storage may be missing or refuse (a private window, blocked site data), so every
// read and write is guarded and a guest without it gets the defaults.
import { CARD_BACKS, DEFAULT_BACK, type CardBack } from '../card-assets.ts';

/** How fast the table moves: as drawn, twice as fast, or not at all. */
export const SPEEDS = ['normal', 'fast', 'off'] as const;
export type Speed = (typeof SPEEDS)[number];

export type Preferences = {
	back: CardBack;
	speed: Speed;
	/** The table's chimes: a turn, and a pot won. Off is their mute. */
	sound: boolean;
	/** The table's keys and voice's: off leaves every key to the browser. */
	shortcuts: boolean;
	/** Auto-muck losing hands at non-all-in showdowns (P8.1). */
	autoMuckLosing: boolean;
};

export const DEFAULT_PREFERENCES: Preferences = {
	back: DEFAULT_BACK,
	speed: 'normal',
	sound: true,
	shortcuts: true,
	autoMuckLosing: true
};

export const PREFERENCES_KEY = 'rivermind.settings';

/** The words for each choice, as the settings show them. */
export const BACK_TEXT: Record<CardBack, string> = {
	'lattice-burgundy': 'Burgundy lattice',
	'lattice-navy': 'Navy lattice',
	'lattice-green': 'Green lattice'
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

/** Each duration of the table's motion is multiplied by this; at zero nothing moves. */
export function motionFactor(speed: Speed): number {
	return speed === 'normal' ? 1 : speed === 'fast' ? 0.5 : 0;
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
	typeof value === 'object' && value !== null && !Array.isArray(value);

/** Preferences as stored, with anything missing or malformed at its default. */
export function parsePreferences(text: string | null): Preferences {
	const prefs: Preferences = { ...DEFAULT_PREFERENCES };
	if (text === null) return prefs;
	let stored: unknown;
	try {
		stored = JSON.parse(text);
	} catch {
		return prefs;
	}
	if (!isRecord(stored)) return prefs;
	if (CARD_BACKS.includes(stored.back as CardBack)) prefs.back = stored.back as CardBack;
	if (SPEEDS.includes(stored.speed as Speed)) prefs.speed = stored.speed as Speed;
	if (typeof stored.sound === 'boolean') prefs.sound = stored.sound;
	if (typeof stored.shortcuts === 'boolean') prefs.shortcuts = stored.shortcuts;
	if (typeof stored.autoMuckLosing === 'boolean') prefs.autoMuckLosing = stored.autoMuckLosing;
	return prefs;
}

export function serializePreferences(prefs: Preferences): string {
	return JSON.stringify({
		back: prefs.back,
		speed: prefs.speed,
		sound: prefs.sound,
		shortcuts: prefs.shortcuts,
		autoMuckLosing: prefs.autoMuckLosing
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
