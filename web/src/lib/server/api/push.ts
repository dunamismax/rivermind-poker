/**
 * Push notifications (P11.5): a turn about to run out while the player is away from the
 * table, a friend request, and a friend's invite to a table, sent by Web Push to the
 * browsers a player turned them on in and, once the owner's APNs key is on the host, to
 * the iPhone app. Opt-in only: nothing is sent to a player who did not subscribe, and
 * each kind can be turned off. Rate-limited per player and kind. A subscription the push
 * service says is gone is dropped; signing out everywhere or deleting the player drops
 * them all. Nothing is sent to any third party but the browser's own push service (or
 * Apple's), and the message is sealed to the browser's key (push-crypto.ts).
 */
import { readFileSync } from 'node:fs';
import { connect, type ClientHttp2Session } from 'node:http2';
import { createPrivateKey, sign } from 'node:crypto';
import { and, eq } from 'drizzle-orm';
import type { Database } from '../db/index.ts';
import { pushSettings, pushSubscriptions } from '../db/schema.ts';
import type { Log } from '../table/runner.ts';
import {
	encryptPush,
	vapidAuthorization,
	vapidKeysValid,
	type SubscriptionKeys,
	type VapidKeys
} from './push-crypto.ts';

export type PushKind = 'turn' | 'friend' | 'invite' | 'club' | 'tournament' | 'waitlist';

/**
 * What a player turned on; turn/friends/invites default on, while club, tournament
 * and waitlist alerts are opt-in (P11.5, P14.3, P16.2).
 */
export interface PushPreferences {
	turn: boolean;
	friends: boolean;
	invites: boolean;
	club?: boolean;
	tournament?: boolean;
	waitlist?: boolean;
}

export const DEFAULT_PREFERENCES: PushPreferences = {
	turn: true,
	friends: true,
	invites: true,
	club: false,
	tournament: false,
	waitlist: false
};

export interface PushSubscriptionRecord {
	id: string;
	playerId: string;
	/** `apns_dev`: a development build's token, sent through Apple's sandbox. */
	kind: 'web' | 'apns' | 'apns_dev';
	/** A Web Push endpoint, or an APNs device token. */
	endpoint: string;
	p256dh: string | null;
	auth: string | null;
}

/** What a notification says, and where it opens. */
export interface Notice {
	kind: PushKind;
	title: string;
	body: string;
	/** A path on the site. */
	url: string;
	/** Notifications with one tag replace each other. */
	tag: string;
}

/** Build a turn-clock push notification deep-linked to `/?table=<table_id>` (P13.4). */
export function turnNotice(tableId: string, tableName: string, seconds: number): Notice {
	return {
		kind: 'turn',
		title: `Your turn at ${tableName}`,
		body: `About ${seconds} seconds left to act.`,
		url: `/?table=${encodeURIComponent(tableId)}`,
		tag: `turn-${tableId}`
	};
}

/** Build an opt-in Home-Game Club alert when a club cash table or tournament opens (P14.3). */
export function clubGameNotice(
	clubId: string,
	clubName: string,
	tableId: string,
	gameLabel: string
): Notice {
	return {
		kind: 'club',
		title: `${clubName}: game open`,
		body: `${gameLabel} is now open for club members.`,
		url: `/clubs?club=${encodeURIComponent(clubId)}&table=${encodeURIComponent(tableId)}`,
		tag: `club-${clubId}`
	};
}

/** Build an opt-in scheduled MTT 5-minute start warning push alert (P16.2). */
export function tournamentStartNotice(
	tournamentId: string,
	tournamentName: string,
	minutes = 5
): Notice {
	return {
		kind: 'tournament',
		title: `${tournamentName} starts soon`,
		body: `Starts in about ${minutes} minutes. Take your seat!`,
		url: `/?tournament=${encodeURIComponent(tournamentId)}`,
		tag: `mtt-start-${tournamentId}`
	};
}

/** Build an opt-in MTT table-move alert when a player is moved to a new table (P16.2). */
export function mttTableMoveNotice(
	tournamentId: string,
	tableId: string,
	tableName: string
): Notice {
	return {
		kind: 'tournament',
		title: 'Moved to a new table',
		body: `You were moved to ${tableName}.`,
		url: `/?table=${encodeURIComponent(tableId)}&tournament=${encodeURIComponent(tournamentId)}`,
		tag: `mtt-move-${tournamentId}`
	};
}

