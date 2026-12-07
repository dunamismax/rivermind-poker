// `RiverMind Lifelike` (`piKL`, P10.3/P10.4, D-35) end-to-end serving tests:
// - `serializeSessionSnapshot` maps strictly in-memory `TableSessionTracker`
//   reads (including in-progress hand actions) into the compact JSON expected
//   by `crates/rivermind-core/src/pikl.rs`.
// - When `RIVERMIND_NATIVE` is set, tests the real Rust addon (`rivermind-node`)
//   across 2, 6, and 9 seats: `loadTrained`, `/api/config`, `/api/tables`,
//   `/api/practice`, `/api/practice/setup` (replay & drill), distinct <=8-letter
//   cardroom persona names with honest `Bot` labels (D-7), persona persistence
//   across snapshot restore, and Shannon entropy export into `pace.ts`.

import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { afterAll, afterEach, beforeAll, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { describeLifelike, LIFELIKE_REPORT, loadTrained } from '../api/runtime.ts';
import { Player, quietLog, TestServer, type TableMessage } from '../api/tables.testing.ts';
import { apply, Action, handConfig, startHand } from '../engine/state.ts';
import { seatView } from '../engine/view.ts';
import { botWaitFor, NATURAL_BOT_PACE } from '../table/pace.ts';
import { tableFromDict, tableToDict } from '../table/snapshot.ts';
import { runnerOptions, TableManager } from '../table/runner.ts';
import {
	defaultBots,
	LIFELIKE,
	LifelikePolicy,
	RECOMMENDED_TAU,
	type Champion
} from './champions.ts';
import { serializeSessionSnapshot, TableLifelikePolicy } from './lifelike.ts';
import { ARCHETYPES, MAX_POD_NAME_LENGTH } from './personas.ts';
import { PythonRandom } from './rng.ts';
import { TableSessionTracker } from './session-tracker.ts';
import { writeChampion, writeNineChampion } from './testing.ts';

describe('serializeSessionSnapshot', () => {
	it('serializes in-memory session reads including current-hand preflop shoves', () => {
		const tracker = TableSessionTracker.forTable(2);
		const cfg = handConfig(50, 100);
		let state = startHand(cfg, [10_000, 10_000], 0, { rng: new PythonRandom(1) });
		// Seat 0 open-shoves preflop.
		state = apply(state, Action.raiseTo(10_000));
		const view = seatView(state, state.toAct!);
		const snap = serializeSessionSnapshot(tracker, view);
		expect(snap.seat_count).toBe(2);
		expect(snap.seats).toHaveLength(2);
		expect(snap.seats[0].consecutive_open_shoves).toBe(1);
		expect(snap.seats[0].rolling_open_shoves).toBe(1);
		expect(snap.seats[0].recent_preflop_all_ins).toBe(1);
		expect(snap.seats[1].consecutive_open_shoves).toBe(0);
	});
});

describe('RiverMind Lifelike through rivermind-node', () => {
	let models: string;
	let extract: string;
	const servers: TestServer[] = [];

	beforeAll(() => {
		models = mkdtempSync(join(tmpdir(), 'rivermind-lifelike-'));
		const { champion: huChamp } = writeChampion(models, {
			name: 'syn-hu',
			abstraction: 'hu-m1',
			depths: [50, 100],
			seed: 0
		});
		const { champion: sixChamp } = writeChampion(models, {
			name: 'syn-six',
			abstraction: '6max-s1',
			depths: [50],
			seed: 0,
			others: [huChamp]
		});
		writeNineChampion(models, sixChamp, {
			name: 'syn-nine',
			seed: 0,
			others: [huChamp, sixChamp]
		});
		extract = join(models, 'champions.json');
	}, 180_000);

	afterEach(async () => {
		while (servers.length) await servers.pop()!.stop();
	});

	afterAll(() => rmSync(models, { recursive: true, force: true }));

	const env = () => ({
		RIVERMIND_MODELS: models,
		RIVERMIND_CHAMPIONS: extract,
		RIVERMIND_NATIVE: process.env.RIVERMIND_NATIVE
	});

	it('loads RiverMind Lifelike across 2 to 9 seats via loadTrained and respects RIVERMIND_LIFELIKE=off', () => {
		const trained = loadTrained(env(), quietLog());
		expect(trained.failed).toBeUndefined();
		const policy = trained.bots[LIFELIKE] as LifelikePolicy;
		expect(policy).toBeInstanceOf(LifelikePolicy);
		expect(policy.seats).toEqual([2, 3, 4, 5, 6, 7, 8, 9]);
		expect(policy.tau).toBe(RECOMMENDED_TAU);

		const meta = trained.trained[LIFELIKE];
		expect(meta.seats).toEqual([2, 3, 4, 5, 6, 7, 8, 9]);
		expect(meta.champion.report).toBe(LIFELIKE_REPORT);
		expect(meta.champions?.map((c) => c.seats)).toEqual([[2], [3, 4, 5, 6], [7, 8, 9]]);
		expect(new Set(meta.champions?.map((c) => c.name)).size).toBe(3);

		const off = loadTrained({ ...env(), RIVERMIND_LIFELIKE: 'off' }, quietLog());
		expect(off.bots[LIFELIKE]).toBeUndefined();

		const noNative = loadTrained(
			{ RIVERMIND_MODELS: models, RIVERMIND_CHAMPIONS: extract, RIVERMIND_NATIVE: '' },
			quietLog()
		);
		expect(noNative.bots[LIFELIKE]).toBeUndefined();
	});

	it('serves 2, 6, and 9 seat tables with distinct cardroom personas, honest Bot labels, entropy pacing, practice & replay setup', async () => {
		const trained = loadTrained(env(), quietLog());
		const server = await new TestServer({
			site: { trained: trained.trained },
			tables: { bots: { ...defaultBots(), ...trained.bots } }
		}).start();
		servers.push(server);

		const allRosterNames = new Set(ARCHETYPES.flatMap((a) => a.names));
		const alice = await Player.create(server);

		// 1. /api/config advertises RiverMind Lifelike with its published report (D-7).
		const cfg = (await (await alice.request('GET', '/api/config')).json()) as p.ConfigResponse;
		const opt = cfg.bots.find((b) => b.kind === LIFELIKE);
		expect(opt).toBeDefined();
		expect(opt!.label).toBe('RiverMind Lifelike');
		expect(opt!.seats).toEqual([2, 3, 4, 5, 6, 7, 8, 9]);
		expect(opt!.champion?.report).toBe(LIFELIKE_REPORT);

		// 2. 6-max table: 5 distinct <=8-letter cardroom persona names, all labelled kind='bot' & bot='lifelike'.
		const sixId = await alice.newTable(6, LIFELIKE);
		await server.settle();
		const s6 = await alice.socket();
		const joined6 = (await s6.join(sixId)).view;
		expect(joined6.name).toBe('6-seat table with RiverMind Lifelike bots');
		const botSeats6 = joined6.seats.slice(1).filter((s): s is p.SeatInfo => s !== null);
		expect(botSeats6).toHaveLength(5);
		const names6 = botSeats6.map((s) => s.name);
		expect(new Set(names6).size).toBe(5);
		for (const seat of botSeats6) {
			expect(seat.kind).toBe('bot');
			expect(seat.bot).toBe(LIFELIKE);
			expect(seat.name.length).toBeLessThanOrEqual(MAX_POD_NAME_LENGTH);
			expect(allRosterNames.has(seat.name)).toBe(true);
		}
		const handNo = (m: TableMessage) => m.view.hand?.hand_no ?? 0;
		await s6.playUntil(sixId, (m) => handNo(m) >= 3);
		// Personas stay coherent for the whole session and produce real decision entropy for pace.ts.
		const runner6 = server.runner(sixId)!;
		const afterNames6 = runner6.table.seats.slice(1).map((s) => s?.name);
		expect(afterNames6).toEqual(names6);
		const policy6 = (
			runner6 as unknown as { policies: Map<string, TableLifelikePolicy> }
		).policies.get(LIFELIKE)!;
		expect(policy6).toBeInstanceOf(TableLifelikePolicy);
		const decisionCtx = policy6.lastDecision();
		expect(decisionCtx).not.toBeNull();
		expect(decisionCtx!.entropy).toBeGreaterThanOrEqual(0);
		expect(decisionCtx!.probabilities!.reduce((a, b) => a + b, 0)).toBeCloseTo(1, 5);
		const wait = botWaitFor(NATURAL_BOT_PACE, runner6.table.hand!, null, () => 0.5, decisionCtx);
		expect(wait).toBeGreaterThanOrEqual(0.45);
		expect(wait).toBeLessThanOrEqual(3.8);

		// Snapshot restore preserves exact persona names and archetypes.
		const saved = tableToDict(runner6.table);
		const restoredTable = tableFromDict(saved, () => 0);
		const mgr = new TableManager(
			{ ...defaultBots(), ...trained.bots },
			runnerOptions({ handPause: 0, botDelay: 0 })
		);
		const restoredRunner = mgr.restore('restored-6', restoredTable, {
			name: runner6.name,
			lobby: { fill: LIFELIKE, private: false, invite: null }
		});
		for (let seat = 1; seat < 6; seat++) {
			expect(restoredRunner.personas.personaForSeat(seat)?.displayName).toBe(names6[seat - 1]);
		}
		await mgr.shutdown();

		// 3. 9-max table: 8 distinct cardroom persona names across all 6 archetypes.
		const bob = await Player.create(server);
		const nineId = await bob.newTable(9, LIFELIKE);
		await server.settle();
		const s9 = await bob.socket();
		const joined9 = (await s9.join(nineId)).view;
		const botSeats9 = joined9.seats.slice(1).filter((s): s is p.SeatInfo => s !== null);
		expect(botSeats9).toHaveLength(8);
		expect(new Set(botSeats9.map((s) => s.name)).size).toBe(8);
		const runner9 = server.runner(nineId)!;
		expect(new Set(runner9.personas.activePersonas().map((p) => p.archetype)).size).toBe(6);
		await s9.playUntil(nineId, (m) => handNo(m) >= 2);

		// 4. One-click practice against RiverMind Lifelike + replay setup with `bot: 'lifelike'` (P10.6).
		const prac = (await (
			await alice.request('POST', '/api/practice', { bot: LIFELIKE })
		).json()) as p.PracticeResponse;
		expect(prac.bot).toBe(LIFELIKE);
		const sp = await alice.socket();
		const joinedP = (await sp.join(prac.table_id)).view;
		expect(joinedP.seats[1]?.kind).toBe('bot');
		expect(joinedP.seats[1]?.bot).toBe(LIFELIKE);
		expect(allRosterNames.has(joinedP.seats[1]!.name)).toBe(true);
		await sp.playUntil(prac.table_id, (m) => handNo(m) >= 2);

		// Replay setup from a finished heads-up hand against `lifelike`.
		const list = (await (await alice.request('GET', '/api/hands')).json()) as p.HandListResponse;
		const huHand = list.hands.find((h) => h.seat_count === 2)!;
		const detail = (await (
			await alice.request('GET', `/api/hands/${huHand.hand_id}`)
		).json()) as p.HandDetail;
		const mySeat = detail.seats.find((s) => s.you)!.seat;
		const myActionIndex = detail.actions.findIndex((a) => a.seat === mySeat);
		expect(myActionIndex).toBeGreaterThanOrEqual(0);
		const setupRes = await alice.request('POST', '/api/practice/setup', {
			kind: 'replay',
			bot: LIFELIKE,
			hand_id: huHand.hand_id,
			action_index: myActionIndex
		});
		expect(setupRes.status, await setupRes.clone().text()).toBe(200);
		const setupBody = (await setupRes.json()) as p.PracticeResponse;
		expect(setupBody.bot).toBe(LIFELIKE);
		expect(setupBody.setup?.kind).toBe('replay');

		// Drill setup against `lifelike`.
		const drillRes = await alice.request('POST', '/api/practice/setup', {
			kind: 'drill',
			bot: LIFELIKE,
			drill: 'preflop_open'
		});
		expect(drillRes.status, await drillRes.clone().text()).toBe(200);
		const drillBody = (await drillRes.json()) as p.PracticeResponse;
		expect(drillBody.bot).toBe(LIFELIKE);
		expect(drillBody.setup?.drill).toBe('preflop_open');
	}, 120_000);

	it('describeLifelike formats each format with distinct names and the published report', () => {
		const fake = (seats: number, name: string): Champion => ({
			format: seats === 2 ? 'heads-up' : `${seats}-max`,
			seats,
			name,
			abstraction: 'hu-m1',
			iterations: 1000,
			promoted: '2026-12-03',
			replaced: null,
			checkpoint: { manifest_sha256: 'a', files: {} },
			bundle: { levels: 255, table_set: 'b', files: {} },
			evaluations: []
		});
		const hu = describeLifelike(fake(2, 'hu-m1'), [2]);
		const six = describeLifelike(fake(6, '6max-s1'), [3, 4, 5, 6]);
		const nine = describeLifelike(fake(9, '9max-o1'), [7, 8, 9]);
		expect(hu.report).toBe(LIFELIKE_REPORT);
		expect(six.report).toBe(LIFELIKE_REPORT);
		expect(nine.report).toBe(LIFELIKE_REPORT);
		expect(new Set([hu.name, six.name, nine.name]).size).toBe(3);
	});
});
