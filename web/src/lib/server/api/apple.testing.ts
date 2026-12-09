/**
 * Sign in with Apple (D-42) through the HTTP API, against a stand-in for Apple's
 * endpoints: it signs identity tokens with its own RSA key, publishes the key, redeems
 * authorization codes for refresh tokens (checking the ES256 client secret) and records
 * what is revoked. `signin.spec.ts` runs the suite in memory and `signin.db.spec.ts` on
 * PostgreSQL.
 */
import { createHash, createSign, generateKeyPairSync, randomBytes, verify } from 'node:crypto';
import { expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { createApi } from './api.ts';
import type { AppleConfig } from './apple.ts';
import { UNLIMITED } from './safety.ts';
import { Site, type SiteOptions } from './site.ts';
import type { Stores } from './signin.testing.ts';

const SECRET = Buffer.from('test-secret-test-secret-test-sec');
const BASE = 'http://testserver';
const ISSUER = 'https://appleid.example.test';
const BUNDLE = 'com.rivermindpoker.app';

export class FakeApple {
	readonly kid = 'apple-key-1';
	private readonly keys = generateKeyPairSync('rsa', { modulusLength: 2048 });
	/** The team's Sign in with Apple key, whose public half checks client secrets. */
	private readonly teamKey = generateKeyPairSync('ec', { namedCurve: 'prime256v1' });
	private readonly codes = new Map<string, string>();
	/** Refresh tokens handed out, and those revoked. */
	readonly issued = new Map<string, string>();
	readonly revoked: string[] = [];
	now: () => number = () => Date.now() / 1000;
	base = 'https://apple.example.test';

	config(): AppleConfig {
		return {
			clientId: BUNDLE,
			teamId: 'TEAM123456',
			keyId: 'SIWAKEY123',
			key: this.teamKey.privateKey,
			tokenUrl: `${this.base}/auth/token`,
			revokeUrl: `${this.base}/auth/revoke`,
			jwksUrl: `${this.base}/auth/keys`,
			issuers: [ISSUER]
		};
	}

	/** What Apple's sheet gives the app when `subject` signs in with `nonce`. */
	signIn(
		subject: string,
		nonce: string,
		claims: Record<string, unknown> = {}
	): { identity_token: string; authorization_code: string; nonce: string } {
		const now = Math.floor(this.now());
		const part = (value: object) => Buffer.from(JSON.stringify(value)).toString('base64url');
		const signed = `${part({ alg: 'RS256', kid: this.kid })}.${part({
			iss: ISSUER,
			aud: BUNDLE,
			exp: now + 600,
			iat: now,
			sub: subject,
			nonce: createHash('sha256').update(nonce).digest('hex'),
			nonce_supported: true,
			...claims
		})}`;
		const signature = createSign('RSA-SHA256').update(signed).sign(this.keys.privateKey);
		const code = randomBytes(12).toString('hex');
		this.codes.set(code, subject);
		return {
			identity_token: `${signed}.${signature.toString('base64url')}`,
			authorization_code: code,
			nonce
		};
	}

	/** A client secret is an ES256 JWT for this team and app, signed with the team's key. */
	private secretIsGood(secret: string | null): boolean {
		if (!secret) return false;
		const [header, claims, signature] = secret.split('.');
		const ok = verify(
			'sha256',
			Buffer.from(`${header}.${claims}`),
			{ key: this.teamKey.publicKey, dsaEncoding: 'ieee-p1363' },
			Buffer.from(signature, 'base64url')
		);
		const body = JSON.parse(Buffer.from(claims, 'base64url').toString()) as Record<string, unknown>;
		const head = JSON.parse(Buffer.from(header, 'base64url').toString()) as Record<string, unknown>;
		return (
			ok &&
			head.kid === 'SIWAKEY123' &&
			body.iss === 'TEAM123456' &&
			body.sub === BUNDLE &&
			body.aud === 'https://appleid.apple.com'
		);
	}

	readonly fetch = async (input: string, init?: RequestInit): Promise<Response> => {
		const url = new URL(input);
		if (url.pathname === '/auth/keys') {
			return Response.json({
				keys: [{ ...this.keys.publicKey.export({ format: 'jwk' }), kid: this.kid, alg: 'RS256' }]
			});
		}
		const form = new URLSearchParams(String(init?.body ?? ''));
		if (form.get('client_id') !== BUNDLE || !this.secretIsGood(form.get('client_secret'))) {
			return Response.json({ error: 'invalid_client' }, { status: 400 });
		}
		if (url.pathname === '/auth/token') {
			const subject = this.codes.get(form.get('code') ?? '');
			if (!subject) return Response.json({ error: 'invalid_grant' }, { status: 400 });
			this.codes.delete(form.get('code')!);
			const token = `rt-${randomBytes(8).toString('hex')}`;
			this.issued.set(token, subject);
			return Response.json({ refresh_token: token, id_token: 'unused' });
		}
		if (url.pathname === '/auth/revoke') {
			this.revoked.push(form.get('token') ?? '');
			return new Response(null, { status: 200 });
		}
		return new Response(null, { status: 404 });
	};
}

export function appleHarness(stores: Partial<SiteOptions>, offered = true) {
	const apple = new FakeApple();
	let now = 1_800_000_000;
	apple.now = () => now;
	const site = new Site({
		secret: SECRET,
		limits: UNLIMITED,
		clock: () => now,
		apple: offered ? apple.config() : null,
		fetch: apple.fetch,
		...stores
	});
	const api = createApi(site, { fetch: apple.fetch });

	/** The app: its session cookie, kept as URLSession keeps it. */
	class App {
		cookie = '';

		async request(method: string, url: string, body?: unknown): Promise<Response> {
			const headers = new Headers({ host: 'testserver', 'rivermind-client': 'ios/25' });
			if (this.cookie) headers.set('cookie', this.cookie);
			const response = await api(
				new Request(BASE + url, {
					method,
					headers,
					body: body === undefined ? null : JSON.stringify(body)
				}),
				{ peer: '127.0.0.1' }
			);
			for (const line of response.headers.getSetCookie()) {
				const pair = line.split('; ')[0];
				if (pair.startsWith('rm_session=')) this.cookie = pair;
			}
			return response;
		}

		async json<T>(method: string, url: string, body?: unknown): Promise<T> {
			const response = await this.request(method, url, body);
			expect(response.status, `${method} ${url}`).toBeLessThan(300);
			return (await response.json()) as T;
		}
	}

	return { site, apple, App, advance: (seconds: number) => (now += seconds) };
}

const nonce = () => randomBytes(16).toString('hex');

export function appleSuite(stores: Stores): void {
	it('offers Apple beside Google only with its key, and refuses it without', async () => {
		const off = appleHarness(await stores(), false);
		const app = new off.App();
		expect((await app.json<p.ConfigResponse>('GET', '/api/config')).sign_in).toEqual([]);
		await app.json('POST', '/api/session');
		const refused = await app.request(
			'POST',
			'/api/auth/apple',
			off.apple.signIn('sub-1', nonce())
		);
		expect(refused.status).toBe(404);

		const on = appleHarness(await stores());
		expect((await new on.App().json<p.ConfigResponse>('GET', '/api/config')).sign_in).toEqual([
			'apple'
		]);
	});

	it('upgrades the app’s guest, keeps a refresh token and signs the same person in again', async () => {
		const { App, apple, site } = appleHarness(await stores());
		const phone = new App();
		const guest = await phone.json<p.SessionResponse>('POST', '/api/session');
		const account = await phone.json<p.AccountResponse>(
			'POST',
			'/api/auth/apple',
			apple.signIn('apple-sub-1', nonce())
		);
		expect(account).toMatchObject({ signed_in: true, provider: 'apple', name: guest.name });
		expect(await site.accounts.find('apple', 'apple-sub-1')).toBe(guest.player_id);
		const kept = await site.accounts.token(guest.player_id);
		expect(kept?.provider).toBe('apple');
		expect(apple.issued.get(kept!.token)).toBe('apple-sub-1');

		// Another phone signs in as the same person and becomes that player.
		const other = new App();
		await other.json('POST', '/api/session');
		const again = await other.json<p.AccountResponse>(
			'POST',
			'/api/auth/apple',
			apple.signIn('apple-sub-1', nonce())
		);
		expect(again).toMatchObject({ signed_in: true, provider: 'apple', name: guest.name });
		const session = await other.json<p.SessionResponse>('POST', '/api/session');
		expect(session.player_id).toBe(guest.player_id);
		const newer = await site.accounts.token(guest.player_id);
		expect(newer!.token).not.toBe(kept!.token);
	});

	it('refuses a token for another app, an old one, a wrong nonce or one used twice', async () => {
		const { App, apple, advance } = appleHarness(await stores());
		const phone = new App();
		await phone.json('POST', '/api/session');
		const n = nonce();
		const cases = [
			{ ...apple.signIn('s', n, { aud: 'com.example.other' }) },
			{ ...apple.signIn('s', n, { iss: 'https://accounts.google.com' }) },
			{ ...apple.signIn('s', n), nonce: nonce() },
			{ ...apple.signIn('s', n, { exp: 1_000 }) }
		];
		for (const asked of cases) {
			expect((await phone.request('POST', '/api/auth/apple', asked)).status).toBe(400);
		}
		const good = apple.signIn('s', n);
		expect((await phone.request('POST', '/api/auth/apple', good)).status).toBe(200);
		expect((await phone.request('POST', '/api/auth/apple', good)).status).toBe(400);
		advance(60);
		expect(
			(await phone.request('POST', '/api/auth/apple', { ...good, nonce: 'short' })).status
		).toBe(400);
	});

	it('revokes the Apple sign-in when the account is deleted', async () => {
		const { App, apple, site } = appleHarness(await stores());
		const phone = new App();
		const guest = await phone.json<p.SessionResponse>('POST', '/api/session');
		await phone.json('POST', '/api/auth/apple', apple.signIn('apple-sub-2', nonce()));
		const kept = await site.accounts.token(guest.player_id);
		const deleted = await phone.request('DELETE', '/api/guest', { confirm: true });
		expect(deleted.status).toBeLessThan(300);
		expect(apple.revoked).toEqual([kept!.token]);
		expect(await site.accounts.find('apple', 'apple-sub-2')).toBeNull();
	});
}