/** Build an opt-in waitlist alert when a player's waitlisted seat opens (P16.2). */
export function waitlistSeatReadyNotice(tableId: string, tableName: string): Notice {
	return {
		kind: 'waitlist',
		title: `Seat ready at ${tableName}`,
		body: 'A seat is held for you now — tap to sit down.',
		url: `/?table=${encodeURIComponent(tableId)}`,
		tag: `waitlist-${tableId}`
	};
}

/** The most subscriptions one player keeps; the oldest goes when another is added. */
export const MAX_SUBSCRIPTIONS = 10;
/** The least time between two notifications of one kind to one player, in seconds. */
export const KIND_GAP_SECONDS: Readonly<Record<PushKind, number>> = {
	turn: 20,
	friend: 30,
	invite: 30,
	club: 30,
	tournament: 15,
	waitlist: 30
};
/** The most notifications to one player in an hour. */
export const HOURLY_LIMIT = 30;
/** Window length for the per-player hourly push cap, in seconds. */
export const HOUR_SECONDS = 3600;
/** Upper bound on tracked entries in each notifier rate-limit map (P12.3). */
export const MAX_RATE_ENTRIES = 10_000;
const MAX_KIND_GAP_SECONDS = Math.max(...Object.values(KIND_GAP_SECONDS));

/**
 * Push services a Web Push endpoint may be at: the browsers' own. Any other host is
 * refused, so a subscription can never make the server call somewhere else.
 */
export const PUSH_SERVICES: readonly RegExp[] = [
	/^fcm\.googleapis\.com$/,
	/^updates\.push\.services\.mozilla\.com$/,
	/^web\.push\.apple\.com$/,
	/(^|\.)notify\.windows\.com$/,
	/^push\.services\.mozilla\.com$/
];

export function endpointAllowed(endpoint: string, extra: readonly RegExp[] = []): boolean {
	let url: URL;
	try {
		url = new URL(endpoint);
	} catch {
		return false;
	}
	if (url.protocol !== 'https:' || url.username || url.password || url.port) return false;
	return [...PUSH_SERVICES, ...extra].some((pattern) => pattern.test(url.hostname));
}

export interface PushStore {
	subscriptions(playerId: string): Promise<PushSubscriptionRecord[]>;
	add(record: Omit<PushSubscriptionRecord, 'id'>): Promise<void>;
	remove(playerId: string, endpoint: string): Promise<boolean>;
	removeAll(playerId: string): Promise<void>;
	/** Drop a subscription the push service says is gone. */
	drop(id: string): Promise<void>;
	preferences(playerId: string): Promise<PushPreferences>;
	setPreferences(playerId: string, preferences: PushPreferences): Promise<void>;
	erase(playerId: string): Promise<void>;
}

export class MemoryPushStore implements PushStore {
	private rows: PushSubscriptionRecord[] = [];
	private readonly prefs = new Map<string, PushPreferences>();
	private next = 1;

	async subscriptions(playerId: string): Promise<PushSubscriptionRecord[]> {
		return this.rows.filter((r) => r.playerId === playerId);
	}

	async add(record: Omit<PushSubscriptionRecord, 'id'>): Promise<void> {
		this.rows = this.rows.filter((r) => r.endpoint !== record.endpoint);
		this.rows.push({ ...record, id: String(this.next++) });
		const mine = this.rows.filter((r) => r.playerId === record.playerId);
		if (mine.length > MAX_SUBSCRIPTIONS) {
			const oldest = mine[0];
			this.rows = this.rows.filter((r) => r !== oldest);
		}
	}

	async remove(playerId: string, endpoint: string): Promise<boolean> {
		const before = this.rows.length;
		this.rows = this.rows.filter((r) => !(r.playerId === playerId && r.endpoint === endpoint));
		return this.rows.length < before;
	}

	async removeAll(playerId: string): Promise<void> {
		this.rows = this.rows.filter((r) => r.playerId !== playerId);
	}

	async drop(id: string): Promise<void> {
		this.rows = this.rows.filter((r) => r.id !== id);
	}

	async preferences(playerId: string): Promise<PushPreferences> {
		return this.prefs.get(playerId) ?? { ...DEFAULT_PREFERENCES };
	}

