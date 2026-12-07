// The guest's table settings (P6.5) for the page: one shared object that every table,
// card and settings panel reads, kept in localStorage and followed across tabs. Its
// speed is applied to the whole page as `data-motion` on the root, which app.css
// turns into the duration of every move the table makes.
import {
	DEFAULT_PREFERENCES,
	PREFERENCES_KEY,
	loadPreferences,
	motionFactor,
	savePreferences,
	type Preferences
} from './preferences.ts';
import { loadSettings, saveSettings, type VoiceSettings } from '../voice/settings.ts';

function storage(): Storage | null {
	try {
		return typeof localStorage === 'undefined' ? null : localStorage;
	} catch {
		return null;
	}
}

const REDUCED = '(prefers-reduced-motion: reduce)';

class Settings {
	current = $state<Preferences>({ ...DEFAULT_PREFERENCES });
	/** The system asks for reduced motion, which stills the table whatever the speed says. */
	reduced = $state(false);
	#started = false;

	get back() {
		return this.current.back;
	}
	get deck() {
		return this.current.deck;
	}
	get felt() {
		return this.current.felt;
	}
	get avatar() {
		return this.current.avatar;
	}
	get speed() {
		return this.current.speed;
	}
	get sound() {
		return this.current.sound;
	}
	get soundVolume() {
		return this.current.soundVolume;
	}
	get shortcuts() {
		return this.current.shortcuts;
	}
	get autoMuckLosing() {
		return this.current.autoMuckLosing;
	}
	get displayInBb() {
		return this.current.displayInBb;
	}
	get preflopPresets() {
		return this.current.preflopPresets;
	}
	get postflopPresets() {
		return this.current.postflopPresets;
	}
	/** How long the table's moves take, against their drawn length: 0 when nothing moves. */
	get motion(): number {
		return this.reduced ? 0 : motionFactor(this.current.speed);
	}

	/** Read the stored choices and follow them; safe to call more than once. */
	start(): void {
		if (this.#started || typeof window === 'undefined') return;
		this.#started = true;
		this.current = loadPreferences(storage());
		try {
			const query = window.matchMedia(REDUCED);
			this.reduced = query.matches;
			query.addEventListener('change', (e) => (this.reduced = e.matches));
		} catch {
			// No media queries: the speed alone decides.
		}
		window.addEventListener('storage', (e) => {
			if (e.key === PREFERENCES_KEY) {
				this.current = loadPreferences(storage());
				this.#apply();
			}
		});
		this.#apply();
	}

	set<K extends keyof Preferences>(name: K, value: Preferences[K]): void {
		this.current = { ...this.current, [name]: value };
		savePreferences(storage(), this.current);
		this.#apply();
	}

	#apply(): void {
		if (typeof document === 'undefined') return;
		document.documentElement.dataset.motion = this.current.speed;
		if (this.current.felt === 'emerald') delete document.documentElement.dataset.felt;
		else document.documentElement.dataset.felt = this.current.felt;
	}
}

export const preferences = new Settings();

/**
 * Voice's settings as this browser keeps them, for the settings away from a table, where
 * no voice runs: they change what the next table's voice starts with.
 */
export class StoredVoice {
	settings = $state<VoiceSettings>(loadSettings(storage()));

	set<K extends keyof VoiceSettings>(name: K, value: VoiceSettings[K]): void {
		this.settings = { ...loadSettings(storage()), [name]: value };
		saveSettings(storage(), this.settings);
	}
}
