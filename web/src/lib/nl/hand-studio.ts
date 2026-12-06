// Pure helpers for the Hand History Studio and upgraded Hand Replay (P15.1):
// query serialization, bookmark presets/validation, export filenames, starting
// stack extraction, live SPR computation, street/decision jumps, and full-hand
// Coach verdict overview mapping.
//
// Kept separate from `replay.ts`'s `buildReplay` return shapes so the iOS
// display fixture (`ios-display.spec.ts` / `display.json`) stays unchanged.

import type { CoachAdvice, CoachRating, HandDetail, HandSummary, Street } from '../protocol-v2.ts';
import type { ReplayStep } from './replay.ts';

export const HAND_KINDS = ['cash', 'tournament', 'practice'] as const;
export type HandKindFilter = (typeof HAND_KINDS)[number];

export const HAND_RESULTS = ['won', 'lost', 'big'] as const;
export type HandResultFilter = (typeof HAND_RESULTS)[number];

export const HAND_POSITIONS = ['EP', 'MP', 'CO', 'BTN', 'SB', 'BB'] as const;
export type HandPositionFilter = (typeof HAND_POSITIONS)[number];

export const EXPORT_FORMATS = ['pokerstars', 'phh', 'json'] as const;
export type HandExportFormat = (typeof EXPORT_FORMATS)[number];

export const EXPORT_FORMAT_LABELS: Readonly<Record<HandExportFormat, string>> = {
	pokerstars: 'PokerStars (.txt)',
	phh: 'PHH (.phh)',
	json: 'JSON (.json)'
};

export const EXPORT_SHORT_LABELS: Readonly<Record<HandExportFormat, string>> = {
	pokerstars: 'PokerStars',
	phh: 'PHH',
	json: 'JSON'
};

/** Quick preset tags offered in the bookmark editor and tag filter (P15.1). */
export const BOOKMARK_PRESET_TAGS = [
	'Review',
	'Bluff',
	'Cooler',
	'Mistake',
	'Hero Call',
	'Value',
	'3-Bet Pot',
	'All-In'
] as const;

export const BOOKMARK_MAX_TAGS = 10;
export const BOOKMARK_MAX_TAG_LENGTH = 32;
export const BOOKMARK_MAX_NOTE_LENGTH = 500;

export interface HandBookmarkData {
	tags: string[];
	note: string;
}

export interface HandBookmarkResponse extends HandBookmarkData {
	hand_id: string;
	updated_at: number;
}

/** `HandSummary` with optional P15.1 tournament/bookmark extensions from `GET /api/hands`. */
export type HandStudioSummary = HandSummary & {
	tournament?: boolean;
	bookmark?: HandBookmarkData;
};

/** `HandDetail` with optional P15.1 bookmark extension from `GET /api/hands/:id`. */
export type HandStudioDetail = HandDetail & {
	bookmark?: HandBookmarkData;
};

export interface HandStudioListResponse {
	hands: HandStudioSummary[];
	more: boolean;
}

/** UI filter state for `GET /api/hands` and batch `GET /api/hands/export` (P15.1). */
export interface HandStudioFilters {
	kind: '' | HandKindFilter;
	stakes: string;
	seats: string;
	result: '' | HandResultFilter;
	showdown: '' | 'true' | 'false';
	position: '' | HandPositionFilter;
	opponent: string;
	/** Local `YYYY-MM-DD` date string or empty. */
	fromDate: string;
	/** Local `YYYY-MM-DD` date string or empty. */
	toDate: string;
	bookmarked: '' | 'true' | 'false';
	tag: string;
}

export const EMPTY_HAND_FILTERS: HandStudioFilters = Object.freeze({
	kind: '',
	stakes: '',
	seats: '',
	result: '',
	showdown: '',
	position: '',
	opponent: '',
	fromDate: '',
	toDate: '',
	bookmarked: '',
	tag: ''
});

export function emptyHandFilters(): HandStudioFilters {
	return { ...EMPTY_HAND_FILTERS };
}

/** Convert a `YYYY-MM-DD` local date input into epoch seconds (start or end of day). */
export function localDateToEpoch(dateStr: string, endOfDay: boolean): number | null {
	const trimmed = dateStr.trim();
	const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(trimmed);
	if (!match) return null;
	const year = Number(match[1]);
	const month = Number(match[2]) - 1;
	const day = Number(match[3]);
	const d = endOfDay
		? new Date(year, month, day, 23, 59, 59, 999)
		: new Date(year, month, day, 0, 0, 0, 0);
	if (Number.isNaN(d.getTime())) return null;
	if (d.getFullYear() !== year || d.getMonth() !== month || d.getDate() !== day) return null;
	return Math.floor(d.getTime() / 1000);
}

