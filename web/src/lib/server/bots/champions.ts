// The champions and bots the site serves (P5.7a, P17.1, D-32(4)):
//
// Thin typed wrappers over unified Rust `ServedBot` (`crates/rivermind-core/src/serve.rs`)
// and `ServedCoach` (`coach.rs`) via `rivermind-node`, backed by one shared
// `Arc<ServingBundle>` memory-mapped pool with zero Node-side `trees.json` parsing.
//
// Every bundle is verified against `src/lib/champions.json` before opening, and
// Rust's `ServingBundle::open(path, true)` hashes every file on disk against the
// bundle's `manifest.json` so the server never plays a strategy other than the
// one whose evaluation its label links to (D-7).

import { createHash } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { Action, type ActionKind } from '../engine/state.ts';
import type { SeatView } from '../engine/view.ts';
import type { BotThinkContext } from '../table/pace.ts';
import type { BotPolicy } from '../table/runner.ts';
import builtIn from '../../champions.json' with { type: 'json' };
import {
	LIFELIKE,
	LifelikePolicy,
	RECOMMENDED_TAU,
	serializeSessionSnapshot,
	TableLifelikePolicy,
	type LifelikeBundles
} from './lifelike.ts';
import {
	nativeBot,
	nativeCoach,
	nativeMultiwaySearch,
	requireNativeBot,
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
import { BundleError, PythonRandom, type BotRandom, type Policy, type Stats } from './rng.ts';
import {
	MultiwaySearchPolicy,
	SearchPolicy,
	type MultiwaySearchSettings,
	type SearchSettings
} from './search.ts';
import type { ReadonlyTableSession } from './session-tracker.ts';

/** The bot kind that plays a format's champion. */
export const HARD = 'hard';
/** The bot kind that plays RiverMind Medium. */
export const MEDIUM = 'medium';
/** Legacy recorded share checked on `champion.levels.medium.share`. */
export const MEDIUM_SHARE = 0.5;
/** Maximum seat count of a nine-seat format. */
export const NINE_SEATS = 9;
/** Bundle manifest `kind` for format 1 / 2 serving bundles. */
export const BUNDLE_KIND = 'rivermind-serving-bundle';
/** Bundle manifest `kind` for legacy `9max-o1` early-seat tables. */
export const NINE_BUNDLE_KIND = 'rivermind-nine-bundle';
export { LIFELIKE, LifelikePolicy, RECOMMENDED_TAU, type LifelikeBundles };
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
	override?: { by: string; note: string; lbr_waived: boolean };
	pinned?: { by: string; note: string; champion: string; champion_abstraction: string };
	levels?: { medium?: ChampionLevel; search?: ChampionSearch | ChampionMultiwaySearch };
}

/** A difficulty level made from a champion, and its own published evaluation. */
export interface ChampionLevel {
	share: number;
	recorded: string;
	evaluation: ChampionEvaluation;
}

/** Recorded PBS value network metadata attached to a search level (P9.6, P17.3). */
export interface RecordedValueNet {
	file: string;
	format: string;
	parameters: number;
	sha256: string;
}

/** Real-time search on a heads-up champion's served bundle (P5.8, P9.6, P17.3). */
export interface ChampionSearch {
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
	settings: RecordedSearchSettings;
	value_net?: RecordedValueNet;
	flop_value_net?: RecordedValueNet;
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

export function searchSettingsOf(
	recorded: RecordedSearchSettings,
	timeLimitMs: number | null,
	valueNets?: {
		valueNet?: string;
		valueNetSha256?: string;
		flopValueNet?: string;
		flopValueNetSha256?: string;
	}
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
				}),
		...(valueNets?.valueNet ? { valueNet: valueNets.valueNet } : {}),
		...(valueNets?.valueNetSha256 ? { valueNetSha256: valueNets.valueNetSha256 } : {}),
		...(valueNets?.flopValueNet ? { flopValueNet: valueNets.flopValueNet } : {}),
		...(valueNets?.flopValueNetSha256 ? { flopValueNetSha256: valueNets.flopValueNetSha256 } : {})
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

/** Multiway real-time depth-limited search on a 9-seat champion's served bundle (P9.14). */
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

export function isMultiwaySearchLevel(
	level: ChampionSearch | ChampionMultiwaySearch | undefined
): level is ChampionMultiwaySearch {
	return level?.level === 'multiway-search';
}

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

/** Each searched decision's limit when served: past it the bot plays its blueprint (P5.8). */
export const SEARCH_TIME_LIMIT_MS = 2000;

