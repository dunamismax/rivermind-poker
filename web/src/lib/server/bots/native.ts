// The Rust addon (P9.3a, `crates/rivermind-node`): serving-bundle files mapped,
// and (P5.8) the Rust core's searching heads-up bot.
//
// With RIVERMIND_NATIVE naming the built addon (`pnpm native` writes
// build/native/rivermind.node), `loadBundle` maps every bundle file
// copy-on-write instead of reading it into memory of the server's own: the
// pages are the page cache's, shared by the live server, a release candidate
// and the next restart, and the bots read the same bytes through the same
// typed arrays. Without it (tests, `pnpm dev`) files are read as before. When
// it is set the addon must load: a server that was told to map never quietly
// reads instead.
//
// The same addon carries the searching bot (`search.ts`): `searchOpen` makes
// one table's bot, `searchAct` decides on a thread of the addon's own and
// settles a promise with its answer, and `searchNewHand` starts a hand. The
// requests and answers are JSON (`crates/rivermind-core/src/serve.rs`).

export type MapFile = (path: string) => ArrayBuffer;

/** A table's searching bot, held by the addon. */
export type SearchHandle = object & { readonly __searchHandle: unique symbol };

/** A table's `RiverMind Lifelike` (`piKL`) bot, held by the addon (P10.4). */
export type LifelikeHandle = object & { readonly __lifelikeHandle: unique symbol };

/** A table's multiway searching bot (3-9 seats), held by the addon (P9.14). */
export type MultiwaySearchHandle = object & { readonly __multiwaySearchHandle: unique symbol };

/** A table's unified Rust bot (`ServedBot`, P17.1 / P17.2), held by the addon. */
export type BotHandle = object & { readonly __botHandle: unique symbol };

/** A unified Rust strategy coach (`ServedCoach`, P17.1), held by the addon. */
export type CoachHandle = object & { readonly __coachHandle: unique symbol };

/**
 * Live tournament context passed to `ServedBot` / `ServedLifelike` for ante-aware
 * `<= 25 bb` Malmuth-Harville ICM and bubble play (P17.2, `crates/rivermind-core/src/icm.rs`).
 */
export interface TournamentContext {
	/** Remaining tournament prize ladder (1st, 2nd, 3rd, ...). */
	payouts: number[];
	/**
	 * Alive tournament stacks in chips: seat-aligned with `view.stacks` (`0..seatCount-1`),
	 * optionally followed by alive stacks at other open tables for MTTs.
	 */
	table_stacks: number[];
	/** Tournament-wide average stack in chips, when known. */
	average_stack?: number | null;
	/** Active per-hand ante in chips. */
	ante: number;
}

/** Optional diagnostic metadata emitted by `ServedBot`/`ServedLifelike` when ICM applies (P17.2). */
export interface IcmDecisionMeta {
	applied: boolean;
	mode: string;
	effectiveStackBb: number;
	bubbleFactor: number | null;
	requiredEquity: number | null;
	handEquity: number | null;
	ante: number;
}

export interface NativeSearch {
	searchOpen(bundle: string, settings: string): SearchHandle;
	searchDescribe(bot: SearchHandle): string;
	searchNewHand(bot: SearchHandle): void;
	searchAct(bot: SearchHandle, request: string): Promise<string>;
}

export interface NativeLifelike {
	lifelikeOpen(config: string): LifelikeHandle;
	lifelikeDescribe(bot: LifelikeHandle): string;
	lifelikeNewHand(bot: LifelikeHandle): void;
	lifelikeAct(bot: LifelikeHandle, request: string): Promise<string>;
}

export interface NativeMultiwaySearch {
	multiwaySearchOpen(config: string): MultiwaySearchHandle;
	multiwaySearchDescribe(bot: MultiwaySearchHandle): string;
	multiwaySearchNewHand(bot: MultiwaySearchHandle): void;
	multiwaySearchAct(bot: MultiwaySearchHandle, request: string): Promise<string>;
}

