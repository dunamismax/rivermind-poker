// Push notifications (P11.5): a fake push service that opens what it is sent with the
// subscribing browser's own key, the preferences and rate limits, the API, a turn alert
// from a real table, and APNs against a fake HTTP/2 endpoint behind its switch.
import {
	createDecipheriv,
	createECDH,
	createHmac,
	createPublicKey,
	generateKeyPairSync,
	randomBytes,
	verify
} from 'node:crypto';
import { mkdtempSync, writeFileSync } from 'node:fs';
import { createServer, type Http2Server } from 'node:http2';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { newVapidKeys } from './push-crypto.ts';
import {
	APNS_PRODUCTION,
	APNS_SANDBOX,
	ApnsSender,
	apnsConfigFrom,
	endpointAllowed,
	MemoryPushStore,
	Notifier,
	WebPushSender,
	type Notice
} from './push.ts';
import { Player, quietLog, TestServer, tick } from './tables.testing.ts';

/** A browser's side of a subscription: its key pair and secret, and how it opens a push. */
function browser() {
	const ecdh = createECDH('prime256v1');
	ecdh.generateKeys();
	const auth = randomBytes(16);
	const hmac = (key: Buffer, data: Buffer) => createHmac('sha256', key).update(data).digest();
	const hkdf = (salt: Buffer, ikm: Buffer, info: Buffer, n: number) =>
		hmac(hmac(salt, ikm), Buffer.concat([info, Buffer.from([1])])).subarray(0, n);
	return {
		keys: { p256dh: ecdh.getPublicKey().toString('base64url'), auth: auth.toString('base64url') },
		open(body: Buffer): unknown {
			const salt = body.subarray(0, 16);
			const idlen = body[20];
			const sender = body.subarray(21, 21 + idlen);
			const secret = ecdh.computeSecret(sender);
			const info = Buffer.concat([Buffer.from('WebPush: info\0'), ecdh.getPublicKey(), sender]);
			const ikm = hkdf(auth, secret, info, 32);
			const cek = hkdf(salt, ikm, Buffer.from('Content-Encoding: aes128gcm\0'), 16);
			const nonce = hkdf(salt, ikm, Buffer.from('Content-Encoding: nonce\0'), 12);
			const sealed = body.subarray(21 + idlen);
			const decipher = createDecipheriv('aes-128-gcm', cek, nonce);
			decipher.setAuthTag(sealed.subarray(sealed.length - 16));
			const plain = Buffer.concat([
				decipher.update(sealed.subarray(0, sealed.length - 16)),
				decipher.final()
			]);
			return JSON.parse(plain.subarray(0, plain.lastIndexOf(2)).toString());
		}
	};
}

/** A fake push service: what it was sent, and what it answers. */
function pushService(status = 201) {
	const sent: { url: string; headers: Record<string, string>; body: Buffer }[] = [];
	const fetcher = (async (url: string | URL, init?: RequestInit) => {
		sent.push({
			url: String(url),
			headers: Object.fromEntries(Object.entries((init?.headers ?? {}) as Record<string, string>)),
			body: Buffer.from(init?.body as Uint8Array)
		});
		return new Response(null, { status: service.status });
	}) as typeof fetch;
	const service = { sent, fetcher, status };
	return service;
}

const TEST_HOSTS = [/^push\.test$/];
const notice = (kind: Notice['kind'] = 'friend'): Notice => ({
	kind,
	title: 'Ann wants to be friends',
	body: 'Open your friends to accept or decline.',
	url: '/friends',
	tag: 'friend-request'
});

