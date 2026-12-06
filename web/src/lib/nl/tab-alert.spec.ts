import { describe, expect, test } from 'vitest';
import { ALERT_FAVICON_URL, TURN_ALERT_TITLE, TabAlert, type TabAlertHost } from './tab-alert.ts';

function stubDoc(initialTitle = 'RiverMind Poker', initialIcon = '/favicon.svg') {
	let href = initialIcon;
	const link = {
		getAttribute: (name: string) => (name === 'href' ? href : null),
		setAttribute: (name: string, value: string) => {
			if (name === 'href') href = value;
		}
	};
	const doc = {
		title: initialTitle,
		visibilityState: 'visible',
		querySelector: (sel: string) => (sel.includes('image/svg+xml') ? link : null),
		get iconHref() {
			return href;
		}
	};
	return doc as TabAlertHost & { visibilityState: string; readonly iconHref: string };
}

describe('tab urgency alerts (P13.2)', () => {
	test('stays quiet while the tab is visible even on your turn', () => {
		const doc = stubDoc();
		const alert = new TabAlert(doc);
		alert.update(true);
		expect(alert.active).toBe(false);
		expect(doc.title).toBe('RiverMind Poker');
		expect(doc.iconHref).toBe('/favicon.svg');
	});

	test('updates title and SVG favicon when tabbed away on your turn, then restores cleanly', () => {
		const doc = stubDoc();
		const alert = new TabAlert(doc);

		doc.visibilityState = 'hidden';
		alert.update(false);
		expect(alert.active).toBe(false);
		expect(doc.title).toBe('RiverMind Poker');

		// Turn arrives while hidden: alert activates.
		alert.update(true);
		expect(alert.active).toBe(true);
		expect(doc.title).toBe(TURN_ALERT_TITLE);
		expect(doc.iconHref).toBe(ALERT_FAVICON_URL);
		expect(decodeURIComponent(doc.iconHref)).toContain('<circle cx="25" cy="7"');

		// Calling update(true) again does not overwrite saved title/icon.
		alert.update(true);
		expect(doc.title).toBe(TURN_ALERT_TITLE);

		// Switching back to the tab restores title and favicon.
		doc.visibilityState = 'visible';
		alert.update(true);
		expect(alert.active).toBe(false);
		expect(doc.title).toBe('RiverMind Poker');
		expect(doc.iconHref).toBe('/favicon.svg');

		// Hiding again on turn and calling restore() directly (on unmount) restores cleanly.
		doc.visibilityState = 'hidden';
		alert.update(true);
		expect(alert.active).toBe(true);
		alert.restore();
		expect(alert.active).toBe(false);
		expect(doc.title).toBe('RiverMind Poker');
		expect(doc.iconHref).toBe('/favicon.svg');
	});
});
