/**
 * Sign in with Google (P11.1): OpenID Connect's authorization code flow with
 * PKCE (`S256`), a `state` and a `nonce`, as a confidential web client.
 *
 * Only the `openid` scope is asked for, so Google's answer names the person by
 * its account number (`sub`) alone: the site never sees their email address,
 * name or picture, and keeps nothing from Google but that number (Q-6). The ID
 * token comes straight from Google's token endpoint over TLS and is checked
 * all the same: its RS256 signature against Google's published keys, its
 * issuer, its audience, its age and the nonce this sign-in sent.
 *
 * Nothing here runs unless the server is given a client: `googleFromEnv`
 * returns null without `RIVERMIND_GOOGLE_CLIENT_ID` and
 * `RIVERMIND_GOOGLE_CLIENT_SECRET`, and the site then offers no sign-in. The
 * endpoints can be pointed elsewhere for the tests' own provider.
 */
import { createHash, createPublicKey, randomBytes, verify } from 'node:crypto';

export const GOOGLE_ISSUERS = ['https://accounts.google.com', 'accounts.google.com'];

export interface GoogleConfig {
	clientId: string;
	clientSecret: string;
	/** Where Google sends the browser back: this site's `/api/auth/google/callback`. */
	redirectUri: string;
	authUrl: string;
	tokenUrl: string;
	jwksUrl: string;
	/** The `iss` values an ID token may carry. */
	issuers: readonly string[];
}

type Env = Readonly<Record<string, string | undefined>>;

/**
 * The Google client from the environment, or null when none is configured:
 *   RIVERMIND_GOOGLE_CLIENT_ID, RIVERMIND_GOOGLE_CLIENT_SECRET   both, or neither
 *   RIVERMIND_PUBLIC_ORIGIN (else ORIGIN)   the site's origin, for the redirect URI
 *   RIVERMIND_GOOGLE_AUTH_URL, _TOKEN_URL, _JWKS_URL, _ISSUER   another provider, for tests
 */
export function googleFromEnv(env: Env): GoogleConfig | null {
	const clientId = env.RIVERMIND_GOOGLE_CLIENT_ID?.trim();
	const clientSecret = env.RIVERMIND_GOOGLE_CLIENT_SECRET?.trim();
	if (!clientId && !clientSecret) return null;
	if (!clientId || !clientSecret) {
		throw new Error('RIVERMIND_GOOGLE_CLIENT_ID and RIVERMIND_GOOGLE_CLIENT_SECRET go together');
	}
	const origin = (env.RIVERMIND_PUBLIC_ORIGIN ?? env.ORIGIN ?? '').trim().replace(/\/+$/, '');
	if (!/^https?:\/\/[^/]+$/.test(origin)) {
		throw new Error(
			'Sign in with Google needs RIVERMIND_PUBLIC_ORIGIN or ORIGIN, such as https://rivermindpoker.com'
		);
	}
	return {
		clientId,
		clientSecret,
		redirectUri: `${origin}/api/auth/google/callback`,
		authUrl: env.RIVERMIND_GOOGLE_AUTH_URL ?? 'https://accounts.google.com/o/oauth2/v2/auth',
		tokenUrl: env.RIVERMIND_GOOGLE_TOKEN_URL ?? 'https://oauth2.googleapis.com/token',
		jwksUrl: env.RIVERMIND_GOOGLE_JWKS_URL ?? 'https://www.googleapis.com/oauth2/v3/certs',
		issuers: env.RIVERMIND_GOOGLE_ISSUER ? [env.RIVERMIND_GOOGLE_ISSUER] : GOOGLE_ISSUERS
	};
}

/** A URL-safe random string of `bytes` random bytes. */
export function randomToken(bytes = 32): string {
	return randomBytes(bytes).toString('base64url');
}

/** PKCE's `S256` challenge of a verifier (RFC 7636). */
export function pkceChallenge(verifier: string): string {
	return createHash('sha256').update(verifier, 'ascii').digest('base64url');
}

/** Where to send the browser to sign in. */
export function authorizationUrl(
	config: GoogleConfig,
	sign: { state: string; nonce: string; verifier: string }
): string {
	const url = new URL(config.authUrl);
	url.search = new URLSearchParams({
		client_id: config.clientId,
		redirect_uri: config.redirectUri,
		response_type: 'code',
		scope: 'openid',
		state: sign.state,
		nonce: sign.nonce,
		code_challenge: pkceChallenge(sign.verifier),
		code_challenge_method: 'S256',
		prompt: 'select_account'
	}).toString();
	return url.toString();
}

/** Why a sign-in failed, as the page and the app are told. */
export class SignInFailed extends Error {
	readonly reason: string;
	constructor(reason: string, message: string) {
		super(message);
		this.reason = reason;
	}
}

export type Fetch = (input: string, init?: RequestInit) => Promise<Response>;