describe('the notifier', () => {
	it('seals each push to the browser, signs it, and keeps to the preferences and limits', async () => {
		const service = pushService();
		const keys = newVapidKeys();
		const web = new WebPushSender(keys, 'https://rivermindpoker.com', {
			fetcher: service.fetcher,
			extraHosts: TEST_HOSTS
		});
		let now = 1000;
		const store = new MemoryPushStore();
		const notifier = new Notifier(store, { web }, () => now, quietLog());
		const ann = browser();
		await store.add({ playerId: 'p1', kind: 'web', endpoint: 'https://push.test/a', ...ann.keys });

		expect(await notifier.notify('p1', notice())).toBe(1);
		const [first] = service.sent;
		expect(first.url).toBe('https://push.test/a');
		expect(first.headers['Content-Encoding']).toBe('aes128gcm');
		expect(first.headers.Authorization).toMatch(/^vapid t=[^,]+, k=/);
		expect(ann.open(first.body)).toEqual(notice());
		// Nobody else's key opens it, and the token is the server's.
		expect(() => browser().open(first.body)).toThrow();
		const token = first.headers.Authorization.slice('vapid t='.length).split(',')[0];
		const [h, c, s] = token.split('.');
		const point = Buffer.from(keys.publicKey, 'base64url');
		const key = createPublicKey({
			format: 'jwk',
			key: {
				kty: 'EC',
				crv: 'P-256',
				x: point.subarray(1, 33).toString('base64url'),
				y: point.subarray(33).toString('base64url')
			}
		});
		expect(
			verify(
				'sha256',
				Buffer.from(`${h}.${c}`),
				{ key, dsaEncoding: 'ieee-p1363' },
				Buffer.from(s, 'base64url')
			)
		).toBe(true);

		// One of a kind at most every 30 seconds.
		expect(await notifier.notify('p1', notice())).toBe(0);
		now += 31;
		expect(await notifier.notify('p1', notice())).toBe(1);
		// Turned off, nothing goes.
		await store.setPreferences('p1', { turn: true, friends: false, invites: true });
		now += 31;
		expect(await notifier.notify('p1', notice())).toBe(0);
		// A subscription the push service says is gone is dropped.
		service.status = 410;
		expect(await notifier.notify('p1', notice('turn'))).toBe(0);
		expect(await store.subscriptions('p1')).toEqual([]);
	});

	it('takes endpoints at the browsers’ push services alone', () => {
		expect(endpointAllowed('https://fcm.googleapis.com/fcm/send/x')).toBe(true);
		expect(endpointAllowed('https://updates.push.services.mozilla.com/wpush/v2/x')).toBe(true);
		expect(endpointAllowed('https://web.push.apple.com/x')).toBe(true);
		expect(endpointAllowed('http://fcm.googleapis.com/x')).toBe(false);
		expect(endpointAllowed('https://127.0.0.1/x')).toBe(false);
		expect(endpointAllowed('https://fcm.googleapis.com:8443/x')).toBe(false);
		expect(endpointAllowed('https://evil.example/fcm.googleapis.com')).toBe(false);
	});
});

const servers: TestServer[] = [];
const closers: (() => void)[] = [];

afterEach(async () => {
	while (servers.length) await servers.pop()!.stop();
	while (closers.length) closers.pop()!();
});

async function serveWithPush(seed: number) {
	const service = pushService();
	const web = new WebPushSender(newVapidKeys(), 'https://rivermindpoker.com', {
		fetcher: service.fetcher,
		extraHosts: TEST_HOSTS
	});
	const server = await new TestServer({ seed, site: { push: { web } } }).start();
	servers.push(server);
	return { server, service };
}

