// Self-hosted observability for rivermind-poker-web (P12.3, Q-6):
//   - Bounded rolling p95 latency trackers (fixed-size circular buffers)
//   - Zero-PII structured JSON logging (never player IDs, handles, IPs or tokens)
//   - Loopback-only OpenMetrics 1.0 renderer for GET /metrics
//   - Non-invasive pg.Pool and BotPolicy latency instrumentation

import type { IncomingMessage } from 'node:http';
import type pg from 'pg';
import type { CountsByClient } from '../src/lib/server/api/clients.ts';
import type { TableCounts } from '../src/lib/server/api/counts.ts';
import type { BotPolicy } from '../src/lib/server/table/runner.ts';
import type { VoiceTally } from '../src/lib/server/voice/service.ts';

/** OpenMetrics 1.0 media type for `/metrics` responses. */
export const OPENMETRICS_CONTENT_TYPE =
	'application/openmetrics-text; version=1.0.0; charset=utf-8';

const DEFAULT_WINDOW = 512;

/** Bounded rolling circular buffer for latency percentiles (milliseconds). */
export class LatencyTracker {
	private readonly samples: Float64Array;
	private filled = 0;
	private cursor = 0;
	private totalCount = 0;
	private totalMs = 0;

	constructor(capacity = DEFAULT_WINDOW) {
		if (!Number.isSafeInteger(capacity) || capacity < 1) {
			throw new RangeError(`capacity must be a positive integer, not ${capacity}`);
		}
		this.samples = new Float64Array(capacity);
	}

	observe(ms: number): void {
		if (!Number.isFinite(ms)) return;
		const clamped = ms < 0 ? 0 : ms;
		this.samples[this.cursor] = clamped;
		this.cursor = (this.cursor + 1) % this.samples.length;
		if (this.filled < this.samples.length) this.filled += 1;
		this.totalCount += 1;
		this.totalMs += clamped;
	}

	get count(): number {
		return this.totalCount;
	}

	get sumMs(): number {
		return this.totalMs;
	}

	/** Nearest-rank percentile in [0, 1] over the rolling window, or 0 when empty. */
	percentile(p: number): number {
		if (this.filled === 0) return 0;
		const sorted = Array.from(this.samples.subarray(0, this.filled)).sort((a, b) => a - b);
		const rank = Math.min(sorted.length - 1, Math.max(0, Math.ceil(p * sorted.length) - 1));
		return sorted[rank];
	}

	p95(): number {
		return this.percentile(0.95);
	}
}

const LOOPBACK_ADDRS = new Set(['127.0.0.1', '::1', '::ffff:127.0.0.1']);
const PROXY_HEADERS = ['x-forwarded-for', 'x-forwarded-host', 'x-real-ip', 'forwarded'] as const;

/**
 * Only direct loopback requests may scrape `/metrics`: reject any non-loopback peer
 * AND any request carrying reverse-proxy forwarding headers (defense in depth beside
 * Caddy's `handle /metrics { respond 404 }`).
 */
export function isLoopbackMetricsRequest(req: IncomingMessage): boolean {
	const remote = req.socket?.remoteAddress;
	if (!remote || !LOOPBACK_ADDRS.has(remote)) return false;
	for (const name of PROXY_HEADERS) {
		if (req.headers[name] !== undefined) return false;
	}
	return true;
}

const IPV4 = /\b(?:\d{1,3}\.){3}\d{1,3}(?::\d{1,5})?\b/g;
const IPV6 = /\[?(?<![\w:.])(?:[0-9a-f]{0,4}:){2,7}[0-9a-f]{0,4}(?:%\w+)?\]?(?::\d{1,5})?/gi;
const PLAYER_ID = /\bp_[A-Za-z0-9_-]{4,}\b/g;
const SESSION_TOKEN = /\bs1\.[A-Za-z0-9._-]+\b/g;
const LONG_SECRET = /[A-Za-z0-9+/_=-]{24,}/g;

