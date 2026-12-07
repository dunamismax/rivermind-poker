// Extended strategy trainer, feltprep-engine solver breakdown, 13x13 range heatmap,
// 10-pack SM-2 drills, Automated Leak Finder and ephemeral external hand import helpers
// (P15.3). Kept separate from `coach.ts` so every P8.6/P10.6 constant and function held
// by `ios-display.spec.ts` remains unchanged.

import type {
	ActionKind,
	ActionRecord,
	Card,
	CoachAdvice,
	CoachBotMix,
	CoachRating,
	CoachVerdict,
	HandCoachResponse,
	HandDetail,
	HandSeat,
	Post,
	Street,
	Suit
} from '../protocol-v2.ts';
import { formatProb } from './coach.ts';

/** Supported practice table seat counts (P15.3). */
export const PRACTICE_SEAT_COUNTS = [2, 6, 9] as const;
export type PracticeSeatCount = (typeof PRACTICE_SEAT_COUNTS)[number];

/** Supported practice stack depths in big blinds (P15.3). */
export const PRACTICE_STACK_BBS = [20, 40, 100, 200] as const;
export type PracticeStackBb = (typeof PRACTICE_STACK_BBS)[number];

/** All 10 strategy drill IDs: original 4 (P10.6) + 6 new packs (P15.3). */
export const ALL_DRILL_IDS = [
	'preflop_open',
	'facing_3bet',
	'short_stack',
	'river_bluff_catch',
	'cbet_ip',
	'facing_cbet',
	'bb_defense',
	'turn_barrel',
	'squeeze_spot',
	'icm_short_stack'
] as const;
export type AllDrillId = (typeof ALL_DRILL_IDS)[number];

export function isAllDrillId(value: unknown): value is AllDrillId {
	return typeof value === 'string' && (ALL_DRILL_IDS as readonly string[]).includes(value);
}

export interface DrillPackMeta {
	readonly id: AllDrillId;
	readonly title: string;
	readonly shortTitle: string;
	readonly summary: string;
	readonly focus: string;
	readonly default_seats: PracticeSeatCount;
	readonly supported_seats: readonly PracticeSeatCount[];
	readonly default_stack_bb: number;
}