describe('push over the API', () => {
	it('subscribes a browser, keeps its choices, and forgets it on request', async () => {
		const { server } = await serveWithPush(51);
		const ann = await Player.create(server);
		const config = await ann.json<p.PushConfigResponse>('GET', '/api/push');
		expect(config).toMatchObject({ apns: false, subscriptions: 0 });
		expect(config.web_key).toMatch(/^B[A-Za-z0-9_-]{86}$/);
		const device = browser();
		const elsewhere = await ann.request('POST', '/api/push/subscriptions', {
			kind: 'web',
			endpoint: 'https://example.com/hook',
			...device.keys
		});
		expect(elsewhere.status).toBe(400);
		const made = await ann.request('POST', '/api/push/subscriptions', {
			kind: 'web',
			endpoint: 'https://push.test/ann',
			...device.keys
		});
		expect(made.status).toBe(201);
		expect(((await made.json()) as p.PushConfigResponse).subscriptions).toBe(1);
		// No APNs key on this server: the app's path is switched off.
		const app = await ann.request('POST', '/api/push/subscriptions', {
			kind: 'apns',
			endpoint: 'a'.repeat(64)
		});
		expect(app.status).toBe(503);
		const chose = await ann.json<p.PushConfigResponse>('PUT', '/api/push/preferences', {
			turn: false,
			friends: true,
			invites: true
		});
		expect(chose.preferences).toEqual({
			turn: false,
			friends: true,
			invites: true,
			club: false,
			tournament: false,
			waitlist: false
		});
		const optedClub = await ann.json<p.PushConfigResponse>('PUT', '/api/push/preferences', {
			turn: false,
			friends: true,
			invites: true,
			club: true
		});
		expect(optedClub.preferences).toEqual({
			turn: false,
			friends: true,
			invites: true,
			club: true,
			tournament: false,
			waitlist: false
		});
		const optedTourney = await ann.json<p.PushConfigResponse>('PUT', '/api/push/preferences', {
			turn: false,
			friends: true,
			invites: true,
			tournament: true,
			waitlist: true
		});
		expect(optedTourney.preferences).toEqual({
			turn: false,
			friends: true,
			invites: true,
			club: true,
			tournament: true,
			waitlist: true
		});
		const gone = await ann.json<p.PushConfigResponse>('POST', '/api/push/unsubscribe', {
			endpoint: 'https://push.test/ann'
		});
		expect(gone.subscriptions).toBe(0);
	});

	it('tells a player away from the table that ten seconds of their turn are left', async () => {
		const { server, service } = await serveWithPush(52);
		const ann = await Player.create(server);
		const device = browser();
		await ann.request('POST', '/api/push/subscriptions', {
			kind: 'web',
			endpoint: 'https://push.test/ann',
			...device.keys
		});
		const tableId = await ann.newTable(2, 'calling_station');
		const runner = server.runner(tableId);
		// Ann has no socket at the table: away. Wait for her turn, then run its clock down.
		for (let i = 0; i < 100_000 && runner.table.turn?.seat !== 0; i++) await tick();
		const turn = runner.table.turn!;
		expect(turn.seat).toBe(0);
		server.clock.advance(turn.final - 10 - server.clock.now() - 1);
		await tick();
		expect(service.sent).toHaveLength(0);
		server.clock.advance(1);
		for (let i = 0; i < 1000 && service.sent.length === 0; i++) await tick();
		expect(service.sent).toHaveLength(1);
		expect(device.open(service.sent[0].body)).toMatchObject({
			kind: 'turn',
			title: expect.stringContaining('Your turn at'),
			body: 'About 10 seconds left to act.',
			url: `/?table=${encodeURIComponent(tableId)}`
		});
	});
});

