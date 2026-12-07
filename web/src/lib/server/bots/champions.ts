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
import { Action, type ActionKind } from '../engine/state.ts';
import type { SeatView } from '../engine/view.ts';
import type { BotThinkContext } from '../table/pace.ts';
import type { BotPolicy } from '../table/runner.ts';
import builtIn from '../../champions.json' with { type: 'json' };
import { abstractionNamed } from './abstraction.ts';
import { BlueprintPolicy } from './blueprint.ts';
import { BundleError, KIND as BUNDLE_KIND, loadBundle, type Bundle } from './bundle.ts';
import {
	LIFELIKE,
	LifelikePolicy,
	RECOMMENDED_TAU,
	serializeSessionSnapshot,
	TableLifelikePolicy,
	type LifelikeBundles
} from './lifelike.ts';
import { CoherentMediumPolicy, MEDIUM, MEDIUM_SHARE } from './levels.ts';
import { MultiwayBlueprintPolicy } from './multiway.ts';
import {
	BUNDLE_KIND as NINE_BUNDLE_KIND,
	loadNineBundle,
	NineSeatPolicy,
	SEATS as NINE_SEATS,
	type NineBundle
} from './nine.ts';
import type { Stats } from './blueprint.ts';
import { PythonRandom } from './mt.ts';
import {
	nativeBot,
	nativeCoach,
	nativeMultiwaySearch,
	type BotHandle,
	type CoachHandle,
	type IcmDecisionMeta,
	type NativeBot,
	type NativeCoach,
	type NativeCoachConfig,
	type NativeLifelike,
	type NativeMultiwaySearch,
	type NativeSearch,
	type TournamentContext
} from './native.ts';
import type { TablePersonaRoster } from './personas.ts';
import {
	CallingStationPolicy,
	HeuristicPolicy,
	RandomPolicy,
	type BotRandom,
	type Policy
} from './policies.ts';
import {
	MultiwaySearchPolicy,
	SearchPolicy,
	type MultiwaySearchSettings,
	type SearchSettings
} from './search.ts';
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
	candidate: 'bundle' | 'checkpoint' | 'medium' | 'search' | 'multiway-search';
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
	/** The champion's difficulty levels with a recorded evaluation (`blueprint level`, P5.7, P9.14). */
	levels?: { medium?: ChampionLevel; search?: ChampionSearch | ChampionMultiwaySearch };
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

export interface RecordedMultiwaySearchSettings {
	hu_river_iterations: number;
	hu_turn_iterations: number;
	hu_turn_rivers: number;
	multiway_iterations: number;
	preflop_shove_iterations: number;
	turn: boolean;
	flop: boolean;
	preflop_unequal: boolean;
	floor: number;
	unequal_stack_threshold: number;
	continuation_biases: number;
	bias_scale: number;
}

/**
 * Multiway real-time depth-limited search on a 9-max champion's served bundle (P9.14),
 * recorded by `blueprint level` once it passed the raised multiway gate.
 */
export interface ChampionMultiwaySearch {
	level: 'multiway-search';
	settings: RecordedMultiwaySearchSettings;
	recorded: string;
	evaluation: ChampionEvaluation;
	lbr: {
		report: string;
		lbr_bb_per_100: number;
		ci95: [number, number];
		blueprint_lbr_bb_per_100: number;
		blueprint_ci95: [number, number];
	};
	gate?: {
		interval: 'aivat';
		by: string;
		results: { opponent: string; bb_per_100: number; ci95: [number, number] }[];
	};
}

/** Type guard distinguishing a multiway search level (`P9.14`) from a heads-up search level (`P5.8`). */
export function isMultiwaySearchLevel(
	level: ChampionSearch | ChampionMultiwaySearch | undefined
): level is ChampionMultiwaySearch {
	return level?.level === 'multiway-search';
}

/**
 * The settings the addon opens a multiway searching bot with to play `recorded`,
 * adding a hard serving wall-clock budget (`timeLimitMs`).
 */
export function multiwaySearchSettingsOf(
	recorded: RecordedMultiwaySearchSettings,
	timeLimitMs: number | null
): MultiwaySearchSettings {
	return {
		huRiverIterations: recorded.hu_river_iterations,
		huTurnIterations: recorded.hu_turn_iterations,
		huTurnRivers: recorded.hu_turn_rivers,
		multiwayIterations: recorded.multiway_iterations,
		preflopShoveIterations: recorded.preflop_shove_iterations,
		turn: recorded.turn,
		flop: recorded.flop,
		preflopUnequal: recorded.preflop_unequal,
		floor: recorded.floor,
		unequalStackThreshold: recorded.unequal_stack_threshold,
		...(timeLimitMs === null ? {} : { timeLimitMs })
	};
}

/** Each searched decision's limit when served: past it the bot plays its blueprint (P5.8's serving budget). */
export const SEARCH_TIME_LIMIT_MS = 2000;

/**
 * Each multiway searched decision's hard serving limit (P9.14): well below
 * `SEARCH_TIME_LIMIT_MS` (2000 ms), with 100% draw-for-draw blueprint fallback on timeout.
 */
export const MULTIWAY_SEARCH_TIME_LIMIT_MS = 1500;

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

/**
 * A multiway searching bot for a 9-seat champion's recorded `multiway-search` level
 * (P9.14), refused unless it describes itself with the recorded settings (D-7).
 */
