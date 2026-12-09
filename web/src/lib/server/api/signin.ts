/**
 * The sign-in flow (P11.1), from the first redirect to Google to the session
 * cookie of the account.
 *
 * On the web: `GET /api/auth/google/start` signs a short-lived `rm_signin`
 * cookie holding the flow's `state`, `nonce` and PKCE verifier and sends the
 * browser to Google; Google sends it back to `GET /api/auth/google/callback`,
 * which checks the state, redeems the code, links or finds the account (see
 * `accounts.ts`), sets `rm_session` and sends the browser back to the page it
 * came from.
 *
 * In the app: the same two steps run in an `ASWebAuthenticationSession`, whose
 * browser has none of the app's cookies. The app sends `app_challenge`, the
 * SHA-256 of a secret it keeps; the callback then, instead of a session, sends
 * the app a short-lived signed hand-off code on its own URL scheme, and the app
 * redeems that code with the secret at `POST /api/auth/app`, with its own
 * session cookie, so its guest is the one upgraded. A code works once, within
 * two minutes, and only with the secret of the app that began the sign-in.
 *
 * Sign in with Apple (D-42) is the app's alone and needs no browser: the app signs in
 * with Apple's own sheet and posts the identity token, the authorization code and the
 * nonce to `POST /api/auth/apple` with its session cookie (`apple.ts`).
 */
import type { PlayerRecord } from './players.ts';
import { safeReturn, seal, unseal, type Provider } from './accounts.ts';
import { sameText } from './auth.ts';
import {
	authorizationUrl,
	KeySet,
	pkceChallenge,
	randomToken,
	redeemCode,
	SignInFailed,
	type Fetch,
	type Identity
} from './google.ts';
import type { Site } from './site.ts';
import { nonceHash, redeemAppleCode, verifyAppleToken } from './apple.ts';

export const SIGN_IN_COOKIE = 'rm_signin';
export const SIGN_IN_COOKIE_PATH = '/api/auth/google';
/** Where the app's web authentication session ends: its own URL scheme (docs/ios.md). */
export const APP_CALLBACK = 'com.rivermindpoker.app://signed-in';
const STATE_SECONDS = 600;
const HANDOFF_SECONDS = 120;
const STATE_PURPOSE = 'signin-state:v1';
const HANDOFF_PURPOSE = 'signin-handoff:v1';

/** What a sign-in did to the player this device was. */
export type SignInOutcome = 'returning' | 'upgraded' | 'new';

export interface Started {
	/** Google's page to send the browser to. */
	location: string;
	/** The signed `rm_signin` cookie's value. */
	cookie: string;
}

export interface Finished {
	identity: Identity & { provider: Provider };
	returnTo: string;
	/** The app's challenge, when the app began this sign-in. */
	app: string | null;
}

/** Checks for an app challenge: PKCE's S256 shape, 43 base64url characters. */
export function isChallenge(value: string | null | undefined): value is string {
	return typeof value === 'string' && /^[A-Za-z0-9_-]{43}$/.test(value);
}

export class SignIn {
	readonly site: Site;
	private readonly fetch: Fetch;
	private readonly keys: KeySet | null;
	private readonly appleKeys: KeySet | null;
	/** Hand-off codes already redeemed, until they expire. */
	private readonly redeemed = new Map<string, number>();
	/** Apple nonces already used, until their tokens could no longer be accepted. */
	private readonly appleNonces = new Map<string, number>();

	constructor(site: Site, fetch: Fetch = (input, init) => globalThis.fetch(input, init)) {
		this.site = site;
		this.fetch = fetch;
		this.keys = site.google ? new KeySet(site.google.jwksUrl, fetch, site.clock) : null;
		this.appleKeys = site.apple ? new KeySet(site.apple.jwksUrl, fetch, site.clock) : null;
	}

	/** Whether the app may sign in with Apple here (D-42). */
	get appleOffered(): boolean {
		return this.site.apple !== null;
	}

	/**
	 * Check a sign-in with Apple from the app: its identity token, made for the SHA-256 of
	 * `nonce`, which may be used once. Returns whom it names and, when Apple gives one for
	 * the authorization code, the refresh token that revokes it when the account is deleted.
	 */
	async apple(
		identityToken: string,
		code: string | null,
		nonce: string
	): Promise<{ identity: Finished['identity']; token: string | null }> {
		const config = this.site.apple;
		if (!config || !this.appleKeys) {
			throw new SignInFailed('unavailable', 'Sign in with Apple is not offered here.');
		}
		const now = this.site.clock();
		for (const [key, until] of this.appleNonces) if (until < now) this.appleNonces.delete(key);
		const used = nonceHash(nonce);
		if (this.appleNonces.has(used))
			throw new SignInFailed('expired', 'That sign-in was already used.');
		const identity = await verifyAppleToken(config, this.appleKeys, identityToken, nonce, now);
		// Apple's identity tokens live ten minutes; keep the nonce a little longer.
		this.appleNonces.set(used, now + 900);
		const token = code ? await redeemAppleCode(config, this.fetch, code, now) : null;
		return { identity: { ...identity, provider: 'apple' }, token };
	}