describe('APNs (behind its switch)', () => {
	it('stays off without the owner’s key file, and sends to a fake APNs with it', async () => {
		expect(apnsConfigFrom({})).toBeNull();
		expect(
			apnsConfigFrom({
				RIVERMIND_APNS_KEY_FILE: '/nonexistent/AuthKey.p8',
				RIVERMIND_APNS_KEY_ID: 'K',
				RIVERMIND_APNS_TEAM_ID: 'T'
			})
		).toBeNull();
		const { privateKey, publicKey } = generateKeyPairSync('ec', { namedCurve: 'prime256v1' });
		const dir = mkdtempSync(join(tmpdir(), 'apns-'));
		const file = join(dir, 'AuthKey_TEST.p8');
		writeFileSync(file, privateKey.export({ format: 'pem', type: 'pkcs8' }));

		const seen: { path: string; headers: Record<string, string>; body: string }[] = [];
		let answer = 200;
		const fake: Http2Server = createServer((request, response) => {
			let body = '';
			request.on('data', (chunk) => (body += chunk));
			request.on('end', () => {
				seen.push({
					path: String(request.headers[':path']),
					headers: request.headers as Record<string, string>,
					body
				});
				response.statusCode = answer;
				response.end(answer === 200 ? '' : JSON.stringify({ reason: 'Unregistered' }));
			});
		});
		await new Promise<void>((resolve) => fake.listen(0, '127.0.0.1', resolve));
		const port = (fake.address() as { port: number }).port;
		const config = apnsConfigFrom({
			RIVERMIND_APNS_KEY_FILE: file,
			RIVERMIND_APNS_KEY_ID: 'KEY123',
			RIVERMIND_APNS_TEAM_ID: 'TEAM456',
			RIVERMIND_APNS_ORIGIN: `http://127.0.0.1:${port}`
		})!;
		expect(config).toMatchObject({
			keyId: 'KEY123',
			teamId: 'TEAM456',
			topic: 'com.rivermindpoker.app'
		});
		const apns = new ApnsSender(config);
		closers.push(() => {
			apns.close();
			fake.close();
		});
		const token = 'ab'.repeat(32);
		const record = {
			id: '1',
			playerId: 'p1',
			kind: 'apns' as const,
			endpoint: token,
			p256dh: null,
			auth: null
		};
		expect(await apns.send(record, notice('invite'), 2000)).toBe('sent');
		const [got] = seen;
		expect(got.path).toBe(`/3/device/${token}`);
		expect(got.headers['apns-topic']).toBe('com.rivermindpoker.app');
		expect(got.headers['apns-push-type']).toBe('alert');
		expect(JSON.parse(got.body)).toMatchObject({
			aps: { alert: { title: 'Ann wants to be friends' } }
		});
		const [h, c, s] = got.headers.authorization.slice('bearer '.length).split('.');
		expect(JSON.parse(Buffer.from(h, 'base64url').toString())).toEqual({
			alg: 'ES256',
			kid: 'KEY123'
		});
		expect(JSON.parse(Buffer.from(c, 'base64url').toString())).toEqual({
			iss: 'TEAM456',
			iat: 2000
		});
		expect(
			verify(
				'sha256',
				Buffer.from(`${h}.${c}`),
				{ key: publicKey, dsaEncoding: 'ieee-p1363' },
				Buffer.from(s, 'base64url')
			)
		).toBe(true);
		answer = 410;
		expect(await apns.send(record, notice('invite'), 2001)).toBe('gone');
	});
});

