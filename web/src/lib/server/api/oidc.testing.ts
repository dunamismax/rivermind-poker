/**
 * A stand-in for Google's OpenID provider, for the sign-in tests (P11.1). It signs
 * ID tokens with its own RSA key, publishes the key as a JWKS, and redeems codes at
 * a token endpoint that checks the client, the redirect URI and PKCE as Google does.
 * Its `fetch` answers the server's requests in process; `serve` puts the same
 * endpoints on a loopback port for a server in another process.
 */
import { createHash, createSign, generateKeyPairSync, randomBytes } from 'node:crypto';
import { createServer, type Server } from 'node:http';
import type { AddressInfo } from 'node:net';
import type { GoogleConfig } from './google.ts';

export const FAKE_ISSUER = 'https://accounts.example.test';

interface Grant {
	subject: string;
	nonce: string;
	challenge: string;
	clientId: string;
	redirectUri: string;
}

/** Claims to change in the next ID token, to test what the server refuses. */
export type Tamper = Partial<Record<'iss' | 'aud' | 'exp' | 'iat' | 'nonce' | 'sub', unknown>> & {
	kid?: string;
	badSignature?: boolean;
};

export class FakeProvider {
	readonly clientId = 'client-123.apps.example.test';
	readonly clientSecret = 'fake-client-secret';
	readonly kid = 'key-1';
	private readonly keys = generateKeyPairSync('rsa', { modulusLength: 2048 });
	private readonly grants = new Map<string, Grant>();
	/** Requests the server made to the token endpoint. */
	tokenRequests = 0;
	tamper: Tamper | null = null;
	now: () => number = () => Date.now() / 1000;
	base = 'https://oauth.example.test';

	config(origin = 'http://testserver'): GoogleConfig {
		return {
			clientId: this.clientId,
			clientSecret: this.clientSecret,
			redirectUri: `${origin}/api/auth/google/callback`,
			authUrl: `${this.base}/authorize`,
			tokenUrl: `${this.base}/token`,
			jwksUrl: `${this.base}/jwks`,
			issuers: [FAKE_ISSUER]
		};
	}

	/** The variables that point a server's runtime at this provider. */
	env(origin: string): Record<string, string> {
		return {
			RIVERMIND_GOOGLE_CLIENT_ID: this.clientId,
			RIVERMIND_GOOGLE_CLIENT_SECRET: this.clientSecret,
			RIVERMIND_PUBLIC_ORIGIN: origin,
			RIVERMIND_GOOGLE_AUTH_URL: `${this.base}/authorize`,
			RIVERMIND_GOOGLE_TOKEN_URL: `${this.base}/token`,
			RIVERMIND_GOOGLE_JWKS_URL: `${this.base}/jwks`,
			RIVERMIND_GOOGLE_ISSUER: FAKE_ISSUER
		};
	}

	/**
	 * The person with Google account number `subject` approves the sign-in at `location`
	 * (Google's page): the URL Google sends the browser back to, with a code.
	 */
	approve(location: string, subject: string): string {
		const url = new URL(location);
		const p = url.searchParams;
		if (p.get('response_type') !== 'code' || p.get('scope') !== 'openid')
			throw new Error('bad request');
		if (p.get('code_challenge_method') !== 'S256') throw new Error('no PKCE');
		const code = randomBytes(16).toString('hex');
		this.grants.set(code, {
			subject,
			nonce: p.get('nonce')!,
			challenge: p.get('code_challenge')!,
			clientId: p.get('client_id')!,
			redirectUri: p.get('redirect_uri')!
		});
		const back = new URL(p.get('redirect_uri')!);
		back.searchParams.set('code', code);
		back.searchParams.set('state', p.get('state')!);
		return back.toString();
	}

	/** The person declines: Google sends the browser back with an error. */
	decline(location: string): string {
		const p = new URL(location).searchParams;
		const back = new URL(p.get('redirect_uri')!);
		back.searchParams.set('error', 'access_denied');
		back.searchParams.set('state', p.get('state')!);
		return back.toString();
	}

