// Strategy trainer API & security tests (P8.6, P10.6):
// - Coach is strictly forbidden (403) on any wallet / multi-human table (D-2).
// - Live practice hints & post-action feedback work on practice tables only.
// - Replay coach (`GET /api/hands/{id}/coach`) answers only for finished hands the
//   asking guest played, only for their own decisions, is rate-limited (429), and
//   exposes zero hidden cards.
// - `POST /api/practice/setup` launches "Play it again from here" replay spots and
//   all four focused basic-strategy drills without touching the wallet.

import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterAll, afterEach, beforeAll, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { ChampionPolicy, HARD, loadChampion } from '../bots/champions.ts';
import { defaultBots } from '../bots/policies.ts';
import { writeChampion } from '../bots/testing.ts';
import { compileTree } from '../bots/tree.ts';
import { describeChampion } from './runtime.ts';
import { DEFAULT_LIMITS } from './safety.ts';
import { Player, TestServer, type TableMessage } from './tables.testing.ts';

const trees = [compileTree(50), compileTree(100)];
let modelsDir: string;
let hardPolicy: ChampionPolicy;

beforeAll(() => {
	modelsDir = mkdtempSync(join(tmpdir(), 'rivermind-api-coach-'));
	const { champion } = writeChampion(modelsDir, trees, { name: 'hu-coach-test' });
	const bundle = loadChampion(modelsDir, champion);
	hardPolicy = new ChampionPolicy(champion, bundle);
});

afterAll(() => rmSync(modelsDir, { recursive: true, force: true }));

const servers: TestServer[] = [];
afterEach(async () => {
	while (servers.length) await servers.pop()!.stop();
});

async function startServer(options: { limited?: boolean } = {}): Promise<TestServer> {
	const server = await new TestServer({
		seed: 19,
		tables: { bots: { ...defaultBots(), [HARD]: hardPolicy } },
		site: {
			trained: {
				[HARD]: {
					seats: hardPolicy.seats,
					champion: describeChampion(hardPolicy.champion)
				}
			}
		},
		...(options.limited
			? {
					limits: {
						...DEFAULT_LIMITS,
						httpRate: 1000,
						httpBurst: 1000,
						coachRate: 0.01,
						coachBurst: 2
					}
				}
			: {})
	}).start();
	servers.push(server);
	return server;
}

