// The voice service's rooms (P4C.4): one for each table with people in voice,
// each a mediasoup Router for its audio and the MLS delivery service for its
// group (delivery.ts), behind voice signalling v2 (src/lib/voice/signalling.ts).
//
// A socket's first message is `hello`, with a voice token from the table
// server (tokens.ts). Everything a room does happens in that room's order: its
// sockets' requests and their departures, one at a time, so the delivery
// service sees one commit at a time and every page hears of each change in
// the order it happened. A socket's answers come in the order it asked.
//
// The service keeps everything in memory and nothing after a room empties. It
// logs counts, durations and errors (log.ts), never who.
import { randomBytes } from 'node:crypto';
import type { IncomingMessage } from 'node:http';
import type { types as ms } from 'mediasoup';
import { Delivery, type Outcome } from '../../voice/delivery.ts';
import type { Identity } from '../../voice/group.ts';
import {
	CLOSE,
	MAX_MESSAGE_BYTES,
	REQUEST_TYPES,
	VOICE_PROTOCOL,
	fromBase64,
	toBase64,
	type Answer,
	type ClientMessage,
	type Notice,
	type PeerInfo,
	type PeerStatus,
	type RequestType,
	type Requests,
	type VoiceError
} from '../../voice/signalling.ts';
import { Buckets, PLAYER_HELLOS, PLAYER_MESSAGES } from './limits.ts';
import { redact, type Log } from './log.ts';
import { AUDIO_LEVEL_URI, type Media } from './media.ts';
import type { SeatList } from './seats.ts';
import { TokenLedger, readToken } from './tokens.ts';

// A room holds at most one socket a seat, and a table has nine.
export const MAX_PEERS = 9;
// What one socket may send: a burst, then a steady rate. Joining a full room
// takes about twenty requests; a page then sends almost nothing.
export const RATE = { burst: 60, perSecond: 20 };
// How long a socket may stay open before its hello is answered (P4C.8). A page
// says hello at once; a socket that said nothing would otherwise stay as long
// as it answered pings.
export const HELLO_MS = 10_000;

// The service's end of one WebSocket.
export interface Transport {
	send(text: string): void;
	close(code: number, reason: string): void;
}

export interface Session {
	receive(text: string): void;
	closed(): void;
}

export type VoiceServiceOptions = {
	// The voice key (tokens.ts `voiceKey`).
	key: Uint8Array;
	media: Media;
	log: Log;
	// Seconds since the epoch.
	now?: () => number;
	rate?: { burst: number; perSecond: number };
	// What one player may do across all their sockets (limits.ts).
	playerHellos?: { burst: number; perSecond: number };
	playerMessages?: { burst: number; perSecond: number };
	helloMs?: number;
	// The most rooms, and the most people across them, the service carries at
	// once (P4C.7): what the host's uplink allows. Without them, no limit.
	maxRooms?: number;
	maxPeople?: number;
};

class Failure extends Error {
	readonly code: VoiceError;
	readonly groupInfo: string | null | undefined;

	constructor(code: VoiceError, groupInfo?: string | null) {
		super(code);
		this.code = code;
		this.groupInfo = groupInfo;
	}
}

function fail(code: VoiceError, groupInfo?: string | null): never {
	throw new Failure(code, groupInfo);
}

type Peer = {
	id: string;
	identity: Identity;
	transport: Transport;
	leaf: number | null;
	send: ms.WebRtcTransport | null;
	recv: ms.WebRtcTransport | null;
	producer: ms.Producer | null;
	consumers: Map<string, ms.Consumer>;
	// What the person last said of themself (`status`, P4C.6).
	status: PeerStatus;
};

type Accepted = Extract<Outcome, { accepted: true }>;

// Who a table lets into its voice room, from its last seat list (seats.ts),
// and who of them may not speak, until when in milliseconds (P4C.8).
type Allowed = {
	at: number;
	seats: Set<string>;
	blocks: Set<string>;
	silenced: Map<string, number>;
};
const seatKey = ({ seat, player }: Identity) => `${seat}:${player}`;
const pairKey = (a: string, b: string) => (a < b ? `${a}|${b}` : `${b}|${a}`);
// A list that empties a room is kept this long, so a token issued just before
// it cannot open the room again.
const EMPTY_KEPT_MS = 120_000;
type Request = Exclude<ClientMessage, { type: 'hello' }>;
type Reply = (result: object) => void;

class Room {
	readonly table: string;
	readonly number: number;
	readonly opened: number;
	readonly router: ms.Router;
	readonly delivery: Delivery;
	peers = new Map<string, Peer>();
	most = 0;
	#queue: Promise<void> = Promise.resolve();

	constructor(
		table: string,
		number: number,
		opened: number,
		router: ms.Router,
		delivery: Delivery
	) {
		this.table = table;
		this.number = number;
		this.opened = opened;
		this.router = router;
		this.delivery = delivery;
	}

	// Run `work` after everything the room was asked to do before it.
	serial<T>(work: () => Promise<T>): Promise<T> {
		const done = this.#queue.then(work);
		this.#queue = done.then(
			() => {},
			() => {}
		);
		return done;
	}

	tell(peer: Peer, notice: Notice): void {
		peer.transport.send(JSON.stringify(notice));
	}

	tellAll(notice: Notice, except?: Peer): void {
		for (const peer of this.peers.values()) if (peer !== except) this.tell(peer, notice);
	}

	info(peer: Peer): PeerInfo {
		return { peer: peer.id, leaf: peer.leaf, producer: peer.producer?.id ?? null, ...peer.status };
	}

	groupInfo(): string | null {
		const info = this.delivery.groupInfo;
		return info ? toBase64(info) : null;
	}
}