export const ALL_DRILLS: readonly DrillPackMeta[] = [
	{
		id: 'preflop_open',
		title: 'Preflop opening',
		shortTitle: 'Preflop opens',
		summary: 'Choose open-raises, limps and folds with clean sizing across positions.',
		focus: 'Position, hand selection and +1 BB per limper sizing.',
		default_seats: 2,
		supported_seats: [2, 6, 9],
		default_stack_bb: 100
	},
	{
		id: 'facing_3bet',
		title: 'Facing a 3-bet',
		shortTitle: 'Facing 3-bets',
		summary: 'Defend, 4-bet or fold after your open raise gets re-raised preflop.',
		focus: 'Position, suited playability and defending without over-folding.',
		default_seats: 2,
		supported_seats: [2, 6, 9],
		default_stack_bb: 100
	},
	{
		id: 'short_stack',
		title: 'Short-stack push/fold',
		shortTitle: 'Short-stack',
		summary: 'Play 15 BB effective stacks where shove-or-fold math dominates.',
		focus: 'All-in equity, pot odds and folding equity at shallow depth.',
		default_seats: 2,
		supported_seats: [2, 6],
		default_stack_bb: 15
	},
	{
		id: 'river_bluff_catch',
		title: 'River bluff-catching',
		shortTitle: 'River calls',
		summary: 'Face a meaningful river bet on a completed 5-card board.',
		focus: 'Pot odds, blockers and defending enough bluff-catchers.',
		default_seats: 2,
		supported_seats: [2, 6],
		default_stack_bb: 100
	},
	{
		id: 'cbet_ip',
		title: 'Flop C-bet in position',
		shortTitle: 'Flop C-bet IP',
		summary: 'You raised preflop in position and the Big Blind checked the flop to you.',
		focus: 'Board texture, range advantage, value vs semi-bluff sizing and check-backs.',
		default_seats: 2,
		supported_seats: [2, 6],
		default_stack_bb: 100
	},
	{
		id: 'facing_cbet',
		title: 'Facing a flop C-bet',
		shortTitle: 'Facing C-bet',
		summary: 'You defended the Big Blind and now face a continuation bet on the flop.',
		focus: 'Minimum defense frequency, floating in/out of position and check-raising draws.',
		default_seats: 2,
		supported_seats: [2, 6],
		default_stack_bb: 100
	},
	{
		id: 'bb_defense',
		title: 'Big Blind defense',
		shortTitle: 'BB defense',
		summary: 'Face a late-position open raise from the Big Blind with discounted pot odds.',
		focus: 'Defending wide enough vs steals with calls and polarized 3-bets.',
		default_seats: 6,
		supported_seats: [2, 6, 9],
		default_stack_bb: 100
	},
	{
		id: 'turn_barrel',
		title: 'Turn second barrel',
		shortTitle: 'Turn barrel',
		summary: 'Your flop continuation bet was called and your opponent checks the turn.',
		focus: 'Selecting strong value and equity-driven turn barrels vs checking back.',
		default_seats: 2,
		supported_seats: [2, 6],
		default_stack_bb: 100
	},
	{
		id: 'squeeze_spot',
		title: 'Preflop squeeze spot',
		shortTitle: 'Squeeze',
		summary: 'An early open and a cold-call create dead money before action reaches you.',
		focus: '3-bet squeeze sizing with strong value hands and blocker semi-bluffs.',
		default_seats: 6,
		supported_seats: [6, 9],
		default_stack_bb: 100
	},
	{
		id: 'icm_short_stack',
		title: 'ICM short-stack pressure',
		shortTitle: 'ICM short-stack',
		summary: '12 BB stacks with antes in a tournament-style bubble pressure spot.',
		focus: 'Ante-adjusted push/fold thresholds and tighter calling ranges under ICM.',
		default_seats: 6,
		supported_seats: [2, 6, 9],
		default_stack_bb: 12
	}
];

export const DRILL_PACK_BY_ID: Readonly<Record<AllDrillId, DrillPackMeta>> = Object.fromEntries(
	ALL_DRILLS.map((pack) => [pack.id, pack])
) as Readonly<Record<AllDrillId, DrillPackMeta>>;

/** Extended practice request supporting 2/6/9 seats and 20/40/100/200 BB (P15.3). */
export interface ExtendedPracticeRequest {
	bot?: string | null;
	seats?: PracticeSeatCount | null;
	stack_bb?: PracticeStackBb | null;
}

/** Extended practice setup request supporting all 10 drills and 2/6/9 seats (P15.3). */
export interface ExtendedPracticeSetupRequest {
	kind: 'replay' | 'drill';
	bot?: string | null;
	hand_id?: string | null;
	action_index?: number | null;
	drill?: AllDrillId | null;
	seats?: number | null;
	stack_bb?: number | null;
}

// ---- feltprep-engine postflop solver breakdown types (matching server `coach.ts` / `native.ts`) ----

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

export interface CoachSolverBreakdown {
	engine: 'feltprep-engine';
	street: string;
	board: string[];
	line: string;
	line_matched: boolean;
	acting_position: string;
	pot: number;
	effective_stack: number;
	big_blind: number;
	oop_range: string;
	ip_range: string;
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
	caveats: readonly string[];
}

export interface DeepCoachVerdict extends CoachVerdict {
	ev_loss_bb?: number | null;
	ev_loss_pct_of_pot?: number | null;
	solver_grade?: string | null;
}

export interface DeepCoachBotMix extends CoachBotMix {
	searched?: boolean;
	search_action?: string | null;
	search_seconds?: number | null;
}

export interface DeepCoachAdvice extends Omit<CoachAdvice, 'bot' | 'verdict'> {
	bot: DeepCoachBotMix | null;
	verdict?: DeepCoachVerdict | null;
	solver?: CoachSolverBreakdown | null;
	solver_note?: string | null;
}