	async setPreferences(playerId: string, preferences: PushPreferences): Promise<void> {
		const prev = this.prefs.get(playerId) ?? DEFAULT_PREFERENCES;
		this.prefs.set(playerId, {
			turn: preferences.turn,
			friends: preferences.friends,
			invites: preferences.invites,
			club: preferences.club ?? prev.club ?? false,
			tournament: preferences.tournament ?? prev.tournament ?? false,
			waitlist: preferences.waitlist ?? prev.waitlist ?? false
		});
	}

	async erase(playerId: string): Promise<void> {
		await this.removeAll(playerId);
		this.prefs.delete(playerId);
	}
}

/** Subscriptions and preferences in PostgreSQL; both go with the player. */
export class DatabasePushStore implements PushStore {
	readonly db: Database;

	constructor(db: Database) {
		this.db = db;
	}

	async subscriptions(playerId: string): Promise<PushSubscriptionRecord[]> {
		const rows = await this.db
			.select()
			.from(pushSubscriptions)
			.where(eq(pushSubscriptions.playerId, playerId))
			.orderBy(pushSubscriptions.id);
		return rows.map((r) => ({
			id: String(r.id),
			playerId: r.playerId,
			kind: r.kind,
			endpoint: r.endpoint,
			p256dh: r.p256dh,
			auth: r.auth
		}));
	}

	async add(record: Omit<PushSubscriptionRecord, 'id'>): Promise<void> {
		await this.db.transaction(async (tx) => {
			await tx.delete(pushSubscriptions).where(eq(pushSubscriptions.endpoint, record.endpoint));
			await tx.insert(pushSubscriptions).values({
				playerId: record.playerId,
				kind: record.kind,
				endpoint: record.endpoint,
				p256dh: record.p256dh,
				auth: record.auth
			});
			const mine = await tx
				.select({ id: pushSubscriptions.id })
				.from(pushSubscriptions)
				.where(eq(pushSubscriptions.playerId, record.playerId))
				.orderBy(pushSubscriptions.id);
			for (const old of mine.slice(0, Math.max(0, mine.length - MAX_SUBSCRIPTIONS))) {
				await tx.delete(pushSubscriptions).where(eq(pushSubscriptions.id, old.id));
			}
		});
	}

	async remove(playerId: string, endpoint: string): Promise<boolean> {
		const gone = await this.db
			.delete(pushSubscriptions)
			.where(
				and(eq(pushSubscriptions.playerId, playerId), eq(pushSubscriptions.endpoint, endpoint))
			)
			.returning({ id: pushSubscriptions.id });
		return gone.length > 0;
	}

	async removeAll(playerId: string): Promise<void> {
		await this.db.delete(pushSubscriptions).where(eq(pushSubscriptions.playerId, playerId));
	}

	async drop(id: string): Promise<void> {
		await this.db.delete(pushSubscriptions).where(eq(pushSubscriptions.id, Number(id)));
	}

	async preferences(playerId: string): Promise<PushPreferences> {
		const [row] = await this.db
			.select()
			.from(pushSettings)
			.where(eq(pushSettings.playerId, playerId));
		return row
			? {
					turn: row.turn,
					friends: row.friends,
					invites: row.invites,
					club: row.club,
					tournament: row.tournament,
					waitlist: row.waitlist
				}
			: { ...DEFAULT_PREFERENCES };
	}

	async setPreferences(playerId: string, p: PushPreferences): Promise<void> {
		const needsPrev =
			p.club === undefined || p.tournament === undefined || p.waitlist === undefined;
		const existing = needsPrev ? await this.preferences(playerId) : null;
		const club = p.club ?? existing?.club ?? false;
		const tournament = p.tournament ?? existing?.tournament ?? false;
		const waitlist = p.waitlist ?? existing?.waitlist ?? false;
		const next = {
			turn: p.turn,
			friends: p.friends,
			invites: p.invites,
			club,
			tournament,
			waitlist
		};
		await this.db
			.insert(pushSettings)
			.values({ playerId, ...next })
			.onConflictDoUpdate({ target: pushSettings.playerId, set: next });
	}

	/** Rows go with the player's own (ON DELETE CASCADE). */
	async erase(): Promise<void> {}
}

/** How a send went: delivered to the push service, gone for good, or failed for now. */
export type SendResult = 'sent' | 'gone' | 'failed';

export interface PushSender {
	send(subscription: PushSubscriptionRecord, notice: Notice, now: number): Promise<SendResult>;
}

/** Web Push to the browsers' push services, VAPID-signed (RFC 8030, 8291, 8292). */
export class WebPushSender implements PushSender {
	readonly keys: VapidKeys;
	readonly subject: string;
	private readonly fetcher: typeof fetch;
	readonly extraHosts: readonly RegExp[];

