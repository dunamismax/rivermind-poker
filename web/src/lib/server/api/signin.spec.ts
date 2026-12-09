// Accounts, sign-in and usernames (P11.1) in memory, and the pieces they are made of.
// The checks of signin.testing.ts run on PostgreSQL in signin.db.spec.ts.
import { describe, expect, it } from 'vitest';
import { safeReturn, seal, unseal, usernameChangeAt, usernameProblem } from './accounts.ts';
import { googleFromEnv } from './google.ts';
import { signInSuite } from './signin.testing.ts';
import { appleSuite } from './apple.testing.ts';
import { appleFromEnv } from './apple.ts';
import { generateKeyPairSync } from 'node:crypto';

const SECRET = Buffer.from('test-secret-test-secret-test-sec');

describe('accounts and sign-in, in memory', () => {
	signInSuite(async () => ({}));
});

describe('Sign in with Apple, in memory', () => {
	appleSuite(async () => ({}));
});

describe('usernames', () => {
	it('allows plain names and refuses the rest with a reason', () => {
		for (const name of [
			'Ace',
			'Botany',
			'Modest_Mouse',
			'Player_1',
			'abcdefghijklmnopqrst',
			'Guesty'
		]) {
			expect(usernameProblem(name), name).toBeNull();
		}
		for (const name of [
			'',
			'Al',
			'_Al',
			'9lives',
			'two words',
			'émile',
			'a__b',
			'trail_',
			'Bot',
			'MOD_1',
			'GUEST_9',
			'xRiverMindx',
			'TheAdmin',
			'Sh1thead'
		]) {
			expect(usernameProblem(name), name).not.toBeNull();
		}
	});

	it('waits out the cooldown only after a change', () => {
		expect(usernameChangeAt(null, 100)).toBeNull();
		expect(usernameChangeAt(100, 100)).toBe(100 + 30 * 24 * 3600);
		expect(usernameChangeAt(100, 100 + 30 * 24 * 3600 + 1)).toBeNull();
	});
});

describe('signed values', () => {
	it('opens only what it sealed, for the same purpose, before it expires', () => {
		const value = seal(SECRET, 'a', { x: 1 }, 200);
		expect(unseal(SECRET, 'a', value, 100)).toEqual({ x: 1, exp: 200 });
		expect(unseal(SECRET, 'b', value, 100)).toBeNull();
		expect(unseal(SECRET, 'a', value, 201)).toBeNull();
		expect(unseal(Buffer.from('another-secret-another-secret-an'), 'a', value, 100)).toBeNull();
		const [body, mac] = value.split('.');
		const forged = Buffer.from(JSON.stringify({ x: 2, exp: 200 })).toString('base64url');
		expect(unseal(SECRET, 'a', `${forged}.${mac}`, 100)).toBeNull();
		expect(unseal(SECRET, 'a', body, 100)).toBeNull();
		expect(unseal(SECRET, 'a', 42, 100)).toBeNull();
	});

	it('keeps return paths on this site', () => {
		expect(safeReturn('/hands')).toBe('/hands');
		expect(safeReturn('/table/abc?x=1')).toBe('/table/abc?x=1');
		for (const bad of [
			null,
			'',
			'hands',
			'//evil.example',
			'/\\evil',
			'https://evil.example',
			'/a b',
			`/${'x'.repeat(300)}`
		]) {
			expect(safeReturn(bad), String(bad)).toBe('/profile');
		}
	});
});

describe('the Google client from the environment', () => {
	it('is off without both values, and on with them', () => {
		expect(googleFromEnv({})).toBeNull();
		expect(() => googleFromEnv({ RIVERMIND_GOOGLE_CLIENT_ID: 'id' })).toThrow();
		expect(() =>
			googleFromEnv({ RIVERMIND_GOOGLE_CLIENT_ID: 'id', RIVERMIND_GOOGLE_CLIENT_SECRET: 's' })
		).toThrow(/ORIGIN/);
		const config = googleFromEnv({
			RIVERMIND_GOOGLE_CLIENT_ID: 'id',
			RIVERMIND_GOOGLE_CLIENT_SECRET: 's',
			ORIGIN: 'https://rivermindpoker.com'
		});
		expect(config).toMatchObject({
			clientId: 'id',
			redirectUri: 'https://rivermindpoker.com/api/auth/google/callback',
			authUrl: 'https://accounts.google.com/o/oauth2/v2/auth',
			issuers: ['https://accounts.google.com', 'accounts.google.com']
		});
	});
});

describe('the Apple client from the environment', () => {
	it('is off without its values, refuses some of them, and reads the key as PEM or base64', () => {
		expect(appleFromEnv({})).toBeNull();
		expect(() => appleFromEnv({ RIVERMIND_APPLE_CLIENT_ID: 'com.rivermindpoker.app' })).toThrow();
		const pem = generateKeyPairSync('ec', { namedCurve: 'prime256v1' })
			.privateKey.export({ format: 'pem', type: 'pkcs8' })
			.toString();
		const base = {
			RIVERMIND_APPLE_CLIENT_ID: 'com.rivermindpoker.app',
			RIVERMIND_APPLE_TEAM_ID: 'TEAM123456',
			RIVERMIND_APPLE_KEY_ID: 'KEY1234567'
		};
		for (const key of [pem, pem.replaceAll('\n', '\\n'), Buffer.from(pem).toString('base64')]) {
			const config = appleFromEnv({ ...base, RIVERMIND_APPLE_PRIVATE_KEY: key });
			expect(config?.key.asymmetricKeyType).toBe('ec');
			expect(config?.tokenUrl).toBe('https://appleid.apple.com/auth/token');
		}
	});
});