/** Unified Rust bot serving (`ServedBot`, P17.1 / P17.2), supporting optional `TournamentContext`. */
export interface NativeBot {
	botOpen(config: string): BotHandle;
	botDescribe(bot: BotHandle): string;
	botNewHand(bot: BotHandle): void;
	botAct(bot: BotHandle, request: string): Promise<string>;
}

/** One champion slot passed to `coachOpen` (`crates/rivermind-core/src/coach.rs`). */
export interface NativeCoachSlotConfig {
	readonly bundle: string;
	readonly champion: string;
	readonly report?: string | null;
	readonly seats?: number;
	readonly hasSearch?: boolean;
	readonly base?: string;
}

/** Configuration JSON passed to `coachOpen` (`ServedCoach`, P17.1). */
export interface NativeCoachConfig {
	readonly heads?: NativeCoachSlotConfig;
	readonly multi?: NativeCoachSlotConfig;
	readonly nine?: NativeCoachSlotConfig;
}

/** Unified Rust blueprint & solver-backed strategy coach (`ServedCoach`, P17.1). */
export interface NativeCoach {
	coachOpen(config: string): CoachHandle;
	coachDescribe(coach: CoachHandle): string;
	coachAnalyzeDecision(coach: CoachHandle, request: string): Promise<string>;
	coachAnalyzeHand(coach: CoachHandle, request: string): Promise<string>;
}

/** Bounded exact postflop solver and PHH/PokerStars parser via `feltprep-engine` (P15.3). */
export interface NativeCoachSolver {
	coachSolvePostflop(request: string): Promise<string>;
	parseHandHistory(input: string): Promise<string>;
}

export interface CoachTournamentInput {
	payouts: number[];
	stacks: number[];
	seats: [number, number];
}

export interface PostflopCoachRequest {
	board: string;
	oop_range: string;
	ip_range: string;
	starting_pot: number;
	effective_stack: number;
	big_blind?: number;
	line?: string | null;
	hero_cards?: string | null;
	hero_action?: string | null;
	bet_sizes?: number[] | null;
	raise_sizes?: number[] | null;
	raise_cap?: number | null;
	allin_threshold?: number | null;
	max_iterations?: number | null;
	target_exploitability?: number | null;
	time_limit_ms?: number | null;
	tournament?: CoachTournamentInput | null;
}

export interface CoachActionSummary {
	index: number;
	label: string;
	text: string;
	short_code: string;
	amount_to: number | null;
	percent_of_pot: number | null;
	range_frequency: number;
	hero_frequency: number | null;
	hero_ev_chips: number | null;
	hero_ev_bb: number | null;
	hero_ev_loss_bb: number | null;
	hero_ev_loss_pct_of_pot: number | null;
	grade: string | null;
}

export interface ChosenActionEval {
	action_index: number;
	label: string;
	short_code: string;
	frequency: number;
	ev_chips: number;
	ev_bb: number;
	ev_loss_bb: number;
	ev_loss_pct_of_pot: number;
	grade: string;
}

export interface HeroComboCoach {
	cards: string;
	hand_class: string;
	reach: number;
	equity: number | null;
	eqr: number | null;
	ev_chips: number | null;
	ev_bb: number | null;
	best_ev_chips: number | null;
	best_ev_bb: number | null;
	best_action_index: number | null;
	made_hand: string;
	draws: string[];
	chosen_action: ChosenActionEval | null;
}

export interface RangeMatrixCell {
	row: number;
	col: number;
	label: string;
	combo_count: number;
	reach: number;
	action_freqs: number[] | null;
	ev_chips: number | null;
	ev_bb: number | null;
	equity: number | null;
}

export interface PostflopCoachResponse {
	street: string;
	board: string[];
	node_id: number;
	line: string;
	line_matched: boolean;
	acting_player: number;
	acting_position: string;
	pot: number;
	effective_stack: number;
	stacks: [number, number];
	big_blind: number;
	payoff_unit: string;
	iterations: number;
	exploitability_pct_of_pot: number;
	reached_target: boolean;
	timed_out: boolean;
	elapsed_ms: number;
	range_equity: number | null;
	opponent_range_equity: number | null;
	range_ev_chips: number | null;
	range_ev_bb: number | null;
	range_eqr: number | null;
	actions: CoachActionSummary[];
	hero: HeroComboCoach | null;
	range_matrix: RangeMatrixCell[];
}