export interface ExtendedHandCoachResponse extends Omit<HandCoachResponse, 'decisions'> {
	decisions: DeepCoachAdvice[];
}

// ---- SM-2 Drill progress types (matching `GET`/`POST /api/drills/progress`) ----

export type DrillAttemptRating = CoachRating;

export interface DrillProgressRecord {
	drill_id: AllDrillId;
	attempts: number;
	solid_count: number;
	mixed_count: number;
	unusual_count: number;
	streak: number;
	best_streak: number;
	mastery_score: number;
	ease_factor: number;
	interval_days: number;
	next_review_at: number | null;
	last_practiced_at: number | null;
	due: boolean;
}

export interface DrillPackWithProgress {
	id: AllDrillId;
	title: string;
	summary: string;
	focus: string;
	default_seats: PracticeSeatCount;
	supported_seats: PracticeSeatCount[];
	default_stack_bb: number;
	progress: DrillProgressRecord;
}

export interface DrillProgressSummary {
	total_attempts: number;
	mastered_count: number;
	due_count: number;
	average_mastery: number;
}

export interface DrillProgressResponse {
	drills: DrillPackWithProgress[];
	summary: DrillProgressSummary;
	recorded?: DrillProgressRecord;
}

// ---- Automated Leak Finder types (matching `GET /api/analytics/leaks`) ----

export type LeakSeverity = 'high' | 'medium' | 'low';

export interface DetectedLeak {
	id: string;
	metric: string;
	title: string;
	severity: LeakSeverity;
	observed: number;
	baseline_min: number;
	baseline_max: number;
	unit: '%' | 'ratio';
	explanation: string;
	recommended_drills: AllDrillId[];
}

export interface LeakFinderResponse {
	hands_analyzed: number;
	min_sample_hands: number;
	sufficient_sample: boolean;
	leaks: DetectedLeak[];
}

// ---- Ephemeral external hand import types (matching `POST /api/practice/import-hand`) ----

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

export interface EphemeralImportedHand {
	ephemeral: true;
	notice: string;
	parsed: ParsedHandSummary;
	spots: ImportedSpotSummary[];
	solved_spot_index: number | null;
	solved_spot: CoachSolverBreakdown | null;
	caveats: readonly string[];
}

// ---- Formatting & WCAG AA display helpers ----

export const MATRIX_RANKS = [
	'A',
	'K',
	'Q',
	'J',
	'T',
	'9',
	'8',
	'7',
	'6',
	'5',
	'4',
	'3',
	'2'
] as const;

export const LEAK_FINDER_TITLE = 'Leak finder';
export const LEAK_FINDER_NOTE =
	'Compares your filtered wallet-table tendencies against winning cash-game baselines and links directly to matching practice drills.';

export const EPHEMERAL_IMPORT_TITLE = 'Import external hand (ephemeral study)';
export const EPHEMERAL_IMPORT_PRIVACY =
	'Parsed strictly in memory for private Replay & Coach study — never saved to your hand history, stats, or bot training data.';

export const LEAK_SEVERITY_LABELS: Readonly<Record<LeakSeverity, string>> = {
	high: 'High priority',
	medium: 'Moderate',
	low: 'Minor'
};

export const LEAK_SEVERITY_CLASSES: Readonly<Record<LeakSeverity, string>> = {
	high: 'border-red-light bg-red-deep text-red-light',
	medium: 'border-gold bg-amber-deep text-gold-light',
	low: 'border-blue-light bg-blue-deep text-blue-light'
};

export function formatSignedBb(value: number): string {
	const rounded = Math.round(value * 100) / 100;
	if (rounded > 0) return `+${rounded.toFixed(2)} BB`;
	return `${rounded.toFixed(2)} BB`;
}

export function formatSignedChips(value: number): string {
	const rounded = Math.round(value * 10) / 10;
	const formatted = rounded.toLocaleString('en-US', {
		minimumFractionDigits: Number.isInteger(rounded) ? 0 : 1,
		maximumFractionDigits: 1
	});
	return rounded > 0 ? `+${formatted}` : formatted;
}