	get offered(): boolean {
		return this.site.google !== null;
	}

	/** Begin a sign-in. Throws when none is offered. */
	start(returnTo: string | null, appChallenge: string | null): Started {
		const config = this.site.google;
		if (!config) throw new SignInFailed('unavailable', 'Sign-in is not offered here.');
		const sign = { state: randomToken(), nonce: randomToken(), verifier: randomToken() };
		const cookie = seal(
			this.site.secret,
			STATE_PURPOSE,
			{ ...sign, ret: safeReturn(returnTo), app: isChallenge(appChallenge) ? appChallenge : null },
			this.site.clock() + STATE_SECONDS
		);
		return { location: authorizationUrl(config, sign), cookie };
	}

	/** Check what Google sent back against the `rm_signin` cookie, and redeem the code. */
	async finish(params: URLSearchParams, cookie: string | undefined): Promise<Finished> {
		const config = this.site.google;
		if (!config || !this.keys)
			throw new SignInFailed('unavailable', 'Sign-in is not offered here.');
		const now = this.site.clock();
		const flow = unseal(this.site.secret, STATE_PURPOSE, cookie, now);
		if (!flow) throw new SignInFailed('expired', 'The sign-in took too long or began elsewhere.');
		const returnTo = safeReturn(typeof flow.ret === 'string' ? flow.ret : null);
		const app = isChallenge(flow.app as string | null) ? (flow.app as string) : null;
		const fail = (reason: string, message: string) =>
			Object.assign(new SignInFailed(reason, message), { returnTo, app });
		const state = params.get('state') ?? '';
		if (typeof flow.state !== 'string' || !sameText(state, flow.state)) {
			throw fail('expired', 'The sign-in does not match the one this browser began.');
		}
		if (params.get('error')) throw fail('cancelled', 'The sign-in was cancelled.');
		const code = params.get('code');
		if (!code || code.length > 2000) throw fail('failed', 'Google sent no code.');
		try {
			const identity = await redeemCode(
				config,
				this.keys,
				this.fetch,
				code,
				{ nonce: String(flow.nonce), verifier: String(flow.verifier) },
				now
			);
			return { identity: { ...identity, provider: 'google' }, returnTo, app };
		} catch (error) {
			if (error instanceof SignInFailed) throw fail('failed', error.message);
			throw fail('failed', error instanceof Error ? error.message : String(error));
		}
	}

	/** A hand-off code for the app, which only the secret behind `challenge` redeems. */
	handoff(identity: Finished['identity'], challenge: string): string {
		return seal(
			this.site.secret,
			HANDOFF_PURPOSE,
			{ p: identity.provider, s: identity.subject, c: challenge, n: randomToken(12) },
			this.site.clock() + HANDOFF_SECONDS
		);
	}

	/** The identity behind a hand-off code, once, for the app holding its secret; else null. */
	redeemHandoff(code: string, verifier: string): Finished['identity'] | null {
		const now = this.site.clock();
		for (const [key, until] of this.redeemed) if (until < now) this.redeemed.delete(key);
		const sealed = unseal(this.site.secret, HANDOFF_PURPOSE, code, now);
		if (!sealed || typeof sealed.s !== 'string' || typeof sealed.n !== 'string') return null;
		if (sealed.p !== 'google' || typeof sealed.c !== 'string') return null;
		if (!sameText(pkceChallenge(verifier), sealed.c)) return null;
		if (this.redeemed.has(sealed.n)) return null;
		this.redeemed.set(sealed.n, Number(sealed.exp));
		return { provider: 'google', issuer: '', subject: sealed.s };
	}

	/**
	 * The player an identity signs in as. A known account is that account's player. A
	 * new one links the player this device already is, when that player is a guest: the
	 * guest becomes the account with everything it has. Otherwise, as when the device is
	 * already signed in to another account, it is a new player. Never merges two players.
	 */
	async resolve(
		identity: Finished['identity'],
		current: PlayerRecord | null,
		token: string | null = null
	): Promise<{ player: PlayerRecord; outcome: SignInOutcome }> {
		const { provider, subject } = identity;
		const accounts = this.site.accounts;
		for (let attempt = 0; attempt < 3; attempt++) {
			const known = await accounts.find(provider, subject);
			if (known) {
				const player = await this.site.player(known);
				if (player) {
					await accounts.keepToken(provider, subject, token);
					return { player, outcome: 'returning' };
				}
			}
			if (current && !(await accounts.of(current.playerId))) {
				if (await accounts.link(current.playerId, provider, subject, token)) {
					return { player: current, outcome: 'upgraded' };
				}
				continue; // Linked meanwhile, by another sign-in: look again.
			}
			const made = await this.site.players.create();
			if (await accounts.link(made.playerId, provider, subject, token)) {
				await this.site.wallet.visit(made.playerId, this.site.clock());
				return { player: made, outcome: 'new' };
			}
		}
		throw new SignInFailed('failed', 'The account could not be made; try again.');
	}
}
