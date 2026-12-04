// The searching heads-up bot through the Rust addon (P5.8, `search.ts`).
// `pnpm bots:parity` holds its decisions to the Rust core's hand for hand;
// these check what only Node can: that it plays whole hands at a table's
// pace, keeps the event loop turning while it searches, hands the table's
// generator back where it drew to, and turns a bad request into a rejection.
// CI's web job sets RIVERMIND_NATIVE (`pnpm native`); without it only the
// generator's state is checked. The bundle is `bots-reference synthetic`'s
// (the real trees, random strategies and card tables), built with cargo as
// `pnpm bots:parity` builds it, or the binary RIVERMIND_BOTS_REFERENCE names.

import { spawnSync } from 'node:child_process';
import { mkdtempSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join, resolve } from 'node:path';
import { afterAll, beforeAll, describe, expect, it } from 'vitest';
import { Action, apply, handConfig, isOver, RIVER, startHand } from '../engine/state.ts';
import { seatView } from '../engine/view.ts';
import { BlueprintPolicy } from './blueprint.ts';
import { loadBundle } from './bundle.ts';
import { PythonRandom } from './mt.ts';
import { nativeMultiwaySearch, nativeSearch } from './native.ts';
import { MultiwaySearchPolicy, SearchPolicy } from './search.ts';
import { TableSessionTracker } from './session-tracker.ts';
import { deal, play } from '../engine/testing.ts';
import { ManualClock } from '../table/clock.ts';
import { TableRunner, runnerOptions } from '../table/runner.ts';
import { tableToDict } from '../table/snapshot.ts';
import { Table, tableConfig } from '../table/table.ts';

describe('the generator state the searching bot draws from', () => {
	it('hands a generator on where it was', () => {
		const a = new PythonRandom(11n);
		for (let i = 0; i < 700; i++) a.random();
		const b = new PythonRandom(0n);
		b.setState(a.getState());
		for (let i = 0; i < 1000; i++) expect(b.uint32()).toBe(a.uint32());
		expect(new PythonRandom(3n).getState()).toHaveLength(625);
		expect(() => b.setState([1, 2, 3])).toThrow(RangeError);
		expect(() => b.setState([...a.getState().slice(0, 624), 700])).toThrow(RangeError);
		expect(() => b.setState([-1, ...a.getState().slice(1)])).toThrow(RangeError);
	});
});