export function formatEvLossBb(lossBb: number): string {
	const rounded = Math.max(0, Math.round(lossBb * 100) / 100);
	if (rounded <= 0.005) return '0.00 BB';
	return `-${rounded.toFixed(2)} BB`;
}

export function solverGradeLabel(grade: string | null): string {
	switch (grade) {
		case 'best':
			return 'Best';
		case 'good':
			return 'Good';
		case 'inaccuracy':
			return 'Inaccuracy';
		case 'mistake':
			return 'Mistake';
		case 'blunder':
			return 'Blunder';
		default:
			return '';
	}
}

/** WCAG 2.2 AA badge classes for solver grades (all >= 7.5:1 contrast). */
export function solverGradeClass(grade: string | null): string {
	switch (grade) {
		case 'best':
			return 'border-green-light bg-green-deep text-green-light';
		case 'good':
			return 'border-blue-light bg-blue-deep text-blue-light';
		case 'inaccuracy':
			return 'border-gold bg-amber-deep text-gold-light';
		case 'mistake':
		case 'blunder':
			return 'border-red-light bg-red-deep text-red-light';
		default:
			return 'border-slate bg-ink text-paper-shade';
	}
}

export type MatrixActionCategory = 'out' | 'fold' | 'check' | 'call' | 'bet' | 'raise' | 'allin';

export function categorizeSolverAction(action: CoachActionSummary): MatrixActionCategory {
	const text = `${action.label} ${action.short_code} ${action.text}`.toLowerCase();
	if (text.includes('all') || action.short_code.toUpperCase() === 'AI') return 'allin';
	if (text.includes('raise') || action.short_code.toUpperCase().startsWith('R')) return 'raise';
	if (text.includes('bet') || action.short_code.toUpperCase().startsWith('B')) return 'bet';
	if (text.includes('call') || action.short_code.toUpperCase() === 'C') return 'call';
	if (text.includes('check') || action.short_code.toUpperCase() === 'X') return 'check';
	return 'fold';
}

export interface DominantMatrixAction {
	category: MatrixActionCategory;
	action: CoachActionSummary | null;
	frequency: number;
}

/** Identify the dominant solver action for one 13x13 matrix cell. */
export function dominantMatrixAction(
	cell: RangeMatrixCell,
	actions: readonly CoachActionSummary[]
): DominantMatrixAction {
	if (cell.reach <= 0.001 || cell.combo_count <= 0 || !cell.action_freqs?.length) {
		return { category: 'out', action: null, frequency: 0 };
	}
	let bestIdx = -1;
	let bestFreq = -1;
	for (let i = 0; i < cell.action_freqs.length && i < actions.length; i++) {
		const f = cell.action_freqs[i] ?? 0;
		if (f > bestFreq) {
			bestFreq = f;
			bestIdx = i;
		}
	}
	if (bestIdx < 0 || bestFreq <= 0.001) {
		return { category: 'out', action: null, frequency: 0 };
	}
	const action = actions[bestIdx];
	return {
		category: categorizeSolverAction(action),
		action,
		frequency: bestFreq
	};
}

/**
 * Palette-only Tailwind classes for each 13x13 matrix cell.
 * Every text/background pair exceeds WCAG 2.2 AA (>= 7.4:1 contrast), with zero inline styles.
 */
export function matrixCellTone(category: MatrixActionCategory): string {
	switch (category) {
		case 'allin':
		case 'raise':
			return 'bg-red-deep text-red-light border-red-dark';
		case 'bet':
			return 'bg-amber-deep text-gold-light border-amber-dark';
		case 'call':
			return 'bg-green-deep text-green-light border-green-dark';
		case 'check':
			return 'bg-blue-deep text-blue-light border-blue-dark';
		case 'fold':
			return 'bg-deep-slate text-paper-shade border-slate';
		case 'out':
		default:
			return 'bg-ink text-haze border-deep-slate';
	}
}