const isObject = (value: unknown): value is Record<string, unknown> =>
	typeof value === 'object' && value !== null && !Array.isArray(value);
const isId = (value: unknown): value is string =>
	typeof value === 'string' && value.length > 0 && value.length <= 64;

// A message of this protocol, as far as its id and type. Each request's fields
// are checked where it is handled; mediasoup checks the WebRTC parameters.
function parse(text: string): ClientMessage | null {
	let message: unknown;
	try {
		message = JSON.parse(text);
	} catch {
		return null;
	}
	if (!isObject(message)) return null;
	if (!Number.isSafeInteger(message.id) || (message.id as number) < 0) return null;
	if (!REQUEST_TYPES.includes(message.type as RequestType)) return null;
	return message as ClientMessage;
}

function withoutAudioLevel(capabilities: ms.RtpCapabilities): ms.RtpCapabilities {
	return {
		...capabilities,
		headerExtensions: capabilities.headerExtensions?.filter(({ uri }) => uri !== AUDIO_LEVEL_URI)
	};
}

const reason = (error: unknown): string => (error instanceof Error ? error.message : String(error));

/** The counts behind {@link VoiceService.tally}, each since the service started. */
type Tally = {
	/** People let into a room. */
	joins: number;
	/** Hellos refused, by the code the page was told (`bad-token`, `not-seated`, `full`, …). */
	refused: Record<string, number>;
	/** Sockets closed for saying no hello, sending too much or not speaking voice signalling. */
	dropped: number;
	/** Requests that failed in the service itself, not by a rule. */
	failed_requests: number;
	/** Media transports whose ICE lost its path, and pages that asked for ICE again. */
	paths_lost: number;
	ice_restarts: number;
	/** Media transports whose DTLS handshake failed. */
	dtls_failed: number;
	/** Media workers that died and were replaced (P4C.7). */
	media_deaths: number;
};

/** What `GET /counts` answers on the voice service's loopback port (P7.1). */
export type VoiceTally = Tally & {
	/** When the service started, in seconds since the epoch. */
	since: number;
	rooms: number;
	people: number;
	rooms_opened: number;
};

/** OpenMetrics 1.0 media type for the voice service's loopback `/metrics` endpoint (P12.3). */
export const VOICE_OPENMETRICS_CONTENT_TYPE =
	'application/openmetrics-text; version=1.0.0; charset=utf-8';

/** Point-in-time metrics snapshot exported by {@link VoiceService.metrics}. */
export interface VoiceMetricsSnapshot {
	tally: VoiceTally;
	sockets: number;
	wsMessages: number;
	wsLatencyP95Ms: number;
	uptimeSeconds: number;
}

const VOICE_LOOPBACK = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1']);
const VOICE_PROXY_HEADERS = [
	'x-forwarded-for',
	'x-forwarded-host',
	'x-real-ip',
	'forwarded'
] as const;

/** Only direct loopback requests without proxy forwarding headers may scrape `/metrics`. */
export function isVoiceLoopbackMetricsRequest(req: IncomingMessage): boolean {
	const remote = req.socket?.remoteAddress;
	if (!remote || !VOICE_LOOPBACK.has(remote)) return false;
	for (const name of VOICE_PROXY_HEADERS) {
		if (req.headers[name] !== undefined) return false;
	}
	return true;
}

/** Build one PII-redacted structured JSON log line for `rivermind-poker-voice` (P12.3, Q-6). */
export function formatVoiceJsonLog(
	line: string,
	level: 'info' | 'warn' | 'error' = 'info',
	event = 'voice'
): string {
	const clean = redact(line)
		.replace(/\bs1\.[A-Za-z0-9._-]+\b/g, '[redacted]')
		.replace(/\bp_[A-Za-z0-9_-]{4,}\b/g, '[player]');
	return JSON.stringify({
		ts: new Date().toISOString(),
		level,
		service: 'rivermind-poker-voice',
		event,
		message: clean
	});
}

function voiceMetricNumber(value: number): string {
	if (!Number.isFinite(value)) return '0';
	return Number.isInteger(value) ? String(value) : value.toFixed(3).replace(/\.?0+$/, '');
}