/** Build URLSearchParams for `GET /api/hands` or `GET /api/hands/export`. */
export function handFilterParams(
	filters: Partial<HandStudioFilters>,
	options?: { limit?: number; before?: string | null; format?: HandExportFormat }
): URLSearchParams {
	const query = new URLSearchParams();
	if (options?.format) query.set('format', options.format);
	if (options?.limit !== undefined) query.set('limit', String(options.limit));
	if (options?.before) query.set('before', options.before);
	if (filters.kind) query.set('kind', filters.kind);
	if (filters.stakes?.trim()) query.set('stakes', filters.stakes.trim());
	if (filters.seats?.trim()) query.set('seats', filters.seats.trim());
	if (filters.result) query.set('result', filters.result);
	if (filters.showdown === 'true' || filters.showdown === 'false') {
		query.set('showdown', filters.showdown);
	}
	if (filters.position) query.set('position', filters.position);
	if (filters.opponent?.trim()) query.set('opponent', filters.opponent.trim());
	if (filters.fromDate) {
		const from = localDateToEpoch(filters.fromDate, false);
		if (from !== null) query.set('from', String(from));
	}
	if (filters.toDate) {
		const to = localDateToEpoch(filters.toDate, true);
		if (to !== null) query.set('to', String(to));
	}
	if (filters.bookmarked === 'true' || filters.bookmarked === 'false') {
		query.set('bookmarked', filters.bookmarked);
	}
	if (filters.tag?.trim()) query.set('tag', filters.tag.trim());
	return query;
}

/** Count how many filter fields are currently active. */
export function activeFilterCount(filters: HandStudioFilters): number {
	let count = 0;
	if (filters.kind) count++;
	if (filters.stakes.trim()) count++;
	if (filters.seats.trim()) count++;
	if (filters.result) count++;
	if (filters.showdown) count++;
	if (filters.position) count++;
	if (filters.opponent.trim()) count++;
	if (filters.fromDate.trim()) count++;
	if (filters.toDate.trim()) count++;
	if (filters.bookmarked) count++;
	if (filters.tag.trim()) count++;
	return count;
}

/** Validate filter dates before calling the API. Returns an error string or null. */
export function filterDateError(filters: HandStudioFilters): string | null {
	if (!filters.fromDate || !filters.toDate) return null;
	const from = localDateToEpoch(filters.fromDate, false);
	const to = localDateToEpoch(filters.toDate, true);
	if (from !== null && to !== null && from > to) {
		return 'Start date must not be after end date.';
	}
	return null;
}

/** Toggle a tag in a bookmark tag list (case-insensitive dedup, capped at BOOKMARK_MAX_TAGS). */
export function toggleBookmarkTag(tags: readonly string[], tag: string): string[] {
	const trimmed = tag.trim();
	if (!trimmed || [...trimmed].length > BOOKMARK_MAX_TAG_LENGTH) return [...tags];
	const needle = trimmed.toLowerCase();
	const exists = tags.some((t) => t.toLowerCase() === needle);
	if (exists) return tags.filter((t) => t.toLowerCase() !== needle);
	if (tags.length >= BOOKMARK_MAX_TAGS) return [...tags];
	return [...tags, trimmed];
}

/** Default download filename for a single-hand or batch personal export. */
export function exportFilename(format: HandExportFormat, handId: string | null): string {
	const ext =
		format === 'pokerstars' ? 'txt' : format === 'phh' ? (handId ? 'phh' : 'phhs') : 'json';
	return handId ? `rivermind-hand-${handId}.${ext}` : `rivermind-hands.${ext}`;
}

// --- Upgraded Hand Replay helpers (P15.1) ------------------------------------------------

/**
 * Extract each seat's starting stack from a `HandDetail`.
 * Reads an optional `starting_stack` field on `HandSeat` first, then falls back
 * to parsing the header lines of `detail.text` (`"<name>: 10,000 chips"`), which
 * `formatText` emits in ascending seat order before `*** Hole cards ***`.
 */
