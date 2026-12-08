// The searching heads-up bot (P5.8), played by the Rust core through the
// addon: one implementation, the one `blueprint evaluate`, `blueprint lbr`
// and `search-match` measure (`crates/rivermind-core/src/search.rs`,
// `serve.rs`). It plays the bundle's blueprint until the river (or the turn,
// with `turn`) and re-solves every decision there.
//
// Each decision sends the seat's view and the table's bot generator to the
// addon, which decides on a thread of its own, so a search of a second or
// more never holds up the event loop, and hands the generator back where the
// bot left it: the bot draws exactly as a TypeScript bot given the same
// generator would. `pnpm bots:parity` replays `bots-reference search`'s hands
// through it (`replaySearchLine`). `act` returns a promise, which the table
// runner waits for under the turn's deadline (`runner.ts`).
//
// A bot keeps the hand's memory (its blueprint's mapping, the turn solve it
// carries into the river), so each table plays its own (`forTable`), and
// decides one request at a time.

import { Action, type ActionKind } from '../engine/state.ts';
import type { SeatView } from '../engine/view.ts';
import type { PythonRandom, Stats } from './rng.ts';
import {
	nativeMultiwaySearch,
	nativeSearch,
	type MultiwaySearchHandle,
	type NativeMultiwaySearch,
	type NativeSearch,
	type SearchHandle
} from './native.ts';
import { serializeSessionSnapshot, type ReadonlyTableSession } from './session-tracker.ts';

/** How a decision is searched, as `serve.rs` reads it; what is left out is the Rust default. */
export interface SearchSettings {
	readonly iterations?: number;
	/** A searched decision not done in time plays the blueprint, counted as `timed_out`. */
	readonly timeLimitMs?: number;
	readonly safety?: 'none' | 'resolve' | 'maxmargin';
	readonly turn?: boolean;
	readonly turnIterations?: number;
	readonly riversPerIteration?: number;
	readonly carry?: 'both' | 'own' | 'blueprint';
	readonly turnThreads?: number;
	readonly turnSizes?: string;
	readonly flop?: boolean;
	readonly flopIterations?: number;
	readonly runoutsPerIteration?: number;
	readonly flopRunoutPool?: number;
	readonly flopSizes?: string;
	/** Optional river PBS value network file path and expected SHA-256 digest (P9.6, P17.3). */
	readonly valueNet?: string;
	readonly valueNetSha256?: string;
	/** Optional flop PBS value network file path and expected SHA-256 digest (P9.6, P17.3). */
	readonly flopValueNet?: string;
	readonly flopValueNetSha256?: string;
}

interface Answer {
	readonly action: { readonly kind: ActionKind; readonly amount: number | null };
	readonly rng: number[];
	readonly probabilities: number[] | null;
	readonly stats: Stats;
	readonly seconds: number;
	readonly searched: boolean;
}

export class SearchPolicy {
	readonly name: string;
	readonly bundlePath: string;
	readonly settings: SearchSettings;
	/** The blueprint's counts, with `searched`, `turn_searched`, `timed_out` and `fallback` beside them. */
	stats: Stats = {};
	/** The probabilities the last decision drew from. */
	lastProbabilities: number[] | null = null;
	/** Whether the last decision was one the bot searches, and how long it took. */
	lastSearched = false;
	lastSeconds = 0;
	private readonly addon: NativeSearch;
	private readonly bot: SearchHandle;
	/** Strictly in-memory per-table session observer for P9.15 safe adaptation (never persisted). */
	private readonly session: ReadonlyTableSession | null;

	/** Throws unless RIVERMIND_NATIVE names the addon, or `addon` is given. */
	constructor(
		bundlePath: string,
		settings: SearchSettings = {},
		options: {
			name?: string;
			addon?: NativeSearch;
			session?: ReadonlyTableSession | null;
		} = {}
	) {
		const addon = options.addon ?? nativeSearch();
		if (addon === null)
			throw new Error('the searching bot needs the Rust addon (RIVERMIND_NATIVE)');
		this.addon = addon;
		this.name = options.name ?? 'search';
		this.bundlePath = bundlePath;
		this.settings = settings;
		this.session = options.session ?? null;
		this.bot = addon.searchOpen(bundlePath, JSON.stringify(settings));
	}

	/** The settings as the Rust core records them in a report. */
	describe(): Record<string, unknown> {
		return JSON.parse(this.addon.searchDescribe(this.bot));
	}

	newHand(): void {
		this.addon.searchNewHand(this.bot);
	}