function escapeVoiceLabel(value: string): string {
	return value.replace(/\\/g, '\\\\').replace(/\n/g, '\\n').replace(/"/g, '\\"');
}

/** Render the voice service's live state and rolling latencies in OpenMetrics 1.0 format (P12.3). */
export function formatVoiceMetrics(
	snapshot: VoiceMetricsSnapshot,
	extra: {
		mediaAlive?: boolean;
		httpByStatus?: Readonly<Record<'2xx' | '3xx' | '4xx' | '5xx', number>>;
		httpLatencyP95Ms?: number;
	} = {}
): string {
	const lines: string[] = [];
	const gauge = (name: string, help: string, value: number) => {
		lines.push(
			`# HELP ${name} ${help}`,
			`# TYPE ${name} gauge`,
			`${name} ${voiceMetricNumber(value)}`
		);
	};
	const counter = (name: string, help: string, value: number) => {
		lines.push(
			`# HELP ${name} ${help}`,
			`# TYPE ${name} counter`,
			`${name} ${voiceMetricNumber(value)}`
		);
	};

	const { tally } = snapshot;
	const mem = process.memoryUsage();
	gauge('rivermind_voice_up', 'Whether rivermind-poker-voice is serving.', 1);
	gauge(
		'rivermind_voice_uptime_seconds',
		'Voice service uptime in seconds.',
		Math.max(0, snapshot.uptimeSeconds)
	);
	gauge(
		'rivermind_voice_process_resident_memory_bytes',
		'Voice service resident set size in bytes.',
		mem.rss
	);
	if (extra.mediaAlive !== undefined) {
		gauge(
			'rivermind_voice_media_alive',
			'Whether the mediasoup worker is alive (1) or down (0).',
			extra.mediaAlive ? 1 : 0
		);
	}
	gauge('rivermind_voice_rooms_active', 'Open voice rooms.', tally.rooms);
	gauge('rivermind_voice_people_active', 'People currently in voice rooms.', tally.people);
	gauge('rivermind_voice_sockets_active', 'Open /voice WebSocket connections.', snapshot.sockets);
	counter(
		'rivermind_voice_rooms_opened_total',
		'Voice rooms opened since start.',
		tally.rooms_opened
	);
	counter('rivermind_voice_joins_total', 'People let into voice rooms since start.', tally.joins);

	const refusedEntries = Object.entries(tally.refused).sort(([a], [b]) => a.localeCompare(b));
	if (refusedEntries.length > 0) {
		lines.push(
			'# HELP rivermind_voice_refused_total Hellos refused by reason.',
			'# TYPE rivermind_voice_refused_total counter'
		);
		for (const [code, count] of refusedEntries) {
			lines.push(`rivermind_voice_refused_total{reason="${escapeVoiceLabel(code)}"} ${count}`);
		}
	}

	counter(
		'rivermind_voice_dropped_total',
		'Voice sockets dropped for protocol or rate errors.',
		tally.dropped
	);
	counter(
		'rivermind_voice_failed_requests_total',
		'Internal voice signalling request failures.',
		tally.failed_requests
	);
	counter(
		'rivermind_voice_paths_lost_total',
		'Media transports that lost ICE connectivity.',
		tally.paths_lost
	);
	counter(
		'rivermind_voice_ice_restarts_total',
		'ICE restart requests handled.',
		tally.ice_restarts
	);
	counter('rivermind_voice_dtls_failed_total', 'DTLS handshake failures.', tally.dtls_failed);
	counter(
		'rivermind_voice_media_deaths_total',
		'Media worker deaths replaced since start.',
		tally.media_deaths
	);
	counter(
		'rivermind_voice_errors_total',
		'Total voice errors (dropped sockets, failed requests, DTLS failures and media deaths).',
		tally.dropped + tally.failed_requests + tally.dtls_failed + tally.media_deaths
	);
	counter(
		'rivermind_voice_ws_messages_total',
		'Voice signalling messages processed since start.',
		snapshot.wsMessages
	);
	gauge(
		'rivermind_voice_ws_latency_p95_ms',
		'Rolling p95 voice signalling message latency in milliseconds.',
		snapshot.wsLatencyP95Ms
	);

	if (extra.httpByStatus) {
		lines.push(
			'# HELP rivermind_voice_http_requests_total Voice loopback HTTP responses by status class.',
			'# TYPE rivermind_voice_http_requests_total counter',
			`rivermind_voice_http_requests_total{status="2xx"} ${extra.httpByStatus['2xx']}`,
			`rivermind_voice_http_requests_total{status="3xx"} ${extra.httpByStatus['3xx']}`,
			`rivermind_voice_http_requests_total{status="4xx"} ${extra.httpByStatus['4xx']}`,
			`rivermind_voice_http_requests_total{status="5xx"} ${extra.httpByStatus['5xx']}`
		);
	}
	if (extra.httpLatencyP95Ms !== undefined) {
		gauge(
			'rivermind_voice_http_latency_p95_ms',
			'Rolling p95 voice loopback HTTP latency in milliseconds.',
			extra.httpLatencyP95Ms
		);
	}

	lines.push('# EOF');
	return `${lines.join('\n')}\n`;
}

export class VoiceService {
	#key: Uint8Array;
	#media: Media;
	#log: Log;
	#now: () => number;
	#rate: { burst: number; perSecond: number };
	#ledger = new TokenLedger();
	#rooms = new Map<string, Room>();
	#opening = new Map<string, Promise<Room>>();
	#allowed = new Map<string, Allowed>();
	#roomsOpened = 0;
	#since: number;
	#tally: Tally = {
		joins: 0,
		refused: {},
		dropped: 0,
		failed_requests: 0,
		paths_lost: 0,
		ice_restarts: 0,
		dtls_failed: 0,
		media_deaths: 0
	};
	#closing = false;
	#hellos: Buckets;
	#messages: Buckets;
	#helloMs: number;
	#maxRooms: number;
	#maxPeople: number;
	// Each suspended person's timer, which lets them speak again when it ends.
	#lifts = new Map<Peer, ReturnType<typeof setTimeout>>();
	#sockets = 0;
	#wsMessages = 0;
	#wsSamples = new Float64Array(512);
	#wsFilled = 0;
	#wsCursor = 0;

	constructor({
		key,
		media,
		log,
		now,
		rate,
		playerHellos,
		playerMessages,
		helloMs,
		maxRooms,
		maxPeople
	}: VoiceServiceOptions) {
		this.#key = key;
		this.#media = media;
		this.#log = (line) => log(redact(line));
		this.#now = now ?? (() => Date.now() / 1000);
		this.#since = this.#now();
		this.#rate = rate ?? RATE;
		const hellos = playerHellos ?? PLAYER_HELLOS;
		const messages = playerMessages ?? PLAYER_MESSAGES;
		this.#hellos = new Buckets(hellos.perSecond, hellos.burst, this.#now);
		this.#messages = new Buckets(messages.perSecond, messages.burst, this.#now);
		this.#helloMs = helloMs ?? HELLO_MS;
		this.#maxRooms = maxRooms ?? Infinity;
		this.#maxPeople = maxPeople ?? Infinity;
		media.onreset = () => this.#reset();
		media.ondied = () => this.#mediaDied();
	}

	/** What the service has seen since it started (P7.1): counts alone, never who. */
	get tally(): VoiceTally {
		return {
			since: this.#since,
			...this.counts,
			rooms_opened: this.#roomsOpened,
			...structuredClone(this.#tally)
		};
	}

	#observeWsLatency(ms: number): void {
		this.#wsMessages += 1;
		if (!Number.isFinite(ms)) return;
		this.#wsSamples[this.#wsCursor] = ms < 0 ? 0 : ms;
		this.#wsCursor = (this.#wsCursor + 1) % this.#wsSamples.length;
		if (this.#wsFilled < this.#wsSamples.length) this.#wsFilled += 1;
	}

	#wsLatencyP95(): number {
		if (this.#wsFilled === 0) return 0;
		const sorted = Array.from(this.#wsSamples.subarray(0, this.#wsFilled)).sort((a, b) => a - b);
		const rank = Math.min(sorted.length - 1, Math.max(0, Math.ceil(0.95 * sorted.length) - 1));
		return sorted[rank];
	}

	/** Live counts and bounded p95 signalling latency for OpenMetrics scraping (P12.3). */
	get metrics(): VoiceMetricsSnapshot {
		return {
			tally: this.tally,
			sockets: this.#sockets,
			wsMessages: this.#wsMessages,
			wsLatencyP95Ms: this.#wsLatencyP95(),
			uptimeSeconds: Math.max(0, this.#now() - this.#since)
		};
	}

	#count(name: Exclude<keyof Tally, 'refused'>): void {
		this.#tally[name]++;
	}

	// How many rooms are open and how many people are in them.
	get counts(): { rooms: number; people: number } {
		let people = 0;
		for (const room of this.#rooms.values()) people += room.peers.size;
		return { rooms: this.#rooms.size, people };
	}

	open(transport: Transport): Session {
		let joined: { room: Room; peer: Peer } | null = null;
		let hello: Promise<void> | null = null;
		let tokens = this.#rate.burst;
		let last = this.#now();
		let gone = false;
		let departed = false;
		let queue: Promise<void> = Promise.resolve();
		this.#sockets += 1;

		const answer = (message: Answer) => {
			if (!gone) transport.send(JSON.stringify(message));
		};
		const refuse = (id: number, error: unknown) => {
			if (error instanceof Failure) {
				answer({
					id,
					ok: false,
					error: error.code,
					...(error.groupInfo !== undefined ? { groupInfo: error.groupInfo } : {})
				});
			} else {
				answer({ id, ok: false, error: 'failed' });
			}
		};
		const depart = async () => {
			gone = true;
			if (departed) return;
			departed = true;
			if (this.#sockets > 0) this.#sockets -= 1;
			await hello;
			if (joined) {
				const { room, peer } = joined;
				await room.serial(() => this.#depart(room, peer));
			}
		};
		const shut = (code: number, why: string) => {
			if (gone) return;
			gone = true;
			clearTimeout(deadline);
			transport.close(code, why);
			void depart();
		};
		// A socket that has not been let in by then is closed.
		const deadline = setTimeout(() => {
			if (joined) return;
			this.#log('closed a socket that said no hello');
			this.#count('dropped');
			shut(CLOSE.protocol, 'no hello');
		}, this.#helloMs);
		deadline.unref?.();

		const handle = async (message: ClientMessage) => {
			if (gone) return;
			const started = performance.now();
			try {
				if (message.type === 'hello') {
					if (joined) {
						answer({ id: message.id, ok: false, error: 'bad-request' });
						return;
					}
					try {
						const { room, peer, welcome } = await this.#hello(message, transport);
						joined = { room, peer };
						clearTimeout(deadline);
						answer({ ...welcome, id: message.id, ok: true });
					} catch (error) {
						refuse(message.id, error);
						const code = error instanceof Failure ? error.code : 'failed';
						this.#tally.refused[code] = (this.#tally.refused[code] ?? 0) + 1;
						shut(
							code === 'bad-token'
								? CLOSE.unauthorised
								: code === 'not-seated'
									? CLOSE.unseated
									: code === 'too-many'
										? CLOSE.rate
										: code === 'full'
											? CLOSE.full
											: CLOSE.protocol,
							'hello refused'
						);
					}
					return;
				}
				if (!joined) {
					answer({ id: message.id, ok: false, error: 'bad-request' });
					return;
				}
				const { room, peer } = joined;
				await room.serial(async () => {
					let replied = false;
					const reply: Reply = (result) => {
						replied = true;
						answer({ ...result, id: message.id, ok: true } as Answer);
					};
					try {
						if (room.peers.get(peer.id) !== peer) fail('failed');
						await this.#request(room, peer, message, reply);
					} catch (error) {
						if (!(error instanceof Failure)) {
							this.#log(`room ${room.number}: ${message.type} failed: ${reason(error)}`);
							this.#count('failed_requests');
						}
						if (!replied) refuse(message.id, error);
					}
				});
			} finally {
				this.#observeWsLatency(performance.now() - started);
			}
		};

		return {
			receive: (text) => {
				if (gone) return;
				if (text.length > MAX_MESSAGE_BYTES) {
					this.#count('dropped');
					shut(CLOSE.protocol, 'too large');
					return;
				}
				const now = this.#now();
				tokens = Math.min(this.#rate.burst, tokens + (now - last) * this.#rate.perSecond);
				last = now;
				// A socket's own limit, then its player's across all their sockets.
				const player = (joined as { peer: Peer } | null)?.peer.identity.player;
				if (tokens < 1 || (player !== undefined && !this.#messages.allow(player))) {
					this.#log('closed a socket that sent too much');
					this.#count('dropped');
					shut(CLOSE.rate, 'too many messages');
					return;
				}
				tokens -= 1;
				const message = parse(text);
				if (!message || (!joined && !hello && message.type !== 'hello')) {
					this.#count('dropped');
					shut(CLOSE.protocol, 'not voice signalling v2');
					return;
				}
				const done = queue.then(() => handle(message));
				if (message.type === 'hello' && !hello) hello = done.catch(() => {});
				queue = done.catch((error: unknown) => {
					this.#log(`a request failed: ${reason(error)}`);
				});
			},
			closed: () => {
				clearTimeout(deadline);
				void depart();
			}
		};
	}

	// The table's room, opened if nobody is in voice there yet.
	async #roomFor(table: string): Promise<Room> {
		const open = this.#rooms.get(table);
		if (open) return open;
		let opening = this.#opening.get(table);
		if (!opening) {
			// As many rooms as the host's uplink allows, and no more (P4C.7).
			if (this.#rooms.size + this.#opening.size >= this.#maxRooms) {
				this.#log('refused a hello: every room is taken');
				fail('full');
			}
			opening = (async () => {
				const router = await this.#media.createRouter();
				const delivery = await Delivery.create(randomBytes(16));
				const room = new Room(table, ++this.#roomsOpened, this.#now(), router, delivery);
				this.#rooms.set(table, room);
				this.#log(`room ${room.number} opened`);
				return room;
			})();
			this.#opening.set(table, opening);
			const forget = () => this.#opening.delete(table);
			opening.then(forget, forget);
		}
		return opening;
	}

	async #hello(
		message: Extract<ClientMessage, { type: 'hello' }>,
		transport: Transport
	): Promise<{ room: Room; peer: Peer; welcome: Requests['hello']['response'] }> {
		if (this.#closing) fail('failed');
		if (message.v !== VOICE_PROTOCOL) fail('unsupported-version');
		const now = this.#now();
		const token = readToken(this.#key, message.token, message.table, now);
		if (typeof token === 'string') {
			this.#log(`refused a token: ${token}`);
			fail('bad-token');
		}
		if (!this.#ledger.admit(token, now)) {
			this.#log('refused a token: reused');
			fail('bad-token');
		}
		// However many tokens they hold, a player comes in only so often.
		if (!this.#hellos.allow(token.player)) {
			this.#log('refused a hello: too many from one player');
			fail('too-many');
		}
		const identity: Identity = { player: token.player, seat: token.seat };
		// A room can close while someone waits to come in; they open the next one.
		for (;;) {
			const room = await this.#roomFor(token.table);
			const entered = await room.serial(async () => {
				if (this.#rooms.get(token.table) !== room) return null;
				try {
					return await this.#enter(room, identity, transport);
				} catch (error) {
					// A room opened for someone who was then refused is not left open.
					if (room.peers.size === 0 && this.#rooms.get(room.table) === room) this.#shut(room);
					throw error;
				}
			});
			if (entered) return entered;
		}
	}

	// Close a room nobody is in.
	#shut(room: Room): void {
		room.delivery.close();
		room.router.close();
		if (this.#rooms.get(room.table) === room) this.#rooms.delete(room.table);
		const lasted = Math.round(this.#now() - room.opened);
		this.#log(`room ${room.number} closed after ${lasted} s, at most ${room.most} in voice`);
	}

	// Let someone into a room, in that room's order.
	async #enter(
		room: Room,
		identity: Identity,
		transport: Transport
	): Promise<{ room: Room; peer: Peer; welcome: Requests['hello']['response'] } | null> {
		// The table has the last word on who is seated. Before it has said
		// (the voice service has just started), the token alone admits.
		const allowed = this.#allowed.get(room.table);
		if (allowed && !allowed.seats.has(seatKey(identity))) {
			this.#log('refused a socket: not seated');
			fail('not-seated');
		}
		// One socket a seat: a page that comes back, or a new holder of the seat,
		// takes the place of whoever had it.
		for (const other of [...room.peers.values()]) {
			if (other.identity.seat === identity.seat) {
				other.transport.close(CLOSE.replaced, 'the seat joined again');
				await this.#depart(room, other);
			}
		}
		if (this.#rooms.get(room.table) !== room) return null;
		if (room.peers.size >= MAX_PEERS) fail('too-many');
		// As many people as the host's uplink allows, and no more (P4C.7). A
		// page that came back to its own seat was counted out just above.
		if (this.counts.people >= this.#maxPeople) {
			this.#log('refused a hello: voice is full');
			fail('full');
		}
		const peer: Peer = {
			id: randomBytes(9).toString('base64url'),
			identity,
			transport,
			leaf: null,
			send: null,
			recv: null,
			producer: null,
			consumers: new Map(),
			status: { muted: false, deafened: false }
		};
		const peers = [...room.peers.values()].map((other) => room.info(other));
		room.peers.set(peer.id, peer);
		room.most = Math.max(room.most, room.peers.size);
		this.#log(`room ${room.number}: someone joined (${room.peers.size} in voice)`);
		this.#count('joins');
		const welcome: Requests['hello']['response'] = {
			v: VOICE_PROTOCOL,
			peer: peer.id,
			seat: identity.seat,
			player: identity.player,
			service: toBase64(room.delivery.servicePublicKey),
			group: toBase64(room.delivery.groupId),
			groupInfo: room.groupInfo(),
			routerRtpCapabilities: withoutAudioLevel(room.router.rtpCapabilities),
			peers,
			statuses: true,
			silenced: this.#silencedUntil(room, peer),
			restarts: true
		};
		if (welcome.silenced) this.#liftLater(room, peer, welcome.silenced);
		return { room, peer, welcome };
	}

	// Someone's socket closed, or another took their seat: their audio stops,
	// everyone hears so, and the group is asked to remove their leaf. The last
	// to leave closes the room.
	async #depart(room: Room, peer: Peer): Promise<void> {
		if (room.peers.get(peer.id) !== peer) return;
		room.peers.delete(peer.id);
		clearTimeout(this.#lifts.get(peer));
		this.#lifts.delete(peer);
		// Their audio ends for everyone now, before anyone hears they left, rather
		// than whenever mediasoup reports the producer closed.
		if (peer.producer) {
			for (const other of room.peers.values()) {
				for (const consumer of [...other.consumers.values()]) {
					if (consumer.producerId !== peer.producer.id) continue;
					other.consumers.delete(consumer.id);
					consumer.close();
					room.tell(other, { notice: 'consumer.closed', consumer: consumer.id });
				}
			}
		}
		peer.send?.close();
		peer.recv?.close();
		room.tellAll({ notice: 'left', peer: peer.id });
		this.#log(`room ${room.number}: someone left (${room.peers.size} in voice)`);
		if (room.peers.size === 0) {
			this.#shut(room);
			return;
		}
		if (peer.leaf === null) return;
		// With nobody left in the group, it is gone: the next to join makes a new one.
		if (![...room.peers.values()].some((one) => one.leaf !== null)) {
			room.delivery.close();
			return;
		}
		const proposal = await room.delivery.remove(peer.leaf);
		if (proposal) room.tellAll({ notice: 'mls', message: toBase64(proposal) });
	}

	async #request(room: Room, peer: Peer, message: Request, reply: Reply): Promise<void> {
		switch (message.type) {
			case 'group.create': {
				if (peer.leaf !== null) fail('bad-request');
				const groupInfo = fromBase64(message.groupInfo) ?? fail('malformed');
				const outcome = await room.delivery.open(groupInfo, peer.identity);
				if (!outcome.accepted) fail(outcome.refusal, room.groupInfo());
				peer.leaf = (outcome as Accepted).joined!.leaf;
				reply({ epoch: 0, leaf: peer.leaf });
				return;
			}
			case 'group.commit': {
				const commit = fromBase64(message.commit) ?? fail('malformed');
				const groupInfo = fromBase64(message.groupInfo) ?? fail('malformed');
				const outcome = await room.delivery.submit(commit, groupInfo, peer.identity, peer.leaf);
				if (!outcome.accepted) fail(outcome.refusal, room.groupInfo());
				await this.#accepted(room, peer, commit, outcome as Accepted, reply);
				return;
			}
			case 'transport.create': {
				const direction = message.direction;
				if (direction !== 'send' && direction !== 'recv') fail('bad-request');
				if (peer[direction]) fail('too-many');
				const transport = await room.router.createWebRtcTransport({
					webRtcServer: this.#media.server,
					enableUdp: true,
					enableTcp: true,
					preferUdp: true
				});
				peer[direction] = transport;
				transport.on('listenserverclose', () => {
					if (peer[direction] === transport) peer[direction] = null;
				});
				// A connection that fails or loses its path is counted, never whose (P7.1).
				transport.on('icestatechange', (state) => {
					if (state === 'disconnected') this.#count('paths_lost');
				});
				transport.on('dtlsstatechange', (state) => {
					if (state === 'failed') this.#count('dtls_failed');
				});
				reply({
					transport: transport.id,
					iceParameters: transport.iceParameters,
					iceCandidates: transport.iceCandidates,
					dtlsParameters: transport.dtlsParameters
				});
				return;
			}
			case 'transport.connect': {
				const transport = this.#transport(peer, message.transport);
				if (!isObject(message.dtlsParameters)) fail('bad-request');
				await transport.connect({
					dtlsParameters: message.dtlsParameters as unknown as ms.DtlsParameters
				});
				reply({});
				return;
			}
			case 'transport.restart': {
				// The page lost its path to the media server: new ICE credentials,
				// and everything on the transport stands.
				const transport = this.#transport(peer, message.transport);
				this.#count('ice_restarts');
				reply({ iceParameters: await transport.restartIce() });
				return;
			}
			case 'produce': {
				const transport = this.#transport(peer, message.transport);
				if (transport !== peer.send) fail('bad-request');
				if (peer.producer) fail('too-many');
				// Audio leaves a page only sealed under a key of the group, so a page
				// sends nothing until it is in it.
				if (peer.leaf === null) fail('not-allowed');
				// Someone whose speaking is suspended is heard by nobody (P4C.8).
				if (this.#silencedUntil(room, peer) !== null) fail('not-allowed');
				const parameters = message.rtpParameters as unknown;
				if (!isObject(parameters)) fail('bad-request');
				const rtpParameters = parameters as unknown as ms.RtpParameters;
				// Audio levels on the wire would tell the server who is speaking.
				if (rtpParameters.headerExtensions?.some(({ uri }) => uri === AUDIO_LEVEL_URI)) {
					fail('not-allowed');
				}
				const producer = await transport.produce({ kind: 'audio', rtpParameters });
				peer.producer = producer;
				producer.on('transportclose', () => {
					if (peer.producer === producer) peer.producer = null;
				});
				reply({ producer: producer.id });
				room.tellAll({ notice: 'producer', peer: room.info(peer) }, peer);
				return;
			}
			case 'producer.pause':
			case 'producer.resume': {
				const producer = peer.producer ?? fail('unknown');
				await (message.type === 'producer.pause' ? producer.pause() : producer.resume());
				reply({});
				return;
			}
			case 'consume': {
				const transport = this.#transport(peer, message.transport);
				if (transport !== peer.recv) fail('bad-request');
				if (!isId(message.producer)) fail('bad-request');
				const owner = [...room.peers.values()].find((one) => one.producer?.id === message.producer);
				if (!owner || owner === peer) fail('unknown');
				// Either of two people who blocked the other never hears the other (P4.5).
				if (this.#blocked(room, peer, owner)) fail('not-allowed');
				if (peer.consumers.size >= MAX_PEERS) fail('too-many');
				for (const one of peer.consumers.values()) {
					if (one.producerId === message.producer) fail('too-many');
				}
				if (!isObject(message.rtpCapabilities)) fail('bad-request');
				const rtpCapabilities = message.rtpCapabilities as unknown as ms.RtpCapabilities;
				if (!room.router.canConsume({ producerId: message.producer, rtpCapabilities })) {
					fail('bad-request');
				}
				const consumer = await transport.consume({
					producerId: message.producer,
					rtpCapabilities,
					paused: true
				});
				peer.consumers.set(consumer.id, consumer);
				consumer.on('producerclose', () => {
					// Unless the service closed it first, as a departure or a block does.
					if (!peer.consumers.delete(consumer.id)) return;
					if (room.peers.get(peer.id) === peer) {
						room.tell(peer, { notice: 'consumer.closed', consumer: consumer.id });
					}
				});
				consumer.on('transportclose', () => peer.consumers.delete(consumer.id));
				reply({
					consumer: consumer.id,
					producer: message.producer,
					rtpParameters: consumer.rtpParameters
				});
				return;
			}
			case 'consumer.pause':
			case 'consumer.resume': {
				if (!isId(message.consumer)) fail('bad-request');
				const consumer = peer.consumers.get(message.consumer) ?? fail('unknown');
				await (message.type === 'consumer.pause' ? consumer.pause() : consumer.resume());
				reply({});
				return;
			}
			case 'status': {
				const { muted, deafened, listening = false } = message;
				if (
					typeof muted !== 'boolean' ||
					typeof deafened !== 'boolean' ||
					typeof listening !== 'boolean'
				) {
					fail('bad-request');
				}
				const changed =
					muted !== peer.status.muted ||
					deafened !== peer.status.deafened ||
					listening !== (peer.status.listening ?? false);
				// `listening` is named only while true, so a page from before never sees it.
				peer.status = listening ? { muted, deafened, listening } : { muted, deafened };
				reply({});
				if (changed) room.tellAll({ notice: 'peer', peer: room.info(peer) }, peer);
				return;
			}
		}
		fail('bad-request');
	}

	#transport(peer: Peer, id: unknown): ms.WebRtcTransport {
		if (!isId(id)) fail('bad-request');
		return [peer.send, peer.recv].find((one) => one?.id === id) ?? fail('unknown');
	}

	// A commit the service accepted. Everyone else applies it; its author hears
	// it was accepted; then everyone, the author and a newcomer included, gets
	// the removals still wanted, which nobody can carry out without having seen.
	async #accepted(
		room: Room,
		peer: Peer,
		commit: Uint8Array,
		outcome: Accepted,
		reply: Reply
	): Promise<void> {
		const stale = outcome.joined ? peer.leaf : null;
		if (outcome.joined) peer.leaf = outcome.joined.leaf;
		room.tellAll({ notice: 'mls', message: toBase64(commit) }, peer);
		reply({ epoch: Number(outcome.epoch), leaf: outcome.joined?.leaf ?? null });
		for (const proposal of outcome.proposals) {
			room.tellAll({ notice: 'mls', message: toBase64(proposal) });
		}
		// A page that joined again on the same socket leaves its old leaf behind.
		if (stale !== null) {
			const proposal = await room.delivery.remove(stale);
			if (proposal) room.tellAll({ notice: 'mls', message: toBase64(proposal) });
		}
		if (outcome.joined && peer.producer) {
			room.tellAll({ notice: 'producer', peer: room.info(peer) }, peer);
		}
		// The commit removed someone still connected: they are out of the group.
		for (const leaf of outcome.removed) {
			for (const one of [...room.peers.values()]) {
				if (one.leaf === leaf) {
					one.leaf = null;
					one.transport.close(CLOSE.removed, 'removed from the group');
					await this.#depart(room, one);
				}
			}
		}
	}

	// When this person's speaking suspension ends, in milliseconds, or null.
	#silencedUntil(room: Room, peer: Peer): number | null {
		const until = this.#allowed.get(room.table)?.silenced.get(peer.identity.player);
		return until !== undefined && until > this.#now() * 1000 ? until : null;
	}

	// Stop someone's audio for everyone, and tell their page until when.
	async #silence(room: Room, peer: Peer, until: number): Promise<void> {
		const producer = peer.producer;
		if (producer) {
			peer.producer = null;
			for (const other of room.peers.values()) {
				for (const consumer of [...other.consumers.values()]) {
					if (consumer.producerId !== producer.id) continue;
					other.consumers.delete(consumer.id);
					consumer.close();
					room.tell(other, { notice: 'consumer.closed', consumer: consumer.id });
				}
			}
			producer.close();
			room.tellAll({ notice: 'peer', peer: room.info(peer) }, peer);
		}
		room.tell(peer, { notice: 'silenced', until });
		this.#liftLater(room, peer, until);
		this.#log(`room ${room.number}: someone's speaking is suspended`);
	}

	// When a suspension ends, the page hears it may speak again.
	#liftLater(room: Room, peer: Peer, until: number): void {
		clearTimeout(this.#lifts.get(peer));
		const timer = setTimeout(
			() => {
				this.#lifts.delete(peer);
				if (room.peers.get(peer.id) !== peer || this.#silencedUntil(room, peer) !== null) return;
				room.tell(peer, { notice: 'silenced', until: null });
			},
			Math.max(0, until - this.#now() * 1000) + 50
		);
		timer.unref?.();
		this.#lifts.set(peer, timer);
	}

	#blocked(room: Room, a: Peer, b: Peer): boolean {
		const allowed = this.#allowed.get(room.table);
		return allowed?.blocks.has(pairKey(a.identity.player, b.identity.player)) ?? false;
	}

	// The table server's list of who may be in a table's voice room (seats.ts).
	// Anyone in the room the list no longer names is taken out at once, and the
	// group is asked to remove their leaf; anyone now blocked by or blocking
	// someone stops hearing them. False when the list is older than one applied.
	async seats(list: SeatList): Promise<boolean> {
		const known = this.#allowed.get(list.table);
		if (known && list.at <= known.at) return false;
		const allowed: Allowed = {
			at: list.at,
			seats: new Set(list.seats.map(seatKey)),
			blocks: new Set(list.blocks.map(([a, b]) => pairKey(a, b))),
			silenced: new Map(list.silenced ?? [])
		};
		const before = known?.silenced ?? new Map<string, number>();
		this.#allowed.set(list.table, allowed);
		for (const [table, one] of this.#allowed) {
			if (one.seats.size === 0 && one.at < list.at - EMPTY_KEPT_MS) this.#allowed.delete(table);
		}
		const room = this.#rooms.get(list.table);
		if (!room) return true;
		await room.serial(async () => {
			for (const peer of [...room.peers.values()]) {
				if (allowed.seats.has(seatKey(peer.identity))) continue;
				peer.transport.close(CLOSE.unseated, 'not seated at the table');
				await this.#depart(room, peer);
			}
			for (const peer of room.peers.values()) {
				for (const consumer of [...peer.consumers.values()]) {
					const owner = [...room.peers.values()].find(
						(one) => one.producer?.id === consumer.producerId
					);
					if (!owner || !this.#blocked(room, peer, owner)) continue;
					consumer.close();
					peer.consumers.delete(consumer.id);
					room.tell(peer, { notice: 'consumer.closed', consumer: consumer.id });
				}
			}
			// Someone newly suspended stops being heard at once, or for longer; someone
			// whose suspension a moderator lifted may speak again.
			const now = this.#now() * 1000;
			for (const peer of [...room.peers.values()]) {
				const until = this.#silencedUntil(room, peer);
				const was = before.get(peer.identity.player);
				if (until !== null && until !== was) {
					await this.#silence(room, peer, until);
				} else if (until === null && was !== undefined && was > now) {
					clearTimeout(this.#lifts.get(peer));
					this.#lifts.delete(peer);
					room.tell(peer, { notice: 'silenced', until: null });
				}
			}
		});
		return true;
	}

	// The media worker died, and every Router with it (P4C.7). Nothing of a room
	// can be carried on: every page is sent away as for a restart, and comes
	// back by itself into a new room and a new group on the next worker. The
	// tables' seat lists stand.
	#mediaDied(): void {
		const { rooms, people } = this.counts;
		this.#count('media_deaths');
		this.#end('the media server is starting again');
		this.#log(`the media worker died with ${rooms} rooms open and ${people} in voice`);
	}

	// Every room ends now, and every socket is told the service is restarting.
	#end(why: string): void {
		for (const timer of this.#lifts.values()) clearTimeout(timer);
		this.#lifts.clear();
		for (const room of this.#rooms.values()) {
			const peers = [...room.peers.values()];
			// Emptied first: each socket's departure then finds nothing left to do.
			room.peers.clear();
			for (const peer of peers) peer.transport.close(CLOSE.restarting, why);
			room.delivery.close();
			room.router.close();
		}
		this.#rooms.clear();
	}

	// The media server's listener started again: every transport, producer and consumer is gone.
	#reset(): void {
		for (const room of this.#rooms.values()) {
			for (const peer of room.peers.values()) {
				peer.send = null;
				peer.recv = null;
				peer.producer = null;
				peer.consumers.clear();
				room.tell(peer, { notice: 'media.reset' });
			}
		}
		this.#log(`the media server started again, with ${this.counts.rooms} rooms open`);
	}

	// Stop: every socket is told the service is restarting.
	close(): void {
		this.#closing = true;
		this.#end('the voice service is restarting');
	}
}