	constructor(
		keys: VapidKeys,
		subject: string,
		options: { fetcher?: typeof fetch; extraHosts?: readonly RegExp[] } = {}
	) {
		if (!vapidKeysValid(keys)) throw new RangeError('the VAPID keys are not a matching P-256 pair');
		this.keys = keys;
		this.subject = subject;
		this.fetcher = options.fetcher ?? fetch;
		this.extraHosts = options.extraHosts ?? [];
	}

	async send(
		subscription: PushSubscriptionRecord,
		notice: Notice,
		now: number
	): Promise<SendResult> {
		if (subscription.kind !== 'web' || !subscription.p256dh || !subscription.auth) return 'gone';
		if (!endpointAllowed(subscription.endpoint, this.extraHosts)) return 'gone';
		const keys: SubscriptionKeys = { p256dh: subscription.p256dh, auth: subscription.auth };
		let body: Buffer;
		try {
			body = encryptPush(Buffer.from(JSON.stringify(notice)), keys);
		} catch {
			return 'gone';
		}
		const response = await this.fetcher(subscription.endpoint, {
			method: 'POST',
			headers: {
				Authorization: vapidAuthorization(subscription.endpoint, this.keys, this.subject, now),
				'Content-Encoding': 'aes128gcm',
				'Content-Type': 'application/octet-stream',
				TTL: notice.kind === 'turn' ? '30' : '3600',
				Urgency: notice.kind === 'turn' ? 'high' : 'normal',
				Topic: notice.tag.replace(/[^A-Za-z0-9_-]/g, '').slice(0, 32) || 'rivermind'
			},
			body: new Uint8Array(body),
			redirect: 'error',
			signal: AbortSignal.timeout(10_000)
		}).catch(() => null);
		if (response === null) return 'failed';
		await response.body?.cancel().catch(() => {});
		if (response.status === 404 || response.status === 410) return 'gone';
		return response.ok ? 'sent' : 'failed';
	}
}

/** The owner's APNs auth key, as the host's apns.env names it (P11.5). */
export interface ApnsConfig {
	/** The .p8 key's PEM. */
	key: string;
	keyId: string;
	teamId: string;
	/** The app's bundle id. */
	topic: string;
	/** Production tokens' service: `https://api.push.apple.com`, or a test's own HTTP/2 server. */
	origin: string;
	/** Development tokens' (a debug build's): `https://api.sandbox.push.apple.com`. */
	sandboxOrigin: string;
}

export const APNS_PRODUCTION = 'https://api.push.apple.com';
export const APNS_SANDBOX = 'https://api.sandbox.push.apple.com';

/**
 * The APNs switch: a config only when the key and every name are set, so the iPhone path
 * stays off until the owner's key is on the host. The key is the .p8's PEM in base64 on
 * one line (`RIVERMIND_APNS_KEY_P8_BASE64`, the host's root-only apns.env) or a file
 * (`RIVERMIND_APNS_KEY_FILE`); the topic is `RIVERMIND_APNS_BUNDLE_ID` (or `_TOPIC`).
 * `RIVERMIND_APNS_ORIGIN` sends both kinds of token to one server, for the tests.
 */
export function apnsConfigFrom(
	env: Readonly<Record<string, string | undefined>>
): ApnsConfig | null {
	const keyId = env.RIVERMIND_APNS_KEY_ID;
	const teamId = env.RIVERMIND_APNS_TEAM_ID;
	if (!keyId || !teamId) return null;
	let key: string;
	try {
		if (env.RIVERMIND_APNS_KEY_P8_BASE64) {
			key = Buffer.from(env.RIVERMIND_APNS_KEY_P8_BASE64.trim(), 'base64').toString('utf8');
		} else if (env.RIVERMIND_APNS_KEY_FILE) {
			key = readFileSync(env.RIVERMIND_APNS_KEY_FILE, 'utf8');
		} else {
			return null;
		}
		createPrivateKey(key);
	} catch {
		return null;
	}
	return {
		key,
		keyId,
		teamId,
		topic: env.RIVERMIND_APNS_BUNDLE_ID || env.RIVERMIND_APNS_TOPIC || 'com.rivermindpoker.app',
		origin: env.RIVERMIND_APNS_ORIGIN || APNS_PRODUCTION,
		sandboxOrigin: env.RIVERMIND_APNS_ORIGIN || APNS_SANDBOX
	};
}

