// The champions the site may serve (P5.7a): each format's promoted model from
// the registry (docs/models.md), as `rivermind-poker blueprint promote` writes
// it into src/lib/champions.json.
//
// `loadChampion` reads a champion's serving bundle and refuses it unless it is
// the registered one: `loadBundle` checks every file against the bundle's own
// manifest, and this checks that manifest against the registry, file by file,
// together with the card table set and the checkpoint the bundle names. A
// server therefore never plays a strategy other than the one whose evaluation
// its label links to (D-7).
//
// A table gets its own policies (`forTable`): a policy remembers how it mapped
// each hand's actions, and one memory shared by every table could forget a
// slow table's hand while busier tables deal.
//
// RiverMind Hard and Medium each play every format the server has a champion
// for (P5.7): a hand with two players dealt in is the heads-up champion's,
// whatever the table's size, and a hand of three to six is the six-seat
// champion's. Heads-up is not the six-seat game with four seats folded (the
// button posts the small blind and acts last after the flop), so the six-seat
// policy refuses it; three to five dealt in are the six-seat game with its
// first seats to act folded, which is exact, since folding in turn puts no
// chips in (docs/bots.md). A hand of seven to nine is the nine-seat model's
// (P5.6, option 1): the six-seat champion's bundle with an early-seat table
// for the first k - 6 players to act (nine.ts), which builds on that champion
// and is served only beside it.

import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Action } from '../engine/state.ts';
import type { SeatView } from '../engine/view.ts';
import builtIn from '../../champions.json' with { type: 'json' };
import { BlueprintPolicy } from './blueprint.ts';
import { BundleError, loadBundle, type Bundle } from './bundle.ts';
import { LIFELIKE, LifelikePolicy, RECOMMENDED_TAU, type LifelikeBundles } from './lifelike.ts';
import { medium, MEDIUM, MEDIUM_SHARE, type CoherentMediumPolicy } from './levels.ts';
import { MultiwayBlueprintPolicy } from './multiway.ts';
import { loadNineBundle, NineSeatPolicy, SEATS as NINE_SEATS, type NineBundle } from './nine.ts';
import type { Stats } from './blueprint.ts';
import { PythonRandom } from './mt.ts';
import type { NativeSearch } from './native.ts';
import type { BotRandom, Policy } from './policies.ts';
import { SearchPolicy, type SearchSettings } from './search.ts';
import type { ReadonlyTableSession } from './session-tracker.ts';

/** The bot kind that plays a format's champion. */
export const HARD = 'hard';
export { LIFELIKE, LifelikePolicy, MEDIUM, RECOMMENDED_TAU, type LifelikeBundles };
export const REGISTRY_KIND = 'rivermind-site-champions';

export interface ChampionResult {
	/** A bot kind, or `champion` for an earlier model, named by `name`. */
	opponent: string;
	name: string | null;
	stack_bb: number;
	hands: number;
	bb_per_100: number;
	ci95: [number, number];
	/** Whether the promotion gate rests on this matchup. */
	gate: boolean;
}

export interface ChampionEvaluation {
	candidate: 'bundle' | 'checkpoint' | 'medium';
	/** The report under docs/, without its extension. */
	report: string;
	deals: number;
	seed: number;
	blinds: [number, number];
	evaluated_at: string | null;
	results: ChampionResult[];
}

export interface Champion {
	format: string;
	seats: number;
	name: string;
	abstraction: string;
	iterations: number;
	promoted: string;
	replaced: string | null;
	checkpoint: { manifest_sha256: string; files: Record<string, string> };
	bundle: { levels: number; table_set: string; files: Record<string, string> };
	evaluations: ChampionEvaluation[];
	/** For a nine-seat model, the six-seat champion whose bundle it plays on. */
	builds_on?: string;
	/**
	 * Set when the owner promoted it although the gate found it even with the
	 * champion it replaced (`blueprint override`, D-30): the settled decision and its reason.
	 */
	override?: { by: string; note: string; lbr_waived: boolean };
	/**
	 * Set when the owner pinned this earlier champion as the one the site serves
	 * while a newer champion waits (`blueprint serve`, D-38): the decision, its
	 * reason and the newer champion's name.
	 */
	pinned?: { by: string; note: string; champion: string; champion_abstraction: string };
	/** The champion's difficulty levels with a recorded evaluation (`blueprint level`, P5.7). */
	levels?: { medium?: ChampionLevel; search?: ChampionSearch };
}