/** Strip IP addresses, player IDs, session cookies and long tokens from log strings (Q-6). */
export function sanitizeLogText(text: string): string {
	return text
		.replace(SESSION_TOKEN, '[redacted]')
		.replace(PLAYER_ID, '[player]')
		.replace(IPV4, '[address]')
		.replace(IPV6, (match) => (/[0-9a-f]:|:[0-9a-f]|::/i.test(match) ? '[address]' : match))
		.replace(LONG_SECRET, (match) => (/[0-9]/.test(match) ? '[redacted]' : match));
}

const STATIC_PAGES = new Set([
	'/',
	'/healthz',
	'/metrics',
	'/ws',
	'/voice',
	'/voice-files.json',
	'/.well-known/apple-app-site-association',
	'/hands',
	'/guest',
	'/settings',
	'/profile',
	'/friends',
	'/stats',
	'/leaderboard',
	'/player',
	'/learn',
	'/hand-rankings',
	'/rules',
	'/fairness',
	'/bots',
	'/privacy',
	'/terms',
	'/support',
	'/style',
	'/sitemap.xml'
]);

/**
 * Collapse dynamic path segments (table IDs, hand IDs, usernames, invite codes) into
 * low-cardinality route templates so logs and metrics carry zero PII (Q-6).
 */
export function normalizeRoute(path: string): string {
	if (STATIC_PAGES.has(path)) return path;
	if (path.startsWith('/_app/')) return '/_app/*';
	if (path.startsWith('/api/')) {
		const parts = path.split('/').filter(Boolean);
		if (parts.length <= 2) return `/${parts.join('/')}`;
		const [, group, third, fourth] = parts;
		if (group === 'tables' && fourth) return `/api/tables/:id/${fourth}`;
		if (group === 'tables') return '/api/tables/:id';
		if (group === 'tournaments') {
			if (third === 'history' || third === 'leaderboard') return `/api/tournaments/${third}`;
			if (fourth) return `/api/tournaments/:id/${fourth}`;
			return '/api/tournaments/:id';
		}
		if (group === 'hands') {
			return fourth === 'coach' ? '/api/hands/:id/coach' : '/api/hands/:id';
		}
		if (group === 'practice') return `/api/practice/${third}`;
		if (group === 'account' || group === 'wallet' || group === 'push') {
			return `/api/${group}/${third}`;
		}
		if (group === 'auth') return `/api/auth/${third}${fourth ? `/${fourth}` : ''}`;
		if (group === 'friends') {
			if (third === 'invites') return '/api/friends/invites/:id';
			return fourth ? `/api/friends/:id/${fourth}` : '/api/friends/:id';
		}
		if (group === 'players' || group === 'invites' || group === 'relations') {
			return `/api/${group}/:id`;
		}
		return `/api/${group}/*`;
	}
	return '/other';
}

export type LogLevel = 'info' | 'warn' | 'error';
export type LogFields = Record<string, string | number | boolean | null | undefined>;

/** Build one PII-redacted JSON log line (Q-6). */
export function formatJsonLog(
	service: string,
	level: LogLevel,
	event: string,
	fields: LogFields = {}
): string {
	const entry: Record<string, string | number | boolean> = {
		ts: new Date().toISOString(),
		level,
		service,
		event
	};
	for (const [key, value] of Object.entries(fields)) {
		if (value === undefined || value === null) continue;
		entry[key] = typeof value === 'string' ? sanitizeLogText(value) : value;
	}
	return JSON.stringify(entry);
}

/** Write a structured JSON log line to stdout (or stderr for errors). */
export function writeJsonLog(
	service: string,
	level: LogLevel,
	event: string,
	fields: LogFields = {}
): void {
	const line = formatJsonLog(service, level, event, fields);
	if (level === 'error') console.error(line);
	else console.log(line);
}

export interface DbPoolStats {
	total: number;
	idle: number;
	waiting: number;
	max: number;
}

export interface WebMetricsProviders {
	tables?: () => TableCounts;
	clients?: () => CountsByClient;
	dbPool?: () => DbPoolStats | null;
	errors?: () => number;
	voice?: () => Promise<VoiceTally | 'unreachable' | null>;
	now?: () => number;
}

