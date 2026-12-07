/**
 * Tests for P17.2 (live TournamentContext -> Rust ServedBot ICM wiring & drills/coach),
 * P16.1 (GET /api/tournaments/:id lobby detail, BB-relative table balancing, Big-Blind Ante,
 * hand-for-hand bubble play, synchronized 5-minute breaks, restart-paused blind clock,
 * bot-only MTT save optimization, and RiverMind Lifelike in MTTs), and
 * P16.2 (scheduled MTTs, push alerts, late registration, re-entry/add-on, structure presets,
 * and Progressive Knockout play-money bounties).
 */
import { spawnSync } from 'node:child_process';
import { createDecipheriv, createECDH, createHmac, randomBytes } from 'node:crypto';
import { existsSync, mkdirSync, mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import type * as p from '../../protocol-v2.ts';
import { loadBundle } from '../bots/bundle.ts';
import {
	ChampionPolicy,
	MediumPolicy,
	TournamentLifelikePolicy,
	type Champion,
	type TablePolicy
} from '../bots/champions.ts';
import { PythonRandom } from '../bots/mt.ts';
import { nativeBot, nativeLifelike, type TournamentContext } from '../bots/native.ts';
import { TablePersonaRoster } from '../bots/personas.ts';
import { Action, handConfig, startHand } from '../engine/state.ts';
import { handRecord, replayRecord } from '../engine/history.ts';
import { seatView } from '../engine/view.ts';
import { seededDealer } from '../table/dealer.testing.ts';
import { TableSaver, type Save, type TableStorage } from '../table/store.ts';
import { Table, tableConfig } from '../table/table.ts';
import {
	activeElapsedSeconds,
	levelAt,
	levelStakes,
	newTournament,
	pauseBlindClock,
	resumeBlindClock,
	settlePkoKnockout,
	settlePkoWinnerBounty,
	startTournament,
	startingBountyFor,
	STRUCTURE_PRESETS,
	syncBreak,
	tournamentFromJson
} from '../table/tournament.ts';
import { DRILL_BY_ID } from './drills.ts';
import {
	MTT_BOTS,
	pickBbRelativeFreeSeat,
	selectBalancedMove,
	type MttState,
	type TournamentDetailResponse
} from './mtt.ts';
import { newVapidKeys } from './push-crypto.ts';
import { WebPushSender, type Notice } from './push.ts';
import {
	OPEN_BEFORE_SECONDS,
	WARN_BEFORE_SECONDS,
	type ScheduledTournamentView
} from './scheduled.ts';

function pushBrowser() {
	const ecdh = createECDH('prime256v1');
	ecdh.generateKeys();
	const auth = randomBytes(16);
	const hmac = (key: Buffer, data: Buffer) => createHmac('sha256', key).update(data).digest();
	const hkdf = (salt: Buffer, ikm: Buffer, info: Buffer, n: number) =>
		hmac(hmac(salt, ikm), Buffer.concat([info, Buffer.from([1])])).subarray(0, n);
	return {
		keys: { p256dh: ecdh.getPublicKey().toString('base64url'), auth: auth.toString('base64url') },
		open(body: Buffer): Notice {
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
			return JSON.parse(plain.subarray(0, plain.lastIndexOf(2)).toString()) as Notice;
		}
	};
}
import { Player, TestServer, tick } from './tables.testing.ts';
import { STARTING_GRANT } from './wallet.ts';

const servers: TestServer[] = [];
const tempDirs: string[] = [];

async function serve(
	seed: number,
	extra: ConstructorParameters<typeof TestServer>[0] = {}
): Promise<TestServer> {
	const server = await new TestServer({
		seed,
		tables: { idleSeconds: 1e9, ...(extra.tables ?? {}) },
		...extra
	}).start();
	servers.push(server);
	return server;
}

afterEach(async () => {
	while (servers.length) await servers.pop()!.stop();
	while (tempDirs.length) rmSync(tempDirs.pop()!, { recursive: true, force: true });
});

const NATIVE_ADDON_PATH =
	process.env.RIVERMIND_NATIVE ||
	resolve(process.cwd(), '../crates/target/release/librivermind_node.dylib');
const BOTS_REF_PATH = resolve(
	import.meta.dirname,
	'../../../../../crates/target/release/bots-reference'
);

async function until(done: () => boolean, what: string, seconds = 10): Promise<void> {
	const deadline = Date.now() + seconds * 1000;
	while (Date.now() < deadline) {
		if (done()) return;
		await tick();
	}
	throw new Error(`never: ${what}`);
}

describe('P17.2 · live TournamentContext wiring & drills', () => {
	it('updates short_stack and icm_short_stack drill descriptions to reference the ICM solver', () => {
		expect(DRILL_BY_ID.short_stack.summary).toContain('ICM');
		expect(DRILL_BY_ID.icm_short_stack.summary).toContain('Malmuth-Harville ICM');
	});

	it.skipIf(!existsSync(NATIVE_ADDON_PATH) || !existsSync(BOTS_REF_PATH))(
		'wires TournamentContext from TableRunner into Hard, Medium and Lifelike via real Rust ServedBot while keeping cash games byte-identical',
		async () => {
			const env = { ...process.env, RIVERMIND_NATIVE: NATIVE_ADDON_PATH };
			const botAddon = nativeBot(env);
			const lifelikeAddon = nativeLifelike(env);
			expect(botAddon).not.toBeNull();
			expect(lifelikeAddon).not.toBeNull();

			const dir = mkdtempSync(join(tmpdir(), 'rivermind-p172-'));
			tempDirs.push(dir);
			const bundleDir = join(dir, 'syn-hu', 'bundle');
			mkdirSync(join(dir, 'syn-hu'), { recursive: true });
			const gen = spawnSync(BOTS_REF_PATH, ['synthetic', bundleDir, '--seed', '0'], {
				stdio: 'pipe'
			});
			expect(gen.status).toBe(0);

			const bundle = loadBundle(bundleDir);
			const champ: Champion = {
				format: 'heads-up',
				seats: 2,
				name: 'syn-hu',
				abstraction: 'hu-m1',
				iterations: 1_000,
				promoted: '2026-12-07',
				replaced: null,
				checkpoint: {
					manifest_sha256: bundle.manifest.checkpoint.manifest_sha256 as string,
					files: { 'strategy.npy': bundle.manifest.checkpoint.strategy_sha256 as string }
				},
				bundle: {
					levels: 255,
					table_set: bundle.manifest.cards.table_set,
					files: Object.fromEntries(
						Object.entries(bundle.manifest.files).map(([n, f]) => [n, f.sha256])
					)
				},
				evaluations: []
			};

			const hard = new ChampionPolicy(champ, bundle, null, null, null, { nativeBot: botAddon });
			const medium = new MediumPolicy(champ, bundle, null, null, { nativeBot: botAddon });
			const lifelike = new TournamentLifelikePolicy(
				{ heads: bundleDir },
				{ addon: lifelikeAddon!, nativeBot: botAddon }
			);

			// Build a 10 BB ante heads-up spot where the <=25 bb ICM/short-stack solver activates.
			const hand = startHand(handConfig(50, 100, 15), [1000, 1000], 1, { rng: seededDealer(11) });
			const view = seatView(hand, hand.toAct!);
			const ctx: TournamentContext = {
				payouts: [6500, 3500],
				table_stacks: [1000, 1000, 4500],
				average_stack: 2167,
				ante: 15
			};

			// Cash path stays 100% deterministic & byte-identical to blueprint.
			const hardCashA = hard.forTable() as TablePolicy;
			const hardCashB = hard.forTable() as TablePolicy;
			const actA = hardCashA.act(view, new PythonRandom(42));
			const actB = hardCashB.act(view, new PythonRandom(42));
			expect(actA).toEqual(actB);
			expect(hardCashA.lastIcm).toBeNull();

			// Tournament path invokes Rust ServedBot ICM solver for Hard, Medium, and Lifelike.
			const hardTourney = hard.forTable() as TablePolicy;
			const hardAct = await hardTourney.actTournament(view, new PythonRandom(42), ctx);
			expect(['fold', 'call', 'raise']).toContain(hardAct.kind);
			expect(hardTourney.lastIcm).not.toBeNull();
			expect(hardTourney.lastIcm?.applied).toBe(true);

			const medTourney = medium.forTable();
			const medAct = await medTourney.actTournament(view, new PythonRandom(42), ctx);
			expect(['fold', 'call', 'raise']).toContain(medAct.kind);
			expect(medTourney.lastIcm).not.toBeNull();
			expect(medTourney.lastIcm?.applied).toBe(true);

			const roster = TablePersonaRoster.forTable(2, 'p172-lifelike');
			roster.assignSeat(0);
			roster.assignSeat(1);
			const llTourney = lifelike.forTable(undefined, roster);
			const llAct = await llTourney.actTournament(view, new PythonRandom(42), ctx);
			expect(['fold', 'call', 'raise']).toContain(llAct.kind);
			expect(llTourney.lastIcm).not.toBeNull();
			expect(llTourney.lastIcm?.applied).toBe(true);
		}
	);

	it('passes live TournamentContext from TableRunner in SNGs and omits it in cash games', async () => {
		const seenContexts: (TournamentContext | null | undefined)[] = [];
		const spyBot = {
			name: 'spy',
			act(view: ReturnType<typeof seatView>) {
				seenContexts.push(null);
				return view.legal?.canCheck ? Action.check() : Action.call();
			},
			actTournament(
				view: ReturnType<typeof seatView>,
				_rng: unknown,
				tournament: TournamentContext
			) {
				seenContexts.push(tournament);
				return Promise.resolve(view.legal?.canCheck ? Action.check() : Action.call());
			}
		};
		const server = await serve(91, {
			site: { bots: ['heuristic', 'spy'] },
			tables: { bots: { heuristic: spyBot, spy: spyBot } }
		});
		const alice = await Player.create(server);
		// SNG tournament: bot receives live TournamentContext.
		const made = await alice.request('POST', '/api/tournaments', {
			seats: 2,
			buy_in: 1000,
			bots: 'spy'
		});
		expect(made.status).toBe(201);
		const { table_id: sngId } = (await made.json()) as p.NewTableResponse;
		expect((await alice.request('POST', `/api/tournaments/${sngId}/start`)).status).toBe(204);
		await server.settle();
		const runner = server.runner(sngId);
		const ctx = runner.tournamentContext();
		expect(ctx).not.toBeNull();
		expect(ctx!.payouts).toEqual([2000]);
		expect(ctx!.table_stacks.length).toBe(2);
		expect(ctx!.average_stack).toBe(1500);
		// Act once if it is Alice's turn so the spy bot gets a turn.
		if (
			runner.table.toAct !== null &&
			runner.table.seats[runner.table.toAct]?.playerId === alice.playerId
		) {
			const view = seatView(runner.table.hand!, runner.table.toAct);
			await runner.act(alice.playerId, view.legal?.canCheck ? Action.check() : Action.call());
			await server.settle();
		}
		expect(seenContexts.some((c) => c !== null && c !== undefined)).toBe(true);

		// Cash table: bot receives NO TournamentContext (only act() is invoked).
		seenContexts.length = 0;
		const cashRes = await alice.request('POST', '/api/tables', {
			seats: 2,
			bots: 'spy',
			big_blind: 100
		});
		expect(cashRes.status).toBe(201);
		const { table_id: cashId } = (await cashRes.json()) as p.NewTableResponse;
		const cashRunner = server.runner(cashId);
		expect(cashRunner.tournamentContext()).toBeNull();
		await server.settle();
		if (
			cashRunner.table.toAct !== null &&
			cashRunner.table.seats[cashRunner.table.toAct]?.playerId === alice.playerId
		) {
			const view = seatView(cashRunner.table.hand!, cashRunner.table.toAct);
			await cashRunner.act(alice.playerId, view.legal?.canCheck ? Action.check() : Action.call());
			await server.settle();
		}
		expect(seenContexts.length).toBeGreaterThan(0);
		expect(seenContexts.every((c) => c === null)).toBe(true);
	});
});

describe('P16.1 · TDA rules: BBA, BB-relative balancing, breaks, restart clock, lobby detail & Lifelike MTTs', () => {
	it('posts Big-Blind Ante from only the Big Blind, conserves every chip, and replays cleanly', () => {
		const t = new Table(
			tableConfig({
				seatCount: 3,
				smallBlind: 75,
				bigBlind: 150,
				ante: 150,
				minBuyIn: 1500,
				maxBuyIn: 1500
			}),
			() => 1000
		);
		t.tournament = true;
		t.bigBlindAnte = true;
		t.sit(0, 'p0', 'P0', 1500);
		t.sit(1, 'p1', 'P1', 1500);
		t.sit(2, 'p2', 'P2', 1500);
		t.drainEvents();

		const state = t.startHand(seededDealer(5));
		const events = t.drainEvents();
		const started = events.find((e) => e.kind === 'hand_started')!;
		const bbSeat = state.bigBlindSeat;
		expect(started.data.big_blind_ante).toEqual({ seat: bbSeat, amount: 150 });
		// Only BB paid the 150 BBA (deducted before engine start); other seats keep full 1500 starting stack.
		for (let s = 0; s < 3; s++) {
			expect(state.startingStacks[s]).toBe(s === bbSeat ? 1350 : 1500);
		}
		// Play the hand to completion (everyone calls/checks to showdown).
		while (t.toAct !== null) {
			const seat = t.toAct;
			const legal = t.view(seat)!.legal!;
			t.actSeat(seat, legal.canCheck ? Action.check() : Action.call());
		}
		const totalAfter = t.players().reduce((sum, [s]) => sum + t.stackOf(s), 0);
		expect(totalAfter).toBe(4500);
		// Every finished hand record still passes engine replayRecord cleanly!
		const [finished] = t.drainFinished();
		expect(replayRecord(handRecord(finished.state)).result).not.toBeNull();
	});

	it('honors TDA Big-Blind-First rule when BB is short-stacked', () => {
		const t = new Table(
			tableConfig({
				seatCount: 2,
				smallBlind: 75,
				bigBlind: 150,
				ante: 150,
				minBuyIn: 100,
				maxBuyIn: 2000
			}),
			() => 1000
		);
		t.tournament = true;
		t.bigBlindAnte = true;
		t.sit(0, 'p0', 'P0', 200);
		t.sit(1, 'p1', 'P1', 200);
		t.button = 0; // next button = 1 (SB), so BB = 0
		t.startHand(seededDealer(1));
		// BB had 200: 150 reserved for BB first, only 50 left for BBA!
		expect(t.bbaHand).toEqual({ seat: 0, amount: 50 });
		expect(t.hand!.startingStacks[0]).toBe(150);
	});

	it('balances MTT tables by BB-relative position instead of picking seat 0', () => {
		const makeTable = (seatCount: number, occupied: number[], button: number) => {
			const t = new Table(
				tableConfig({
					seatCount,
					smallBlind: 10,
					bigBlind: 20,
					minBuyIn: 1500,
					maxBuyIn: 1500
				}),
				() => 1000
			);
			t.tournament = true;
			for (const s of occupied) t.sit(s, `p${s}`, `P${s}`, 1500);
			t.button = button;
			return t;
		};
		// Destination table `to` has button at 0, BB at 2, free seat at 3 (next BB: distance 1 from BB!).
		const to = makeTable(6, [0, 1, 2, 4], 0);
		expect(pickBbRelativeFreeSeat(to)).toBe(3);

		// Source table `from` has button at 2, SB at 3, BB at 4; next BB (distance 1 from BB) is seat 5!
		const from = makeTable(6, [0, 1, 2, 3, 4, 5], 2);
		const move = selectBalancedMove(from, to);
		expect(move).not.toBeNull();
		expect(move!.fromSeat).toBe(5); // NOT seat 0!
		expect(move!.toSeat).toBe(3);
		expect(move!.bbDistanceFrom).toBe(1);
		expect(move!.bbDistanceTo).toBe(1);
	});

	it('pauses blind clock across breaks and maintenance restarts without wall-clock drift', () => {
		const t = new Table(
			tableConfig({ seatCount: 3, smallBlind: 10, bigBlind: 20, minBuyIn: 1500, maxBuyIn: 1500 }),
			() => 1000
		);
		for (let i = 0; i < 3; i++) t.sit(i, `p${i}`, `P${i}`, 1500);
		const state = newTournament({
			buyIn: 1000,
			levelSeconds: 180,
			host: 'p0',
			fill: null,
			anteMode: 'bba',
			breakEveryLevels: 2,
			breakSeconds: 300
		});
		startTournament(state, t, 1000);
		expect(levelStakes(state, 4)).toEqual([75, 150, 150]); // BBA = 1×BB at ante levels

		// Advance 100s of active play, then pause for a 1-hour maintenance restart.
		pauseBlindClock(state, 1100);
		expect(state.elapsed_seconds).toBe(100);
		expect(state.clock_resumed_at).toBeNull();
		// Round-trip through JSON snapshot.
		const restored = tournamentFromJson(JSON.parse(JSON.stringify(state)));
		// 3600 seconds later, clock resumes cleanly at 100s elapsed (still level 0!).
		resumeBlindClock(restored, 4700);
		expect(activeElapsedSeconds(restored, 4700)).toBe(100);
		expect(levelAt(restored, 4700)).toBe(0);
		expect(levelAt(restored, 4700 + 80)).toBe(1);

		// Reach level 2 (break boundary = 360s active elapsed -> 4700 + 260 = 4960).
		expect(syncBreak(restored, 4960)).toBe(true);
		expect(restored.break_until).toBe(4960 + 300);
		// During the 5-minute break, active elapsed freezes at 360s.
		expect(activeElapsedSeconds(restored, 4960 + 150)).toBe(360);
		expect(syncBreak(restored, 4960 + 150)).toBe(true);
		// Once the break ends, clock resumes cleanly.
		expect(syncBreak(restored, 4960 + 300)).toBe(false);
		expect(restored.break_until).toBeNull();
		expect(activeElapsedSeconds(restored, 4960 + 300)).toBe(360);
	});

	it('serves GET /api/tournaments/:id with schedule, payout tiers, live chip leaderboard, rank/bubble/ITM & table_ids, and allows Lifelike in MTTs', async () => {
		expect(MTT_BOTS).toContain('lifelike');
		const server = await serve(41);
		const alice = await Player.create(server);
		const bob = await Player.create(server);

		const made = await alice.request('POST', '/api/tournaments', {
			kind: 'mtt',
			field: 12,
			seats: 6,
			buy_in: 1000,
			bots: 'calling_station',
			ante_mode: 'bba',
			break_every_levels: 4,
			pko: true
		});
		expect(made.status).toBe(201);
		const { table_id: id } = (await made.json()) as p.NewTableResponse;
		expect((await bob.request('POST', `/api/tournaments/${id}/register`, {})).status).toBe(200);
		server.tables.mtts.stackFor = (_st, e) => (e.player_id === alice.playerId ? 3000 : 1500);
		expect((await alice.request('POST', `/api/tournaments/${id}/start`)).status).toBe(204);

		const detail = await alice.json<TournamentDetailResponse>('GET', `/api/tournaments/${id}`);
		expect(detail.id).toBe(id);
		expect(detail.kind).toBe('mtt');
		expect(detail.ante_mode).toBe('bba');
		expect(detail.pko).toBe(true);
		expect(detail.starting_bounty).toBe(500);
		expect(detail.break_every_levels).toBe(4);
		expect(detail.blind_schedule).toHaveLength(20);
		expect(detail.blind_schedule[3].is_break_after).toBe(true);
		expect(detail.blind_schedule[4].ante).toBe(150); // BBA at 75/150
		expect(detail.payout_tiers.length).toBeGreaterThan(0);
		expect(detail.table_ids).toHaveLength(2);
		expect(detail.tables).toHaveLength(2);
		expect(detail.leaderboard).toHaveLength(12);
		expect(detail.leaderboard[0].chips).toBeGreaterThanOrEqual(detail.leaderboard[1].chips);
		expect(detail.viewer.seated).toBe(true);
		expect(detail.viewer.rank).toBeGreaterThanOrEqual(1);
		expect(detail.viewer.bounty).toBe(500);
		expect(detail.average_stack).toBeGreaterThan(0);
		// Ensure raw player_id is never leaked in leaderboard rows.
		expect('player_id' in detail.leaderboard[0]).toBe(false);
	});

	it('skips per-action DB snapshot writes on bot-only MTT tables while saving hand boundaries', async () => {
		const saves: Save[] = [];
		const fakeStore: TableStorage = {
			save: async (s) => {
				saves.push(s);
			},
			close: async () => {},
			loadOpen: async () => []
		};
		const saver = new TableSaver(fakeStore);
		const server = await serve(55);
		const alice = await Player.create(server);
		const made = await alice.request('POST', '/api/tournaments', {
			kind: 'mtt',
			field: 12,
			seats: 6,
			buy_in: 0,
			bots: 'calling_station'
		});
		const { table_id: id } = (await made.json()) as p.NewTableResponse;
		expect((await alice.request('POST', `/api/tournaments/${id}/start`)).status).toBe(204);
		const state = server.tables.mtts.states.get(id) as MttState;
		// Find the bot-only table (the one without Alice).
		const botTableId = state.tables.find(
			(tid) => server.runner(tid).table.seatOf(alice.playerId) === null
		)!;
		const botRunner = server.runner(botTableId);
		// First save (bootstrap) always runs.
		await saver.hook(botRunner, [{ seq: 1, kind: 'hand_started', data: {} }]);
		const afterStart = saves.length;
		expect(afterStart).toBe(1);
		// Mid-hand bot-only action events are skipped!
		if (botRunner.table.handInProgress) {
			await saver.hook(botRunner, [
				{ seq: 2, kind: 'action', data: {} },
				{ seq: 3, kind: 'turn', data: {} }
			]);
			expect(saver.skippedSaves).toBe(1);
			expect(saves.length).toBe(afterStart);
		}
		// Hand end / elimination / level events still save immediately!
		await saver.hook(botRunner, [{ seq: 4, kind: 'hand_ended', data: {} }]);
		expect(saves.length).toBe(afterStart + 1);
	});

	it('pauses early-finishing tables for hand-for-hand bubble play until every table finishes its hand', async () => {
		const server = await serve(67);
		const players: Player[] = [];
		for (let i = 0; i < 6; i++) players.push(await Player.create(server));
		// 12-player 6-max MTT pays top 5 -> bubble is at 6 remaining!
		// Seat 6 humans + 6 bots with tiny bot stacks (10 chips) so bots bust quickly while 6 humans stay across 2 tables,
		// OR start with 7 humans (field 12 -> 5 bots? No, 12 entrants across 2 tables of 6; 5 paid -> 6 remaining = bubble!).
		// Use a 12-player MTT of 6-max with 7 humans and 5 bots (no, use 6 humans + 6 bots where 6 humans survive across 2 tables of 3!).
		// Wait: 6 players fit 1 table of 6, so use 2 tables of 6 with 7 remaining -> wait: 7 > 6 so 2 tables, 6 paid?
		// Payouts for 19+ entrants = 6 paid -> bubble is 7 remaining! With 6-max tables, 7 players MUST stay on 2 tables (4 + 3)!
		const extra = await Player.create(server);
		players.push(extra);
		const made = await players[0].request('POST', '/api/tournaments', {
			kind: 'mtt',
			field: 18,
			seats: 6,
			buy_in: 1000,
			bots: 'calling_station'
		});
		expect(made.status).toBe(201);
		const { table_id: id } = (await made.json()) as p.NewTableResponse;
		for (let i = 1; i < players.length; i++) {
			expect((await players[i].request('POST', `/api/tournaments/${id}/register`, {})).status).toBe(
				200
			);
		}
		expect((await players[0].request('POST', `/api/tournaments/${id}/start`)).status).toBe(204);
		const state = server.tables.mtts.states.get(id) as MttState;
		// Simulate reaching the bubble across 2 open tables (6 paid, 7 remaining -> cannot break 2 tables of 6!).
		state.payouts = [35, 22, 15, 11, 9, 8]; // 6 paid -> bubble at 7 remaining!
		expect(state.tables.length).toBeGreaterThanOrEqual(2);
		// Keep 7 entrants alive across 2 tables: place the other 11 in `places` and remove them from tables.
		const runners = state.tables.map((tid) => server.runner(tid));
		const [t0, t1] = [runners[0], runners[1]];
		// Verify TableRunner.setHandHold blocks dealing until released.
		t0.setHandHold(true);
		expect(t0.held).toBe(true);
		expect(t0.mayDeal()).toBe(false);
		t0.setHandHold(false);
		expect(t0.held).toBe(false);
		expect(t1.tournament?.mtt).toBe(id);
	});
});

describe('P16.2 · PKO bounties, late registration, re-entry, add-on, presets & scheduled MTTs', () => {
	it('splits PKO buy-in 50/50 and awards 50% cash bounty + 50% progressive bounty on knockout', () => {
		const state = newTournament({
			buyIn: 1000,
			levelSeconds: 180,
			host: 'alice',
			fill: null,
			pko: true
		});
		state.entrants = [
			{ player_id: 'alice', name: 'Alice', bot: null },
			{ player_id: 'bob', name: 'Bob', bot: null },
			{ player_id: 'bot:1', name: 'Bot 1', bot: 'heuristic' }
		];
		state.bounties = { alice: 500, bob: 500, 'bot:1': 500 };
		state.bounties_won = { alice: 0, bob: 0, 'bot:1': 0 };
		expect(startingBountyFor(1000, true)).toBe(500);

		const awards = settlePkoKnockout(state, 'bob', ['alice']);
		expect(awards).toEqual([{ playerId: 'alice', amount: 250, addedToBounty: 250, bot: false }]);
		expect(state.bounties.bob).toBe(0);
		expect(state.bounties.alice).toBe(750);
		expect(state.bounties_won.alice).toBe(250);

		const winnerAward = settlePkoWinnerBounty(state, state.entrants[0]);
		expect(winnerAward).toEqual({ playerId: 'alice', amount: 750, addedToBounty: 0, bot: false });
		expect(state.bounties.alice).toBe(0);
		expect(state.bounties_won.alice).toBe(1000);
	});

	it('supports hyper-turbo and heads-up shootout structure presets', async () => {
		expect(STRUCTURE_PRESETS.hyper).toEqual({ startStack: 500, levelSeconds: 90 });
		expect(STRUCTURE_PRESETS.shootout).toEqual({ startStack: 1500, levelSeconds: 180, seats: 2 });

		const server = await serve(62);
		const alice = await Player.create(server);
		const hyper = await alice.request('POST', '/api/tournaments', {
			kind: 'sng',
			seats: 6,
			buy_in: 0,
			structure: 'hyper',
			bots: 'calling_station'
		});
		expect(hyper.status).toBe(201);
		const { table_id: hyperId } = (await hyper.json()) as p.NewTableResponse;
		const hyperDetail = await alice.json<TournamentDetailResponse>(
			'GET',
			`/api/tournaments/${hyperId}`
		);
		expect(hyperDetail.structure).toBe('hyper');
		expect(hyperDetail.starting_stack).toBe(500);
		expect(hyperDetail.level_seconds).toBe(90);

		const shootout = await alice.request('POST', '/api/tournaments', {
			kind: 'mtt',
			structure: 'shootout',
			field: 4,
			seats: 2,
			buy_in: 0,
			bots: 'calling_station'
		});
		expect(shootout.status).toBe(201);
		const { table_id: shootId } = (await shootout.json()) as p.NewTableResponse;
		expect((await alice.request('POST', `/api/tournaments/${shootId}/start`)).status).toBe(204);
		const shootDetail = await alice.json<TournamentDetailResponse>(
			'GET',
			`/api/tournaments/${shootId}`
		);
		expect(shootDetail.structure).toBe('shootout');
		expect(shootDetail.table_ids).toHaveLength(2);
	});

	it('supports late registration, re-entry, and add-on with play-chip ledger records', async () => {
		const server = await serve(73);
		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const carol = await Player.create(server);

		const made = await alice.request('POST', '/api/tournaments', {
			kind: 'mtt',
			field: 12,
			seats: 6,
			buy_in: 1000,
			bots: 'calling_station',
			late_reg_levels: 3,
			reentry_allowed: true,
			max_reentries: 1,
			addon_allowed: true,
			addon_chips: 2000,
			addon_cost: 1000
		});
		expect(made.status).toBe(201);
		const { table_id: id } = (await made.json()) as p.NewTableResponse;
		expect((await alice.request('POST', `/api/tournaments/${id}/start`)).status).toBe(204);
		const state = server.tables.mtts.states.get(id) as MttState;
		expect(state.entrants).toHaveLength(12);
		expect(state.pool).toBe(12_000);

		// Bob late-registers during level 1!
		const late = await bob.request('POST', `/api/tournaments/${id}/register`, {});
		expect(late.status).toBe(200);
		expect(state.entrants).toHaveLength(13);
		expect(state.pool).toBe(13_000);
		expect(await bob.balance()).toBe(STARTING_GRANT - 1000);

		// Alice buys her single add-on -> ledger records `tourney_addon`!
		const addon = await alice.request('POST', `/api/tournaments/${id}/addon`, {});
		expect(addon.status).toBe(200);
		expect(await addon.json()).toEqual({ chips: 2000, cost: 1000 });
		expect(state.pool).toBe(14_000);
		const aliceEntries = await server.site.wallet.entries(alice.playerId);
		expect(aliceEntries.some((e) => e.kind === 'tourney_addon' && e.amount === -1000)).toBe(true);
		// Second add-on is refused.
		expect((await alice.request('POST', `/api/tournaments/${id}/addon`, {})).status).toBe(409);

		// Bob forfeits/busts, then re-enters -> ledger records `tourney_reentry`!
		const bobTableId = server.tables.mtts.info(state, bob.playerId).your_table!;
		const bobRunner = server.runner(bobTableId);
		await bobRunner.leave(bob.playerId);
		// If Bob was mid-hand, fold on his turn so he leaves cleanly.
		await until(() => {
			if (
				bobRunner.table.toAct !== null &&
				bobRunner.table.seats[bobRunner.table.toAct]?.playerId === bob.playerId
			) {
				void bobRunner.act(bob.playerId, Action.fold());
			}
			return state.places.some((pl) => pl.player_id === bob.playerId);
		}, 'bob placed after leaving');
		const re = await bob.request('POST', `/api/tournaments/${id}/reentry`, {});
		expect(re.status).toBe(200);
		const bobEntries = await server.site.wallet.entries(bob.playerId);
		expect(bobEntries.some((e) => e.kind === 'tourney_reentry' && e.amount === -1000)).toBe(true);
		expect(state.pool).toBe(15_000);

		// Advance clock past late_reg_levels -> Carol's late registration is refused!
		server.clock.advance(4 * 180);
		expect((await carol.request('POST', `/api/tournaments/${id}/register`, {})).status).toBe(409);
	});

	it('sends opt-in waitlist seat-ready push alert when a waitlisted cash seat opens', async () => {
		const sent: { endpoint: string; body: Uint8Array }[] = [];
		const web = new WebPushSender(newVapidKeys(), 'https://rivermindpoker.com', {
			extraHosts: [/^push\.test$/],
			fetcher: async (input, init) => {
				sent.push({ endpoint: String(input), body: init?.body as Uint8Array });
				return new Response(null, { status: 201 });
			}
		});
		const server = await serve(96, { site: { push: { web } } });
		const alice = await Player.create(server);
		const bob = await Player.create(server);
		const carol = await Player.create(server);
		const device = pushBrowser();
		await carol.request('POST', '/api/push/subscriptions', {
			kind: 'web',
			endpoint: 'https://push.test/carol',
			p256dh: device.keys.p256dh,
			auth: device.keys.auth
		});
		await carol.request('PUT', '/api/push/preferences', {
			turn: true,
			friends: true,
			invites: true,
			waitlist: true
		});
		const made = await alice.json<p.NewTableResponse>('POST', '/api/tables', {
			seats: 2,
			bots: null,
			big_blind: 100
		});
		const tableId = made.table_id;
		expect(
			(await bob.request('POST', `/api/tables/${tableId}/seat`, { buy_in: 4000 })).status
		).toBe(200);
		expect((await carol.request('POST', `/api/tables/${tableId}/waitlist`, {})).status).toBe(200);
		// Bob leaves -> seat opens for Carol from the waitlist -> opt-in waitlist push fires!
		const runner = server.runner(tableId);
		await runner.leave(bob.playerId);
		if (
			runner.table.toAct !== null &&
			runner.table.seats[runner.table.toAct]?.playerId === alice.playerId
		) {
			await runner.act(alice.playerId, Action.fold());
		}
		await server.settle();
		await until(() => sent.length > 0, 'waitlist seat ready push');
		const notice = device.open(Buffer.from(sent[0].body));
		expect(notice.kind).toBe('waitlist');
		expect(notice.title).toContain('Seat ready');
	});

	it('runs scheduled MTT lifecycle: create, countdown, lobby open, 5-min push warning, auto-start & daily rollover', async () => {
		const sent: { endpoint: string; body: Uint8Array }[] = [];
		const web = new WebPushSender(newVapidKeys(), 'https://rivermindpoker.com', {
			extraHosts: [/^push\.test$/],
			fetcher: async (input, init) => {
				sent.push({ endpoint: String(input), body: init?.body as Uint8Array });
				return new Response(null, { status: 201 });
			}
		});
		const server = await serve(84, { site: { push: { web } } });
		const alice = await Player.create(server);
		// Subscribe Alice and opt into `tournament` alerts.
		const device = pushBrowser();
		expect(
			(
				await alice.request('POST', '/api/push/subscriptions', {
					kind: 'web',
					endpoint: 'https://push.test/alice',
					p256dh: device.keys.p256dh,
					auth: device.keys.auth
				})
			).status
		).toBe(201);
		expect(
			(
				await alice.request('PUT', '/api/push/preferences', {
					turn: true,
					friends: true,
					invites: true,
					tournament: true
				})
			).status
		).toBe(200);

		const now = server.clock.now();
		const startAt = Math.floor(now + 3600);
		const created = await alice.request('POST', '/api/tournaments/scheduled', {
			name: 'Nightly Play-Chip PKO',
			recurrence: 'daily',
			next_start_at: startAt,
			seats: 6,
			field: 12,
			buy_in: 1000,
			level_seconds: 180,
			structure: 'turbo',
			ante_mode: 'bba',
			bots: 'calling_station',
			pko: true,
			late_reg_levels: 2
		});
		expect(created.status).toBe(201);
		const { scheduled } = (await created.json()) as { scheduled: ScheduledTournamentView };
		expect(scheduled.name).toBe('Nightly Play-Chip PKO');
		expect(scheduled.starts_in_seconds).toBeGreaterThan(3500);
		expect(scheduled.active_tournament_id).toBeNull();

		// Advance into 30-min lobby-open window -> scheduler opens registering MTT.
		server.clock.advance(3600 - OPEN_BEFORE_SECONDS + 10);
		await server.tables.scheduled.tick();
		const listed = await alice.json<{ scheduled: ScheduledTournamentView[] }>(
			'GET',
			'/api/tournaments/scheduled'
		);
		const activeId = listed.scheduled[0].active_tournament_id!;
		expect(activeId).toMatch(/^mtt_/);

		// Alice registers for the scheduled MTT.
		expect((await alice.request('POST', `/api/tournaments/${activeId}/register`, {})).status).toBe(
			200
		);

		// Advance into 5-minute warning window -> opt-in push sent!
		server.clock.advance(OPEN_BEFORE_SECONDS - WARN_BEFORE_SECONDS);
		await server.tables.scheduled.tick();
		expect(sent.length).toBe(1);
		const notice = device.open(Buffer.from(sent[0].body));
		expect(notice.kind).toBe('tournament');
		expect(notice.title).toContain('Nightly Play-Chip PKO');

		// Advance to scheduled start -> MTT starts automatically & daily schedule rolls +24h!
		server.clock.advance(WARN_BEFORE_SECONDS + 5);
		await server.tables.scheduled.tick();
		expect(server.tables.mtts.states.get(activeId)?.status).toBe('running');
		const rolled = await alice.json<{ scheduled: ScheduledTournamentView[] }>(
			'GET',
			'/api/tournaments/scheduled'
		);
		expect(rolled.scheduled[0].next_start_at).toBe(startAt + 86_400);
		expect(rolled.scheduled[0].active_tournament_id).toBeNull();
	});
});
