/**
 * Accounts, sign-in and usernames (P11.1), through the HTTP API against the
 * stand-in provider of `oidc.testing.ts`. `signin.spec.ts` runs these in memory and
 * `signin.db.spec.ts` on PostgreSQL.
 */
import { expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { USERNAME_COOLDOWN_SECONDS } from './accounts.ts';
import { createApi } from './api.ts';
import { COOKIE_NAME } from './auth.ts';
import { pkceChallenge, randomToken } from './google.ts';
import { FakeProvider } from './oidc.testing.ts';
import { UNLIMITED } from './safety.ts';
import { APP_CALLBACK, SIGN_IN_COOKIE } from './signin.ts';
import { Site, type SiteOptions } from './site.ts';
import { STARTING_GRANT } from './wallet.ts';

const SECRET = Buffer.from('test-secret-test-secret-test-sec');
const BASE = 'http://testserver';

/** The site's stores for one test: in memory, or on a database. */
export type Stores = () => Promise<Partial<SiteOptions>>;

export function harness(stores: Partial<SiteOptions>, offered = true) {
	const provider = new FakeProvider();
	let now = 1_800_000_000;
	provider.now = () => now;
	const site = new Site({
		secret: SECRET,
		limits: UNLIMITED,
		clock: () => now,
		google: offered ? provider.config(BASE) : null,
		...stores
	});
	const api = createApi(site, { fetch: provider.fetch });

	async function send(method: string, url: string, cookie: string, body?: unknown) {
		const headers = new Headers({ host: 'testserver' });
		if (cookie) headers.set('cookie', cookie);
		const target = url.startsWith('http') ? url : BASE + url;
		return api(
			new Request(target, {
				method,
				headers,
				body: body === undefined ? null : JSON.stringify(body)
			}),
			{ peer: '127.0.0.1' }
		);
	}

	/** A browser: its cookies, kept as a browser keeps them. */
	class Browser {
		jar = new Map<string, string>();

		get cookie(): string {
			return [...this.jar].map(([k, v]) => `${k}=${v}`).join('; ');
		}

		keep(response: Response): Response {
			for (const line of response.headers.getSetCookie()) {
				const [pair, ...attrs] = line.split('; ');
				const eq = pair.indexOf('=');
				const name = pair.slice(0, eq);
				const value = pair.slice(eq + 1);
				if (attrs.includes('Max-Age=0') || !value) this.jar.delete(name);
				else this.jar.set(name, value);
			}
			return response;
		}

		async request(method: string, url: string, body?: unknown): Promise<Response> {
			return this.keep(await send(method, url, this.cookie, body));
		}

		async json<T>(method: string, url: string, body?: unknown): Promise<T> {
			const response = await this.request(method, url, body);
			expect(response.status, `${method} ${url}`).toBeLessThan(300);
			return (await response.json()) as T;
		}

		session(): Promise<p.SessionResponse> {
			return this.json('POST', '/api/session');
		}

		account(): Promise<p.AccountResponse> {
			return this.json('GET', '/api/account');
		}

		/** Sign in as Google account `subject`: where the browser lands afterwards. */
		async signIn(subject: string, returnTo = '/profile'): Promise<URL> {
			const start = await this.request(
				'GET',
				`/api/auth/google/start?return=${encodeURIComponent(returnTo)}`
			);
			expect(start.status).toBe(302);
			const back = provider.approve(start.headers.get('location')!, subject);
			const done = await this.request('GET', back);
			expect(done.status).toBe(302);
			return new URL(done.headers.get('location')!, BASE);
		}
	}

	return {
		site,
		provider,
		send,
		Browser,
		advance: (seconds: number) => (now += seconds)
	};
}

export function signInSuite(stores: Stores): void {
	async function setup(offered = true) {
		return harness(await stores(), offered);
	}

	it('offers no sign-in without a client, and guests play as before', async () => {
		const { Browser } = await setup(false);
		const browser = new Browser();
		const config = await browser.json<p.ConfigResponse>('GET', '/api/config');
		expect(config.sign_in).toEqual([]);
		const guest = await browser.session();
		expect(guest).toMatchObject({ created: true, signed_in: false, username: null });
		const start = await browser.request('GET', '/api/auth/google/start');
		expect(start.status).toBe(302);
		expect(start.headers.get('location')).toBe('/profile?sign_in_error=unavailable');
		const app = await browser.request(
			'GET',
			`/api/auth/google/start?app_challenge=${'a'.repeat(43)}`
		);
		expect(app.status).toBe(404);
		expect(await browser.account()).toMatchObject({ signed_in: false, sign_in: [] });
	});

	it('upgrades the guest who signs in, keeping their chips and player', async () => {
		const { Browser, provider } = await setup();
		const browser = new Browser();
		expect((await browser.json<p.ConfigResponse>('GET', '/api/config')).sign_in).toEqual([
			'google'
		]);
		const guest = await browser.session();
		expect(guest.balance).toBe(STARTING_GRANT);

		const start = await browser.request('GET', '/api/auth/google/start?return=/hands');
		const location = new URL(start.headers.get('location')!);
		expect(location.origin + location.pathname).toBe(`${provider.base}/authorize`);
		expect(location.searchParams.get('scope')).toBe('openid');
		expect(location.searchParams.get('client_id')).toBe(provider.clientId);
		expect(location.searchParams.get('redirect_uri')).toBe(`${BASE}/api/auth/google/callback`);
		const flow = start.headers.getSetCookie().find((c) => c.startsWith(SIGN_IN_COOKIE))!;
		expect(flow).toMatch(/HttpOnly; Max-Age=600; Path=\/api\/auth\/google; SameSite=lax/);

		const done = await browser.request(
			'GET',
			provider.approve(location.toString(), 'alice-google')
		);
		expect(done.headers.get('location')).toBe('/hands?signed_in=upgraded');
		expect(browser.jar.has(SIGN_IN_COOKIE)).toBe(false);
		const after = await browser.session();
		expect(after).toMatchObject({
			player_id: guest.player_id,
			name: guest.name,
			balance: STARTING_GRANT,
			signed_in: true,
			username: null
		});
		const account = await browser.account();
		expect(account).toMatchObject({ signed_in: true, provider: 'google', username: null });
		expect(account.since).toBeGreaterThan(0);
	});

	it('signs in as the same player on another device, leaving that device’s guest alone', async () => {
		const { Browser, site } = await setup();
		const desktop = new Browser();
		const alice = await desktop.session();
		await desktop.signIn('alice-google');

		const phone = new Browser();
		const phoneGuest = await phone.session();
		expect(phoneGuest.player_id).not.toBe(alice.player_id);
		const landed = await phone.signIn('alice-google');
		expect(landed.searchParams.get('signed_in')).toBe('returning');
		const now = await phone.session();
		expect(now.player_id).toBe(alice.player_id);
		expect(now.signed_in).toBe(true);
		// The phone's guest is untouched: a player of its own with its own chips, not merged.
		expect(await site.player(phoneGuest.player_id)).not.toBeNull();
		expect(await site.wallet.balance(phoneGuest.player_id)).toBe(STARTING_GRANT);
		expect(await site.accounts.of(phoneGuest.player_id)).toBeNull();
	});

	it('makes a new player when a signed-in device signs in to another account', async () => {
		const { Browser } = await setup();
		const browser = new Browser();
		const alice = await browser.session();
		await browser.signIn('alice-google');
		const landed = await browser.signIn('bob-google');
		expect(landed.searchParams.get('signed_in')).toBe('new');
		const bob = await browser.session();
		expect(bob.player_id).not.toBe(alice.player_id);
		expect(bob).toMatchObject({ signed_in: true, balance: STARTING_GRANT });
		// And back: Alice's account is Alice's player.
		await browser.signIn('alice-google');
		expect((await browser.session()).player_id).toBe(alice.player_id);
	});

	it('makes an account for someone signing in with no guest yet', async () => {
		const { Browser } = await setup();
		const browser = new Browser();
		const landed = await browser.signIn('carol-google');
		expect(landed.searchParams.get('signed_in')).toBe('new');
		// Starting grant is paid immediately on sign-in, even before POST /api/session (P12.1).
		const wallet = await browser.json<p.WalletResponse>('GET', '/api/wallet');
		expect(wallet.balance).toBe(STARTING_GRANT);
		expect(wallet.reloads![1].available).toBe(false);
		const carol = await browser.session();
		expect(carol).toMatchObject({ created: false, signed_in: true, balance: STARTING_GRANT });
	});

	it('refuses a sign-in it did not begin, a declined one, and every bad ID token', async () => {
		const { Browser, provider } = await setup();
		const browser = new Browser();
		const guest = await browser.session();
		const original = browser.jar.get(COOKIE_NAME);

		// Back from Google without the flow's cookie (another browser began it).
		const other = new Browser();
		const start = await other.request('GET', '/api/auth/google/start');
		const stolen = provider.approve(start.headers.get('location')!, 'mallory');
		const refused = await browser.request('GET', stolen);
		expect(refused.headers.get('location')).toBe('/profile?sign_in_error=expired');

		// A forged state.
		const mine = await browser.request('GET', '/api/auth/google/start');
		const back = new URL(provider.approve(mine.headers.get('location')!, 'alice'));
		back.searchParams.set('state', 'forged');
		await browser.request('GET', '/api/auth/google/start'); // a fresh flow cookie
		expect((await browser.request('GET', back.toString())).headers.get('location')).toBe(
			'/profile?sign_in_error=expired'
		);

		// Declined at Google.
		const declined = await browser.request('GET', '/api/auth/google/start');
		const answer = await browser.request(
			'GET',
			provider.decline(declined.headers.get('location')!)
		);
		expect(answer.headers.get('location')).toBe('/profile?sign_in_error=cancelled');

		for (const tamper of [
			{ badSignature: true },
			{ aud: 'someone-else' },
			{ iss: 'https://evil.example' },
			{ exp: 1 },
			{ nonce: 'replayed' },
			{ kid: 'unknown-key' },
			{ sub: '' }
		]) {
			provider.tamper = tamper;
			const landed = await browser.signIn('alice');
			expect(landed.pathname + landed.search, JSON.stringify(tamper)).toBe(
				'/profile?sign_in_error=failed'
			);
		}
		provider.tamper = null;
		// Nothing changed: still the same guest, with no account.
		expect(browser.jar.get(COOKIE_NAME)).toBe(original);
		expect(await browser.session()).toMatchObject({ player_id: guest.player_id, signed_in: false });

		// A code is good once.
		const once = await browser.request('GET', '/api/auth/google/start');
		const url = provider.approve(once.headers.get('location')!, 'alice');
		const flowCookie = browser.jar.get(SIGN_IN_COOKIE)!;
		expect((await browser.request('GET', url)).headers.get('location')).toBe(
			'/profile?signed_in=upgraded'
		);
		browser.jar.set(SIGN_IN_COOKIE, flowCookie);
		expect((await browser.request('GET', url)).headers.get('location')).toBe(
			'/profile?sign_in_error=failed'
		);
	});

	it('sends the browser back only to a page of this site', async () => {
		const { Browser } = await setup();
		for (const [asked, landed] of [
			['//evil.example/x', '/profile'],
			['https://evil.example/', '/profile'],
			['/\\evil.example', '/profile'],
			['/hands?x=1', '/hands'],
			['/', '/']
		]) {
			const browser = new Browser();
			const url = await browser.signIn(`person-${asked}`, asked);
			expect(url.origin, asked).toBe(BASE);
			expect(url.pathname, asked).toBe(landed);
		}
	});

	it('lets an account choose a username, unique in any case, with a cooldown', async () => {
		const { Browser, advance } = await setup();
		const guest = new Browser();
		await guest.session();
		const refused = await guest.request('PUT', '/api/account/username', { username: 'Alice' });
		expect(refused.status).toBe(403);

		const alice = new Browser();
		await alice.signIn('alice');
		for (const [name, status] of [
			['ab', 400],
			['1alice', 400],
			['alice smith', 400],
			['Alice__S', 400],
			['Alice_', 400],
			['RiverMindHero', 400],
			['bot_7', 400],
			['Guest', 400],
			['admin_jo', 400],
			['FuckFace', 400],
			['a'.repeat(21), 400]
		] as const) {
			const response = await alice.request('PUT', '/api/account/username', { username: name });
			expect(response.status, name).toBe(status);
			expect(((await response.json()) as p.HttpError).detail).toBeTruthy();
		}
		const chosen = await alice.json<p.AccountResponse>('PUT', '/api/account/username', {
			username: 'Alice_Plays'
		});
		expect(chosen).toMatchObject({ name: 'Alice_Plays', username: 'Alice_Plays' });
		expect(chosen.username_change_at).toBeGreaterThan(0);
		expect(await alice.session()).toMatchObject({ name: 'Alice_Plays', username: 'Alice_Plays' });
		// Botany and Modest are fine: only the reserved words themselves are refused.
		const bob = new Browser();
		await bob.signIn('bob');
		expect(
			(await bob.request('PUT', '/api/account/username', { username: 'alice_plays' })).status
		).toBe(409);
		expect((await bob.request('PUT', '/api/account/username', { username: 'Botany' })).status).toBe(
			200
		);

		// A change of case is free; another name waits out the cooldown.
		expect(
			(
				await alice.json<p.AccountResponse>('PUT', '/api/account/username', {
					username: 'alice_plays'
				})
			).name
		).toBe('alice_plays');
		const early = await alice.request('PUT', '/api/account/username', { username: 'Alicia' });
		expect(early.status).toBe(429);
		expect(((await early.json()) as p.HttpError).detail).toMatch(/30 days/);
		advance(USERNAME_COOLDOWN_SECONDS + 1);
		const later = await alice.json<p.AccountResponse>('PUT', '/api/account/username', {
			username: 'Alicia'
		});
		expect(later).toMatchObject({ name: 'Alicia', username: 'Alicia' });
		// Alice's old name is free again.
		const carol = new Browser();
		await carol.signIn('carol');
		expect(
			(await carol.request('PUT', '/api/account/username', { username: 'Alice_Plays' })).status
		).toBe(200);
	});

	it('signs a device out, and every device out when asked', async () => {
		const { Browser, advance } = await setup();
		const desktop = new Browser();
		const alice = await desktop.session();
		await desktop.signIn('alice');
		const phone = new Browser();
		await phone.signIn('alice');
		advance(5);

		expect((await desktop.request('POST', '/api/account/sign-out', {})).status).toBe(204);
		expect(desktop.jar.has(COOKIE_NAME)).toBe(false);
		const fresh = await desktop.session();
		expect(fresh).toMatchObject({ created: true, signed_in: false });
		expect(fresh.player_id).not.toBe(alice.player_id);
		expect((await phone.session()).player_id).toBe(alice.player_id);
		// A guest has nothing to sign out of.
		expect((await desktop.request('POST', '/api/account/sign-out', {})).status).toBe(400);

		// In the same second as the sign-ins: they end too.
		const laptop = new Browser();
		await laptop.signIn('alice');
		const everywhere = await laptop.request('POST', '/api/account/sign-out', { everywhere: true });
		expect(everywhere.status).toBe(204);
		expect((await phone.request('GET', '/api/wallet')).status).toBe(401);
		// Signing in again works at once, in that same second.
		await phone.signIn('alice');
		expect((await phone.session()).player_id).toBe(alice.player_id);
	});

	it('deletes an account: the identity signs in afresh as someone new', async () => {
		const { Browser, site } = await setup();
		const browser = new Browser();
		const alice = await browser.session();
		await browser.signIn('alice');
		await browser.json('PUT', '/api/account/username', { username: 'AliceGone' });
		const deleted = await browser.request('DELETE', '/api/guest', { confirm: true });
		expect(deleted.status).toBe(200);
		expect(await site.accounts.of(alice.player_id)).toBeNull();
		const landed = await browser.signIn('alice');
		expect(landed.searchParams.get('signed_in')).toBe('new');
		const again = await browser.session();
		expect(again.player_id).not.toBe(alice.player_id);
		expect(again.username).toBeNull();
		// The username went with the old player.
		expect(
			(await browser.request('PUT', '/api/account/username', { username: 'AliceGone' })).status
		).toBe(200);
	});

	it('signs the app in through a hand-off code only its secret redeems, once', async () => {
		const { Browser, provider } = await setup();
		const app = new Browser();
		const guest = await app.session();
		// The web authentication session: a browser with none of the app's cookies.
		const web = new Browser();
		const verifier = randomToken();
		const start = await web.request(
			'GET',
			`/api/auth/google/start?app_challenge=${pkceChallenge(verifier)}`
		);
		const back = await web.request('GET', provider.approve(start.headers.get('location')!, 'dave'));
		const callback = new URL(back.headers.get('location')!);
		expect(`${callback.protocol}//${callback.host}${callback.pathname}`).toBe(APP_CALLBACK);
		expect(web.jar.has(COOKIE_NAME)).toBe(false);
		const code = callback.searchParams.get('code')!;

		expect(
			(await app.request('POST', '/api/auth/app', { code, verifier: randomToken() })).status
		).toBe(400);
		const account = await app.json<p.AccountResponse>('POST', '/api/auth/app', { code, verifier });
		expect(account).toMatchObject({ signed_in: true, provider: 'google', name: guest.name });
		expect((await app.session()).player_id).toBe(guest.player_id);
		expect((await app.request('POST', '/api/auth/app', { code, verifier })).status).toBe(400);

		// A challenge that is not one is refused, not taken for a page's sign-in.
		expect((await web.request('GET', '/api/auth/google/start?app_challenge=short')).status).toBe(
			400
		);

		// A declined sign-in reaches the app as an error.
		const declined = await web.request(
			'GET',
			`/api/auth/google/start?app_challenge=${pkceChallenge(randomToken())}`
		);
		const error = await web.request('GET', provider.decline(declined.headers.get('location')!));
		expect(error.headers.get('location')).toBe(`${APP_CALLBACK}?error=cancelled`);
	});

	it('expires an unredeemed hand-off code and a slow sign-in', async () => {
		const { Browser, provider, advance } = await setup();
		const web = new Browser();
		const verifier = randomToken();
		const start = await web.request(
			'GET',
			`/api/auth/google/start?app_challenge=${pkceChallenge(verifier)}`
		);
		const back = await web.request('GET', provider.approve(start.headers.get('location')!, 'erin'));
		const code = new URL(back.headers.get('location')!).searchParams.get('code')!;
		advance(121);
		const app = new Browser();
		expect((await app.request('POST', '/api/auth/app', { code, verifier })).status).toBe(400);

		const slow = new Browser();
		const begun = await slow.request('GET', '/api/auth/google/start');
		advance(601);
		const late = await slow.request(
			'GET',
			provider.approve(begun.headers.get('location')!, 'erin')
		);
		expect(late.headers.get('location')).toBe('/profile?sign_in_error=expired');
	});

	it('clears a username when moderation renames the player', async () => {
		const { Browser, site } = await setup();
		const browser = new Browser();
		const alice = await browser.session();
		await browser.signIn('alice');
		await browser.json('PUT', '/api/account/username', { username: 'Rude_Name' });
		const renamed = await site.players.rename(alice.player_id);
		expect(renamed.username ?? null).toBeNull();
		expect(renamed.handle).not.toBe('Rude_Name');
		expect((await site.players.get(alice.player_id))?.username ?? null).toBeNull();
	});
}
