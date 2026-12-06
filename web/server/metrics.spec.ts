// Self-hosted observability (P12.3): bounded p95 latency trackers, zero-PII
// structured JSON logs, pg.Pool and BotPolicy latency instrumentation, and the
// loopback-only OpenMetrics /metrics endpoint on rivermind-poker-web.
import type { AddressInfo } from 'node:net';
import type pg from 'pg';
import { afterEach, describe, expect, it } from 'vitest';
import { WebSocket } from 'ws';
import { createApi } from '../src/lib/server/api/api.ts';
import { UNLIMITED } from '../src/lib/server/api/safety.ts';
import { Site } from '../src/lib/server/api/site.ts';
import { createSocketServer } from '../src/lib/server/api/socket.ts';
import { Tables } from '../src/lib/server/api/tables.ts';
import { Action } from '../src/lib/server/engine/state.ts';
import type { SeatView } from '../src/lib/server/engine/view.ts';
import type { BotPolicy } from '../src/lib/server/table/runner.ts';
import { createApp, type Handler } from './app.ts';
import {
	formatJsonLog,
	instrumentBots,
	instrumentPool,
	LatencyTracker,
	normalizeRoute,
	OPENMETRICS_CONTENT_TYPE,
	sanitizeLogText,
	WebMetrics
} from './metrics.ts';

const cleanups: (() => Promise<void> | void)[] = [];

afterEach(async () => {
	while (cleanups.length) await cleanups.pop()!();
});

describe('LatencyTracker and zero-PII logging (P12.3)', () => {
	it('computes p95 over a bounded rolling window without unbounded growth', () => {
		const tracker = new LatencyTracker(10);
		expect(tracker.p95()).toBe(0);
		for (let i = 1; i <= 20; i++) tracker.observe(i * 10);
		// Window holds 110..200; p95 nearest-rank (ceil(0.95*10)=10th -> index 9) is 200.
		expect(tracker.count).toBe(20);
		expect(tracker.p95()).toBe(200);
		expect(tracker.percentile(0.5)).toBe(150);
	});

	it('normalizes dynamic routes and redacts PII from structured JSON logs (Q-6)', () => {
		expect(normalizeRoute('/api/tables/abc123def456/seat')).toBe('/api/tables/:id/seat');
		expect(normalizeRoute('/api/players/AliceHandle')).toBe('/api/players/:id');
		expect(normalizeRoute('/api/invites/secretcode99')).toBe('/api/invites/:id');
		expect(normalizeRoute('/api/hands/9941/coach')).toBe('/api/hands/:id/coach');
		expect(normalizeRoute('/api/tournaments/mtt_1/register')).toBe('/api/tournaments/:id/register');
		expect(normalizeRoute('/api/tournaments/leaderboard')).toBe('/api/tournaments/leaderboard');
		expect(normalizeRoute('/_app/immutable/chunks/abc.js')).toBe('/_app/*');
		expect(normalizeRoute('/unknown-secret-path')).toBe('/other');

		const raw =
			'player p_1234abcd from 203.0.113.42 / 2001:db8::1 cookie s1.p_1234abcd.deadbeef token AbCdEf0123456789GhIjKlMn';
		const clean = sanitizeLogText(raw);
		expect(clean).not.toContain('p_1234abcd');
		expect(clean).not.toContain('203.0.113.42');
		expect(clean).not.toContain('2001:db8::1');
		expect(clean).not.toContain('s1.');
		expect(clean).not.toContain('AbCdEf0123456789GhIjKlMn');

		const parsed = JSON.parse(
			formatJsonLog('rivermind-poker-web', 'error', 'http_request', {
				route: '/api/tables/:id/seat',
				status: 500,
				detail: raw
			})
		) as Record<string, unknown>;
		expect(parsed.service).toBe('rivermind-poker-web');
		expect(parsed.level).toBe('error');
		expect(parsed.event).toBe('http_request');
		expect(parsed.status).toBe(500);
		expect(String(parsed.detail)).not.toContain('203.0.113.42');
		expect(String(parsed.detail)).not.toContain('p_1234abcd');
	});
});