/** APNs reasons that mean the token will never work again here: forget it. */
const APNS_GONE = new Set([
	'BadDeviceToken',
	'DeviceTokenNotForTopic',
	'Unregistered',
	'ExpiredToken'
]);

/** Apple's push service over HTTP/2, with a provider token (JWT, ES256) from the .p8 key. */
export class ApnsSender implements PushSender {
	readonly config: ApnsConfig;
	private token: { value: string; at: number } | null = null;
	/** One HTTP/2 session per origin: production and the sandbox. */
	private sessions = new Map<string, ClientHttp2Session>();

	constructor(config: ApnsConfig) {
		this.config = config;
	}

	/** A provider token, made again every 50 minutes (Apple refuses one older than an hour). */
	private bearer(now: number): string {
		if (this.token && now - this.token.at < 50 * 60) return this.token.value;
		const b64 = (v: object) => Buffer.from(JSON.stringify(v)).toString('base64url');
		const input = `${b64({ alg: 'ES256', kid: this.config.keyId })}.${b64({ iss: this.config.teamId, iat: Math.floor(now) })}`;
		const signature = sign('sha256', Buffer.from(input), {
			key: createPrivateKey(this.config.key),
			dsaEncoding: 'ieee-p1363'
		}).toString('base64url');
		this.token = { value: `${input}.${signature}`, at: now };
		return this.token.value;
	}

	private connection(origin: string): ClientHttp2Session {
		const open = this.sessions.get(origin);
		if (open && !open.closed && !open.destroyed) return open;
		const session = connect(origin);
		session.on('error', () => {
			if (this.sessions.get(origin) === session) this.sessions.delete(origin);
		});
		session.unref();
		this.sessions.set(origin, session);
		return session;
	}

	send(subscription: PushSubscriptionRecord, notice: Notice, now: number): Promise<SendResult> {
		if (
			(subscription.kind !== 'apns' && subscription.kind !== 'apns_dev') ||
			!/^[0-9a-f]{64,200}$/i.test(subscription.endpoint)
		) {
			return Promise.resolve('gone');
		}
		const origin =
			subscription.kind === 'apns_dev' ? this.config.sandboxOrigin : this.config.origin;
		const body = JSON.stringify({
			aps: {
				alert: { title: notice.title, body: notice.body },
				sound: 'default',
				'thread-id': notice.kind
			},
			url: notice.url
		});
		return new Promise((resolve) => {
			let session: ClientHttp2Session;
			try {
				session = this.connection(origin);
			} catch {
				resolve('failed');
				return;
			}
			const request = session.request({
				':method': 'POST',
				':path': `/3/device/${subscription.endpoint}`,
				authorization: `bearer ${this.bearer(now)}`,
				'apns-topic': this.config.topic,
				'apns-push-type': 'alert',
				'apns-priority': notice.kind === 'turn' ? '10' : '5',
				'apns-collapse-id': notice.tag.slice(0, 64),
				'content-type': 'application/json'
			});
			request.setTimeout(10_000, () => {
				request.close();
				resolve('failed');
			});
			request.on('response', (headers) => {
				const status = Number(headers[':status']);
				if (status === 200) {
					request.resume();
					resolve('sent');
					return;
				}
				// 410, or a 400 whose reason says the token is no good: forget the token. Any
				// other refusal (a bad topic or key: the host's mistake) keeps it.
				let text = '';
				request.setEncoding('utf8');
				request.on('data', (chunk: string) => (text += chunk.slice(0, 1024)));
				request.on('end', () => {
					let reason = '';
					try {
						reason = String((JSON.parse(text) as { reason?: unknown }).reason ?? '');
					} catch {
						// not JSON: no reason
					}
					resolve(status === 410 || APNS_GONE.has(reason) ? 'gone' : 'failed');
				});
			});
			request.on('error', () => resolve('failed'));
			request.end(body);
		});
	}

	close(): void {
		for (const session of this.sessions.values()) session.close();
		this.sessions.clear();
	}
}

/** Sends notices to a player's subscriptions, by their preferences and within the limits. */
export class Notifier {
	readonly store: PushStore;
	readonly web: WebPushSender | null;
	readonly apns: ApnsSender | null;
	/** Push services allowed beyond the browsers' own: a test's fake one alone. */
	readonly extraHosts: readonly RegExp[];
	private readonly clock: () => number;
	private readonly log: Log;
	private readonly maxRateEntries: number;
	/** (player, kind) -> when one was last sent; player -> the sends in the last hour. */
	private readonly last = new Map<string, number>();
	private readonly hour = new Map<string, number[]>();