export function parseStartingStacks(detail: HandDetail): Map<number, number> {
	const stacks = new Map<number, number>();
	for (const seat of detail.seats) {
		const raw = (seat as { starting_stack?: unknown }).starting_stack;
		if (typeof raw === 'number' && Number.isFinite(raw) && raw >= 0) {
			stacks.set(seat.seat, Math.round(raw));
		}
	}
	if (stacks.size === detail.seats.length) return stacks;

	const headerLines: { name: string; amount: number }[] = [];
	const lines = detail.text.split('\n');
	for (let i = 0; i < lines.length; i++) {
		const line = lines[i].trim();
		if (line.startsWith('***')) break;
		if (i < 2) continue;
		const match = /^(.+): (\d[\d,]*) chips$/.exec(line);
		if (match) {
			const amount = Number(match[2].replaceAll(',', ''));
			if (Number.isSafeInteger(amount) && amount >= 0) {
				headerLines.push({ name: match[1], amount });
			}
		}
	}

	const ordered = [...detail.seats].sort((a, b) => a.seat - b.seat);
	if (headerLines.length === ordered.length) {
		ordered.forEach((seat, idx) => {
			if (!stacks.has(seat.seat)) stacks.set(seat.seat, headerLines[idx].amount);
		});
		return stacks;
	}

	// Fallback: match by seat name for synthetic or partial fixtures.
	const used = new Set<number>();
	for (const seat of ordered) {
		if (stacks.has(seat.seat)) continue;
		const foundIdx = headerLines.findIndex(
			(entry, idx) => !used.has(idx) && entry.name === seat.name
		);
		if (foundIdx >= 0) {
			used.add(foundIdx);
			stacks.set(seat.seat, headerLines[foundIdx].amount);
		}
	}
	return stacks;
}

/** A seat's stack remaining at `step`, given its starting stack. */
export function liveSeatStack(
	step: ReplayStep,
	seatIndex: number,
	startingStacks: ReadonlyMap<number, number>
): number | null {
	const start = startingStacks.get(seatIndex);
	if (start === undefined) return null;
	const seat = step.seats.find((s) => s.seat === seatIndex);
	if (!seat) return null;
	if (step.kind === 'result' && seat.net !== null) {
		return Math.max(0, start + seat.net);
	}
	return Math.max(0, start - seat.total);
}

export interface SprReading {
	/** Effective stack behind among active players. */
	effectiveStack: number;
	/** Pot at this step. */
	pot: number;
	/** Stack-to-pot ratio (`effectiveStack / pot`). */
	ratio: number;
	/** Human-readable formatted ratio, e.g. `"4.2"`, `"49.5"`, `"0.0"`. */
	label: string;
}

/**
 * Compute live Stack-to-Pot Ratio (SPR = effective stack / pot) at `step`.
 * When the viewer (`you`) is still in the hand, effective stack is
 * `min(heroStack, max(otherActiveStacks))`; otherwise it is the second-largest
 * stack among active seats. Returns null on the settled result step, when pot
 * is 0, when fewer than 2 seats remain active, or when stacks are unavailable.
 */
export function stepSpr(
	step: ReplayStep,
	startingStacks: ReadonlyMap<number, number>
): SprReading | null {
	if (step.kind === 'result' || step.pot <= 0) return null;
	const active = step.seats.filter((s) => !s.folded);
	if (active.length < 2) return null;

	const stacks = active.map((s) => {
		const start = startingStacks.get(s.seat);
		return start === undefined ? null : { seat: s, stack: Math.max(0, start - s.total) };
	});
	if (stacks.some((entry) => entry === null)) return null;
	const valid = stacks as { seat: ReplayStep['seats'][number]; stack: number }[];

	const hero = valid.find((entry) => entry.seat.you);
	let effectiveStack: number;
	if (hero) {
		const maxOther = Math.max(
			...valid.filter((entry) => entry.seat.seat !== hero.seat.seat).map((entry) => entry.stack)
		);
		effectiveStack = Math.min(hero.stack, maxOther);
	} else {
		const sorted = valid.map((entry) => entry.stack).sort((a, b) => b - a);
		effectiveStack = sorted[1] ?? 0;
	}

	const ratio = effectiveStack / step.pot;
	const label = ratio >= 100 ? String(Math.round(ratio)) : ratio.toFixed(1);
	return { effectiveStack, pot: step.pot, ratio, label };
}

export type JumpStageId = 'pre' | 'flop' | 'turn' | 'river' | 'showdown';

export interface StreetJumpTarget {
	readonly id: JumpStageId;
	readonly label: string;
	readonly stepIndex: number | null;
}

