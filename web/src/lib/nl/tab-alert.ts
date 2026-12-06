// Dynamic browser tab urgency alerts (P13.2): when the player is tabbed away and
// it becomes their turn to act, update `<title>` to `(!) Your turn · RiverMind Poker`
// and show an urgent red-dot badge on the SVG favicon. Restores both cleanly as soon
// as the tab becomes visible again, the turn ends, or the table unmounts.

export const TURN_ALERT_TITLE = '(!) Your turn · RiverMind Poker';

/** RiverMind mark on night with a high-contrast red urgency dot (palette colours only). */
const ALERT_SVG =
	'<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">' +
	'<rect width="32" height="32" rx="7" fill="#11141b"/>' +
	'<g transform="translate(4.75 3.25) scale(0.75)">' +
	'<path transform="translate(0 2) scale(0.3)" d="M50 4C74 26 95 42 95 62C95 75 85 83 73 83C65 83 58 79 54 72C55 83 59 90 67 96L33 96C41 90 45 83 46 72C42 79 35 83 27 83C15 83 5 75 5 62C5 42 26 26 50 4Z" fill="#f0bd4f"/>' +
	'<path d="M5.5 23C10.5 18.5 19.5 24 24.5 19.5" fill="none" stroke="#11141b" stroke-width="3.2" stroke-linecap="round"/>' +
	'</g>' +
	'<circle cx="25" cy="7" r="6" fill="#d9474f" stroke="#ffffff" stroke-width="1.5"/>' +
	'</svg>';

export const ALERT_FAVICON_URL = `data:image/svg+xml,${encodeURIComponent(ALERT_SVG)}`;

export interface TabAlertHost {
	title: string;
	readonly visibilityState: string;
	querySelector(selector: string): {
		getAttribute(name: string): string | null;
		setAttribute(name: string, value: string): void;
	} | null;
}

/**
 * Manages temporary tab title & favicon alert state while tabbed away on your turn.
 * Safe in SSR/test environments when passed a stub host or when `document` is absent.
 */
export class TabAlert {
	#doc: TabAlertHost | null;
	#active = false;
	#savedTitle: string | null = null;
	#savedIconHref: string | null = null;

	constructor(doc: TabAlertHost | null = typeof document === 'undefined' ? null : document) {
		this.#doc = doc;
	}

	get active(): boolean {
		return this.#active;
	}

	/** Synchronize the tab title and favicon badge with turn + visibility state. */
	update(myTurn: boolean): void {
		const doc = this.#doc;
		if (!doc) return;
		const shouldAlert = myTurn && doc.visibilityState === 'hidden';
		if (shouldAlert === this.#active) return;
		const link = doc.querySelector('link[rel="icon"][type="image/svg+xml"]');
		if (shouldAlert) {
			this.#savedTitle = doc.title;
			this.#savedIconHref = link?.getAttribute('href') ?? null;
			doc.title = TURN_ALERT_TITLE;
			if (link) link.setAttribute('href', ALERT_FAVICON_URL);
			this.#active = true;
		} else {
			this.restore();
		}
	}

	/** Restore the original tab title and favicon immediately. */
	restore(): void {
		const doc = this.#doc;
		if (!this.#active || !doc) return;
		if (this.#savedTitle !== null) doc.title = this.#savedTitle;
		const link = doc.querySelector('link[rel="icon"][type="image/svg+xml"]');
		if (link && this.#savedIconHref !== null) link.setAttribute('href', this.#savedIconHref);
		this.#active = false;
		this.#savedTitle = null;
		this.#savedIconHref = null;
	}
}