/** A difficulty level made from a champion, and its own published evaluation. */
export interface ChampionLevel {
	/** The share of hands played as the champion; the rest are RiverMind Easy's. */
	share: number;
	recorded: string;
	evaluation: ChampionEvaluation;
}

/**
 * Real-time search on a heads-up champion's served bundle (P5.8), recorded by
 * `blueprint level` only once it passed the raised gate: it beat RiverMind
 * Easy, the calling station and the blueprint alone, and its LBR was no worse
 * than the champion's. RiverMind Hard plays it in heads-up hands, with the
 * recorded settings.
 */
export interface ChampionSearch {
	/** River, turn+river or flop+turn+river search, unsafe or with a safety gadget (`registry::SEARCH_LEVELS`). */
	level:
		| 'search'
		| 'search-resolve'
		| 'search-maxmargin'
		| 'turn-search'
		| 'turn-search-resolve'
		| 'turn-search-maxmargin'
		| 'flop-search'
		| 'flop-search-resolve'
		| 'flop-search-maxmargin';
	/** The settings as the Rust core records them in a report (`describe_settings`). */
	settings: RecordedSearchSettings;
	recorded: string;
	/** Its evaluation: `blueprint` is the same bundle without search. */
	evaluation: ChampionEvaluation;
	lbr: {
		report: string;
		lbr_bb_per_100: number;
		ci95: [number, number];
		blueprint_lbr_bb_per_100: number;
		blueprint_ci95: [number, number];
	};
	/**
	 * Set when the owner's settled decision put this level to the gate on its
	 * AIVAT intervals instead of the plain ones (`blueprint level --aivat`, D-38),
	 * with those intervals; `evaluation` keeps the plain ones.
	 */
	gate?: {
		interval: 'aivat';
		by: string;
		results: { opponent: string; bb_per_100: number; ci95: [number, number] }[];
	};
}

export interface RecordedSearchSettings {
	iterations: number;
	floor: number;
	river_sizes: string;
	safety?: 'resolve' | 'maxmargin';
	turn?: {
		iterations: number;
		rivers_per_iteration: number;
		turn_sizes: string;
		continuations: number;
		bias: number;
		carry: 'both' | 'own' | 'blueprint';
	};
	flop?: {
		iterations: number;
		runouts_per_iteration: number;
		runout_pool: number;
		flop_sizes: string;
		continuations: number;
		bias: number;
		carry: 'both' | 'own' | 'blueprint';
	};
}

/**
 * The settings the addon opens a bot with to play `recorded`, with a time
 * limit for serving. What the addon cannot be told (the floor, the river's
 * sizes, the turn's continuations) is its default, and `openSearch` checks
 * the opened bot describes itself as `recorded`.
 */
export function searchSettingsOf(
	recorded: RecordedSearchSettings,
	timeLimitMs: number | null
): SearchSettings {
	const turn = recorded.turn;
	const flop = recorded.flop;
	return {
		iterations: recorded.iterations,
		...(timeLimitMs === null ? {} : { timeLimitMs }),
		...(recorded.safety ? { safety: recorded.safety } : {}),
		turn: turn !== undefined,
		...(turn === undefined
			? {}
			: {
					turnIterations: turn.iterations,
					riversPerIteration: turn.rivers_per_iteration,
					carry: turn.carry,
					turnSizes: turn.turn_sizes
				}),
		...(flop === undefined
			? {}
			: {
					flop: true,
					flopIterations: flop.iterations,
					runoutsPerIteration: flop.runouts_per_iteration,
					flopRunoutPool: flop.runout_pool,
					carry: flop.carry,
					flopSizes: flop.flop_sizes
				})
	};
}

