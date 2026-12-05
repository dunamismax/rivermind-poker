// The reload and bankroll words (P11.2). ReloadWordsTests.swift checks the same sentences.
import { describe, expect, it } from 'vitest';
import type { Bankroll, ReloadOffer } from '../protocol-v2.ts';
import { netLine, reloadButton, reloadedLine, reloadWait, waitFor } from './reload.ts';

const offer = (o: Partial<ReloadOffer>): ReloadOffer => ({
	kind: 'daily',
	available: true,
	amount: 2000,
	reason: null,
	next_at: null,
	left: null,
	...o
});

const bankroll = (b: Partial<Bankroll>): Bankroll => ({
	chips_in_play: 0,
	starting_grant: 20000,
	reload_count: 0,
	reloaded: 0,
	net: 0,
	...b
});

describe('reload words', () => {
	it('names each button', () => {
		expect(reloadButton(offer({}))).toBe('Claim your daily 2,000');
		expect(reloadButton(offer({ kind: 'bust', amount: 19900, left: 3 }))).toBe(
			'Reload 19,900 chips'
		);
	});

	it('says how long to wait', () => {
		expect(waitFor(1000 + 5 * 3600 + 20 * 60, 1000)).toBe('5 h 20 min');
		expect(waitFor(1000 + 2 * 3600, 1000)).toBe('2 h');
		expect(waitFor(1000 + 12 * 60 - 30, 1000)).toBe('12 min');
		expect(waitFor(1030, 1000)).toBe('under a minute');
		expect(reloadWait(offer({}), 0)).toBeNull();
		expect(reloadWait(offer({ available: false, amount: 0, next_at: 7200 }), 0)).toBe(
			'Next daily bonus in 2 h.'
		);
		const notBust = offer({ kind: 'bust', available: false, amount: 0, left: 3 });
		expect(reloadWait(notBust, 0)).toBeNull();
		const used = offer({ kind: 'bust', available: false, amount: 0, left: 0, next_at: 600 });
		expect(reloadWait(used, 0)).toBe('No reloads left today; the next in 10 min.');
	});

	it('keeps what play won apart from the free chips', () => {
		expect(netLine(bankroll({ net: 1500 }))).toBe('Up 1,500 at the tables');
		expect(netLine(bankroll({ net: -20000 }))).toBe('Down 20,000 at the tables');
		expect(netLine(bankroll({}))).toBe('Even at the tables');
		expect(reloadedLine(bankroll({}))).toBe('No free chips since your first 20,000.');
		expect(reloadedLine(bankroll({ reload_count: 1, reloaded: 2000 }))).toBe(
			'2,000 free chips since your first 20,000, reloaded once.'
		);
		expect(reloadedLine(bankroll({ reload_count: 3, reloaded: 41800 }))).toBe(
			'41,800 free chips since your first 20,000, reloaded 3 times.'
		);
	});
});