/** Direct street jump targets (`Pre` / `Flop` / `Turn` / `River` / `Showdown`) for a replay. */
export function streetJumpTargets(steps: readonly ReplayStep[]): StreetJumpTarget[] {
	const findStreet = (street: Street): number | null => {
		const dealIdx = steps.findIndex((s) => s.kind === 'street' && s.street === street);
		if (dealIdx >= 0) return dealIdx;
		const anyIdx = steps.findIndex((s) => s.street === street);
		return anyIdx >= 0 ? anyIdx : null;
	};
	const showdownIdx = steps.findIndex((s) => s.kind === 'showdown');
	return [
		{ id: 'pre', label: 'Pre', stepIndex: steps.length > 0 ? 0 : null },
		{ id: 'flop', label: 'Flop', stepIndex: findStreet('flop') },
		{ id: 'turn', label: 'Turn', stepIndex: findStreet('turn') },
		{ id: 'river', label: 'River', stepIndex: findStreet('river') },
		{ id: 'showdown', label: 'Showdown', stepIndex: showdownIdx >= 0 ? showdownIdx : null }
	];
}

/** Which jump button matches `step` (`null` on the settled result step). */
export function activeJumpStage(step: ReplayStep): JumpStageId | null {
	if (step.kind === 'result') return null;
	if (step.kind === 'showdown') return 'showdown';
	if (step.street === 'pre-flop') return 'pre';
	return step.street;
}

/** Map 0-based `action_index` into `detail.actions` to its `ReplayStep` index. */
export function stepIndexByAction(steps: readonly ReplayStep[]): Map<number, number> {
	const map = new Map<number, number>();
	let actionIndex = 0;
	for (let i = 0; i < steps.length; i++) {
		if (steps[i].kind === 'action') {
			map.set(actionIndex, i);
			actionIndex += 1;
		}
	}
	return map;
}

/** All `ReplayStep` indices where `viewerSeat` made a decision. */
export function heroDecisionSteps(
	steps: readonly ReplayStep[],
	viewerSeat: number | null
): number[] {
	if (viewerSeat === null) return [];
	const indices: number[] = [];
	for (let i = 0; i < steps.length; i++) {
		if (steps[i].kind === 'action' && steps[i].acting === viewerSeat) indices.push(i);
	}
	return indices;
}

/**
 * Next hero decision step index after `currentIndex`, wrapping to the first
 * hero decision when at/past the last one (e.g. when a hand opens on Result).
 * Returns null if the viewer had no decisions or is already on their sole decision.
 */
export function nextDecisionStep(
	steps: readonly ReplayStep[],
	currentIndex: number,
	viewerSeat: number | null
): number | null {
	const decisions = heroDecisionSteps(steps, viewerSeat);
	if (decisions.length === 0) return null;
	const after = decisions.find((i) => i > currentIndex);
	if (after !== undefined) return after;
	if (decisions.length === 1 && decisions[0] === currentIndex) return null;
	return decisions[0];
}

const SHORT_STREETS: Readonly<Record<Street, string>> = {
	'pre-flop': 'Pre',
	flop: 'Flop',
	turn: 'Turn',
	river: 'River'
};

export const SHORT_RATING_LABELS: Readonly<Record<CoachRating, string>> = {
	solid: 'Solid',
	mixed: 'Mixed',
	unusual: 'Unusual'
};

export interface CoachOverviewItem {
	readonly actionIndex: number;
	readonly stepIndex: number;
	readonly street: Street;
	readonly streetLabel: string;
	readonly rating: CoachRating;
	readonly ratingLabel: string;
	readonly actionLabel: string;
}

/** Build clickable Coach verdict overview pills mapping each rated hero decision to its replay step. */
export function coachOverviewItems(
	steps: readonly ReplayStep[],
	decisions: readonly CoachAdvice[]
): CoachOverviewItem[] {
	const byAction = stepIndexByAction(steps);
	const items: CoachOverviewItem[] = [];
	for (const decision of decisions) {
		if (decision.action_index === null || !decision.verdict) continue;
		const stepIndex = byAction.get(decision.action_index);
		if (stepIndex === undefined) continue;
		items.push({
			actionIndex: decision.action_index,
			stepIndex,
			street: decision.street,
			streetLabel: SHORT_STREETS[decision.street],
			rating: decision.verdict.rating,
			ratingLabel: SHORT_RATING_LABELS[decision.verdict.rating],
			actionLabel: decision.verdict.label
		});
	}
	return items;
}