/** Each searched decision's limit when served: past it the bot plays its blueprint (P5.8's serving budget). */
export const SEARCH_TIME_LIMIT_MS = 2000;

/**
 * A searching bot for `champion`'s recorded search level on the bundle at
 * `path`, refused unless it describes itself with the recorded settings: the
 * site plays what was evaluated (D-7).
 */
export function openSearch(
	path: string,
	search: ChampionSearch,
	options: { timeLimitMs?: number | null; addon?: NativeSearch } = {}
): SearchPolicy {
	const timeLimitMs =
		options.timeLimitMs === undefined ? SEARCH_TIME_LIMIT_MS : options.timeLimitMs;
	const policy = new SearchPolicy(path, searchSettingsOf(search.settings, timeLimitMs), {
		name: HARD,
		...(options.addon ? { addon: options.addon } : {})
	});
	const described = policy.describe();
	delete described.time_limit_ms;
	if (canonical(described) !== canonical(search.settings)) {
		throw new BundleError(
			`the searching bot plays ${canonical(described)}, not the recorded ${canonical(search.settings)}`
		);
	}
	return policy;
}

/** JSON with every object's keys sorted, to compare settings. */
function canonical(value: unknown): string {
	return JSON.stringify(value, (_, v: unknown) =>
		v !== null && typeof v === 'object' && !Array.isArray(v)
			? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : a > b ? 1 : 0)))
			: v
	);
}

export interface ChampionRegistry {
	format: number;
	kind: string;
	champions: Champion[];
}

/** The registry this build was made with. */
export const REGISTRY = builtIn as unknown as ChampionRegistry;

/** A registry extract from a file, for tests that serve a synthetic bundle. */
export function readRegistry(path: string): ChampionRegistry {
	const registry = JSON.parse(readFileSync(path, 'utf8')) as ChampionRegistry;
	if (registry.kind !== REGISTRY_KIND || !Array.isArray(registry.champions)) {
		throw new BundleError(`${path} is not a registry of champions`);
	}
	return registry;
}

/** The champion that plays tables of `seats`, if its format has one. */
export function championFor(registry: ChampionRegistry, seats: number): Champion | null {
	return registry.champions.find((c) => c.seats === seats) ?? null;
}

/** Where a champion's bundle is kept under a models directory, as `blueprint promote` lays it out. */
export function bundlePath(models: string, champion: Champion): string {
	return join(models, champion.name, 'bundle');
}

/** Load the champion's bundle from `models`, refusing anything but the registered files. */
export function loadChampion(models: string, champion: Champion): Bundle {
	const bundle = loadBundle(bundlePath(models, champion), { tableSet: champion.bundle.table_set });
	const found = bundle.manifest.files;
	const wanted = champion.bundle.files;
	const bad = [...new Set([...Object.keys(found), ...Object.keys(wanted)])]
		.filter((name) => found[name]?.sha256 !== wanted[name])
		.sort();
	if (bad.length) {
		throw new BundleError(
			`${bundle.path} is not the bundle registered for ${champion.name}: ${bad.join(', ')} differ`
		);
	}
	const source = bundle.manifest.checkpoint;
	if (
		source.manifest_sha256 !== champion.checkpoint.manifest_sha256 ||
		source.strategy_sha256 !== champion.checkpoint.files['strategy.npy']
	) {
		throw new BundleError(`${bundle.path} was not exported from ${champion.name}'s checkpoint`);
	}
	return bundle;
}

/** A champion and its checked bundle. */
export interface LoadedChampion {
	champion: Champion;
	bundle: Bundle;
}

/** Whether a loaded nine-seat bundle is the legacy `9max-o1` early table (`early.u8`) rather than a native 9-seat graph bundle (`9max-s2`). */
export function isNineEarlyBundle(bundle: NineBundle | Bundle): bundle is NineBundle {
	return 'early' in bundle;
}

