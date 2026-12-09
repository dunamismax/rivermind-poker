/**
 * Sign in with Apple (D-42), from the iPhone app only: the App Store asks an app that
 * offers Sign in with Google to offer Sign in with Apple beside it (guideline 4.8).
 *
 * The app asks Apple for no scope at all, so Apple names the person by its account
 * number for this team (`sub`) alone, as Google's sign-in does: the site never sees an
 * email address or a name and keeps nothing from Apple but that number (Q-6). The app
 * sends the identity token Apple gave it, the one-time authorization code and the raw
 * nonce whose SHA-256 (hex) it put in the request. The token is checked here as
 * Google's is (`verifyIdToken`): its RS256 signature against Apple's published keys,
 * its issuer, its audience (the app's bundle id), its age and the nonce.
 *
 * Apple asks that deleting an account revoke its tokens. So the authorization code is
 * redeemed for a refresh token, kept with the account, and revoked when the account is
 * deleted; both calls are signed with the team's Sign in with Apple key.
 *
 * Nothing here runs unless the server is given the app and its key: `appleFromEnv`
 * returns null without them, and the app then offers no Apple sign-in. The endpoints
 * can be pointed elsewhere for the tests' own provider.
 */
import { createHash, createPrivateKey, sign, type KeyObject } from 'node:crypto';
import { KeySet, SignInFailed, verifyIdToken, type Fetch, type Identity } from './google.ts';

export const APPLE_ISSUER = 'https://appleid.apple.com';

export interface AppleConfig {
	/** The app's bundle id, the audience of its identity tokens. */
	clientId: string;
	teamId: string;
	/** The Sign in with Apple key's id, and the key. */
	keyId: string;
	key: KeyObject;
	tokenUrl: string;
	revokeUrl: string;
	jwksUrl: string;
	issuers: readonly string[];
}

type Env = Readonly<Record<string, string | undefined>>;

/**
 * The Apple client from the environment, or null when none is configured:
 *   RIVERMIND_APPLE_CLIENT_ID      the app's bundle id, com.rivermindpoker.app
 *   RIVERMIND_APPLE_TEAM_ID        the developer team
 *   RIVERMIND_APPLE_KEY_ID         the Sign in with Apple key's id
 *   RIVERMIND_APPLE_PRIVATE_KEY    its .p8: the PEM in base64 on one line (as apns.env's), or the
 *                                  PEM itself, newlines as they are or written \n
 * All four, or none.
 *   RIVERMIND_APPLE_TOKEN_URL, _REVOKE_URL, _JWKS_URL, _ISSUER   another provider, for tests
 */
export function appleFromEnv(env: Env): AppleConfig | null {
	const names = [
		'RIVERMIND_APPLE_CLIENT_ID',
		'RIVERMIND_APPLE_TEAM_ID',
		'RIVERMIND_APPLE_KEY_ID',
		'RIVERMIND_APPLE_PRIVATE_KEY'
	] as const;
	const values = names.map((name) => env[name]?.trim() ?? '');
	if (values.every((value) => !value)) return null;
	if (values.some((value) => !value)) throw new Error(`${names.join(', ')} go together`);
	const [clientId, teamId, keyId, pem] = values;
	return {
		clientId,
		teamId,
		keyId,
		key: createPrivateKey(
			pem.includes('BEGIN')
				? pem.replaceAll('\\n', '\n')
				: Buffer.from(pem, 'base64').toString('utf8')
		),
		tokenUrl: env.RIVERMIND_APPLE_TOKEN_URL ?? `${APPLE_ISSUER}/auth/token`,
		revokeUrl: env.RIVERMIND_APPLE_REVOKE_URL ?? `${APPLE_ISSUER}/auth/revoke`,
		jwksUrl: env.RIVERMIND_APPLE_JWKS_URL ?? `${APPLE_ISSUER}/auth/keys`,
		issuers: [env.RIVERMIND_APPLE_ISSUER ?? APPLE_ISSUER]
	};
}

/** The SHA-256 (hex) of a nonce, as the app puts it in its request to Apple. */
export function nonceHash(nonce: string): string {
	return createHash('sha256').update(nonce, 'utf8').digest('hex');
}

/** The client secret Apple's token and revoke endpoints want: an ES256 JWT, good for five minutes. */
export function clientSecret(config: AppleConfig, now: number): string {
	const part = (value: object) => Buffer.from(JSON.stringify(value), 'utf8').toString('base64url');
	const iat = Math.floor(now);
	const input = `${part({ alg: 'ES256', kid: config.keyId })}.${part({
		iss: config.teamId,
		iat,
		exp: iat + 300,
		aud: APPLE_ISSUER,
		sub: config.clientId
	})}`;
	const signature = sign('sha256', Buffer.from(input, 'ascii'), {
		key: config.key,
		dsaEncoding: 'ieee-p1363'
	});
	return `${input}.${signature.toString('base64url')}`;
}

/** Check an identity token from the app, made for the SHA-256 of `nonce`. */
export async function verifyAppleToken(
	config: AppleConfig,
	keys: KeySet,
	token: string,
	nonce: string,
	now: number
): Promise<Identity> {
	return verifyIdToken(config, keys, token, nonceHash(nonce), now);
}

/**
 * Redeem the app's authorization code for a refresh token, which revokes the sign-in when
 * the account is deleted. Null, and a warning, when Apple will not give one: the sign-in
 * itself stands on the identity token.
 */
export async function redeemAppleCode(
	config: AppleConfig,
	fetch: Fetch,
	code: string,
	now: number
): Promise<string | null> {
	try {
		const response = await fetch(config.tokenUrl, {
			method: 'POST',
			headers: { 'content-type': 'application/x-www-form-urlencoded', accept: 'application/json' },
			body: new URLSearchParams({
				client_id: config.clientId,
				client_secret: clientSecret(config, now),
				code,
				grant_type: 'authorization_code'
			}).toString(),
			signal: AbortSignal.timeout(10_000)
		});
		if (!response.ok) {
			console.warn(`Apple's token endpoint: ${response.status}`);
			return null;
		}
		const body = (await response.json()) as { refresh_token?: unknown };
		return typeof body.refresh_token === 'string' && body.refresh_token.length <= 2000
			? body.refresh_token
			: null;
	} catch (error) {
		console.warn(`Apple's token endpoint: ${error instanceof Error ? error.name : 'failed'}`);
		return null;
	}
}

/** Revoke a deleted account's refresh token. Throws when Apple refuses. */
export async function revokeAppleToken(
	config: AppleConfig,
	fetch: Fetch,
	token: string,
	now: number
): Promise<void> {
	const response = await fetch(config.revokeUrl, {
		method: 'POST',
		headers: { 'content-type': 'application/x-www-form-urlencoded' },
		body: new URLSearchParams({
			client_id: config.clientId,
			client_secret: clientSecret(config, now),
			token,
			token_type_hint: 'refresh_token'
		}).toString(),
		signal: AbortSignal.timeout(10_000)
	});
	if (!response.ok)
		throw new SignInFailed('provider', `Apple's revoke endpoint: ${response.status}`);
}
