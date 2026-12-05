import { readFileSync } from 'node:fs';
import { describe, expect, it } from 'vitest';
import { SESSION_SECONDS } from '../server/api/auth.ts';
import { USERNAME_COOLDOWN_DAYS as COOLDOWN } from '../server/api/accounts.ts';
import { FRIEND_INVITE_SECONDS } from '../server/api/tables.ts';
import {
	ACCESS_LOG_DAYS,
	FRIEND_INVITE_MINUTES,
	SESSION_DAYS,
	USERNAME_COOLDOWN_DAYS
} from './policies.ts';

// What the privacy policy and the terms state must be what the code does (P5D.15).
describe('the facts the policies state', () => {
	it('gives the session cookie’s life as auth.ts sets it', () => {
		expect(SESSION_DAYS * 24 * 3600).toBe(SESSION_SECONDS);
	});

	it('gives the username cooldown as accounts.ts sets it', () => {
		expect(USERNAME_COOLDOWN_DAYS).toBe(COOLDOWN);
		expect(FRIEND_INVITE_MINUTES * 60).toBe(FRIEND_INVITE_SECONDS);
	});

	it('gives the access log’s life as the Caddy site keeps it', () => {
		const site = readFileSync(
			new URL('../../../../deploy/rivermindpoker.com.caddy', import.meta.url),
			'utf8'
		);
		const kept = [...site.matchAll(/roll_keep_for (\d+)h/g)].map((m) => Number(m[1]));
		expect(kept.length).toBeGreaterThan(0);
		for (const hours of kept) expect(hours).toBeLessThanOrEqual(ACCESS_LOG_DAYS * 24);
	});
});