/** A nine-seat champion and its checked bundle (either legacy `early.u8` or native 9-seat graph). */
export interface LoadedNine {
	champion: Champion;
	bundle: NineBundle | Bundle;
	/**
	 * The six-seat bundle a legacy early table builds on, when that is not the
	 * six-seat champion's (D-38: `9max-o1-e50-s0` stays on `6max-s1-s0-3600m`
	 * after `6max-s2` became the six-seat champion). Absent, it is the champion's.
	 */
	base?: Bundle;
}

/** Load a nine-seat champion from `models`, refusing anything but the registered early table on `six`, the six-seat model it builds on. */
export function loadNineChampion(
	models: string,
	champion: Champion,
	six: { champion: { name: string }; bundle: Bundle }
): NineBundle {
	if (champion.builds_on !== six.champion.name) {
		throw new BundleError(
			`${champion.name} builds on ${champion.builds_on ?? 'no six-seat champion'}, not ${six.champion.name}`
		);
	}
	const bundle = loadNineBundle(bundlePath(models, champion), six.bundle);
	const found = bundle.manifest.files;
	const wanted = champion.bundle.files;
	const bad = [...new Set([...Object.keys(found), ...Object.keys(wanted)])]
		.filter((name) => found[name]?.sha256 !== wanted[name])
		.sort();
	if (bad.length) {
		throw new BundleError(
			`${bundle.path} is not the bundle registered for ${champion.name}: ${bad.join(', ')} differ`
		);
	}
	const source = bundle.manifest.checkpoint;
	if (
		source.manifest_sha256 !== champion.checkpoint.manifest_sha256 ||
		source.strategy_sha256 !== champion.checkpoint.files['strategy.npy']
	) {
		throw new BundleError(`${bundle.path} was not exported from ${champion.name}'s checkpoint`);
	}
	return bundle;
}

/**
 * The six-seat bundle a legacy nine-seat champion builds on, from `models`,
 * when it is no longer the six-seat champion (D-38). `loadNineChampion`
 * then checks every file of it against the nine-seat bundle's manifest.
 */
export function loadNineBase(models: string, champion: Champion): Bundle {
	if (champion.builds_on === undefined) {
		throw new BundleError(`${champion.name} builds on no six-seat bundle`);
	}
	return loadBundle(join(models, champion.builds_on, 'bundle'));
}

/** The fewest players dealt in that a multiway champion plays; two is heads-up. */
export const MULTIWAY_LEAST = 3;

/**
 * The trained bot at one table: the heads-up champion for a hand of two, the
 * six-seat champion, when there is one, for a hand of three to six, and the
 * nine-seat model (either legacy `early.u8` on `multi` or a native 9-seat
 * graph bundle), when there is one, for a hand of seven to nine (or three to
 * nine when no six-seat champion is loaded beside a native nine-seat bundle).
 */
export class TablePolicy implements Policy {
	readonly name: string;
	readonly heads: BlueprintPolicy;
	readonly multi: MultiwayBlueprintPolicy | null;
	readonly nine: NineSeatPolicy | MultiwayBlueprintPolicy | null;

	constructor(
		name: string,
		heads: Bundle,
		multi: Bundle | null = null,
		nine: NineBundle | Bundle | null = null,
		nineBase: Bundle | null = null
	) {
		this.name = name;
		this.heads = new BlueprintPolicy(heads, { name });
		this.multi = multi === null ? null : new MultiwayBlueprintPolicy(multi, { name });
		if (nine === null) {
			this.nine = null;
		} else if (isNineEarlyBundle(nine)) {
			// A legacy early table plays over the six-seat bundle it builds on.
			const base = nineBase ?? multi;
			this.nine = multi === null || base === null ? null : new NineSeatPolicy(base, nine, { name });
		} else {
			this.nine = new MultiwayBlueprintPolicy(nine, { name });
		}
	}