interface Jwk extends globalThis.JsonWebKey {
	kid?: string;
	alg?: string;
	use?: string;
}

/** A provider's signing keys (Google's, or Apple's: apple.ts), fetched when a token names one not yet known and kept an hour. */
export class KeySet {
	private keys = new Map<string, Jwk>();
	private fetchedAt = -Infinity;
	private readonly url: string;
	private readonly fetch: Fetch;
	private readonly clock: () => number;

	constructor(url: string, fetch: Fetch, clock: () => number) {
		this.url = url;
		this.fetch = fetch;
		this.clock = clock;
	}

	async key(kid: string): Promise<Jwk | null> {
		const age = this.clock() - this.fetchedAt;
		// A key not yet known fetches the set again at most once a minute, so tokens
		// naming made-up keys cannot make many requests.
		if (age >= 3600 || (!this.keys.has(kid) && age >= 60)) await this.refresh();
		return this.keys.get(kid) ?? null;
	}

	private async refresh(): Promise<void> {
		this.fetchedAt = this.clock();
		const response = await this.fetch(this.url, { signal: AbortSignal.timeout(10_000) });
		if (!response.ok) throw new SignInFailed('provider', `signing keys: ${response.status}`);
		const body = (await response.json()) as { keys?: Jwk[] };
		this.keys = new Map((body.keys ?? []).filter((k) => k.kid).map((k) => [k.kid!, k]));
	}
}

function decodePart(part: string): Record<string, unknown> {
	const value = JSON.parse(Buffer.from(part, 'base64url').toString('utf8')) as unknown;
	if (typeof value !== 'object' || value === null || Array.isArray(value))
		throw new Error('not an object');
	return value as Record<string, unknown>;
}

/** A checked ID token's claims that matter here. */
export interface Identity {
	issuer: string;
	subject: string;
}

/** Check an ID token and return whom it names, or throw {@link SignInFailed}. */
export async function verifyIdToken(
	config: Pick<GoogleConfig, 'clientId' | 'issuers'>,
	keys: KeySet,
	token: string,
	nonce: string,
	now: number
): Promise<Identity> {
	const bad = (why: string) => new SignInFailed('token', `ID token: ${why}`);
	const parts = token.split('.');
	if (parts.length !== 3) throw bad('not a JWT');
	let header: Record<string, unknown>;
	let claims: Record<string, unknown>;
	try {
		header = decodePart(parts[0]);
		claims = decodePart(parts[1]);
	} catch {
		throw bad('unreadable');
	}
	if (header.alg !== 'RS256' || typeof header.kid !== 'string') throw bad('not RS256');
	const jwk = await keys.key(header.kid);
	if (!jwk) throw bad('unknown key');
	const signed = verify(
		'sha256',
		Buffer.from(`${parts[0]}.${parts[1]}`, 'ascii'),
		createPublicKey({ key: jwk, format: 'jwk' }),
		Buffer.from(parts[2], 'base64url')
	);
	if (!signed) throw bad('bad signature');
	if (typeof claims.iss !== 'string' || !config.issuers.includes(claims.iss)) throw bad('issuer');
	const audience = Array.isArray(claims.aud) ? claims.aud : [claims.aud];
	if (!audience.includes(config.clientId)) throw bad('audience');
	if (audience.length > 1 && claims.azp !== config.clientId) throw bad('authorized party');
	if (typeof claims.exp !== 'number' || claims.exp < now - 60) throw bad('expired');
	if (typeof claims.iat !== 'number' || claims.iat > now + 300) throw bad('issued in the future');
	if (claims.nonce !== nonce) throw bad('nonce');
	if (typeof claims.sub !== 'string' || !claims.sub || claims.sub.length > 255)
		throw bad('subject');
	return { issuer: claims.iss, subject: claims.sub };
}

/** Exchange an authorization code for an ID token and check it. */
export async function redeemCode(
	config: GoogleConfig,
	keys: KeySet,
	fetch: Fetch,
	code: string,
	sign: { nonce: string; verifier: string },
	now: number
): Promise<Identity> {
	const response = await fetch(config.tokenUrl, {
		method: 'POST',
		headers: { 'content-type': 'application/x-www-form-urlencoded', accept: 'application/json' },
		body: new URLSearchParams({
			grant_type: 'authorization_code',
			code,
			redirect_uri: config.redirectUri,
			client_id: config.clientId,
			client_secret: config.clientSecret,
			code_verifier: sign.verifier
		}).toString(),
		signal: AbortSignal.timeout(10_000)
	});
	if (!response.ok) throw new SignInFailed('provider', `token endpoint: ${response.status}`);
	const body = (await response.json()) as { id_token?: unknown };
	if (typeof body.id_token !== 'string') throw new SignInFailed('provider', 'no ID token');
	return verifyIdToken(config, keys, body.id_token, sign.nonce, now);
}
