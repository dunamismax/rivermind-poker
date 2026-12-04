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

/** Whether the table renders as the classic 2D felt or the interactive 3D cardroom (D-36). */
export const TABLE_MODES = ['2d', '3d'] as const;
export type TableMode = (typeof TABLE_MODES)[number];

export type Preferences = {
	back: CardBack;
	speed: Speed;
	/** The table's chimes: a turn, and a pot won. Off is their mute. */
	sound: boolean;
	/** The table's keys and voice's: off leaves every key to the browser. */
	shortcuts: boolean;
	/** Table renderer: classic 2D (default) or lazy-loaded interactive 3D cardroom. */
	tableMode: TableMode;
};

export const DEFAULT_PREFERENCES: Preferences = {
	back: DEFAULT_BACK,
	speed: 'normal',
	sound: true,
	shortcuts: true,
	tableMode: '2d'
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

export const TABLE_MODE_TEXT: Record<TableMode, string> = {
	'2d': '2D (Classic)',
	'3d': '3D Cardroom'
};

export const TABLE_MODE_HINT =
	'Switch between the classic 2D table and the interactive 3D cardroom. 3D assets load only when 3D mode is active and fall back to 2D if WebGPU/WebGL is unavailable.';

export const SPEED_HINT =
	'How quickly cards are dealt and chips move. Off leaves them still, as a system that asks for reduced motion does.';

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
	if (TABLE_MODES.includes(stored.tableMode as TableMode)) {
		prefs.tableMode = stored.tableMode as TableMode;
	}
	return prefs;
}

export function serializePreferences(prefs: Preferences): string {
	return JSON.stringify({
		back: prefs.back,
		speed: prefs.speed,
		sound: prefs.sound,
		shortcuts: prefs.shortcuts,
		tableMode: prefs.tableMode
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
