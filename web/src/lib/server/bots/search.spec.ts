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
import { nativeSearch } from './native.ts';
import { SearchPolicy } from './search.ts';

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
});