export interface ParsedActionEntry {
	street: string;
	player: string;
	kind: string;
	amount: number | null;
	all_in: boolean;
}

export interface ParsedSeatSummary {
	seat_number: number;
	name: string;
	position: string;
	starting_stack: number;
	hole_cards: string | null;
	is_hero: boolean;
}

export interface SuggestedRanges {
	oop_range: string;
	ip_range: string;
	note?: string;
}

export interface ImportedSpotSummary {
	street: string;
	board: string;
	board_cards: string[];
	active_players: number;
	solvable_heads_up: boolean;
	unsolvable_reason: string | null;
	oop_position: string | null;
	ip_position: string | null;
	oop_player: string | null;
	ip_player: string | null;
	starting_pot_raw: number;
	effective_stack_raw: number;
	starting_pot_bb: number | null;
	effective_stack_bb: number | null;
	pot_type: string;
	preflop_aggressor: string;
	suggested_ranges: SuggestedRanges | null;
	street_summary: string;
}

export interface ParsedHandSummary {
	format: string;
	hand_id: string | null;
	table_name: string | null;
	is_tournament: boolean;
	unit_kind: string;
	currency: string | null;
	small_blind: number | null;
	big_blind: number | null;
	ante: number | null;
	player_count: number;
	hero_name: string | null;
	hero_cards: string | null;
	pot_type: string;
	board: string[];
	seats: ParsedSeatSummary[];
	actions: ParsedActionEntry[];
	spots: ImportedSpotSummary[];
	warnings: string[];
}

export interface NativeAddon
	extends
		NativeSearch,
		NativeLifelike,
		NativeMultiwaySearch,
		NativeBot,
		NativeCoach,
		NativeCoachSolver {
	map: MapFile;
}

let loaded: { path: string; addon: Partial<NativeAddon> } | null = null;

function load(path: string): Partial<NativeAddon> {
	if (loaded?.path === path) return loaded.addon;
	const module = { exports: {} as Partial<NativeAddon> };
	try {
		process.dlopen(module, path);
	} catch (error) {
		throw new Error(`RIVERMIND_NATIVE names ${path}, which Node cannot load: ${error}`, {
			cause: error
		});
	}
	if (typeof module.exports.map !== 'function') {
		throw new Error(`${path} is not RiverMind's addon: it has no map()`);
	}
	loaded = { path, addon: module.exports };
	return module.exports;
}

/** The addon's `map`, or null when RIVERMIND_NATIVE is unset. */
export function nativeMap(env: NodeJS.ProcessEnv = process.env): MapFile | null {
	const path = env.RIVERMIND_NATIVE;
	if (!path) return null;
	return load(path).map as MapFile;
}

/** The addon's searching bot, or null when RIVERMIND_NATIVE is unset. */
export function nativeSearch(env: NodeJS.ProcessEnv = process.env): NativeSearch | null {
	const path = env.RIVERMIND_NATIVE;
	if (!path) return null;
	const addon = load(path);
	for (const name of ['searchOpen', 'searchDescribe', 'searchNewHand', 'searchAct'] as const) {
		if (typeof addon[name] !== 'function') {
			throw new Error(`${path} is an addon without the searching bot: it has no ${name}()`);
		}
	}
	return addon as NativeSearch;
}

/** The addon's `RiverMind Lifelike` (`piKL`) bot, or null when RIVERMIND_NATIVE is unset. */
export function nativeLifelike(env: NodeJS.ProcessEnv = process.env): NativeLifelike | null {
	const path = env.RIVERMIND_NATIVE;
	if (!path) return null;
	const addon = load(path);
	for (const name of [
		'lifelikeOpen',
		'lifelikeDescribe',
		'lifelikeNewHand',
		'lifelikeAct'
	] as const) {
		if (typeof addon[name] !== 'function') {
			throw new Error(`${path} is an addon without RiverMind Lifelike: it has no ${name}()`);
		}
	}
	return addon as NativeLifelike;
}