export const MATRIX_LEGEND_ITEMS: readonly { category: MatrixActionCategory; label: string }[] = [
	{ category: 'raise', label: 'Raise / All-in' },
	{ category: 'bet', label: 'Bet' },
	{ category: 'call', label: 'Call' },
	{ category: 'check', label: 'Check' },
	{ category: 'fold', label: 'Fold' },
	{ category: 'out', label: 'Not in range' }
];

/** Accessible single-line summary for a 13x13 range cell. */
export function matrixCellSummary(
	cell: RangeMatrixCell,
	actions: readonly CoachActionSummary[]
): string {
	if (cell.reach <= 0.001 || cell.combo_count <= 0) {
		return `${cell.label}: not in active range`;
	}
	const parts: string[] = [];
	if (cell.action_freqs) {
		const mixes = actions
			.map((act, idx) => ({ act, freq: cell.action_freqs?.[idx] ?? 0 }))
			.filter((entry) => entry.freq >= 0.01)
			.sort((a, b) => b.freq - a.freq)
			.map((entry) => `${entry.act.short_code || entry.act.label} ${formatProb(entry.freq)}`);
		if (mixes.length) parts.push(mixes.join(', '));
	}
	if (cell.ev_bb !== null) parts.push(`EV ${formatSignedBb(cell.ev_bb)}`);
	if (cell.equity !== null) parts.push(`Eq ${Math.round(cell.equity * 100)}%`);
	return `${cell.label} (${cell.combo_count} combos): ${parts.join(' · ') || 'in range'}`;
}

export function masteryStatus(progress: DrillProgressRecord): {
	label: string;
	tone: string;
} {
	if (progress.attempts === 0) {
		return { label: 'New', tone: 'border-slate bg-ink text-paper-shade' };
	}
	if (progress.mastery_score >= 80 && progress.attempts >= 5) {
		return { label: 'Mastered', tone: 'border-green-light bg-green-deep text-green-light' };
	}
	if (progress.due) {
		return { label: 'Due', tone: 'border-gold bg-amber-deep text-gold-light' };
	}
	return { label: 'Practised', tone: 'border-blue-light bg-blue-deep text-blue-light' };
}

export function formatLeakValue(value: number, unit: '%' | 'ratio'): string {
	return unit === '%' ? `${value.toFixed(1)}%` : value.toFixed(2);
}

export function formatLeakBaseline(min: number, max: number, unit: '%' | 'ratio'): string {
	return unit === '%' ? `${min}–${max}%` : `${min}–${max}`;
}

// ---- External imported hand → HandDetail & DeepCoachAdvice adapters (Q-18 ephemeral study) ----

const SUIT_MAP: Readonly<Record<string, Suit>> = {
	c: 'clubs',
	d: 'diamonds',
	h: 'hearts',
	s: 'spades'
};

const RANK_MAP: Readonly<Record<string, number>> = {
	'2': 2,
	'3': 3,
	'4': 4,
	'5': 5,
	'6': 6,
	'7': 7,
	'8': 8,
	'9': 9,
	T: 10,
	'10': 10,
	J: 11,
	Q: 12,
	K: 13,
	A: 14
};

/** Parse card strings like "As", "Th", "10d" into protocol `Card` values. */
export function parseCardToken(token: string): Card | null {
	const cleaned = token.trim();
	if (cleaned.length < 2 || cleaned.length > 3) return null;
	const suitChar = cleaned.slice(-1).toLowerCase();
	const rankPart = cleaned.slice(0, -1).toUpperCase();
	const suit = SUIT_MAP[suitChar];
	const rank = RANK_MAP[rankPart];
	if (!suit || !rank) return null;
	return { rank, suit };
}

export function parseCardList(raw: string | null | undefined): Card[] {
	if (!raw) return [];
	const trimmed = raw.trim();
	if (!trimmed) return [];
	const tokens = trimmed.includes(' ')
		? trimmed.split(/\s+/)
		: (trimmed.match(/(?:10|[2-9TJQKA])[cdhsCDHS]/g) ?? []);
	const cards: Card[] = [];
	for (const token of tokens) {
		const card = parseCardToken(token);
		if (card) cards.push(card);
	}
	return cards;
}