export function openMultiwaySearch(
	bundles: { readonly bundle?: string; readonly nine?: string },
	search: ChampionMultiwaySearch,
	options: { timeLimitMs?: number | null; addon?: NativeMultiwaySearch } = {}
): MultiwaySearchPolicy {
	const timeLimitMs =
		options.timeLimitMs === undefined ? MULTIWAY_SEARCH_TIME_LIMIT_MS : options.timeLimitMs;
	const addon = options.addon ?? nativeMultiwaySearch();
	if (addon === null) {
		throw new Error('the multiway searching bot needs the Rust addon (RIVERMIND_NATIVE)');
	}
	const policy = new MultiwaySearchPolicy(
		{
			...(bundles.bundle ? { bundle: bundles.bundle } : {}),
			...(bundles.nine ? { nine: bundles.nine } : {}),
			settings: multiwaySearchSettingsOf(search.settings, timeLimitMs)
		},
		{ name: HARD, addon }
	);
	const described = policy.describe();
	delete described.time_limit_ms;
	delete described.max_seats;
	delete described.abstraction;
	if (canonical(described) !== canonical(search.settings)) {
		throw new BundleError(
			`the multiway searching bot plays ${canonical(described)}, not the recorded ${canonical(search.settings)}`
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

/**
 * A champion bundle verified against `champions.json`'s manifest hashes without
 * parsing `trees.json` into Node V8 heap (P17.1, D-32(4)). Rust's
 * `ServingBundle::open(path, true)` hashes every file on disk and maps it once
 * into the shared `Arc<ServingBundle>` pool.
 */
export interface VerifiedBundleRef {
	readonly path: string;
	readonly seats: number;
	readonly mapped: true;
	readonly nativeOnly: true;
	readonly isEarlyNine: boolean;
}

export type ChampionBundleRef = Bundle | VerifiedBundleRef;
export type NineBundleRef = NineBundle | Bundle | VerifiedBundleRef;

/** Whether `bundle` is a native-only verified reference (no Node-side `trees.json` parse). */
export function isNativeOnlyBundle(
	bundle: ChampionBundleRef | NineBundleRef
): bundle is VerifiedBundleRef {
	return 'nativeOnly' in bundle && bundle.nativeOnly === true;
}

/** A champion and its checked bundle (either TS-loaded `Bundle` or native-only `VerifiedBundleRef`). */
export interface LoadedChampion {
	champion: Champion;
	bundle: ChampionBundleRef;
}

/** Whether a loaded nine-seat bundle is the legacy `9max-o1` early table (`early.u8`) rather than a native 9-seat graph bundle (`9max-s2`). */
export function isNineEarlyBundle(bundle: NineBundleRef): bundle is NineBundle {
	return 'early' in bundle;
}

/** Whether a nine-seat bundle (TS-loaded or native-only) is a legacy `9max-o1` early-table bundle. */
export function isEarlyNineRef(bundle: NineBundleRef): boolean {
	return isNativeOnlyBundle(bundle) ? bundle.isEarlyNine : isNineEarlyBundle(bundle);
}

/** A nine-seat champion and its checked bundle (either legacy `early.u8` or native 9-seat graph). */
export interface LoadedNine {
	champion: Champion;
	bundle: NineBundleRef;
	/**
	 * The six-seat bundle a legacy early table builds on, when that is not the
	 * six-seat champion's (D-38: `9max-o1-e50-s0` stays on `6max-s1-s0-3600m`
	 * after `6max-s2` became the six-seat champion). Absent, it is the champion's.
	 */
	base?: ChampionBundleRef;
}

/**
 * Verify a champion's `manifest.json` against `champions.json` without parsing
 * `trees.json` in Node (P17.1). Caller then opens it through Rust (`ServedBot::open`),
 * which hashes every file on disk against `manifest.json` (D-7).
 */
export function verifyChampionManifest(models: string, champion: Champion): VerifiedBundleRef {
	const path = bundlePath(models, champion);
	let manifest: {
		format?: number;
		kind?: string;
		abstraction?: string;
		cards?: { table_set?: string };
		checkpoint?: { manifest_sha256?: string; strategy_sha256?: string };
		files?: Record<string, { sha256?: string }>;
	};
	try {
		manifest = JSON.parse(readFileSync(join(path, 'manifest.json'), 'utf8'));
	} catch (error) {
		throw new BundleError(`${path} has no readable manifest.json: ${error}`);
	}
	if (manifest.kind !== BUNDLE_KIND || (manifest.format !== 1 && manifest.format !== 2)) {
		throw new BundleError(`${path} is not a format 1 or 2 serving bundle`);
	}
	if (manifest.cards?.table_set !== champion.bundle.table_set) {
		throw new BundleError(
			`${path} uses card table set ${manifest.cards?.table_set}, not ${champion.bundle.table_set}`
		);
	}
	const found = manifest.files ?? {};
	const wanted = champion.bundle.files;
	const bad = [...new Set([...Object.keys(found), ...Object.keys(wanted)])]
		.filter((name) => found[name]?.sha256 !== wanted[name])
		.sort();
	if (bad.length) {
		throw new BundleError(
			`${path} is not the bundle registered for ${champion.name}: ${bad.join(', ')} differ`
		);
	}
	const source = manifest.checkpoint ?? {};
	if (
		source.manifest_sha256 !== champion.checkpoint.manifest_sha256 ||
		source.strategy_sha256 !== champion.checkpoint.files['strategy.npy']
	) {
		throw new BundleError(`${path} was not exported from ${champion.name}'s checkpoint`);
	}
	const abs = manifest.abstraction ? abstractionNamed(manifest.abstraction) : null;
	const seats = abs?.seats ?? champion.seats;
	if (champion.seats === NINE_SEATS && champion.builds_on === undefined) {
		if (manifest.format !== 2 || seats !== NINE_SEATS) {
			throw new BundleError(
				`native nine-seat champion ${champion.name} must be a format 2 nine-seat bundle`
			);
		}
	}
	return { path, seats, mapped: true, nativeOnly: true, isEarlyNine: false };
}

/**
 * Verify a legacy `9max-o1` early-table `manifest.json` against `champions.json`
 * without loading it into Node heap; Rust's `check_builds_on` + `load_table`
 * hashes `early.u8` and verifies the base six-seat bundle on open.
 */
export function verifyNineManifest(
	models: string,
	champion: Champion,
	sixName: string
): VerifiedBundleRef {
	if (champion.builds_on !== sixName) {
		throw new BundleError(
			`${champion.name} builds on ${champion.builds_on ?? 'no six-seat champion'}, not ${sixName}`
		);
	}
	const path = bundlePath(models, champion);
	let manifest: {
		kind?: string;
		checkpoint?: { manifest_sha256?: string; strategy_sha256?: string };
		files?: Record<string, { sha256?: string }>;
	};
	try {
		manifest = JSON.parse(readFileSync(join(path, 'manifest.json'), 'utf8'));
	} catch (error) {
		throw new BundleError(`${path} has no readable manifest.json: ${error}`);
	}
	if (manifest.kind !== NINE_BUNDLE_KIND) {
		throw new BundleError(`${path} is not a nine-seat early bundle`);
	}
	const found = manifest.files ?? {};
	const wanted = champion.bundle.files;
	const bad = [...new Set([...Object.keys(found), ...Object.keys(wanted)])]
		.filter((name) => found[name]?.sha256 !== wanted[name])
		.sort();
	if (bad.length) {
		throw new BundleError(
			`${path} is not the bundle registered for ${champion.name}: ${bad.join(', ')} differ`
		);
	}
	const source = manifest.checkpoint ?? {};
	if (
		source.manifest_sha256 !== champion.checkpoint.manifest_sha256 ||
		source.strategy_sha256 !== champion.checkpoint.files['strategy.npy']
	) {
		throw new BundleError(`${path} was not exported from ${champion.name}'s checkpoint`);
	}
	return { path, seats: NINE_SEATS, mapped: true, nativeOnly: true, isEarlyNine: true };
}

/** Reference to the legacy six-seat bundle a `9max-o1` champion builds on (D-38, native-only). */
export function verifyNineBaseManifest(models: string, champion: Champion): VerifiedBundleRef {
	if (champion.builds_on === undefined) {
		throw new BundleError(`${champion.name} builds on no six-seat bundle`);
	}
	const path = join(models, champion.builds_on, 'bundle');
	try {
		const manifest = JSON.parse(readFileSync(join(path, 'manifest.json'), 'utf8')) as {
			kind?: string;
		};
		if (manifest.kind !== BUNDLE_KIND) {
			throw new BundleError(`${path} is not a serving bundle`);
		}
	} catch (error) {
		if (error instanceof BundleError) throw error;
		throw new BundleError(`${path} has no readable manifest.json: ${error}`);
	}
	return { path, seats: 6, mapped: true, nativeOnly: true, isEarlyNine: false };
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

/** Simple bot kind served by unified Rust `ServedBot` (`P17.1`). */
export type NativeSimpleBotKind =
	'random' | 'calling_station' | 'heuristic' | 'heuristic_v1' | 'min_bettor' | 'shover';

/** Configuration for opening a unified Rust `ServedBot` (`P17.1` / `P17.2`). */
export interface NativeTournamentConfig {
	readonly kind: 'hard' | 'medium' | 'lifelike' | NativeSimpleBotKind;
	readonly heads?: string;
	readonly multi?: string;
	readonly nine?: string;
	readonly nineBase?: string;
	readonly searchSettings?: SearchSettings;
	readonly multiwaySearchSettings?: MultiwaySearchSettings;
	readonly tau?: number;
}

interface NativeBotAnswer {
	readonly action: { readonly kind: ActionKind; readonly amount: number | null };
	readonly rng: number[];
	readonly probabilities?: number[] | null;
	readonly strong?: boolean | null;
	readonly searched?: boolean;
	readonly entropy?: number | null;
	readonly actionCount?: number | null;
	readonly stats?: Stats;
	readonly seconds?: number;
	readonly icm?: IcmDecisionMeta | null;
}

/**
 * Unified Rust `ServedBot` handle (`P17.1`, `P17.2`), supporting every RiverMind
 * bot kind, optional per-table `TableSessionTracker` reads, persona archetypes,
 * and optional `TournamentContext` ICM / `<= 25 bb` ante solving.
 */
export class NativeTournamentBot {
	readonly config: NativeTournamentConfig;
	private readonly explicitAddon: NativeBot | null | undefined;
	private readonly session: ReadonlyTableSession | null;
	private readonly personas: TablePersonaRoster | null;
	private addon: NativeBot | null = null;
	private handle: BotHandle | null = null;
	private unavailable = false;
	stats: Stats = {};
	lastProbabilities: number[] | null = null;
	lastStrong: boolean | null = null;
	lastSearched = false;
	lastEntropy: number | null = null;
	lastActionCount = 0;
	lastSeconds = 0;
	lastIcm: IcmDecisionMeta | null = null;

	constructor(
		config: NativeTournamentConfig,
		options: {
			addon?: NativeBot | null;
			session?: ReadonlyTableSession | null;
			personas?: TablePersonaRoster | null;
		} = {}
	) {
		this.config = config;
		this.explicitAddon = options.addon;
		this.session = options.session ?? null;
		this.personas = options.personas ?? null;
	}

	private ensureOpen(): { addon: NativeBot; handle: BotHandle } | null {
		if (this.unavailable) return null;
		if (this.addon !== null && this.handle !== null) {
			return { addon: this.addon, handle: this.handle };
		}
		const addon = this.explicitAddon === undefined ? nativeBot() : this.explicitAddon;
		if (addon === null) {
			this.unavailable = true;
			return null;
		}
		try {
			const payload: Record<string, unknown> = { kind: this.config.kind };
			if (this.config.heads) payload.heads = this.config.heads;
			if (this.config.multi) payload.multi = this.config.multi;
			if (this.config.nine) payload.nine = this.config.nine;
			if (this.config.nineBase) payload.nineBase = this.config.nineBase;
			if (this.config.searchSettings) payload.searchSettings = this.config.searchSettings;
			if (this.config.multiwaySearchSettings) {
				payload.multiwaySearchSettings = this.config.multiwaySearchSettings;
			}
			if (this.config.tau !== undefined) payload.tau = this.config.tau;
			this.handle = addon.botOpen(JSON.stringify(payload));
			this.addon = addon;
			return { addon, handle: this.handle };
		} catch {
			this.unavailable = true;
			return null;
		}
	}

	/** Eagerly open and describe the underlying Rust `ServedBot`, throwing if it cannot open. */
	describe(): Record<string, unknown> {
		const opened = this.ensureOpen();
		if (opened === null) throw new Error(`unable to open unified Rust bot ${this.config.kind}`);
		return JSON.parse(opened.addon.botDescribe(opened.handle)) as Record<string, unknown>;
	}

	newHand(): void {
		if (this.addon !== null && this.handle !== null) {
			this.addon.botNewHand(this.handle);
		}
	}

	lastDecision(): BotThinkContext | null {
		if (this.lastProbabilities === null || this.lastEntropy === null) return null;
		return {
			entropy: this.lastEntropy,
			actionCount: Math.max(1, this.lastActionCount),
			probabilities: this.lastProbabilities
		};
	}

	/**
	 * Decide using Rust `ServedBot` (with optional `TournamentContext`), or return
	 * null when the native addon is unavailable or `rng` is not a `PythonRandom`.
	 */
	async act(
		view: SeatView,
		rng: BotRandom,
		tournament: TournamentContext | null = null
	): Promise<Action | null> {
		if (!(rng instanceof PythonRandom)) return null;
		const opened = this.ensureOpen();
		if (opened === null) return null;
		const before = rng.getState();
		const session = this.session ? serializeSessionSnapshot(this.session, view) : undefined;
		const archetype =
			this.config.kind === 'lifelike'
				? (this.personas?.personaForSeat(view.seat)?.archetypeIndex ?? null)
				: undefined;
		const request: Record<string, unknown> = {
			view,
			rng: before
		};
		if (tournament !== null) request.tournament = tournament;
		if (session !== undefined) request.session = session;
		if (archetype !== undefined) request.archetype = archetype;
		const raw = await opened.addon.botAct(opened.handle, JSON.stringify(request));
		const answer = JSON.parse(raw) as NativeBotAnswer;
		const after = rng.getState();
		if (after.every((word, i) => word === before[i])) rng.setState(answer.rng);
		if (answer.stats) this.stats = answer.stats;
		this.lastProbabilities = answer.probabilities ?? null;
		this.lastStrong = answer.strong ?? null;
		this.lastSearched = answer.searched ?? false;
		this.lastEntropy = answer.entropy ?? null;
		this.lastActionCount = answer.actionCount ?? answer.probabilities?.length ?? 0;
		this.lastSeconds = answer.seconds ?? 0;
		this.lastIcm = answer.icm ?? null;
		return Action.of(answer.action.kind, answer.action.amount);
	}
}

/**
 * Unified Rust `ServedBot` wrapper for simple bots (`random`, `calling_station`,
 * `heuristic`, `heuristic_v1`, `min_bettor`, `shover`) when `RIVERMIND_NATIVE` is loaded (P17.1).
 */
export class NativeSimpleBotPolicy implements BotPolicy {
	readonly name: NativeSimpleBotKind;
	private readonly addon: NativeBot;
	private readonly fallback: Policy | null;
	private readonly bot: NativeTournamentBot;

	constructor(kind: NativeSimpleBotKind, addon: NativeBot, fallback: Policy | null = null) {
		this.name = kind;
		this.addon = addon;
		this.fallback = fallback;
		this.bot = new NativeTournamentBot({ kind }, { addon });
		// Eagerly verify handle creation so a bad addon surfaces at start-up, not mid-hand.
		this.bot.describe();
	}

	newHand(): void {
		this.bot.newHand();
	}

	forTable(): NativeSimpleBotPolicy {
		return new NativeSimpleBotPolicy(this.name, this.addon, this.fallback);
	}

	async act(view: SeatView, rng: BotRandom): Promise<Action> {
		const native = await this.bot.act(view, rng, null);
		if (native !== null) return native;
		if (this.fallback !== null) return this.fallback.act(view, rng);
		throw new Error(`${this.name} draws from a PythonRandom when served natively`);
	}
}

/** Simple bots (`random`, `calling_station`, `heuristic`) routed through unified Rust `ServedBot` (P17.1). */
export function defaultNativeBots(addon: NativeBot): Record<string, BotPolicy> {
	return {
		random: new NativeSimpleBotPolicy('random', addon, new RandomPolicy()),
		calling_station: new NativeSimpleBotPolicy(
			'calling_station',
			addon,
			new CallingStationPolicy()
		),
		heuristic: new NativeSimpleBotPolicy('heuristic', addon, new HeuristicPolicy())
	};
}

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
	private readonly tournamentBot: NativeTournamentBot | null;

	constructor(
		name: string,
		heads: Bundle,
		multi: Bundle | null = null,
		nine: NineBundle | Bundle | null = null,
		nineBase: Bundle | null = null,
		tournamentBot: NativeTournamentBot | null = null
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
		this.tournamentBot = tournamentBot;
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
		if (this.tournamentBot !== null) {
			for (const [key, count] of Object.entries(this.tournamentBot.stats)) {
				out[key] = (out[key] ?? 0) + count;
			}
		}
		return out;
	}

	/** The probabilities of the last decision, from whichever model made it. */
	lastProbabilities: number[] | null = null;
	/** Last tournament ICM solver metadata, when invoked via `actTournament` (P17.2). */
	lastIcm: IcmDecisionMeta | null = null;

	newHand(): void {
		this.heads.newHand();
		this.multi?.newHand();
		this.nine?.newHand();
		this.tournamentBot?.newHand();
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

	/** Tournament decision wired to Rust `ServedBot` ICM / `<= 25 bb` ante solver (P17.2). */
	async actTournament(
		view: SeatView,
		rng: BotRandom,
		tournament: TournamentContext
	): Promise<Action> {
		if (this.tournamentBot !== null) {
			const native = await this.tournamentBot.act(view, rng, tournament);
			if (native !== null) {
				this.lastProbabilities = this.tournamentBot.lastProbabilities;
				this.lastIcm = this.tournamentBot.lastIcm;
				return native;
			}
		}
		return this.act(view, rng);
	}
}

/**
 * RiverMind Hard at one table with real-time search (P5.8, P9.14): a heads-up hand
 * is the HU searching bot's, a 7-9 seat hand is the 9-max `MultiwaySearchPolicy`'s
 * when recorded (P9.14), and 3-6 seat hands stay on the 6-max blueprint alone (D-39).
 */
export class SearchingTablePolicy {
	readonly name: string;
	readonly table: TablePolicy;
	readonly search: SearchPolicy | null;
	readonly nineSearch: MultiwaySearchPolicy | null;
	private readonly tournamentBot: NativeTournamentBot | null;
	private readonly nineTournamentBot: NativeTournamentBot | null;
	/** The probabilities of the last decision, from whichever model made it. */
	lastProbabilities: number[] | null = null;
	/** Last tournament ICM solver metadata, when invoked via `actTournament` (P17.2). */
	lastIcm: IcmDecisionMeta | null = null;

	constructor(
		table: TablePolicy,
		search: SearchPolicy | null,
		tournamentBot: NativeTournamentBot | null = null,
		nineSearch: MultiwaySearchPolicy | null = null,
		nineTournamentBot: NativeTournamentBot | null = null
	) {
		this.name = table.name;
		this.table = table;
		this.search = search;
		this.nineSearch = nineSearch;
		this.tournamentBot = tournamentBot;
		this.nineTournamentBot = nineTournamentBot;
	}

	plays(dealt: number): boolean {
		return this.table.plays(dealt);
	}

	/** Whether `dealt` is served by the nine-seat model (7..=9 when 6-max is loaded; never 3..=6 per D-39). */
	private isNineHand(dealt: number): boolean {
		if (this.table.nine === null) return false;
		const least = this.table.multi !== null ? this.table.multi.seats + 1 : MULTIWAY_LEAST;
		const most = this.table.nine instanceof NineSeatPolicy ? NINE_SEATS : this.table.nine.seats;
		return dealt >= least && dealt <= most;
	}

	/** The blueprints' statistics and the searching bots' (`searched`, `turn_searched`, `timed_out` and their blueprints'), added together. */
	get stats(): Stats {
		const out: Stats = { ...this.table.stats };
		for (const source of [
			this.search?.stats,
			this.nineSearch?.stats,
			this.tournamentBot?.stats,
			this.nineTournamentBot?.stats
		]) {
			for (const [key, count] of Object.entries(source ?? {})) {
				out[key] = (out[key] ?? 0) + count;
			}
		}
		return out;
	}

	newHand(): void {
		this.table.newHand();
		this.search?.newHand();
		this.nineSearch?.newHand();
		this.tournamentBot?.newHand();
		this.nineTournamentBot?.newHand();
	}

	act(view: SeatView, rng: BotRandom): Action | Promise<Action> {
		const dealt = view.seatOrder.length;
		if (dealt === 2 && this.search !== null) {
			// The addon draws from the generator's whole state, which only Python's generator hands over.
			if (!(rng instanceof PythonRandom))
				throw new Error('the searching bot draws from a PythonRandom');
			return this.search.act(view, rng).then((action) => {
				this.lastProbabilities = this.search!.lastProbabilities;
				return action;
			});
		}
		if (this.nineSearch !== null && this.isNineHand(dealt)) {
			if (!(rng instanceof PythonRandom))
				throw new Error('the multiway searching bot draws from a PythonRandom');
			return this.nineSearch.act(view, rng).then((action) => {
				this.lastProbabilities = this.nineSearch!.lastProbabilities;
				return action;
			});
		}
		const action = this.table.act(view, rng);
		this.lastProbabilities = this.table.lastProbabilities;
		return action;
	}

	/** Tournament decision wired to Rust `ServedBot` ICM / `<= 25 bb` ante solver + HU/9-max search (P17.2, P9.14). */
	async actTournament(
		view: SeatView,
		rng: BotRandom,
		tournament: TournamentContext
	): Promise<Action> {
		const dealt = view.seatOrder.length;
		if (this.nineTournamentBot !== null && this.isNineHand(dealt)) {
			const native = await this.nineTournamentBot.act(view, rng, tournament);
			if (native !== null) {
				this.lastProbabilities = this.nineTournamentBot.lastProbabilities;
				this.lastIcm = this.nineTournamentBot.lastIcm;
				return native;
			}
		}
		if (this.tournamentBot !== null) {
			const native = await this.tournamentBot.act(view, rng, tournament);
			if (native !== null) {
				this.lastProbabilities = this.tournamentBot.lastProbabilities;
				this.lastIcm = this.tournamentBot.lastIcm;
				return native;
			}
		}
		return this.act(view, rng);
	}
}

/**
 * Per-table RiverMind Hard routed directly through unified Rust `ServedBot` (P17.1)
 * and 9-max `MultiwaySearchPolicy` (P9.14), backed by the shared `Arc<ServingBundle>`
 * memory-mapped pool with zero Node-side `trees.json` parsing.
 * Per D-39, 3..=6 seats always run `6max-s2-s0-6000m` blueprint alone; 7..=9 seats
 * run `MultiwaySearchPolicy` when `nineSearch` is open.
 */
export class NativeHardTablePolicy implements BotPolicy {
	readonly name = HARD;
	readonly seats: number[];
	readonly multiSeats: number;
	readonly hasNine: boolean;
	readonly nineMostSeats: number;
	readonly nineSearch: MultiwaySearchPolicy | null;
	private readonly mainBot: NativeTournamentBot;
	private readonly nineTournamentBot: NativeTournamentBot | null;
	lastProbabilities: number[] | null = null;
	lastIcm: IcmDecisionMeta | null = null;

	constructor(options: {
		seats: number[];
		multiSeats: number;
		hasNine: boolean;
		nineMostSeats: number;
		mainBot: NativeTournamentBot;
		nineSearch?: MultiwaySearchPolicy | null;
		nineTournamentBot?: NativeTournamentBot | null;
	}) {
		this.seats = [...options.seats];
		this.multiSeats = options.multiSeats;
		this.hasNine = options.hasNine;
		this.nineMostSeats = options.nineMostSeats;
		this.mainBot = options.mainBot;
		this.nineSearch = options.nineSearch ?? null;
		this.nineTournamentBot = options.nineTournamentBot ?? null;
	}

	plays(dealt: number): boolean {
		return this.seats.includes(dealt);
	}

	private isNineHand(dealt: number): boolean {
		if (!this.hasNine) return false;
		const least = this.multiSeats >= MULTIWAY_LEAST ? this.multiSeats + 1 : MULTIWAY_LEAST;
		return dealt >= least && dealt <= this.nineMostSeats;
	}

	get stats(): Stats {
		const out: Stats = {};
		for (const source of [
			this.mainBot.stats,
			this.nineSearch?.stats,
			this.nineTournamentBot?.stats
		]) {
			for (const [key, count] of Object.entries(source ?? {})) {
				out[key] = (out[key] ?? 0) + count;
			}
		}
		return out;
	}

	newHand(): void {
		this.mainBot.newHand();
		this.nineSearch?.newHand();
		this.nineTournamentBot?.newHand();
	}

	async act(view: SeatView, rng: BotRandom): Promise<Action> {
		const dealt = view.seatOrder.length;
		if (!this.plays(dealt)) throw new Error(`${this.name} has no model for ${dealt} players`);
		if (!(rng instanceof PythonRandom)) {
			throw new Error('RiverMind Hard draws from a PythonRandom when served natively');
		}
		if (this.nineSearch !== null && this.isNineHand(dealt)) {
			const action = await this.nineSearch.act(view, rng);
			this.lastProbabilities = this.nineSearch.lastProbabilities;
			this.lastIcm = null;
			return action;
		}
		const action = await this.mainBot.act(view, rng, null);
		if (action === null) throw new Error('unified Rust Hard bot is unavailable');
		this.lastProbabilities = this.mainBot.lastProbabilities;
		this.lastIcm = null;
		return action;
	}

	async actTournament(
		view: SeatView,
		rng: BotRandom,
		tournament: TournamentContext
	): Promise<Action> {
		const dealt = view.seatOrder.length;
		if (!this.plays(dealt)) throw new Error(`${this.name} has no model for ${dealt} players`);
		if (!(rng instanceof PythonRandom)) {
			throw new Error('RiverMind Hard draws from a PythonRandom when served natively');
		}
		if (this.nineTournamentBot !== null && this.isNineHand(dealt)) {
			const action = await this.nineTournamentBot.act(view, rng, tournament);
			if (action !== null) {
				this.lastProbabilities = this.nineTournamentBot.lastProbabilities;
				this.lastIcm = this.nineTournamentBot.lastIcm;
				return action;
			}
		}
		const action = await this.mainBot.act(view, rng, tournament);
		if (action === null) throw new Error('unified Rust Hard bot is unavailable');
		this.lastProbabilities = this.mainBot.lastProbabilities;
		this.lastIcm = this.mainBot.lastIcm;
		return action;
	}
}

/** The table sizes a bot made from these champions plays: two, three to the multiway champion's size, and up to nine with the nine-seat model. */
export function seatsFor(multi: LoadedChampion | null, nine: LoadedNine | null = null): number[] {
	const seats = [2];
	const hasNativeNine = nine !== null && !isEarlyNineRef(nine.bundle);
	if (multi === null && !hasNativeNine) return seats;
	const most =
		nine !== null
			? isEarlyNineRef(nine.bundle)
				? NINE_SEATS
				: (nine.bundle as Bundle | VerifiedBundleRef).seats
			: multi!.champion.seats;
	for (let n = MULTIWAY_LEAST; n <= most; n++) seats.push(n);
	return seats;
}

/**
 * A loaded champion as a table's bot, RiverMind Hard: the heads-up champion,
 * with `multi` the six-seat one for hands of three to six (blueprint alone per D-39),
 * and with `nine` the nine-seat champion for hands of seven to nine. With
 * `search`, heads-up hands are searched (P5.8); with `nineSearch`, 7-9 seat hands
 * run multiway depth-limited search (P9.14). When backed by `RIVERMIND_NATIVE`,
 * routes all play through unified Rust `ServedBot` + shared `Arc<ServingBundle>` (P17.1).
 */
export class ChampionPolicy {
	readonly name = HARD;
	readonly champion: Champion;
	readonly bundle: ChampionBundleRef;
	readonly multi: LoadedChampion | null;
	readonly nine: LoadedNine | null;
	readonly search: SearchPolicy | null;
	readonly nineSearch: MultiwaySearchPolicy | null;
	private readonly addon: NativeBot | null | undefined;
	private readonly coachAddon: NativeCoach | null | undefined;
	private readonly useUnifiedNative: boolean;
	private coachCache: { addon: NativeCoach; handle: CoachHandle } | null | undefined;
	private readonly shared: TablePolicy | SearchingTablePolicy | NativeHardTablePolicy;

	constructor(
		champion: Champion,
		bundle: ChampionBundleRef,
		multi: LoadedChampion | null = null,
		nine: LoadedNine | null = null,
		search: SearchPolicy | null = null,
		options: {
			nativeBot?: NativeBot | null;
			nativeCoach?: NativeCoach | null;
			nineSearch?: MultiwaySearchPolicy | null;
			useUnifiedNative?: boolean;
		} = {}
	) {
		this.champion = champion;
		this.bundle = bundle;
		this.multi = multi;
		this.nine = nine === null ? null : isEarlyNineRef(nine.bundle) && multi === null ? null : nine;
		this.search = search;
		this.nineSearch = options.nineSearch ?? null;
		this.addon = options.nativeBot;
		this.coachAddon = options.nativeCoach;
		this.useUnifiedNative =
			isNativeOnlyBundle(bundle) || (options.useUnifiedNative === true && Boolean(this.addon));
		this.shared = this.forTable();
	}

	/** Whether this policy runs on the unified Rust `ServedBot` path (P17.1). */
	get unified(): boolean {
		return this.useUnifiedNative;
	}

	/** The table sizes it plays. */
	get seats(): number[] {
		return seatsFor(this.multi, this.nine);
	}

	act(view: SeatView, rng: BotRandom): Action | Promise<Action> {
		return this.shared.act(view, rng);
	}

	actTournament(view: SeatView, rng: BotRandom, tournament: TournamentContext): Promise<Action> {
		return this.shared.actTournament(view, rng, tournament);
	}

	/** Configuration JSON for opening a unified Rust `ServedCoach` (`coachOpen`, P17.1). */
	coachConfig(): NativeCoachConfig {
		const reportOf = (c: Champion): string | null => {
			const served = c.evaluations.find((e) => e.candidate === 'bundle') ?? c.evaluations[0];
			return served?.report ? `docs/${served.report}.md` : null;
		};
		return {
			heads: {
				bundle: this.bundle.path,
				champion: this.champion.name,
				report: reportOf(this.champion),
				seats: 2,
				hasSearch: this.search !== null
			},
			...(this.multi
				? {
						multi: {
							bundle: this.multi.bundle.path,
							champion: this.multi.champion.name,
							report: reportOf(this.multi.champion),
							seats: this.multi.champion.seats,
							hasSearch: false
						}
					}
				: {}),
			...(this.nine
				? {
						nine: {
							bundle: this.nine.bundle.path,
							champion: this.nine.champion.name,
							report: reportOf(this.nine.champion),
							seats: isEarlyNineRef(this.nine.bundle)
								? NINE_SEATS
								: (this.nine.bundle as Bundle | VerifiedBundleRef).seats,
							hasSearch: this.nineSearch !== null,
							...(this.nine.base ? { base: this.nine.base.path } : {})
						}
					}
				: {})
		};
	}

	/**
	 * Shared unified Rust `ServedCoach` handle backed by the process-wide
	 * `Arc<ServingBundle>` pool (P17.1), or null when `RIVERMIND_NATIVE` is unavailable.
	 */
	nativeCoachHandle(): { addon: NativeCoach; handle: CoachHandle } | null {
		if (this.coachCache !== undefined) return this.coachCache;
		const addon = this.coachAddon === undefined ? nativeCoach() : this.coachAddon;
		if (addon === null) {
			this.coachCache = null;
			return null;
		}
		try {
			const handle = addon.coachOpen(JSON.stringify(this.coachConfig()));
			this.coachCache = { addon, handle };
			return this.coachCache;
		} catch {
			this.coachCache = null;
			return null;
		}
	}

	private nativeConfig(): NativeTournamentConfig {
		// Never pass `multiwaySearchSettings` alongside `multi` (D-39: 3-6 seats stay on blueprint alone).
		return {
			kind: 'hard',
			heads: this.bundle.path,
			...(this.multi ? { multi: this.multi.bundle.path } : {}),
			...(this.nine ? { nine: this.nine.bundle.path } : {}),
			...(this.nine?.base ? { nineBase: this.nine.base.path } : {}),
			...(this.search ? { searchSettings: this.search.settings } : {})
		};
	}

	private nativeNineSearchConfig(): NativeTournamentConfig | null {
		if (this.nine === null || this.nineSearch === null) return null;
		return {
			kind: 'hard',
			nine: this.nine.bundle.path,
			...(this.nine.base
				? { nineBase: this.nine.base.path }
				: isEarlyNineRef(this.nine.bundle) && this.multi
					? { nineBase: this.multi.bundle.path }
					: {}),
			...(this.nineSearch.config.settings
				? { multiwaySearchSettings: this.nineSearch.config.settings }
				: {})
		};
	}

	/** Policies with their own memory of hands and strictly in-memory table session reads, for one table. */
	forTable(
		session?: ReadonlyTableSession
	): TablePolicy | SearchingTablePolicy | NativeHardTablePolicy {
		const mainBot = new NativeTournamentBot(this.nativeConfig(), {
			addon: this.addon,
			session: session ?? null
		});
		const nineCfg = this.nativeNineSearchConfig();
		const nineTournamentBot =
			nineCfg !== null
				? new NativeTournamentBot(nineCfg, {
						addon: this.addon,
						session: session ?? null
					})
				: null;
		if (this.useUnifiedNative) {
			return new NativeHardTablePolicy({
				seats: this.seats,
				multiSeats: this.multi ? this.multi.champion.seats : 0,
				hasNine: this.nine !== null,
				nineMostSeats:
					this.nine === null
						? 0
						: isEarlyNineRef(this.nine.bundle)
							? NINE_SEATS
							: (this.nine.bundle as Bundle | VerifiedBundleRef).seats,
				mainBot,
				nineSearch: this.nineSearch ? this.nineSearch.forTable(session) : null,
				nineTournamentBot
			});
		}
		const multiBundle = this.multi?.bundle ?? null;
		const nineBundle = this.nine?.bundle ?? null;
		const nineBase = this.nine?.base ?? null;
		if (
			isNativeOnlyBundle(this.bundle) ||
			(multiBundle !== null && isNativeOnlyBundle(multiBundle)) ||
			(nineBundle !== null && isNativeOnlyBundle(nineBundle)) ||
			(nineBase !== null && isNativeOnlyBundle(nineBase))
		) {
			throw new Error('native-only champion bundles require unified Rust ServedBot');
		}
		const table = new TablePolicy(
			HARD,
			this.bundle,
			multiBundle,
			nineBundle,
			nineBase,
			this.search === null && this.nineSearch === null ? mainBot : null
		);
		return this.search === null && this.nineSearch === null
			? table
			: new SearchingTablePolicy(
					table,
					this.search ? this.search.forTable(session) : null,
					mainBot,
					this.nineSearch ? this.nineSearch.forTable(session) : null,
					nineTournamentBot
				);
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
/** Per-table Medium policy that keeps cash play byte-identical and adds Rust ICM in tournaments (P17.2). */
export class MediumTablePolicy extends CoherentMediumPolicy {
	private readonly tournamentBot: NativeTournamentBot | null;
	lastIcm: IcmDecisionMeta | null = null;

	constructor(strong: TablePolicy, tournamentBot: NativeTournamentBot | null = null) {
		super(strong);
		this.tournamentBot = tournamentBot;
	}

	override get stats(): Stats {
		const out: Stats = { ...super.stats };
		if (this.tournamentBot !== null) {
			for (const [key, count] of Object.entries(this.tournamentBot.stats)) {
				out[key] = (out[key] ?? 0) + count;
			}
		}
		return out;
	}

	override newHand(): void {
		super.newHand();
		this.tournamentBot?.newHand();
	}

	async actTournament(
		view: SeatView,
		rng: BotRandom,
		tournament: TournamentContext
	): Promise<Action> {
		if (this.tournamentBot !== null) {
			const native = await this.tournamentBot.act(view, rng, tournament);
			if (native !== null) {
				this.lastProbabilities = this.tournamentBot.lastProbabilities;
				this.lastIcm = this.tournamentBot.lastIcm;
				return native;
			}
		}
		return this.act(view, rng);
	}
}

/**
 * Per-table RiverMind Medium routed directly through unified Rust `ServedBot` (`kind: 'medium'`,
 * P17.1), backed by the shared `Arc<ServingBundle>` memory-mapped pool with zero Node-side `trees.json`.
 */
export class NativeMediumTablePolicy implements BotPolicy {
	readonly name = MEDIUM;
	readonly seats: number[];
	private readonly bot: NativeTournamentBot;
	lastProbabilities: number[] | null = null;
	lastIcm: IcmDecisionMeta | null = null;

	constructor(seats: number[], bot: NativeTournamentBot) {
		this.seats = [...seats];
		this.bot = bot;
	}

	plays(dealt: number): boolean {
		return this.seats.includes(dealt);
	}

	get stats(): Stats {
		return { ...this.bot.stats };
	}

	newHand(): void {
		this.bot.newHand();
	}

	async act(view: SeatView, rng: BotRandom): Promise<Action> {
		const dealt = view.seatOrder.length;
		if (!this.plays(dealt)) throw new Error(`${this.name} has no model for ${dealt} players`);
		if (!(rng instanceof PythonRandom)) {
			throw new Error('RiverMind Medium draws from a PythonRandom when served natively');
		}
		const action = await this.bot.act(view, rng, null);
		if (action === null) throw new Error('unified Rust Medium bot is unavailable');
		this.lastProbabilities = this.bot.lastProbabilities;
		this.lastIcm = null;
		return action;
	}

	async actTournament(
		view: SeatView,
		rng: BotRandom,
		tournament: TournamentContext
	): Promise<Action> {
		const dealt = view.seatOrder.length;
		if (!this.plays(dealt)) throw new Error(`${this.name} has no model for ${dealt} players`);
		if (!(rng instanceof PythonRandom)) {
			throw new Error('RiverMind Medium draws from a PythonRandom when served natively');
		}
		const action = await this.bot.act(view, rng, tournament);
		if (action === null) throw new Error('unified Rust Medium bot is unavailable');
		this.lastProbabilities = this.bot.lastProbabilities;
		this.lastIcm = this.bot.lastIcm;
		return action;
	}
}

/**
 * Shared server-level RiverMind Medium backed by unified Rust `ServedBot` (`P17.1`),
 * used when `RIVERMIND_NATIVE` is loaded so zero Node-side `trees.json` memory is allocated.
 */
export class NativeMediumPolicy implements BotPolicy {
	readonly name = MEDIUM;
	readonly champion: Champion;
	readonly bundle: ChampionBundleRef;
	readonly multi: LoadedChampion | null;
	readonly nine: LoadedNine | null;
	readonly unified = true;
	private readonly addon: NativeBot;
	private readonly shared: NativeMediumTablePolicy;

	constructor(
		champion: Champion,
		bundle: ChampionBundleRef,
		multi: LoadedChampion | null,
		nine: LoadedNine | null,
		addon: NativeBot
	) {
		this.champion = champion;
		this.bundle = bundle;
		this.multi = multi;
		this.nine = nine === null ? null : isEarlyNineRef(nine.bundle) && multi === null ? null : nine;
		this.addon = addon;
		this.shared = this.forTable();
	}

	get seats(): number[] {
		return seatsFor(this.multi, this.nine);
	}

	act(view: SeatView, rng: BotRandom): Promise<Action> {
		return this.shared.act(view, rng);
	}

	actTournament(view: SeatView, rng: BotRandom, tournament: TournamentContext): Promise<Action> {
		return this.shared.actTournament(view, rng, tournament);
	}

	forTable(): NativeMediumTablePolicy {
		const bot = new NativeTournamentBot(
			{
				kind: 'medium',
				heads: this.bundle.path,
				...(this.multi ? { multi: this.multi.bundle.path } : {}),
				...(this.nine ? { nine: this.nine.bundle.path } : {}),
				...(this.nine?.base ? { nineBase: this.nine.base.path } : {})
			},
			{ addon: this.addon }
		);
		return new NativeMediumTablePolicy(this.seats, bot);
	}
}

export class MediumPolicy implements Policy {
	readonly name = MEDIUM;
	readonly champion: Champion;
	readonly bundle: Bundle;
	readonly multi: LoadedChampion | null;
	readonly nine: LoadedNine | null;
	private readonly addon: NativeBot | null | undefined;
	private readonly shared: MediumTablePolicy;

	constructor(
		champion: Champion,
		bundle: Bundle,
		multi: LoadedChampion | null = null,
		nine: LoadedNine | null = null,
		options: { nativeBot?: NativeBot | null } = {}
	) {
		this.champion = champion;
		this.bundle = bundle;
		this.multi = multi;
		this.nine =
			nine === null ? null : isNineEarlyBundle(nine.bundle) && multi === null ? null : nine;
		this.addon = options.nativeBot;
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

	actTournament(view: SeatView, rng: BotRandom, tournament: TournamentContext): Promise<Action> {
		return this.shared.actTournament(view, rng, tournament);
	}

	/** A Medium with its own memory of hands, the champions' included, for one table. */
	forTable(): MediumTablePolicy {
		const tournamentBot = new NativeTournamentBot(
			{
				kind: 'medium',
				heads: this.bundle.path,
				...(this.multi ? { multi: this.multi.bundle.path } : {}),
				...(this.nine ? { nine: this.nine.bundle.path } : {}),
				...(this.nine?.base ? { nineBase: this.nine.base.path } : {})
			},
			{ addon: this.addon }
		);
		const multiBundle = this.multi?.bundle ?? null;
		const nineBundle = this.nine?.bundle ?? null;
		const nineBase = this.nine?.base ?? null;
		if (
			(multiBundle !== null && isNativeOnlyBundle(multiBundle)) ||
			(nineBundle !== null && isNativeOnlyBundle(nineBundle)) ||
			(nineBase !== null && isNativeOnlyBundle(nineBase))
		) {
			throw new Error('MediumPolicy requires parsed TS bundles; use NativeMediumPolicy for native');
		}
		return new MediumTablePolicy(
			new TablePolicy(HARD, this.bundle, multiBundle, nineBundle, nineBase),
			tournamentBot
		);
	}
}

/**
 * Per-table `RiverMind Lifelike` wrapper (P17.1, P17.2): when `nativeBot` is available,
 * `TableLifelikePolicy` itself routes both cash and tournament ICM play through one unified
 * Rust `ServedBot` (`kind: 'lifelike'`); otherwise falls back to `NativeTournamentBot`.
 */
export class TournamentLifelikeTablePolicy extends TableLifelikePolicy {
	private readonly tournamentBot: NativeTournamentBot | null;
	private usedTournamentLast = false;

	constructor(
		bundles: LifelikeBundles,
		options: {
			addon?: NativeLifelike;
			nativeBot?: NativeBot | null;
			session?: ReadonlyTableSession | null;
			personas?: TablePersonaRoster | null;
		},
		tournamentBot: NativeTournamentBot | null = null
	) {
		super(bundles, options);
		this.tournamentBot = this.unified ? null : tournamentBot;
	}

	override newHand(): void {
		super.newHand();
		this.tournamentBot?.newHand();
	}

	override lastDecision(): BotThinkContext | null {
		if (this.usedTournamentLast && this.tournamentBot !== null) {
			return this.tournamentBot.lastDecision();
		}
		return super.lastDecision();
	}

	override act(view: SeatView, rng: BotRandom): Promise<Action> {
		this.usedTournamentLast = false;
		return super.act(view, rng);
	}

	override async actTournament(
		view: SeatView,
		rng: BotRandom,
		tournament: TournamentContext
	): Promise<Action> {
		if (this.unified) {
			this.usedTournamentLast = false;
			return super.actTournament(view, rng, tournament);
		}
		if (this.tournamentBot !== null) {
			const native = await this.tournamentBot.act(view, rng, tournament);
			if (native !== null) {
				this.usedTournamentLast = true;
				this.lastIcm = this.tournamentBot.lastIcm;
				for (const [key, count] of Object.entries(this.tournamentBot.stats)) {
					this.stats[key] = count;
				}
				return native;
			}
		}
		this.usedTournamentLast = false;
		return super.act(view, rng);
	}
}

/**
 * Shared server-level `RiverMind Lifelike` policy with live tournament ICM support (P17.1, P17.2).
 * Routes through unified Rust `ServedBot` (`kind: 'lifelike'`) whenever `nativeBot` is available.
 */
export class TournamentLifelikePolicy extends LifelikePolicy {
	private readonly lifelikeAddon: NativeLifelike | undefined;
	private readonly botAddon: NativeBot | null | undefined;
	private readonly tournamentShared: TournamentLifelikeTablePolicy;

	constructor(
		bundles: LifelikeBundles,
		options: { addon?: NativeLifelike; nativeBot?: NativeBot | null } = {}
	) {
		super(bundles, {
			...(options.addon ? { addon: options.addon } : {}),
			...(options.nativeBot !== undefined ? { nativeBot: options.nativeBot } : {})
		});
		this.lifelikeAddon = options.addon;
		this.botAddon = options.nativeBot;
		this.tournamentShared = this.forTable();
	}

	override act(view: SeatView, rng: BotRandom): Promise<Action> {
		return this.tournamentShared.act(view, rng);
	}

	override actTournament(
		view: SeatView,
		rng: BotRandom,
		tournament: TournamentContext
	): Promise<Action> {
		return this.tournamentShared.actTournament(view, rng, tournament);
	}

	override lastDecision(): BotThinkContext | null {
		return this.tournamentShared.lastDecision();
	}

	override forTable(
		session?: ReadonlyTableSession,
		personas?: TablePersonaRoster
	): TournamentLifelikeTablePolicy {
		const useUnified = this.unified;
		const tournamentBot = useUnified
			? null
			: new NativeTournamentBot(
					{
						kind: 'lifelike',
						heads: this.bundles.heads,
						...(this.bundles.multi ? { multi: this.bundles.multi } : {}),
						...(this.bundles.nine ? { nine: this.bundles.nine } : {}),
						...(this.bundles.nineBase ? { nineBase: this.bundles.nineBase } : {}),
						tau: this.bundles.tau ?? RECOMMENDED_TAU
					},
					{
						addon: this.botAddon,
						session: session ?? null,
						personas: personas ?? null
					}
				);
		return new TournamentLifelikeTablePolicy(
			this.bundles,
			{
				addon: this.lifelikeAddon,
				nativeBot: this.botAddon,
				session: session ?? null,
				personas: personas ?? null
			},
			tournamentBot
		);
	}
}
