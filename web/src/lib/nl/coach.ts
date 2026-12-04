// Shared strategy trainer ("Coach mode") wording, drill catalogue and local session
// accuracy helpers (P8.6, P10.6). Browser-safe and ported to Swift (`CoachWords.swift`),
// held in sync by `ios-display.spec.ts` (`pnpm ios:fixtures`).
//
// Everything shown as "what RiverMind Hard plays" is framed honestly as that bot's
// evaluated play, never as an infallible oracle (D-7). Drill session accuracy is
// kept locally in the browser or app only, with zero third-party tracking (Q-6).

import type { CoachRating, DrillKind } from '../protocol-v2.ts';

export interface DrillOption {
	readonly kind: DrillKind;
	readonly title: string;
	readonly shortTitle: string;
	readonly summary: string;
}

/** The four focused basic-strategy drills offered in practice (P10.6). */
export const DRILLS: readonly DrillOption[] = [
	{
		kind: 'preflop_open',
		title: 'Preflop opening & limpers',
		shortTitle: 'Preflop opens',
		summary: 'Practise position-aware opens (2.5×–3× BB) and +1 BB per limper iso-raises.'
	},
	{
		kind: 'facing_3bet',
		title: 'Facing 3-bets',
		shortTitle: 'Facing 3-bets',
		summary: 'Decide when to fold, call in position, or 4-bet after your button open is 3-bet.'
	},
	{
		kind: 'short_stack',
		title: 'Short-stack shove / call',
		shortTitle: 'Short-stack',
		summary: 'Play 15 bb push-or-fold decisions and calculate pot odds against all-in shoves.'
	},
	{
		kind: 'river_bluff_catch',
		title: 'River bluff-catching',
		shortTitle: 'River calls',
		summary: 'Weigh pot odds, hand strength and RiverMind Hard’s mix against a river bet.'
	}
];

export const DRILL_BY_KIND: Readonly<Record<DrillKind, DrillOption>> = Object.fromEntries(
	DRILLS.map((d) => [d.kind, d])
) as Readonly<Record<DrillKind, DrillOption>>;

export const COACH_TITLE = 'Strategy coach';
export const COACH_DISCLAIMER =
	'Shown as what RiverMind Hard plays from your cards and the public actions alone — never as the only right answer.';
export const COACH_PRACTICE_ONLY =
	'Coach mode is available at practice tables and in finished hand replays only, never during live wallet games.';
export const COACH_BOT_HEADING = 'What RiverMind Hard plays here';
export const COACH_REPLAY_BUTTON = 'Play it again from here';
export const COACH_REPLAY_LIFELIKE_BUTTON = 'Play vs Lifelike';
export const COACH_SETUP_NOTE =
	'Set-up practice hand: your cards, the board so far and the pot match the original spot; the opponent’s cards and remaining deck are dealt afresh. Your wallet is not touched.';

export const RATING_LABELS: Readonly<Record<CoachRating, string>> = {
	solid: 'Solid line',
	mixed: 'Mixed spot',
	unusual: 'Unusual line'
};

/** Local-only session accuracy tally for practice coach & drills (never sent to any server, Q-6). */
export interface CoachSessionStats {
	readonly total: number;
	readonly solid: number;
	readonly mixed: number;
	readonly unusual: number;
}

export const EMPTY_COACH_STATS: CoachSessionStats = Object.freeze({
	total: 0,
	solid: 0,
	mixed: 0,
	unusual: 0
});

export function recordCoachRating(
	stats: CoachSessionStats,
	rating: CoachRating
): CoachSessionStats {
	return {
		total: stats.total + 1,
		solid: stats.solid + (rating === 'solid' ? 1 : 0),
		mixed: stats.mixed + (rating === 'mixed' ? 1 : 0),
		unusual: stats.unusual + (rating === 'unusual' ? 1 : 0)
	};
}

/** Share of reviewed decisions that were Solid or Mixed (0 to 100), or null before the first decision. */
export function coachAccuracyPct(stats: CoachSessionStats): number | null {
	if (stats.total === 0) return null;
	return Math.round(((stats.solid + stats.mixed) / stats.total) * 100);
}

/** Concise one-line summary of local session accuracy, e.g. "8 of 10 in range (80%)". */
export function coachStatsLine(stats: CoachSessionStats): string {
	if (stats.total === 0) return 'Act or tap Hint to start tracking this session.';
	const inRange = stats.solid + stats.mixed;
	const pct = coachAccuracyPct(stats) ?? 0;
	const noun = stats.total === 1 ? 'decision' : 'decisions';
	return `${inRange} of ${stats.total} ${noun} aligned (${pct}%) · ${stats.solid} solid, ${stats.mixed} mixed, ${stats.unusual} unusual`;
}

/** Format a probability (0..1) as a whole-number percentage, e.g. "74%". */
export function formatProb(probability: number): string {
	return `${Math.round(Math.max(0, Math.min(1, probability)) * 100)}%`;
}