function escapeLabel(value: string): string {
	return value.replace(/\\/g, '\\\\').replace(/\n/g, '\\n').replace(/"/g, '\\"');
}

function metricNumber(value: number): string {
	if (!Number.isFinite(value)) return '0';
	return Number.isInteger(value) ? String(value) : value.toFixed(3).replace(/\.?0+$/, '');
}

/** In-process metrics collector and OpenMetrics renderer for `rivermind-poker-web`. */
export class WebMetrics {
	private readonly startedAt: number;
	private readonly now: () => number;
	private readonly providers: WebMetricsProviders;

	private readonly httpByStatus: Record<'2xx' | '3xx' | '4xx' | '5xx', number> = {
		'2xx': 0,
		'3xx': 0,
		'4xx': 0,
		'5xx': 0
	};
	readonly httpLatency = new LatencyTracker();
	readonly wsLatency = new LatencyTracker();
	readonly dbLatency = new LatencyTracker();
	readonly botSearchLatency = new LatencyTracker();

	private wsActive = 0;
	private wsMessages = 0;
	private wsErrors = 0;
	private dbQueries = 0;
	private dbErrors = 0;
	private botDecisions = 0;
	private botSearches = 0;

	constructor(providers: WebMetricsProviders = {}) {
		this.providers = providers;
		this.now = providers.now ?? (() => Date.now() / 1000);
		this.startedAt = this.now();
	}

	observeHttp(status: number, durationMs: number): void {
		const bucket = status >= 500 ? '5xx' : status >= 400 ? '4xx' : status >= 300 ? '3xx' : '2xx';
		this.httpByStatus[bucket] += 1;
		this.httpLatency.observe(durationMs);
	}

	wsOpened(): void {
		this.wsActive += 1;
	}

	wsClosed(): void {
		if (this.wsActive > 0) this.wsActive -= 1;
	}

	observeWsMessage(durationMs: number, failed = false): void {
		this.wsMessages += 1;
		if (failed) this.wsErrors += 1;
		this.wsLatency.observe(durationMs);
	}

	observeDbQuery(durationMs: number, failed = false): void {
		this.dbQueries += 1;
		if (failed) this.dbErrors += 1;
		this.dbLatency.observe(durationMs);
	}

	observeBotDecision(durationMs: number, searched: boolean): void {
		this.botDecisions += 1;
		if (searched) {
			this.botSearches += 1;
			this.botSearchLatency.observe(durationMs);
		}
	}

	get activeSockets(): number {
		return this.wsActive;
	}

	/** Render all current gauges, counters and p95 latencies in OpenMetrics 1.0 text. */
	async render(): Promise<string> {
		const lines: string[] = [];
		const gauge = (name: string, help: string, value: number) => {
			lines.push(
				`# HELP ${name} ${help}`,
				`# TYPE ${name} gauge`,
				`${name} ${metricNumber(value)}`
			);
		};
		const counter = (name: string, help: string, value: number) => {
			lines.push(
				`# HELP ${name} ${help}`,
				`# TYPE ${name} counter`,
				`${name} ${metricNumber(value)}`
			);
		};

		const uptime = Math.max(0, this.now() - this.startedAt);
		const mem = process.memoryUsage();
		gauge('rivermind_up', 'Whether rivermind-poker-web is serving.', 1);
		gauge('rivermind_process_uptime_seconds', 'Process uptime in seconds.', uptime);
		gauge(
			'rivermind_process_resident_memory_bytes',
			'Process resident set size in bytes.',
			mem.rss
		);
		gauge('rivermind_process_heap_used_bytes', 'V8 heap used in bytes.', mem.heapUsed);

		const tables = this.providers.tables?.();
		if (tables) {
			lines.push(
				'# HELP rivermind_tables_active Open tables by kind.',
				'# TYPE rivermind_tables_active gauge',
				`rivermind_tables_active{kind="public"} ${tables.public}`,
				`rivermind_tables_active{kind="private"} ${tables.private}`,
				`rivermind_tables_active{kind="practice"} ${tables.practice}`
			);
			gauge('rivermind_tables_in_hand', 'Open tables with a hand currently dealt.', tables.in_hand);
			gauge('rivermind_table_people_seated', 'Human players currently seated.', tables.people);
			gauge(
				'rivermind_table_people_connected',
				'Seated human players with an open socket.',
				tables.connected
			);
			gauge(
				'rivermind_table_bots_seated',
				'Bots currently seated across open tables.',
				tables.bots
			);
			gauge('rivermind_table_followers', 'Sockets following an open table.', tables.following);
		}

		gauge('rivermind_ws_sockets_active', 'Open /ws WebSocket connections.', this.wsActive);
		counter('rivermind_ws_messages_total', 'WebSocket frames processed on /ws.', this.wsMessages);
		counter('rivermind_ws_errors_total', 'WebSocket message handler errors on /ws.', this.wsErrors);
		gauge(
			'rivermind_ws_message_latency_p95_ms',
			'Rolling p95 /ws message handling latency in milliseconds.',
			this.wsLatency.p95()
		);

		lines.push(
			'# HELP rivermind_http_requests_total HTTP responses by status class.',
			'# TYPE rivermind_http_requests_total counter',
			`rivermind_http_requests_total{status="2xx"} ${this.httpByStatus['2xx']}`,
			`rivermind_http_requests_total{status="3xx"} ${this.httpByStatus['3xx']}`,
			`rivermind_http_requests_total{status="4xx"} ${this.httpByStatus['4xx']}`,
			`rivermind_http_requests_total{status="5xx"} ${this.httpByStatus['5xx']}`
		);
		gauge(
			'rivermind_http_latency_p95_ms',
			'Rolling p95 HTTP request latency in milliseconds.',
			this.httpLatency.p95()
		);

		const pool = this.providers.dbPool?.() ?? null;
		if (pool) {
			const active = Math.max(0, pool.total - pool.idle);
			const ratio = pool.max > 0 ? active / pool.max : 0;
			lines.push(
				'# HELP rivermind_db_pool_connections PostgreSQL pool connections by state.',
				'# TYPE rivermind_db_pool_connections gauge',
				`rivermind_db_pool_connections{state="total"} ${pool.total}`,
				`rivermind_db_pool_connections{state="idle"} ${pool.idle}`,
				`rivermind_db_pool_connections{state="active"} ${active}`,
				`rivermind_db_pool_connections{state="waiting"} ${pool.waiting}`
			);
			gauge('rivermind_db_pool_max_connections', 'Configured PostgreSQL pool size.', pool.max);
			gauge(
				'rivermind_db_pool_utilization_ratio',
				'Fraction of PostgreSQL pool connections currently checked out.',
				ratio
			);
		}
		counter('rivermind_db_queries_total', 'PostgreSQL queries executed.', this.dbQueries);
		counter('rivermind_db_errors_total', 'PostgreSQL queries that failed.', this.dbErrors);
		gauge(
			'rivermind_db_query_latency_p95_ms',
			'Rolling p95 PostgreSQL query latency in milliseconds.',
			this.dbLatency.p95()
		);

		counter('rivermind_bot_decisions_total', 'Bot decisions completed.', this.botDecisions);
		counter(
			'rivermind_bot_search_decisions_total',
			'Searched (async) bot decisions completed.',
			this.botSearches
		);
		gauge(
			'rivermind_bot_search_latency_p95_ms',
			'Rolling p95 bot search decision latency in milliseconds.',
			this.botSearchLatency.p95()
		);

		const errors = this.providers.errors?.() ?? 0;
		counter('rivermind_errors_total', 'Errors logged by the web process since start.', errors);

		const clients = this.providers.clients?.();
		if (clients) {
			lines.push(
				'# HELP rivermind_client_events_total Client funnel events by event and client kind.',
				'# TYPE rivermind_client_events_total counter'
			);
			for (const [event, byClient] of Object.entries(clients)) {
				const safeEvent = escapeLabel(event);
				lines.push(
					`rivermind_client_events_total{event="${safeEvent}",client="site"} ${byClient.site}`,
					`rivermind_client_events_total{event="${safeEvent}",client="ios"} ${byClient.ios}`
				);
			}
		}

		if (this.providers.voice) {
			const voice = await this.providers.voice().catch(() => 'unreachable' as const);
			if (voice && voice !== 'unreachable') {
				gauge(
					'rivermind_voice_rooms_active',
					'Open voice rooms reported by voice service.',
					voice.rooms
				);
				gauge(
					'rivermind_voice_people_active',
					'People currently in voice reported by voice service.',
					voice.people
				);
				gauge('rivermind_voice_reachable', 'Whether the voice service answered /counts.', 1);
			} else if (voice === 'unreachable') {
				gauge('rivermind_voice_reachable', 'Whether the voice service answered /counts.', 0);
			}
		}

		lines.push('# EOF');
		return `${lines.join('\n')}\n`;
	}
}

/**
 * Observe `pg.Pool` query latency and pool utilization without altering query behavior.
 * Wraps both direct `pool.query(...)` calls and pooled clients acquired via `pool.connect()`.
 */
export function instrumentPool(pool: pg.Pool, metrics: WebMetrics): () => DbPoolStats {
	const wrappedClients = new WeakSet<object>();

	const wrapQuery = <T extends { query: (...args: unknown[]) => unknown }>(target: T): void => {
		const original = target.query.bind(target);
		target.query = (...args: unknown[]) => {
			const start = performance.now();
			const last = args[args.length - 1];
			if (typeof last === 'function') {
				const callback = last as (...cbArgs: unknown[]) => void;
				args[args.length - 1] = (...cbArgs: unknown[]) => {
					metrics.observeDbQuery(performance.now() - start, Boolean(cbArgs[0]));
					callback(...cbArgs);
				};
				return original(...args);
			}
			const result = original(...args);
			if (result && typeof (result as PromiseLike<unknown>).then === 'function') {
				return (result as Promise<unknown>).then(
					(value) => {
						metrics.observeDbQuery(performance.now() - start, false);
						return value;
					},
					(error: unknown) => {
						metrics.observeDbQuery(performance.now() - start, true);
						throw error;
					}
				);
			}
			return result;
		};
	};

	wrapQuery(pool as unknown as { query: (...args: unknown[]) => unknown });

	const originalConnect = pool.connect.bind(pool) as (...args: unknown[]) => unknown;
	(pool as unknown as { connect: (...args: unknown[]) => unknown }).connect = (
		...args: unknown[]
	) => {
		const last = args[args.length - 1];
		if (typeof last === 'function') {
			const callback = last as (err: unknown, client?: object, done?: unknown) => void;
			args[args.length - 1] = (err: unknown, client?: object, done?: unknown) => {
				if (!err && client && !wrappedClients.has(client)) {
					wrappedClients.add(client);
					wrapQuery(client as { query: (...qArgs: unknown[]) => unknown });
				}
				callback(err, client, done);
			};
			return originalConnect(...args);
		}
		const result = originalConnect(...args);
		if (result && typeof (result as PromiseLike<unknown>).then === 'function') {
			return (result as Promise<object>).then((client) => {
				if (client && !wrappedClients.has(client)) {
					wrappedClients.add(client);
					wrapQuery(client as { query: (...qArgs: unknown[]) => unknown });
				}
				return client;
			});
		}
		return result;
	};

	return () => ({
		total: pool.totalCount,
		idle: pool.idleCount,
		waiting: pool.waitingCount,
		max: pool.options.max ?? 10
	});
}

function wrapPolicy(policy: BotPolicy, metrics: WebMetrics): BotPolicy {
	const wrapped: BotPolicy = {
		name: policy.name,
		act(view, rng) {
			const start = performance.now();
			const result = policy.act(view, rng);
			if (result && typeof (result as PromiseLike<unknown>).then === 'function') {
				return (result as Promise<Awaited<typeof result>>).then((action) => {
					const searched = (policy as { lastSearched?: boolean }).lastSearched !== false;
					metrics.observeBotDecision(performance.now() - start, searched);
					return action;
				});
			}
			metrics.observeBotDecision(performance.now() - start, false);
			return result;
		}
	};
	if (policy.forTable) {
		wrapped.forTable = (session, personas) =>
			wrapPolicy(policy.forTable!(session, personas), metrics);
	}
	if (policy.lastDecision) {
		wrapped.lastDecision = () => policy.lastDecision!();
	}
	return wrapped;
}

/** Wrap a table server's bot registry in place to measure bot and search latencies. */
export function instrumentBots(bots: Record<string, BotPolicy>, metrics: WebMetrics): void {
	for (const [kind, policy] of Object.entries(bots)) {
		bots[kind] = wrapPolicy(policy, metrics);
	}
}