function normalizeStreet(street: string): Street {
	const s = street.toLowerCase();
	if (s.includes('flop')) return 'flop';
	if (s.includes('turn')) return 'turn';
	if (s.includes('river')) return 'river';
	return 'pre-flop';
}

function normalizeActionKind(kind: string): ActionKind | null {
	const k = kind.toLowerCase();
	if (k === 'fold') return 'fold';
	if (k === 'check') return 'check';
	if (k === 'call') return 'call';
	if (k === 'bet') return 'bet';
	if (k === 'raise' || k === 'allin' || k === 'all_in') return 'raise';
	return null;
}

/**
 * Convert an ephemeral `ParsedHandSummary` into a `HandDetail` compatible with `HandReplay.svelte`.
 * Never persisted; uses integer scaled chips when external hand blinds are fractional (e.g. 0.5/1).
 */
export function importedToHandDetail(parsed: ParsedHandSummary): HandDetail {
	const rawBb = parsed.big_blind && parsed.big_blind > 0 ? parsed.big_blind : 1;
	const rawSb = parsed.small_blind && parsed.small_blind > 0 ? parsed.small_blind : rawBb / 2;
	const scale = Number.isInteger(rawBb) && Number.isInteger(rawSb) ? 1 : 100;
	const toChips = (n: number | null | undefined) => Math.max(0, Math.round((n ?? 0) * scale));

	const smallBlind = Math.max(1, toChips(rawSb));
	const bigBlind = Math.max(smallBlind, toChips(rawBb));
	const ante = toChips(parsed.ante);

	const seatByName = new Map<string, number>();
	const seats: (HandSeat & { starting_stack: number })[] = parsed.seats.map((s, idx) => {
		seatByName.set(s.name, idx);
		const hole = parseCardList(s.hole_cards);
		return {
			seat: idx,
			name: s.name,
			kind: 'human',
			bot: null,
			you: s.is_hero,
			cards: hole.length === 2 ? hole : null,
			shown: false,
			net: 0,
			starting_stack: toChips(s.starting_stack)
		};
	});

	// Identify button, SB and BB from parsed positions (fallback to canonical indices).
	const findPos = (re: RegExp) => parsed.seats.findIndex((s) => re.test(s.position.toUpperCase()));
	const btnIdx = Math.max(0, findPos(/\bBTN\b|\bBU\b|BUTTON/));
	const sbIdx = findPos(/\bSB\b/);
	const bbIdx = findPos(/\bBB\b/);
	const resolvedSb =
		sbIdx >= 0 ? sbIdx : seats.length === 2 ? btnIdx : (btnIdx + 1) % Math.max(1, seats.length);
	const resolvedBb = bbIdx >= 0 ? bbIdx : (resolvedSb + 1) % Math.max(1, seats.length);

	const posts: Post[] = [];
	const contributed = new Array<number>(seats.length).fill(0);
	const streetBets = new Array<number>(seats.length).fill(0);
	if (ante > 0) {
		for (let i = 0; i < seats.length; i++) {
			posts.push({ seat: i, kind: 'ante', amount: ante, all_in: false });
			contributed[i] += ante;
		}
	}
	if (seats.length >= 2) {
		posts.push({ seat: resolvedSb, kind: 'small_blind', amount: smallBlind, all_in: false });
		contributed[resolvedSb] += smallBlind;
		streetBets[resolvedSb] += smallBlind;
		posts.push({ seat: resolvedBb, kind: 'big_blind', amount: bigBlind, all_in: false });
		contributed[resolvedBb] += bigBlind;
		streetBets[resolvedBb] += bigBlind;
	}

	const actions: ActionRecord[] = [];
	let currentStreet: Street = 'pre-flop';
	for (const entry of parsed.actions) {
		const seatIdx = seatByName.get(entry.player);
		const kind = normalizeActionKind(entry.kind);
		if (seatIdx === undefined || kind === null) continue;
		const street = normalizeStreet(entry.street);
		if (street !== currentStreet) {
			streetBets.fill(0);
			currentStreet = street;
		}
		const amount = entry.amount === null ? null : toChips(entry.amount);
		let added = 0;
		if (kind === 'call' || kind === 'bet') {
			added = amount ?? 0;
			streetBets[seatIdx] += added;
		} else if (kind === 'raise') {
			const toAmount = amount ?? streetBets[seatIdx];
			added = Math.max(0, toAmount - streetBets[seatIdx]);
			streetBets[seatIdx] = Math.max(streetBets[seatIdx], toAmount);
		}
		contributed[seatIdx] += added;
		actions.push({
			street,
			seat: seatIdx,
			action: kind,
			to: streetBets[seatIdx],
			added,
			all_in: entry.all_in
		});
	}

	const pot = contributed.reduce((sum, x) => sum + x, 0);
	const board = parsed.board.map(parseCardToken).filter((c): c is Card => c !== null);
	const heroSeat = seats.find((s) => s.you);
	const headerLines = [
		`Imported hand (${parsed.format.toUpperCase()})`,
		`Blinds ${smallBlind}/${bigBlind}`,
		...seats.map((s) => `${s.name}: ${s.starting_stack.toLocaleString('en-US')} chips`)
	];

	return {
		hand: {
			hand_id: `ephemeral:${parsed.hand_id ?? 'import'}`,
			table_id: 'ephemeral',
			table_name: parsed.table_name ?? `Imported (${parsed.format.toUpperCase()})`,
			hand_no: 1,
			at: Math.floor(Date.now() / 1000),
			seat: heroSeat?.seat ?? 0,
			seat_count: seats.length,
			practice: true,
			small_blind: smallBlind,
			big_blind: bigBlind,
			pot,
			net: 0,
			showdown: false,
			cards: heroSeat?.cards ?? [],
			board
		},
		button: btnIdx,
		seats,
		posts,
		actions,
		uncalled: null,
		pots: [],
		text: headerLines.join('\n'),
		deal: null
	};
}