describe.runIf(process.env.RIVERMIND_NATIVE)('the searching bot in the Rust addon', () => {
	let dir: string;
	let made: { path: string };

	beforeAll(() => {
		dir = mkdtempSync(join(tmpdir(), 'rivermind-search-'));
		made = { path: join(dir, 'bundle') };
		let binary = process.env.RIVERMIND_BOTS_REFERENCE;
		if (!binary) {
			const crates = resolve(import.meta.dirname, '..', '..', '..', '..', '..', 'crates');
			const build = spawnSync(
				'cargo',
				['build', '--locked', '--release', '--quiet', '--bin', 'bots-reference'],
				{ cwd: crates, stdio: ['ignore', 'inherit', 'inherit'] }
			);
			if (build.error || build.status !== 0)
				throw new Error(`cargo could not build bots-reference`);
			binary = join(crates, 'target', 'release', 'bots-reference');
		}
		const wrote = spawnSync(binary, ['synthetic', made.path, '--seed', '0'], { stdio: 'inherit' });
		if (wrote.status !== 0) throw new Error('bots-reference could not write a synthetic bundle');
	}, 600_000);
	afterAll(() => rmSync(dir, { recursive: true, force: true }));

	/** A hand checked and called down to the river's first decision. */
	function river() {
		const deck = Array.from({ length: 52 }, (_, i) => i);
		let state = startHand(handConfig(50, 100), [10_000, 10_000], 0, { deck });
		state = apply(state, Action.call());
		while (state.street !== RIVER) state = apply(state, Action.check());
		return seatView(state, state.toAct as number);
	}

	it('plays whole hands against the blueprint, searching the river', async () => {
		const search = new SearchPolicy(made.path, { iterations: 50 });
		const blueprint = new BlueprintPolicy(loadBundle(made.path));
		expect(search.describe()).toMatchObject({ iterations: 50, river_sizes: 'search-river' });
		const rng = new PythonRandom(7n);
		const deals = new PythonRandom(8n);
		for (let hand = 0; hand < 30; hand++) {
			const deck = Array.from({ length: 52 }, (_, i) => i);
			for (let i = deck.length - 1; i > 0; i--) {
				const j = deals.below(i + 1);
				[deck[i], deck[j]] = [deck[j], deck[i]];
			}
			let state = startHand(handConfig(50, 100), [10_000, 8_000], hand % 2, { deck });
			search.newHand();
			blueprint.newHand();
			while (!isOver(state)) {
				const seat = state.toAct as number;
				const view = seatView(state, seat);
				const action = seat === 0 ? await search.act(view, rng) : blueprint.act(view, rng);
				state = apply(state, action);
			}
		}
		expect(search.stats.searched).toBeGreaterThan(0);
		expect(search.stats.decisions).toBeGreaterThan(0);
	}, 60_000);

	it('keeps the event loop turning while it searches', async () => {
		const search = new SearchPolicy(made.path, { iterations: 600 });
		let ticks = 0;
		const timer = setInterval(() => ticks++, 5);
		try {
			const started = performance.now();
			await search.act(river(), new PythonRandom(1n));
			const took = performance.now() - started;
			expect(search.lastSearched).toBe(true);
			// A blocked loop would run no timer until the search was done.
			if (took > 100) expect(ticks).toBeGreaterThan(2);
		} finally {
			clearInterval(timer);
		}
	}, 60_000);

	it('draws from the table generator as the bot itself would, and leaves it there', async () => {
		const view = river();
		const a = new SearchPolicy(made.path, { iterations: 30 });
		const b = a.forTable();
		const one = new PythonRandom(5n);
		const two = new PythonRandom(5n);
		const first = await a.act(view, one);
		expect(await b.act(view, two)).toEqual(first);
		expect(one.getState()).toEqual(two.getState());
		expect(one.getState()).not.toEqual(new PythonRandom(5n).getState());
		expect(a.lastProbabilities).toEqual(b.lastProbabilities);
		// An answer that comes after something else drew leaves the generator alone.
		const three = new PythonRandom(5n);
		const late = a.forTable().act(view, three);
		three.random();
		const moved = three.getState();
		await late;
		expect(three.getState()).toEqual(moved);
	});

	it('rejects a request it cannot decide, leaving the generator alone', async () => {
		const search = new SearchPolicy(made.path);
		const view = river();
		const rng = new PythonRandom(2n);
		const before = rng.getState();
		const other = { ...view, seat: 1 - view.seat, legal: null };
		await expect(search.act(other, rng)).rejects.toThrow(/not the one to act|no legal/);
		expect(rng.getState()).toEqual(before);
		// The bot still decides afterwards.
		await expect(search.act(view, rng)).resolves.toHaveProperty('kind');
		expect(() => new SearchPolicy(made.path, { carry: 'nobody' as 'own' })).toThrow(/carry/);
		expect(() => new SearchPolicy(join(dir, 'missing'))).toThrow();
		expect(nativeSearch({})).toBeNull();
	});

	it('isolates P9.15 session adaptation strictly per table and resets cleanly on seat change', async () => {
		const shared = new SearchPolicy(made.path, { iterations: 30 });
		const sessionA = TableSessionTracker.forTable(2);
		const sessionB = TableSessionTracker.forTable(2);
		const botA = shared.forTable(sessionA);
		const botB = shared.forTable(sessionB);
		const staticBot = shared.forTable();

		// Build a 200 bb preflop shove view where seat 1 (BB) holds 8s 8d facing seat 0's open-shove.
		const shoveState = apply(
			deal([20_000, 20_000], 0, { 0: '7c 2d', 1: '8s 8d' }),
			Action.raiseTo(20_000)
		);
		const shoveView = seatView(shoveState, 1);

		// Fresh table (0 observed hands): adaptive bots match static Hard bit-for-bit!
		const r0 = new PythonRandom(9n);
		const r1 = new PythonRandom(9n);
		const r2 = new PythonRandom(9n);
		const staticAct = await staticBot.act(shoveView, r0);
		expect(await botA.act(shoveView, r1)).toEqual(staticAct);
		expect(await botB.act(shoveView, r2)).toEqual(staticAct);
		expect(botA.lastProbabilities).toEqual(staticBot.lastProbabilities);
		expect(botB.lastProbabilities).toEqual(staticBot.lastProbabilities);

		// Table A observes 4 consecutive open-shoves by seat 0 ('maniac'); Table B observes nothing.
		for (let h = 1; h <= 4; h++) {
			const finished = play(deal([10_000, 10_000], 0), 'S0:a S1:f');
			sessionA.observeHand({
				handNo: h,
				state: finished,
				seats: [{ playerId: 'maniac' }, { playerId: 'bot:hard:1' }]
			});
		}

		// Table A adapts (records `adapted` stat and widens call prob), while Table B stays identical to static!
		await botA.act(shoveView, new PythonRandom(11n));
		await botB.act(shoveView, new PythonRandom(11n));
		await staticBot.act(shoveView, new PythonRandom(11n));
		expect(botA.stats.adapted).toBeGreaterThan(0);
		expect(botB.stats.adapted ?? 0).toBe(0);
		expect(botB.lastProbabilities).toEqual(staticBot.lastProbabilities);

		// Seat 0 leaves Table A and a new occupant sits down -> seat 0 resets immediately to static baseline!
		sessionA.syncSeats([{ playerId: 'newcomer' }, { playerId: 'bot:hard:1' }]);
		const resetA = new PythonRandom(11n);
		const resetStatic = new PythonRandom(11n);
		expect(await botA.act(shoveView, resetA)).toEqual(await staticBot.act(shoveView, resetStatic));
		expect(botA.lastProbabilities).toEqual(staticBot.lastProbabilities);
	});

	it('wires P9.14 multiwaySearch* bindings through rivermind-node with P9.15 session isolation', async () => {
		expect(nativeMultiwaySearch({})).toBeNull();
		const sixPath = join(dir, 'six-bundle');
		let binary = process.env.RIVERMIND_BOTS_REFERENCE;
		if (!binary) {
			const crates = resolve(import.meta.dirname, '..', '..', '..', '..', '..', 'crates');
			binary = join(crates, 'target', 'release', 'bots-reference');
		}
		const wroteSix = spawnSync(
			binary,
			['synthetic', sixPath, '--seed', '0', '--abstraction', '6max-s1', '--depths', '50'],
			{ stdio: 'inherit' }
		);
		if (wroteSix.status !== 0)
			throw new Error('bots-reference could not write synthetic 6max bundle');

		const shared = new MultiwaySearchPolicy({
			bundle: sixPath,
			settings: { huRiverIterations: 16, multiwayIterations: 60, preflopShoveIterations: 60 }
		});
		expect(shared.describe()).toMatchObject({ max_seats: 6, abstraction: '6max-s1' });

		const sessionA = TableSessionTracker.forTable(6);
		const sessionB = TableSessionTracker.forTable(6);
		const botA = shared.forTable(sessionA);
		const botB = shared.forTable(sessionB);
		const staticBot = shared.forTable();

		const stacks6 = [10_000, 10_000, 10_000, 10_000, 10_000, 10_000];
		const state6 = deal(stacks6, 0);
		const firstSeat = state6.toAct as number;
		const view6 = seatView(state6, firstSeat);

		// Fresh tables match static multiway search draw-for-draw.
		const rngA = new PythonRandom(21n);
		const rngB = new PythonRandom(21n);
		const rngS = new PythonRandom(21n);
		const actS = await staticBot.act(view6, rngS);
		expect(await botA.act(view6, rngA)).toEqual(actS);
		expect(await botB.act(view6, rngB)).toEqual(actS);
		expect(rngA.getState()).toEqual(rngS.getState());

		// Also verify multiway preflop unequal-stack search executes cleanly and returns legal action.
		const shortShove = apply(
			deal([15_000, 15_000, 15_000, 3_500, 15_000, 15_000], 0),
			Action.raiseTo(3_500)
		);
		const nextView = seatView(shortShove, shortShove.toAct as number);
		const mwAct = await botA.act(nextView, new PythonRandom(22n));
		expect(mwAct).toHaveProperty('kind');
		expect(botA.lastSearched).toBe(true);
		expect(() => new MultiwaySearchPolicy({ bundle: join(dir, 'missing') })).toThrow();
	}, 60_000);

	it('never persists session tracker state into table snapshots or lobby state (Q-6, D-12)', async () => {
		const table = new Table(tableConfig({ seatCount: 2, smallBlind: 50, bigBlind: 100 }));
		const runner = new TableRunner(
			't-ephemeral',
			table,
			{},
			runnerOptions({ clock: new ManualClock(), handPause: 0, botDelay: 0 })
		);
		const finished = play(deal([10_000, 10_000], 0), 'S0:a S1:f');
		runner.session.observeHand({
			handNo: 1,
			state: finished,
			seats: [{ playerId: 'guest-a' }, { playerId: 'bot:hard:1' }]
		});
		expect(runner.session.handsObserved).toBe(1);
		expect(runner.session.seatRead(0).consecutiveOpenShoves).toBe(1);

		// Neither tableToDict(table) nor TableRunner.lobbyState() contains any session tracking data.
		const snapText = JSON.stringify(tableToDict(table));
		const lobbyText = JSON.stringify(runner.lobbyState());
		for (const forbidden of ['hmmShove', 'openShove', 'consecutiveOpenShoves', 'session']) {
			expect(snapText).not.toContain(forbidden);
			expect(lobbyText).not.toContain(forbidden);
		}
		await runner.stop();
		expect(runner.session.handsObserved).toBe(0);
	});
});