	jwks(): { keys: object[] } {
		const jwk = this.keys.publicKey.export({ format: 'jwk' });
		return { keys: [{ ...jwk, kid: this.kid, alg: 'RS256', use: 'sig' }] };
	}

	idToken(grant: Grant): string {
		const now = this.now();
		const t = this.tamper ?? {};
		const header = { alg: 'RS256', kid: t.kid ?? this.kid, typ: 'JWT' };
		const claims = {
			iss: t.iss ?? FAKE_ISSUER,
			aud: t.aud ?? grant.clientId,
			sub: t.sub ?? grant.subject,
			iat: t.iat ?? Math.floor(now),
			exp: t.exp ?? Math.floor(now) + 3600,
			nonce: t.nonce ?? grant.nonce
		};
		const part = (o: object) => Buffer.from(JSON.stringify(o)).toString('base64url');
		const signed = `${part(header)}.${part(claims)}`;
		let signature = createSign('RSA-SHA256').update(signed).sign(this.keys.privateKey);
		if (t.badSignature) signature = Buffer.from(signature.map((b, i) => (i === 0 ? b ^ 1 : b)));
		return `${signed}.${signature.toString('base64url')}`;
	}

	/** The token endpoint: a JSON answer, or an error status. */
	redeem(form: URLSearchParams): { status: number; body: object } {
		this.tokenRequests += 1;
		const code = form.get('code') ?? '';
		const grant = this.grants.get(code);
		this.grants.delete(code);
		if (!grant) return { status: 400, body: { error: 'invalid_grant' } };
		const verifier = form.get('code_verifier') ?? '';
		const challenge = createHash('sha256').update(verifier).digest('base64url');
		if (
			challenge !== grant.challenge ||
			form.get('client_id') !== grant.clientId ||
			form.get('client_secret') !== this.clientSecret ||
			form.get('redirect_uri') !== grant.redirectUri ||
			form.get('grant_type') !== 'authorization_code'
		) {
			return { status: 400, body: { error: 'invalid_grant' } };
		}
		return { status: 200, body: { id_token: this.idToken(grant), token_type: 'Bearer' } };
	}

	/** Answers the server's requests to the provider, in process. */
	readonly fetch = async (input: string, init?: RequestInit): Promise<Response> => {
		const url = new URL(input);
		if (url.pathname === '/jwks') return Response.json(this.jwks());
		if (url.pathname === '/token' && init?.method === 'POST') {
			const { status, body } = this.redeem(new URLSearchParams(String(init.body)));
			return Response.json(body, { status });
		}
		return new Response('not found', { status: 404 });
	};

	/**
	 * Serve the provider on a loopback port: `/authorize` approves at once as the subject
	 * named by the `login_hint`-like `fake_subject` cookie (or `person-1`).
	 */
	async serve(): Promise<{ server: Server; base: string }> {
		const server = createServer(async (req, res) => {
			const url = new URL(req.url ?? '/', 'http://localhost');
			if (url.pathname === '/authorize') {
				const cookie = /fake_subject=([^;]+)/.exec(req.headers.cookie ?? '')?.[1];
				const subject = url.searchParams.get('fake_subject') ?? cookie ?? 'person-1';
				const target = new URL(url.toString());
				res.writeHead(302, {
					location: this.approve(`${this.base}/authorize${target.search}`, subject)
				});
				res.end();
				return;
			}
			const chunks: Buffer[] = [];
			for await (const chunk of req) chunks.push(chunk as Buffer);
			const answer = await this.fetch(`${this.base}${url.pathname}`, {
				method: req.method,
				body: Buffer.concat(chunks).toString()
			});
			res.writeHead(answer.status, { 'content-type': 'application/json' });
			res.end(await answer.text());
		});
		await new Promise<void>((done) => server.listen(0, '127.0.0.1', done));
		const { port } = server.address() as AddressInfo;
		this.base = `http://127.0.0.1:${port}`;
		return { server, base: this.base };
	}
}