	/** A bot with its own memory of hands and strictly in-memory table session reads, for one table. */
	forTable(session?: ReadonlyTableSession): SearchPolicy {
		return new SearchPolicy(this.bundlePath, this.settings, {
			name: this.name,
			addon: this.addon,
			session: session ?? null
		});
	}

	/**
	 * Choose a legal action for `view.seat`, drawing from `rng`. The generator
	 * is left where the bot's draws left it once the promise settles; until
	 * then nothing else may draw from it.
	 */
	async act(view: SeatView, rng: PythonRandom): Promise<Action> {
		const before = rng.getState();
		const session = this.session ? serializeSessionSnapshot(this.session, view) : undefined;
		const request = JSON.stringify(
			session === undefined ? { view, rng: before } : { view, rng: before, session }
		);
		const answer = JSON.parse(await this.addon.searchAct(this.bot, request)) as Answer;
		// A runner that stopped waiting (the turn ran out) may have let another
		// bot draw since: its draws stand, and this late answer's do not.
		const after = rng.getState();
		if (after.every((word, i) => word === before[i])) rng.setState(answer.rng);
		this.stats = answer.stats;
		this.lastProbabilities = answer.probabilities;
		this.lastSearched = answer.searched;
		this.lastSeconds = answer.seconds;
		return Action.of(answer.action.kind, answer.action.amount);
	}
}

/** Multiway real-time depth-limited search settings (P9.14, `serve.rs`). */
export interface MultiwaySearchSettings {
	readonly huRiverIterations?: number;
	readonly huTurnIterations?: number;
	readonly huTurnRivers?: number;
	readonly multiwayIterations?: number;
	readonly preflopShoveIterations?: number;
	readonly turn?: boolean;
	readonly flop?: boolean;
	readonly preflopUnequal?: boolean;
	readonly floor?: number;
	readonly unequalStackThreshold?: number;
	readonly timeLimitMs?: number;
}

export interface MultiwaySearchBundles {
	readonly bundle?: string;
	readonly nine?: string;
	readonly settings?: MultiwaySearchSettings;
}

/**
 * Multiway real-time depth-limited searching bot (P9.14, P9.15), played by the
 * Rust core through `rivermind-node` with optional strictly in-memory per-table
 * safe session adaptation.
 */
export class MultiwaySearchPolicy {
	readonly name: string;
	readonly config: MultiwaySearchBundles;
	stats: Stats = {};
	lastProbabilities: number[] | null = null;
	lastSearched = false;
	lastSeconds = 0;
	private readonly addon: NativeMultiwaySearch;
	private readonly bot: MultiwaySearchHandle;
	private readonly session: ReadonlyTableSession | null;

	constructor(
		config: MultiwaySearchBundles,
		options: {
			name?: string;
			addon?: NativeMultiwaySearch;
			session?: ReadonlyTableSession | null;
		} = {}
	) {
		const addon = options.addon ?? nativeMultiwaySearch();
		if (addon === null)
			throw new Error('the multiway searching bot needs the Rust addon (RIVERMIND_NATIVE)');
		this.addon = addon;
		this.name = options.name ?? 'multiway-search';
		this.config = config;
		this.session = options.session ?? null;
		this.bot = addon.multiwaySearchOpen(JSON.stringify(config));
	}

	describe(): Record<string, unknown> {
		return JSON.parse(this.addon.multiwaySearchDescribe(this.bot));
	}

	newHand(): void {
		this.addon.multiwaySearchNewHand(this.bot);
	}

	forTable(session?: ReadonlyTableSession): MultiwaySearchPolicy {
		return new MultiwaySearchPolicy(this.config, {
			name: this.name,
			addon: this.addon,
			session: session ?? null
		});
	}

	async act(view: SeatView, rng: PythonRandom): Promise<Action> {
		const before = rng.getState();
		const session = this.session ? serializeSessionSnapshot(this.session, view) : undefined;
		const request = JSON.stringify(
			session === undefined ? { view, rng: before } : { view, rng: before, session }
		);
		const answer = JSON.parse(await this.addon.multiwaySearchAct(this.bot, request)) as Answer;
		const after = rng.getState();
		if (after.every((word, i) => word === before[i])) rng.setState(answer.rng);
		this.stats = answer.stats;
		this.lastProbabilities = answer.probabilities;
		this.lastSearched = answer.searched;
		this.lastSeconds = answer.seconds;
		return Action.of(answer.action.kind, answer.action.amount);
	}
}