/** Each multiway searched decision's hard serving limit (P9.14). */
export const MULTIWAY_SEARCH_TIME_LIMIT_MS = 1500;

export function openSearch(
	path: string,
	search: ChampionSearch,
	options: {
		timeLimitMs?: number | null;
		addon?: NativeSearch;
		valueNetPath?: string;
		flopValueNetPath?: string;
	} = {}
): SearchPolicy {
	const timeLimitMs =
		options.timeLimitMs === undefined ? SEARCH_TIME_LIMIT_MS : options.timeLimitMs;
	const valueNets: {
		valueNet?: string;
		valueNetSha256?: string;
		flopValueNet?: string;
		flopValueNetSha256?: string;
	} = {};
	if (search.value_net) {
		valueNets.valueNet = options.valueNetPath ?? join(dirname(path), search.value_net.file);
		valueNets.valueNetSha256 = search.value_net.sha256;
	}
	if (search.flop_value_net) {
		valueNets.flopValueNet =
			options.flopValueNetPath ?? join(dirname(path), search.flop_value_net.file);
		valueNets.flopValueNetSha256 = search.flop_value_net.sha256;
	}
	const policy = new SearchPolicy(path, searchSettingsOf(search.settings, timeLimitMs, valueNets), {
		name: HARD,
		...(options.addon ? { addon: options.addon } : {})
	});
	const described = policy.describe();
	delete described.time_limit_ms;
	const describedVn = described.value_net as
		{ format?: string; parameters?: number; sha256?: string } | undefined;
	delete described.value_net;
	const describedFvn = described.flop_value_net as
		{ format?: string; parameters?: number; sha256?: string } | undefined;
	delete described.flop_value_net;
	if (canonical(described) !== canonical(search.settings)) {
		throw new BundleError(
			`the searching bot plays ${canonical(described)}, not the recorded ${canonical(search.settings)}`
		);
	}
	if (search.value_net) {
		const expected = {
			format: search.value_net.format,
			parameters: search.value_net.parameters,
			sha256: search.value_net.sha256
		};
		if (canonical(describedVn) !== canonical(expected)) {
			throw new BundleError(
				`the searching bot loaded value net ${canonical(describedVn)}, not the recorded ${canonical(expected)}`
			);
		}
	} else if (describedVn !== undefined) {
		throw new BundleError('the searching bot loaded an unexpected value net');
	}
	if (search.flop_value_net) {
		const expected = {
			format: search.flop_value_net.format,
			parameters: search.flop_value_net.parameters,
			sha256: search.flop_value_net.sha256
		};
		if (canonical(describedFvn) !== canonical(expected)) {
			throw new BundleError(
				`the searching bot loaded flop value net ${canonical(describedFvn)}, not the recorded ${canonical(expected)}`
			);
		}
	} else if (describedFvn !== undefined) {
		throw new BundleError('the searching bot loaded an unexpected flop value net');
	}
	return policy;
}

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

/** Where a champion's PBS value network file is kept under a models directory (`P9.6`, `P17.3`). */
export function valueNetPath(models: string, champion: Champion, file = 'value-net.json'): string {
	return join(models, champion.name, file);
}