	/** The players dealt in that this bot has a model for. */
	plays(dealt: number): boolean {
		if (dealt === 2) return true;
		if (this.multi !== null && MULTIWAY_LEAST <= dealt && dealt <= this.multi.seats) return true;
		if (this.nine !== null) {
			const least = this.multi !== null ? this.multi.seats + 1 : MULTIWAY_LEAST;
			const most = this.nine instanceof NineSeatPolicy ? NINE_SEATS : this.nine.seats;
			return least <= dealt && dealt <= most;
		}
		return false;
	}

	/** Every model's decision statistics, added together. */
	get stats(): Stats {
		const out: Stats = { ...this.heads.stats };
		for (const model of [this.multi, this.nine]) {
			for (const [key, count] of Object.entries(model?.stats ?? {})) {
				out[key] = (out[key] ?? 0) + count;
			}
		}
		return out;
	}

	/** The probabilities of the last decision, from whichever model made it. */
	lastProbabilities: number[] | null = null;

	newHand(): void {
		this.heads.newHand();
		this.multi?.newHand();
		this.nine?.newHand();
	}

	act(view: SeatView, rng: BotRandom): Action {
		const dealt = view.seatOrder.length;
		if (!this.plays(dealt)) throw new Error(`${this.name} has no model for ${dealt} players`);
		const model =
			dealt === 2
				? this.heads
				: this.multi !== null && dealt <= this.multi.seats
					? this.multi
					: this.nine!;
		const action = model.act(view, rng);
		this.lastProbabilities = model.lastProbabilities;
		return action;
	}
}

/**
 * RiverMind Hard at one table with real-time search (P5.8): a heads-up hand
 * is the searching bot's, which plays the champion's blueprint until the
 * river (or the turn) and searches from there, and a hand of three or more
 * is the table's blueprints', as without search. Its answer to a heads-up
 * decision is a promise, which the runner waits for under the turn's deadline.
 */
export class SearchingTablePolicy {
	readonly name: string;
	readonly table: TablePolicy;
	readonly search: SearchPolicy;
	/** The probabilities of the last decision, from whichever model made it. */
	lastProbabilities: number[] | null = null;

	constructor(table: TablePolicy, search: SearchPolicy) {
		this.name = table.name;
		this.table = table;
		this.search = search;
	}

	plays(dealt: number): boolean {
		return this.table.plays(dealt);
	}

	/** The blueprints' statistics and the searching bot's (`searched`, `turn_searched`, `timed_out` and its blueprint's), added together. */
	get stats(): Stats {
		const out: Stats = { ...this.table.stats };
		for (const [key, count] of Object.entries(this.search.stats))
			out[key] = (out[key] ?? 0) + count;
		return out;
	}

	newHand(): void {
		this.table.newHand();
		this.search.newHand();
	}

	act(view: SeatView, rng: BotRandom): Action | Promise<Action> {
		if (view.seatOrder.length !== 2) {
			const action = this.table.act(view, rng);
			this.lastProbabilities = this.table.lastProbabilities;
			return action;
		}
		// The addon draws from the generator's whole state, which only Python's generator hands over.
		if (!(rng instanceof PythonRandom))
			throw new Error('the searching bot draws from a PythonRandom');
		return this.search.act(view, rng).then((action) => {
			this.lastProbabilities = this.search.lastProbabilities;
			return action;
		});
	}
}

/** The table sizes a bot made from these champions plays: two, three to the multiway champion's size, and up to nine with the nine-seat model. */
export function seatsFor(multi: LoadedChampion | null, nine: LoadedNine | null = null): number[] {
	const seats = [2];
	const hasNativeNine = nine !== null && !isNineEarlyBundle(nine.bundle);
	if (multi === null && !hasNativeNine) return seats;
	const most =
		nine !== null
			? isNineEarlyBundle(nine.bundle)
				? NINE_SEATS
				: nine.bundle.seats
			: multi!.champion.seats;
	for (let n = MULTIWAY_LEAST; n <= most; n++) seats.push(n);
	return seats;
}

/**
 * A loaded champion as a table's bot, RiverMind Hard: the heads-up champion,
 * and with `multi` the six-seat one for hands of three or more. With
 * `search`, the heads-up champion's recorded search level (`openSearch`),
 * heads-up hands are searched (P5.8) and its answers to them are promises.
 */