	constructor(
		store: PushStore,
		senders: { web?: WebPushSender | null; apns?: ApnsSender | null },
		clock: () => number,
		log: Log,
		options: { maxRateEntries?: number } = {}
	) {
		this.store = store;
		this.web = senders.web ?? null;
		this.extraHosts = this.web?.extraHosts ?? [];
		this.apns = senders.apns ?? null;
		this.clock = clock;
		this.log = log;
		const maxRateEntries = options.maxRateEntries ?? MAX_RATE_ENTRIES;
		if (!Number.isSafeInteger(maxRateEntries) || maxRateEntries < 1) {
			throw new RangeError(`maxRateEntries must be a positive integer, not ${maxRateEntries}`);
		}
		this.maxRateEntries = maxRateEntries;
	}

	/** Drop rate-limit history for a player (e.g. when erased). */
	forget(playerId: string): void {
		this.hour.delete(playerId);
		for (const kind of ['turn', 'friend', 'invite', 'club', 'tournament', 'waitlist'] as const) {
			this.last.delete(`${playerId}\n${kind}`);
		}
	}

	/** Remove expired rate-limit entries whose windows have passed (P12.3). */
	pruneRateMaps(now: number = this.clock()): void {
		for (const [key, at] of this.last) {
			if (now - at < MAX_KIND_GAP_SECONDS) break;
			this.last.delete(key);
		}
		for (const [playerId, times] of this.hour) {
			const newest = times[times.length - 1];
			if (newest !== undefined && now - newest < HOUR_SECONDS) break;
			this.hour.delete(playerId);
		}
	}

	/** Current entry counts of the bounded rate-limit maps, after pruning expired windows. */
	rateMapSizes(): { last: number; hour: number } {
		this.pruneRateMaps();
		return { last: this.last.size, hour: this.hour.size };
	}

	/** Whether the rate limits let one more of `kind` go to the player now; counts it if so. */
	private allowed(playerId: string, kind: PushKind, now: number): boolean {
		this.pruneRateMaps(now);
		const key = `${playerId}\n${kind}`;
		const last = this.last.get(key);
		if (last !== undefined && now - last < KIND_GAP_SECONDS[kind]) return false;
		const recent = (this.hour.get(playerId) ?? []).filter((t) => now - t < HOUR_SECONDS);
		if (recent.length >= HOURLY_LIMIT) return false;
		recent.push(now);
		this.hour.delete(playerId);
		this.hour.set(playerId, recent);
		while (this.hour.size > this.maxRateEntries) {
			const oldest = this.hour.keys().next();
			if (oldest.done) break;
			this.hour.delete(oldest.value);
		}
		this.last.delete(key);
		this.last.set(key, now);
		while (this.last.size > this.maxRateEntries) {
			const oldest = this.last.keys().next();
			if (oldest.done) break;
			this.last.delete(oldest.value);
		}
		return true;
	}

	/**
	 * Send `notice` to every subscription of the player that has its kind turned on. Resolves
	 * to how many push services took it. Never throws: a notification is a nicety.
	 */
	async notify(playerId: string, notice: Notice): Promise<number> {
		try {
			const subscriptions = await this.store.subscriptions(playerId);
			if (!subscriptions.length) return 0;
			const prefs = await this.store.preferences(playerId);
			const on =
				notice.kind === 'turn'
					? prefs.turn
					: notice.kind === 'friend'
						? prefs.friends
						: notice.kind === 'club'
							? prefs.club === true
							: notice.kind === 'tournament'
								? prefs.tournament === true
								: notice.kind === 'waitlist'
									? prefs.waitlist === true
									: prefs.invites;
			if (!on) return 0;
			const now = this.clock();
			if (!this.allowed(playerId, notice.kind, now)) return 0;
			let sent = 0;
			for (const subscription of subscriptions) {
				const sender = subscription.kind === 'web' ? this.web : this.apns;
				if (sender === null) continue;
				const result = await sender.send(subscription, notice, now);
				if (result === 'sent') sent += 1;
				if (result === 'gone') await this.store.drop(subscription.id);
			}
			return sent;
		} catch (error) {
			this.log.error('A push notification failed', error);
			return 0;
		}
	}
}