/**
 * Wrap an ephemeral imported hand's `CoachSolverBreakdown` into a `DeepCoachAdvice`
 * so `CoachCard.svelte` displays exact EV, range equity, 13x13 range matrix and D-7 caveats.
 */
export function importedSpotToCoachAdvice(
	imported: EphemeralImportedHand,
	spotIndex: number
): DeepCoachAdvice {
	const spot = imported.spots[spotIndex];
	const solver = imported.solved_spot;
	const effectiveBb =
		spot?.effective_stack_bb !== null && spot?.effective_stack_bb !== undefined
			? Math.round(spot.effective_stack_bb * 10) / 10
			: solver && solver.big_blind > 0
				? Math.round((solver.effective_stack / solver.big_blind) * 10) / 10
				: 0;

	return {
		action_index: null,
		street: spot ? normalizeStreet(spot.street) : 'flop',
		position: solver?.acting_position ?? spot?.oop_position ?? 'Postflop',
		hand_label: solver?.hero?.made_hand || (imported.parsed.hero_cards ?? 'Imported spot'),
		pot: spot?.starting_pot_raw ?? solver?.pot ?? 0,
		to_call: 0,
		effective_bb: effectiveBb,
		pot_odds_pct: null,
		equity_pct:
			solver?.hero?.equity !== null && solver?.hero?.equity !== undefined
				? Math.round(solver.hero.equity * 100)
				: solver?.range_equity !== null && solver?.range_equity !== undefined
					? Math.round(solver.range_equity)
					: null,
		principles: [
			imported.notice,
			spot
				? `${spot.street_summary} · ${spot.pot_type.replace(/_/g, ' ')} (${spot.oop_position ?? 'OOP'} vs ${spot.ip_position ?? 'IP'}).`
				: 'External hand history imported for private study.'
		],
		bot: null,
		verdict: null,
		solver,
		solver_note:
			solver === null
				? (spot?.unsolvable_reason ??
					'Select a solvable heads-up postflop spot to inspect the feltprep-engine solution.')
				: null
	};
}