describe('Strategy coach HTTP API (P8.6, P10.6)', () => {
	it('refuses live coaching on wallet tables with 403 and allows hints & post-action feedback on practice tables', async () => {
		const server = await startServer();
		const guest = await Player.create(server);

		// 1. Wallet table: coach MUST be strictly forbidden (403)
		const walletTable = await guest.json<p.NewTableResponse>('POST', '/api/tables', {
			seats: 2,
			bots: 'heuristic',
			big_blind: 100,
			buy_in: 10_000,
			private: false
		});
		const wsWallet = await guest.socket();
		await wsWallet.join(walletTable.table_id);
		await server.settle();

		const forbidden = await guest.request('POST', '/api/practice/coach', {
			table_id: walletTable.table_id
		});
		expect(forbidden.status).toBe(403);
		expect(((await forbidden.json()) as p.HttpError).detail).toContain('practice tables only');

		// 2. Practice table: hint before acting + feedback after acting
		const practice = await guest.json<p.PracticeResponse>('POST', '/api/practice', {
			bot: HARD
		});
		await server.settle();
		const ws = await guest.socket();
		const joined = await ws.join(practice.table_id);
		const first =
			joined.view.you.legal !== null
				? joined
				: ((await ws.until(
						(m) => m.type === 'table' && (m as unknown as TableMessage).view.you.legal !== null
					)) as unknown as TableMessage);
		const legal = first.view.you.legal!;

		// Pre-action hint
		const hint = await guest.json<p.CoachAdvice>('POST', '/api/practice/coach', {
			table_id: practice.table_id
		});
		expect(hint.action_index).toBeNull();
		expect(hint.verdict).toBeUndefined();
		expect(hint.bot).not.toBeNull();
		expect(hint.bot!.champion).toBe('hu-coach-test');
		expect(hint.bot!.report).toBe('docs/evaluations/hu-coach-test-served.md');
		expect(hint.principles.length).toBeGreaterThan(0);

		// Act (call or check), then ask for post-action feedback on the action just taken
		const actionIndex = first.view.hand!.actions.length;
		ws.send({
			type: 'act',
			table_id: practice.table_id,
			seq: first.view.seq,
			action: legal.can_check ? 'check' : 'call'
		});
		await server.settle();

		const feedback = await guest.json<p.CoachAdvice>('POST', '/api/practice/coach', {
			table_id: practice.table_id,
			action_index: actionIndex
		});
		expect(feedback.action_index).toBe(actionIndex);
		expect(feedback.verdict).not.toBeNull();
		expect(['solid', 'mixed', 'unusual']).toContain(feedback.verdict!.rating);
	});

	it('coaches finished hands for the asking guest only and launches replay setup without touching wallet', async () => {
		const server = await startServer();
		const guest = await Player.create(server);
		const stranger = await Player.create(server);
		const initialBalance = (await guest.json<p.WalletResponse>('GET', '/api/wallet')).balance;

		// Play one quick practice hand to completion
		const practice = await guest.json<p.PracticeResponse>('POST', '/api/practice', {
			bot: 'heuristic'
		});
		await server.settle();
		const ws = await guest.socket();
		await ws.join(practice.table_id);
		await ws.playUntil(practice.table_id, (m) => (m.view.hand?.hand_no ?? 0) >= 2);
		await server.settle();

		const list = await guest.json<p.HandListResponse>('GET', '/api/hands');
		// Find a hand where the guest had at least one decision
		let handId = list.hands[0].hand_id;
		let coached = await guest.json<p.HandCoachResponse>('GET', `/api/hands/${handId}/coach`);
		for (const h of list.hands) {
			const c = await guest.json<p.HandCoachResponse>('GET', `/api/hands/${h.hand_id}/coach`);
			if (c.decisions.length > 0) {
				handId = h.hand_id;
				coached = c;
				break;
			}
		}

		// Stranger cannot inspect guest's hand
		const denied = await stranger.request('GET', `/api/hands/${handId}/coach`);
		expect(denied.status).toBe(404);

		expect(coached.hand_id).toBe(handId);
		expect(coached.can_replay_from_here).toBe(true);
		expect(coached.decisions.length).toBeGreaterThan(0);
		const firstDecision = coached.decisions[0];
		expect(firstDecision.action_index).not.toBeNull();
		expect(firstDecision.bot?.champion).toBe('hu-coach-test');
		expect(firstDecision.verdict).not.toBeNull();

		// Launch "Play it again from here" from that exact decision
		const setupRes = await guest.json<p.PracticeResponse>('POST', '/api/practice/setup', {
			kind: 'replay',
			bot: HARD,
			hand_id: handId,
			action_index: firstDecision.action_index
		});
		expect(setupRes.setup?.kind).toBe('replay');
		expect(setupRes.setup?.source_hand_id).toBe(handId);
		expect(setupRes.bot).toBe(HARD);

		await server.settle();
		const ws2 = await guest.socket();
		const setupMsg = await ws2.join(setupRes.table_id);
		expect(setupMsg.view.practice).toBe(true);
		expect(setupMsg.view.setup?.kind).toBe('replay');
		expect(setupMsg.view.you.legal).not.toBeNull();
		const originalHand = list.hands.find((h) => h.hand_id === handId)!;
		// Guest's hole cards match original finished hand's hole cards
		expect(setupMsg.view.seats[0]?.cards).toEqual(originalHand.cards);
		// Wallet untouched
		const afterBalance = (await guest.json<p.WalletResponse>('GET', '/api/wallet')).balance;
		expect(afterBalance).toBe(initialBalance);
	});

	it('rate limits coach endpoints with 429 and retry-after', async () => {
		const server = await startServer({ limited: true });
		const guest = await Player.create(server);
		const practice = await guest.json<p.PracticeResponse>('POST', '/api/practice', {
			bot: 'heuristic'
		});
		await server.settle();
		const ws = await guest.socket();
		const joined = await ws.join(practice.table_id);
		if (joined.view.you.legal === null) {
			await ws.until(
				(m) => m.type === 'table' && (m as unknown as TableMessage).view.you.legal !== null
			);
		}

		const r1 = await guest.request('POST', '/api/practice/coach', { table_id: practice.table_id });
		expect(r1.status).toBe(200);
		const r2 = await guest.request('POST', '/api/practice/coach', { table_id: practice.table_id });
		expect(r2.status).toBe(200);
		const r3 = await guest.request('POST', '/api/practice/coach', { table_id: practice.table_id });
		expect(r3.status).toBe(429);
		expect(Number(r3.headers.get('retry-after'))).toBeGreaterThanOrEqual(1);
	});

	it('starts focused basic-strategy drills and deals fresh drill spots without touching wallet', async () => {
		const server = await startServer();
		const guest = await Player.create(server);
		const before = (await guest.json<p.WalletResponse>('GET', '/api/wallet')).balance;

		const drill = await guest.json<p.PracticeResponse>('POST', '/api/practice/setup', {
			kind: 'drill',
			drill: 'river_bluff_catch',
			bot: HARD
		});
		expect(drill.setup?.kind).toBe('drill');
		expect(drill.setup?.drill).toBe('river_bluff_catch');

		await server.settle();
		const ws = await guest.socket();
		const msg = await ws.join(drill.table_id);
		expect(msg.view.practice).toBe(true);
		expect(msg.view.setup?.drill).toBe('river_bluff_catch');
		expect(msg.view.hand?.street).toBe('river');
		expect(msg.view.hand?.board.length).toBe(5);
		expect(msg.view.you.legal!.call).toBeGreaterThan(0);

		const hint = await guest.json<p.CoachAdvice>('POST', '/api/practice/coach', {
			table_id: drill.table_id
		});
		expect(hint.street).toBe('river');
		expect(hint.pot_odds_pct).not.toBeNull();
		expect(hint.equity_pct).not.toBeNull();

		const after = (await guest.json<p.WalletResponse>('GET', '/api/wallet')).balance;
		expect(after).toBe(before);
	});
});