function seatsForAbstraction(name: string | undefined): number | null {
	if (!name) return null;
	if (name.startsWith('hu-')) return 2;
	if (name.startsWith('6max-')) return 6;
	if (name.startsWith('9max-')) return 9;
	return null;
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

export type ChampionBundleRef = VerifiedBundleRef;
export type NineBundleRef = VerifiedBundleRef;

/** All champion bundles are native-only under D-32(4). */
export function isNativeOnlyBundle(bundle: VerifiedBundleRef): bundle is VerifiedBundleRef {
	return bundle.nativeOnly === true;
}

/** Whether a nine-seat bundle is a legacy `9max-o1` early-table bundle (`early.u8`). */
export function isEarlyNineRef(bundle: VerifiedBundleRef): boolean {
	return bundle.isEarlyNine;
}

/** A champion and its checked bundle reference. */
export interface LoadedChampion {
	champion: Champion;
	bundle: VerifiedBundleRef;
}

/** A nine-seat champion and its checked bundle reference (legacy `early.u8` or native 9-seat graph). */
export interface LoadedNine {
	champion: Champion;
	bundle: VerifiedBundleRef;
	base?: VerifiedBundleRef;
}

/**
 * Verify a champion's `manifest.json` against `champions.json` without parsing
 * `trees.json` in Node (P17.1). Caller opens it through Rust (`ServedBot::open`),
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
	const seats = seatsForAbstraction(manifest.abstraction) ?? champion.seats;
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
	// Hash early.u8 on disk (36 KB) so any tampering after export is refused immediately (D-7).
	for (const [name, expected] of Object.entries(wanted)) {
		let actual: string;
		try {
			actual = createHash('sha256')
				.update(readFileSync(join(path, name)))
				.digest('hex');
		} catch (error) {
			throw new BundleError(`${path}/${name} could not be read: ${error}`, { cause: error });
		}
		if (actual !== expected) {
			throw new BundleError(`${path}/${name} does not match the registered SHA-256`);
		}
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

/** Verify a champion's manifest and hash every file on disk via Rust's `ServingBundle::open`. */
export function loadChampion(
	models: string,
	champion: Champion,
	addon: NativeBot = requireNativeBot()
): VerifiedBundleRef {
	const ref = verifyChampionManifest(models, champion);
	const slot = ref.seats === 2 ? 'heads' : ref.seats === 6 ? 'multi' : 'nine';
	try {
		addon.botOpen(JSON.stringify({ kind: 'hard', [slot]: ref.path }));
	} catch (error) {
		throw new BundleError(
			`${ref.path} failed Rust bundle verification for ${champion.name}: ${error}`,
			{ cause: error }
		);
	}
	return ref;
}

/** Verify a legacy nine-seat early-table champion and hash `early.u8` + base bundle via Rust. */
export function loadNineChampion(
	models: string,
	champion: Champion,
	six: { champion: { name: string }; bundle: VerifiedBundleRef },
	addon: NativeBot = requireNativeBot()
): VerifiedBundleRef {
	const ref = verifyNineManifest(models, champion, six.champion.name);
	try {
		addon.botOpen(JSON.stringify({ kind: 'hard', nine: ref.path, nineBase: six.bundle.path }));
	} catch (error) {
		throw new BundleError(
			`${ref.path} failed Rust nine-seat bundle verification for ${champion.name}: ${error}`,
			{ cause: error }
		);
	}
	return ref;
}

/** Verify the six-seat bundle a legacy nine-seat champion builds on via Rust. */
export function loadNineBase(
	models: string,
	champion: Champion,
	addon: NativeBot = requireNativeBot()
): VerifiedBundleRef {
	const ref = verifyNineBaseManifest(models, champion);
	try {
		addon.botOpen(JSON.stringify({ kind: 'hard', multi: ref.path }));
	} catch (error) {
		throw new BundleError(`${ref.path} failed Rust base bundle verification: ${error}`, {
			cause: error
		});
	}
	return ref;
}

/** The fewest players dealt in that a multiway champion plays; two is heads-up. */
export const MULTIWAY_LEAST = 3;

/** Simple bot kind served by unified Rust `ServedBot` (`P17.1`). */
export type NativeSimpleBotKind =
	'random' | 'calling_station' | 'heuristic' | 'heuristic_v1' | 'min_bettor' | 'shover';

/** Configuration for opening a unified Rust `ServedBot` (`P17.1` / `P17.2`). */
export interface NativeTournamentConfig {
	readonly kind: 'hard' | 'medium' | 'medium_v1' | 'lifelike' | NativeSimpleBotKind;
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

	/** Decide using Rust `ServedBot` (with optional `TournamentContext`). */
	async act(
		view: SeatView,
		rng: BotRandom = new PythonRandom(0n),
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
 * Thin typed wrapper for simple bots (`random`, `calling_station`, `heuristic`,
 * `heuristic_v1`, `min_bettor`, `shover`) served by unified Rust `ServedBot` (P17.1).
 */
export class NativeSimpleBotPolicy implements BotPolicy, Policy {
	readonly name: NativeSimpleBotKind;
	private readonly addon: NativeBot;
	private readonly bot: NativeTournamentBot;

	constructor(kind: NativeSimpleBotKind, addon: NativeBot = requireNativeBot()) {
		this.name = kind;
		this.addon = addon;
		this.bot = new NativeTournamentBot({ kind }, { addon });
		this.bot.describe();
	}

	newHand(): void {
		this.bot.newHand();
	}

	forTable(): NativeSimpleBotPolicy {
		return new NativeSimpleBotPolicy(this.name, this.addon);
	}

	async act(view: SeatView, rng: BotRandom = new PythonRandom(0n)): Promise<Action> {
		const native = await this.bot.act(view, rng, null);
		if (native !== null) return native;
		throw new Error(`${this.name} draws from a PythonRandom when served natively`);
	}
}

export class RandomPolicy extends NativeSimpleBotPolicy {
	constructor(addon?: NativeBot) {
		super('random', addon);
	}
}

export class CallingStationPolicy extends NativeSimpleBotPolicy {
	constructor(addon?: NativeBot) {
		super('calling_station', addon);
	}
}

export class HeuristicPolicy extends NativeSimpleBotPolicy {
	constructor(addon?: NativeBot) {
		super('heuristic', addon);
	}
}

export class HeuristicV1Policy extends NativeSimpleBotPolicy {
	constructor(addon?: NativeBot) {
		super('heuristic_v1', addon);
	}
}

export class MinBetPolicy extends NativeSimpleBotPolicy {
	constructor(addon?: NativeBot) {
		super('min_bettor', addon);
	}
}

export class ShovePolicy extends NativeSimpleBotPolicy {
	constructor(addon?: NativeBot) {
		super('shover', addon);
	}
}

/** Simple bots (`random`, `calling_station`, `heuristic`) routed through unified Rust `ServedBot` (P17.1). */
export function defaultNativeBots(
	addon: NativeBot = requireNativeBot()
): Record<string, BotPolicy> {
	return {
		random: new RandomPolicy(addon),
		calling_station: new CallingStationPolicy(addon),
		heuristic: new HeuristicPolicy(addon)
	};
}

/** Default simple bots (`random`, `calling_station`, `heuristic`) backed by Rust `ServedBot`. */
export const defaultBots = defaultNativeBots;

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
	lastSearched = false;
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

	async act(view: SeatView, rng: BotRandom = new PythonRandom(0n)): Promise<Action> {
		const dealt = view.seatOrder.length;
		if (!this.plays(dealt)) throw new Error(`${this.name} has no model for ${dealt} players`);
		if (!(rng instanceof PythonRandom)) {
			throw new Error('RiverMind Hard draws from a PythonRandom when served natively');
		}
		if (this.nineSearch !== null && this.isNineHand(dealt)) {
			const action = await this.nineSearch.act(view, rng);
			this.lastProbabilities = this.nineSearch.lastProbabilities;
			this.lastSearched = this.nineSearch.lastSearched;
			this.lastIcm = null;
			return action;
		}
		const action = await this.mainBot.act(view, rng, null);
		if (action === null) throw new Error('unified Rust Hard bot is unavailable');
		this.lastProbabilities = this.mainBot.lastProbabilities;
		this.lastSearched = this.mainBot.lastSearched;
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
				this.lastSearched = this.nineTournamentBot.lastSearched;
				this.lastIcm = this.nineTournamentBot.lastIcm;
				return action;
			}
		}
		const action = await this.mainBot.act(view, rng, tournament);
		if (action === null) throw new Error('unified Rust Hard bot is unavailable');
		this.lastProbabilities = this.mainBot.lastProbabilities;
		this.lastSearched = this.mainBot.lastSearched;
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
				: nine.bundle.seats
			: multi!.champion.seats;
	for (let n = MULTIWAY_LEAST; n <= most; n++) seats.push(n);
	return seats;
}

/**
 * RiverMind Hard backed by unified Rust `ServedBot` + shared `Arc<ServingBundle>` (P17.1),
 * with optional HU real-time search (P5.8) and 9-max `MultiwaySearchPolicy` (P9.14).
 */
export class ChampionPolicy implements BotPolicy {
	readonly name = HARD;
	readonly champion: Champion;
	readonly bundle: VerifiedBundleRef;
	readonly multi: LoadedChampion | null;
	readonly nine: LoadedNine | null;
	readonly search: SearchPolicy | null;
	readonly nineSearch: MultiwaySearchPolicy | null;
	readonly unified = true;
	private readonly addon: NativeBot;
	private readonly coachAddon: NativeCoach | null | undefined;
	private coachCache: { addon: NativeCoach; handle: CoachHandle } | null | undefined;
	private readonly shared: NativeHardTablePolicy;

	constructor(
		champion: Champion,
		bundle: VerifiedBundleRef,
		multi: LoadedChampion | null = null,
		nine: LoadedNine | null = null,
		search: SearchPolicy | null = null,
		options: {
			nativeBot?: NativeBot | null;
			nativeCoach?: NativeCoach | null;
			nineSearch?: MultiwaySearchPolicy | null;
		} = {}
	) {
		this.champion = champion;
		this.bundle = bundle;
		this.multi = multi;
		this.nine = nine === null ? null : isEarlyNineRef(nine.bundle) && multi === null ? null : nine;
		this.search = search;
		this.nineSearch = options.nineSearch ?? null;
		this.addon = options.nativeBot ?? requireNativeBot();
		this.coachAddon = options.nativeCoach;
		this.shared = this.forTable();
	}

	/** The table sizes it plays. */
	get seats(): number[] {
		return seatsFor(this.multi, this.nine);
	}

	act(view: SeatView, rng: BotRandom = new PythonRandom(0n)): Promise<Action> {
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
							seats: isEarlyNineRef(this.nine.bundle) ? NINE_SEATS : this.nine.bundle.seats,
							hasSearch: this.nineSearch !== null,
							...(this.nine.base ? { base: this.nine.base.path } : {})
						}
					}
				: {})
		};
	}

	/** Shared unified Rust `ServedCoach` handle backed by the process-wide `Arc<ServingBundle>` pool. */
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

	/** Per-table policy with its own hand memory and strictly in-memory table session reads. */
	forTable(session?: ReadonlyTableSession): NativeHardTablePolicy {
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
		return new NativeHardTablePolicy({
			seats: this.seats,
			multiSeats: this.multi ? this.multi.champion.seats : 0,
			hasNine: this.nine !== null,
			nineMostSeats:
				this.nine === null
					? 0
					: isEarlyNineRef(this.nine.bundle)
						? NINE_SEATS
						: this.nine.bundle.seats,
			mainBot,
			nineSearch: this.nineSearch ? this.nineSearch.forTable(session) : null,
			nineTournamentBot
		});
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
 * Per-table RiverMind Medium routed directly through unified Rust `ServedBot` (`kind: 'medium'`,
 * P17.1), backed by the shared `Arc<ServingBundle>` memory-mapped pool.
 */
export class NativeMediumTablePolicy implements BotPolicy {
	readonly name = MEDIUM;
	readonly seats: number[];
	private readonly bot: NativeTournamentBot;
	lastProbabilities: number[] | null = null;
	lastStrong: boolean | null = null;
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

	async act(view: SeatView, rng: BotRandom = new PythonRandom(0n)): Promise<Action> {
		const dealt = view.seatOrder.length;
		if (!this.plays(dealt)) throw new Error(`${this.name} has no model for ${dealt} players`);
		if (!(rng instanceof PythonRandom)) {
			throw new Error('RiverMind Medium draws from a PythonRandom when served natively');
		}
		const action = await this.bot.act(view, rng, null);
		if (action === null) throw new Error('unified Rust Medium bot is unavailable');
		this.lastProbabilities = this.bot.lastProbabilities;
		this.lastStrong = this.bot.lastStrong;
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
		this.lastStrong = this.bot.lastStrong;
		this.lastIcm = this.bot.lastIcm;
		return action;
	}
}

/**
 * Shared server-level RiverMind Medium backed by unified Rust `ServedBot` (`P17.1`),
 * backed by the shared `Arc<ServingBundle>` memory-mapped pool with zero Node-side `trees.json`.
 */
export class MediumPolicy implements BotPolicy {
	readonly name = MEDIUM;
	readonly champion: Champion;
	readonly bundle: VerifiedBundleRef;
	readonly multi: LoadedChampion | null;
	readonly nine: LoadedNine | null;
	readonly unified = true;
	private readonly addon: NativeBot;
	private readonly shared: NativeMediumTablePolicy;

	constructor(
		champion: Champion,
		bundle: VerifiedBundleRef,
		multi: LoadedChampion | null = null,
		nine: LoadedNine | null = null,
		options: { nativeBot?: NativeBot | null } = {}
	) {
		this.champion = champion;
		this.bundle = bundle;
		this.multi = multi;
		this.nine = nine === null ? null : isEarlyNineRef(nine.bundle) && multi === null ? null : nine;
		this.addon = options.nativeBot ?? requireNativeBot();
		this.shared = this.forTable();
	}

	/** Whether the registry or P10.2 evaluation records a Medium for `champion` that this server plays. */
	static recorded(champion: Champion): boolean {
		return (
			COHERENT_MEDIUM_EVALUATED.has(champion.name) ||
			champion.levels?.medium?.share === MEDIUM_SHARE
		);
	}

	get seats(): number[] {
		return seatsFor(this.multi, this.nine);
	}

	act(view: SeatView, rng: BotRandom = new PythonRandom(0n)): Promise<Action> {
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

export { MediumPolicy as NativeMediumPolicy };

/**
 * Per-table `RiverMind Lifelike` wrapper (P17.1, P17.2): routes both cash and
 * tournament ICM play through unified Rust `ServedBot` (`kind: 'lifelike'`).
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