describe('pool, bot and OpenMetrics /metrics instrumentation (P12.3)', () => {
	it('tracks pg.Pool queries, client queries and utilization without changing results', async () => {
		const metrics = new WebMetrics();
		const fakeClient = {
			query: async (sql: string) => ({ rows: [{ sql }] })
		};
		const fakePool = {
			totalCount: 4,
			idleCount: 1,
			waitingCount: 0,
			options: { max: 10 },
			query: async (sql: string) => {
				if (sql === 'FAIL') throw new Error('boom');
				return { rows: [{ ok: 1 }] };
			},
			connect: async () => fakeClient
		};
		const readStats = instrumentPool(fakePool as unknown as pg.Pool, metrics);
		expect(await fakePool.query('SELECT 1')).toEqual({ rows: [{ ok: 1 }] });
		await expect(fakePool.query('FAIL')).rejects.toThrow('boom');
		const client = await fakePool.connect();
		expect(await client.query('SELECT 2')).toEqual({ rows: [{ sql: 'SELECT 2' }] });
		expect(readStats()).toEqual({ total: 4, idle: 1, waiting: 0, max: 10 });

		const rendered = await new WebMetrics({ dbPool: readStats }).render();
		expect(rendered).toContain('rivermind_db_pool_connections{state="active"} 3');
		expect(rendered).toContain('rivermind_db_pool_utilization_ratio 0.3');

		const full = await metrics.render();
		expect(full).toContain('rivermind_db_queries_total 3');
		expect(full).toContain('rivermind_db_errors_total 1');
	});

	it('tracks sync and async/search bot decision latencies through forTable()', async () => {
		const metrics = new WebMetrics();
		const searchBot: BotPolicy & { lastSearched: boolean } = {
			name: 'hard',
			lastSearched: true,
			async act() {
				await new Promise((resolve) => setTimeout(resolve, 10));
				return Action.check();
			},
			forTable() {
				return searchBot;
			}
		};
		const simpleBot: BotPolicy = {
			name: 'easy',
			act() {
				return Action.fold();
			}
		};
		const bots: Record<string, BotPolicy> = { hard: searchBot, easy: simpleBot };
		instrumentBots(bots, metrics);
		const tableHard = bots.hard.forTable!();
		const rng = {
			below: () => 0,
			random: () => 0,
			randint: (low: number) => low,
			choice: <T>(items: readonly T[]) => items[0]
		};
		expect((await tableHard.act({} as SeatView, rng)).kind).toBe('check');
		expect((bots.easy.act({} as SeatView, rng) as Action).kind).toBe('fold');
		const text = await metrics.render();
		expect(text).toContain('rivermind_bot_decisions_total 2');
		expect(text).toContain('rivermind_bot_search_decisions_total 1');
		expect(metrics.botSearchLatency.p95()).toBeGreaterThan(0);
	});

	it('serves loopback-only OpenMetrics /metrics and blocks forwarded requests', async () => {
		const logs: string[] = [];
		const site = new Site({ secret: Buffer.from('metrics-secret'), limits: UNLIMITED });
		const tables = new Tables(site);
		cleanups.push(() => tables.stop());
		const metrics = new WebMetrics({
			tables: () => ({
				public: 1,
				private: 0,
				practice: 2,
				in_hand: 1,
				people: 3,
				connected: 2,
				bots: 3,
				following: 2
			}),
			clients: () => site.counts.snapshot(),
			dbPool: () => ({ total: 5, idle: 3, waiting: 1, max: 10 }),
			errors: () => 4,
			voice: async () => ({
				since: 1_796_000_000,
				rooms: 2,
				people: 6,
				rooms_opened: 5,
				joins: 10,
				refused: {},
				dropped: 0,
				failed_requests: 0,
				paths_lost: 0,
				ice_restarts: 0,
				dtls_failed: 0,
				media_deaths: 0
			})
		});
		const pages: Handler = (req, res) => {
			if (req.url === '/boom') {
				res.writeHead(500, { 'content-type': 'text/plain' });
				res.end('fail');
				return;
			}
			res.writeHead(200, { 'content-type': 'text/plain' });
			res.end('ok');
		};
		const app = createApp({
			handler: pages,
			api: createApi(site, { tables }),
			sockets: createSocketServer(tables),
			metrics,
			log: (level, event, fields) =>
				logs.push(formatJsonLog('rivermind-poker-web', level, event, fields))
		});
		await new Promise<void>((resolve) => app.server.listen(0, '127.0.0.1', resolve));
		cleanups.push(() => app.close());
		const host = `127.0.0.1:${(app.server.address() as AddressInfo).port}`;

		// Exercise HTTP 200, HTTP 500 (triggers structured error log), session creation and an authenticated /ws connection.
		expect((await fetch(`http://${host}/`)).status).toBe(200);
		expect((await fetch(`http://${host}/boom`)).status).toBe(500);
		const visit = await fetch(`http://${host}/api/session`, { method: 'POST' });
		expect(visit.status).toBe(200);
		const cookie = (visit.headers.get('set-cookie') ?? '').split(';')[0];
		const ws = new WebSocket(`ws://${host}/ws`, { headers: { cookie } });
		await new Promise<void>((resolve, reject) => {
			ws.once('open', () => resolve());
			ws.once('error', reject);
		});
		ws.send(JSON.stringify({ type: 'hello', protocol: 2 }));
		await new Promise<void>((resolve) => ws.once('message', () => resolve()));

		// Proxy-forwarded requests to /metrics are refused even from loopback.
		const forwarded = await fetch(`http://${host}/metrics`, {
			headers: { 'x-forwarded-for': '203.0.113.5' }
		});
		expect(forwarded.status).toBe(403);
		expect((await fetch(`http://${host}/metrics`, { method: 'POST' })).status).toBe(405);

		// Direct loopback scrape succeeds in OpenMetrics 1.0 format.
		const scraped = await fetch(`http://${host}/metrics`);
		expect(scraped.status).toBe(200);
		expect(scraped.headers.get('content-type')).toBe(OPENMETRICS_CONTENT_TYPE);
		expect(scraped.headers.get('cache-control')).toBe('no-store');
		const body = await scraped.text();
		expect(body.endsWith('# EOF\n')).toBe(true);
		expect(body).toContain('rivermind_tables_active{kind="practice"} 2');
		expect(body).toContain('rivermind_ws_sockets_active 1');
		expect(body).toContain('rivermind_ws_messages_total 1');
		expect(body).toContain('rivermind_http_requests_total{status="2xx"} 2');
		expect(body).toContain('rivermind_http_requests_total{status="5xx"} 1');
		expect(body).toContain('rivermind_db_pool_utilization_ratio 0.2');
		expect(body).toContain('rivermind_errors_total 4');
		expect(body).toContain('rivermind_voice_rooms_active 2');
		expect(body).toContain('rivermind_client_events_total{event="guest_made",client="site"} 1');
		expect(body).toContain('rivermind_client_events_total{event="guest_made",client="ios"} 0');

		// 5xx response emitted a structured zero-PII JSON log line.
		expect(logs.length).toBeGreaterThanOrEqual(1);
		const parsed = JSON.parse(logs[0]) as Record<string, unknown>;
		expect(parsed).toMatchObject({
			service: 'rivermind-poker-web',
			level: 'error',
			event: 'http_request',
			status: 500,
			route: '/other'
		});

		ws.close();
		await new Promise<void>((resolve) => ws.once('close', () => resolve()));
	});
});