export class ChampionPolicy {
	readonly name = HARD;
	readonly champion: Champion;
	readonly bundle: Bundle;
	readonly multi: LoadedChampion | null;
	readonly nine: LoadedNine | null;
	readonly search: SearchPolicy | null;
	private readonly shared: TablePolicy | SearchingTablePolicy;

	constructor(
		champion: Champion,
		bundle: Bundle,
		multi: LoadedChampion | null = null,
		nine: LoadedNine | null = null,
		search: SearchPolicy | null = null
	) {
		this.champion = champion;
		this.bundle = bundle;
		this.multi = multi;
		this.nine =
			nine === null ? null : isNineEarlyBundle(nine.bundle) && multi === null ? null : nine;
		this.search = search;
		this.shared = this.forTable();
	}

	/** The table sizes it plays. */
	get seats(): number[] {
		return seatsFor(this.multi, this.nine);
	}

	act(view: SeatView, rng: BotRandom): Action | Promise<Action> {
		return this.shared.act(view, rng);
	}

	/** Policies with their own memory of hands and strictly in-memory table session reads, for one table. */
	forTable(session?: ReadonlyTableSession): TablePolicy | SearchingTablePolicy {
		const table = new TablePolicy(
			HARD,
			this.bundle,
			this.multi?.bundle ?? null,
			this.nine?.bundle ?? null,
			this.nine?.base ?? null
		);
		return this.search === null
			? table
			: new SearchingTablePolicy(table, this.search.forTable(session));
	}
}

/** Champions with a published P10.2 Coherent Medium evaluation (`docs/evaluations/easy-medium-v2.md`). */
export const COHERENT_MEDIUM_EVALUATED: ReadonlySet<string> = new Set([
	'hu-m1-s0-1024m',
	'hu-m2-s0-1500m',
	'hu-m2-s0-3500m',
	'6max-s1-s0-3600m',
	'6max-s2-s0-6000m',
	'9max-o1-e50-s0',
	'9max-s2-s0-12000m'
]);

/**
 * RiverMind Medium for a loaded champion (P5.7, rebuilt coherent at P10.2):
 * plays a single coherent intermediate strategy built over the champion's
 * blueprint (`CoherentMediumPolicy` in `levels.ts`). It is offered only for a
 * champion whose Medium has a published evaluation, so its label always links
 * to a measurement of what it plays (D-7).
 */
export class MediumPolicy implements Policy {
	readonly name = MEDIUM;
	readonly champion: Champion;
	readonly bundle: Bundle;
	readonly multi: LoadedChampion | null;
	readonly nine: LoadedNine | null;
	private readonly shared: CoherentMediumPolicy;

	constructor(
		champion: Champion,
		bundle: Bundle,
		multi: LoadedChampion | null = null,
		nine: LoadedNine | null = null
	) {
		this.champion = champion;
		this.bundle = bundle;
		this.multi = multi;
		this.nine =
			nine === null ? null : isNineEarlyBundle(nine.bundle) && multi === null ? null : nine;
		this.shared = this.forTable();
	}

	/** Whether the registry or P10.2 evaluation records a Medium for `champion` that this server plays. */
	static recorded(champion: Champion): boolean {
		return (
			COHERENT_MEDIUM_EVALUATED.has(champion.name) ||
			champion.levels?.medium?.share === MEDIUM_SHARE
		);
	}

	/** The table sizes it plays. */
	get seats(): number[] {
		return seatsFor(this.multi, this.nine);
	}

	act(view: SeatView, rng: BotRandom): Action {
		return this.shared.act(view, rng);
	}

	/** A Medium with its own memory of hands, the champions' included, for one table. */
	forTable(): CoherentMediumPolicy {
		return medium(
			new TablePolicy(
				HARD,
				this.bundle,
				this.multi?.bundle ?? null,
				this.nine?.bundle ?? null,
				this.nine?.base ?? null
			)
		);
	}
}