describe('APNs: the owner’s key, production and sandbox tokens', () => {
	/** A fake APNs that answers each request with `answer()`. */
	async function fakeApns(answer: () => [number, string]) {
		const seen: { path: string; topic: string }[] = [];
		const fake: Http2Server = createServer((request, response) => {
			request.resume();
			request.on('end', () => {
				seen.push({
					path: String(request.headers[':path']),
					topic: String(request.headers['apns-topic'])
				});
				const [status, reason] = answer();
				response.statusCode = status;
				response.end(status === 200 ? '' : JSON.stringify({ reason }));
			});
		});
		await new Promise<void>((resolve) => fake.listen(0, '127.0.0.1', resolve));
		closers.push(() => fake.close());
		return { origin: `http://127.0.0.1:${(fake.address() as { port: number }).port}`, seen };
	}

	function ownerKey() {
		const { privateKey } = generateKeyPairSync('ec', { namedCurve: 'prime256v1' });
		const pem = privateKey.export({ format: 'pem', type: 'pkcs8' }) as string;
		return Buffer.from(pem).toString('base64');
	}

	it('reads the key from apns.env and sends each token to its own service', async () => {
		const env = {
			RIVERMIND_APNS_KEY_P8_BASE64: ownerKey(),
			RIVERMIND_APNS_KEY_ID: 'KEY123',
			RIVERMIND_APNS_TEAM_ID: 'TEAM456',
			RIVERMIND_APNS_BUNDLE_ID: 'com.example.app'
		};
		const config = apnsConfigFrom(env)!;
		expect(config).toMatchObject({
			keyId: 'KEY123',
			teamId: 'TEAM456',
			topic: 'com.example.app',
			origin: APNS_PRODUCTION,
			sandboxOrigin: APNS_SANDBOX
		});
		expect(apnsConfigFrom({ ...env, RIVERMIND_APNS_KEY_P8_BASE64: 'bm90IGEga2V5' })).toBeNull();
		expect(apnsConfigFrom({ ...env, RIVERMIND_APNS_TEAM_ID: '' })).toBeNull();

		let reason = '';
		const production = await fakeApns(() => [200, '']);
		const sandbox = await fakeApns(() => (reason ? [400, reason] : [200, '']));
		const apns = new ApnsSender({
			...config,
			origin: production.origin,
			sandboxOrigin: sandbox.origin
		});
		closers.push(() => apns.close());
		const token = 'cd'.repeat(32);
		const record = (kind: 'apns' | 'apns_dev') => ({
			id: '1',
			playerId: 'p1',
			kind,
			endpoint: token,
			p256dh: null,
			auth: null
		});
		expect(await apns.send(record('apns'), notice('turn'), 3000)).toBe('sent');
		expect(await apns.send(record('apns_dev'), notice('turn'), 3000)).toBe('sent');
		expect(production.seen).toEqual([{ path: `/3/device/${token}`, topic: 'com.example.app' }]);
		expect(sandbox.seen).toHaveLength(1);
		// A refusal that is the host's mistake keeps the token; one that says the token is
		// no good forgets it.
		reason = 'BadTopic';
		expect(await apns.send(record('apns_dev'), notice('turn'), 3001)).toBe('failed');
		reason = 'BadDeviceToken';
		expect(await apns.send(record('apns_dev'), notice('turn'), 3002)).toBe('gone');
	});

	it('keeps a development build’s token as one for the sandbox', async () => {
		const config = apnsConfigFrom({
			RIVERMIND_APNS_KEY_P8_BASE64: ownerKey(),
			RIVERMIND_APNS_KEY_ID: 'K',
			RIVERMIND_APNS_TEAM_ID: 'T'
		})!;
		const apns = new ApnsSender(config);
		const server = await new TestServer({ seed: 53, site: { push: { apns } } }).start();
		servers.push(server);
		const ann = await Player.create(server);
		expect((await ann.json<p.PushConfigResponse>('GET', '/api/push')).apns).toBe(true);
		const debug = await ann.request('POST', '/api/push/subscriptions', {
			kind: 'apns',
			endpoint: 'AB'.repeat(32),
			sandbox: true
		});
		expect(debug.status).toBe(201);
		const release = await ann.request('POST', '/api/push/subscriptions', {
			kind: 'apns',
			endpoint: 'ef'.repeat(32)
		});
		expect(release.status).toBe(201);
		const kept = await server.site.push.store.subscriptions(ann.playerId);
		expect(kept.map((x) => [x.kind, x.endpoint]).sort()).toEqual([
			['apns', 'ef'.repeat(32)],
			['apns_dev', 'ab'.repeat(32)]
		]);
	});

	it('bounds rate-limit maps by LRU/TTL and drops state on forget (P12.3)', async () => {
		const service = pushService();
		const keys = newVapidKeys();
		const web = new WebPushSender(keys, 'https://rivermindpoker.com', {
			fetcher: service.fetcher,
			extraHosts: TEST_HOSTS
		});
		let now = 5000;
		const store = new MemoryPushStore();
		const notifier = new Notifier(store, { web }, () => now, quietLog(), { maxRateEntries: 2 });
		for (const id of ['p1', 'p2', 'p3']) {
			const b = browser();
			await store.add({
				playerId: id,
				kind: 'web',
				endpoint: `https://push.test/${id}`,
				...b.keys
			});
		}
		expect(await notifier.notify('p1', notice())).toBe(1);
		expect(await notifier.notify('p2', notice())).toBe(1);
		expect(await notifier.notify('p3', notice())).toBe(1);
		// Capacity cap evicts oldest entry so both maps stay <= 2.
		expect(notifier.rateMapSizes()).toEqual({ last: 2, hour: 2 });

		// Forget removes a player's rate entries immediately.
		notifier.forget('p2');
		expect(notifier.rateMapSizes()).toEqual({ last: 1, hour: 1 });

		// Advancing past the kind gap prunes `last`; advancing past the hour prunes `hour`.
		now += 31;
		expect(notifier.rateMapSizes()).toEqual({ last: 0, hour: 1 });
		now += 3600;
		expect(notifier.rateMapSizes()).toEqual({ last: 0, hour: 0 });
	});
});