/** The addon's multiway searching bot (P9.14), or null when RIVERMIND_NATIVE is unset. */
export function nativeMultiwaySearch(
	env: NodeJS.ProcessEnv = process.env
): NativeMultiwaySearch | null {
	const path = env.RIVERMIND_NATIVE;
	if (!path) return null;
	const addon = load(path);
	for (const name of [
		'multiwaySearchOpen',
		'multiwaySearchDescribe',
		'multiwaySearchNewHand',
		'multiwaySearchAct'
	] as const) {
		if (typeof addon[name] !== 'function') {
			throw new Error(
				`${path} is an addon without the multiway searching bot: it has no ${name}()`
			);
		}
	}
	return addon as NativeMultiwaySearch;
}

/**
 * The addon's unified `ServedBot` (P17.1 / P17.2, supporting `TournamentContext` ICM),
 * or null when RIVERMIND_NATIVE is unset or an older addon build lacks these exports.
 */
export function nativeBot(env: NodeJS.ProcessEnv = process.env): NativeBot | null {
	const path = env.RIVERMIND_NATIVE;
	if (!path) return null;
	let addon: Partial<NativeAddon>;
	try {
		addon = load(path);
	} catch {
		return null;
	}
	for (const name of ['botOpen', 'botDescribe', 'botNewHand', 'botAct'] as const) {
		if (typeof addon[name] !== 'function') return null;
	}
	return addon as NativeBot;
}

/**
 * The addon's unified `ServedCoach` (P17.1), backed by the shared `Arc<ServingBundle>`
 * pool, or null when RIVERMIND_NATIVE is unset or an older addon build lacks these exports.
 */
export function nativeCoach(env: NodeJS.ProcessEnv = process.env): NativeCoach | null {
	const path = env.RIVERMIND_NATIVE;
	if (!path) return null;
	let addon: Partial<NativeAddon>;
	try {
		addon = load(path);
	} catch {
		return null;
	}
	for (const name of [
		'coachOpen',
		'coachDescribe',
		'coachAnalyzeDecision',
		'coachAnalyzeHand'
	] as const) {
		if (typeof addon[name] !== 'function') return null;
	}
	return addon as NativeCoach;
}

/**
 * The addon's `feltprep-engine` postflop solver & hand-history parser (P15.3),
 * or null when RIVERMIND_NATIVE is unset or an older addon build lacks these exports.
 */
export function nativeCoachSolver(env: NodeJS.ProcessEnv = process.env): NativeCoachSolver | null {
	const path = env.RIVERMIND_NATIVE;
	if (!path) return null;
	let addon: Partial<NativeAddon>;
	try {
		addon = load(path);
	} catch {
		return null;
	}
	if (
		typeof addon.coachSolvePostflop !== 'function' ||
		typeof addon.parseHandHistory !== 'function'
	) {
		return null;
	}
	return addon as NativeCoachSolver;
}

/** Run `coachSolvePostflop` via the native addon, returning null when unavailable. */
export async function solvePostflopNative(
	request: PostflopCoachRequest,
	addon: NativeCoachSolver | null = nativeCoachSolver()
): Promise<PostflopCoachResponse | null> {
	if (addon === null) return null;
	const raw = await addon.coachSolvePostflop(JSON.stringify(request));
	return JSON.parse(raw) as PostflopCoachResponse;
}

/** Parse external PHH or PokerStars hand text via the native addon, returning null when unavailable. */
export async function parseHandHistoryNative(
	input: string,
	addon: NativeCoachSolver | null = nativeCoachSolver()
): Promise<ParsedHandSummary | null> {
	if (addon === null) return null;
	const raw = await addon.parseHandHistory(input);
	return JSON.parse(raw) as ParsedHandSummary;
}
