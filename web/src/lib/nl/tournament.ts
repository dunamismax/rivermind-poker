// What the lobby and the table say about a tournament (P11.6). Kept here, not in the
// components, so the app can port the same words (as table.ts and lobby.ts are).
// Play money only (D-1): a buy-in and a prize are play chips and nothing else.

import type {
	NewTournamentRequest,
	TableSummary,
	TournamentInfo,
	TournamentPlace,
	TournamentStatus,
	TournamentTrophies
} from '../protocol-v2.ts';

export type TournamentStructure = 'standard' | 'turbo' | 'hyper' | 'shootout';
export type AnteMode = 'classic' | 'bba';
export type ScheduledRecurrence = 'once' | 'daily' | 'weekly';

/** Bots allowed to fill MTT fields, including RiverMind Lifelike personas (P16.1). */
export const MTT_BOTS: ReadonlySet<string> = new Set([
	'heuristic',
	'medium',
	'hard',
	'lifelike',
	'random',
	'calling_station'
]);

/** Allowed field sizes for Heads-Up Shootout MTTs (P16.2). */
export const SHOOTOUT_FIELDS: readonly number[] = [4, 8, 12, 16, 18, 27, 36];

/** Structure preset metadata matching server STRUCTURE_PRESETS (P16.2). */
export const STRUCTURE_PRESETS: readonly {
	id: TournamentStructure;
	label: string;
	note: string;
	startStack: number;
	levelSeconds: number;
	fixedSeats?: number;
}[] = [
	{
		id: 'standard',
		label: 'Standard',
		note: '1,500 chips · 5-min levels',
		startStack: 1500,
		levelSeconds: 300
	},
	{
		id: 'turbo',
		label: 'Turbo',
		note: '1,500 chips · 3-min levels',
		startStack: 1500,
		levelSeconds: 180
	},
	{
		id: 'hyper',
		label: 'Hyper-Turbo',
		note: '500 chips · 90-sec levels',
		startStack: 500,
		levelSeconds: 90
	},
	{
		id: 'shootout',
		label: 'Heads-Up Shootout',
		note: '1,500 chips · 2-seat tables · 3-min levels',
		startStack: 1500,
		levelSeconds: 180,
		fixedSeats: 2
	}
];

export interface ExtendedNewTournamentRequest extends NewTournamentRequest {
	club_id?: string | null;
	structure?: TournamentStructure | null;
	ante_mode?: AnteMode | null;
	break_every_levels?: number | null;
	break_seconds?: number | null;
	late_reg_levels?: number | null;
	reentry_allowed?: boolean | null;
	max_reentries?: number | null;
	addon_allowed?: boolean | null;
	addon_chips?: number | null;
	addon_cost?: number | null;
	pko?: boolean | null;
}

export interface BlindScheduleLevel {
	level: number;
	small_blind: number;
	big_blind: number;
	ante: number;
	ante_mode: AnteMode;
	duration_seconds: number;
	is_break_after: boolean;
}

export interface TournamentLeaderboardEntry {
	rank: number;
	name: string;
	ref: string;
	bot: boolean;
	chips: number;
	chips_bb: number;
	table_id: string | null;
	seat: number | null;
	bounty: number | null;
	bounties_won: number;
	you: boolean;
}

export interface TournamentTableRow {
	table_id: string;
	name: string;
	players: number;
	avg_stack: number;
	min_stack: number;
	max_stack: number;
	hand_in_progress: boolean;
}

export interface TournamentDetailPlace {
	place: number;
	name: string;
	bot: boolean;
	prize: number;
	bounties_won: number;
	you: boolean;
}

export interface TournamentViewerState {
	registered: boolean;
	seated: boolean;
	eliminated: boolean;
	rank: number | null;
	place: number | null;
	chips: number | null;
	bounty: number | null;
	bounties_won: number;
	table_id: string | null;
	status: 'none' | 'registered' | 'playing' | 'bubble' | 'itm' | 'eliminated';
	reentries_used: number;
	can_reentry: boolean;
	can_addon: boolean;
}

export interface TournamentDetailResponse {
	id: string;
	name: string;
	kind: 'sng' | 'mtt';
	status: TournamentStatus;
	private: boolean;
	club_id: string | null;
	structure: TournamentStructure;
	ante_mode: AnteMode;
	starting_stack: number;
	buy_in: number;
	level_seconds: number;
	break_every_levels: number;
	break_seconds: number;
	on_break: boolean;
	break_ends_at: number | null;
	late_reg_levels: number;
	late_reg_open: boolean;
	reentry_allowed: boolean;
	max_reentries: number;
	addon_allowed: boolean;
	addon_chips: number;
	addon_cost: number;
	pko: boolean;
	starting_bounty: number;
	hand_for_hand: boolean;
	bubble: boolean;
	remaining_count: number;
	paid_places: number;
	average_stack: number;
	average_stack_bb: number;
	blind_schedule: BlindScheduleLevel[];
	payout_tiers: { place: number; percent: number; prize: number }[];
	leaderboard: TournamentLeaderboardEntry[];
	table_ids: string[];
	tables: TournamentTableRow[];
	places: TournamentDetailPlace[];
	viewer: TournamentViewerState;
	tournament: TournamentInfo;
}

export interface ScheduledTournamentView {
	id: string;
	name: string;
	recurrence: ScheduledRecurrence;
	next_start_at: number;
	starts_in_seconds: number;
	seats: number;
	field: number;
	buy_in: number;
	level_seconds: number;
	structure: TournamentStructure;
	ante_mode: AnteMode;
	bots: string | null;
	late_reg_levels: number;
	reentry_allowed: boolean;
	addon_allowed: boolean;
	pko: boolean;
	break_every_levels: number;
	club_id: string | null;
	active_tournament_id: string | null;
	registered_count: number;
	registered: boolean;
	can_delete: boolean;
}

export interface CreateScheduledTournamentInput {
	name: string;
	recurrence: ScheduledRecurrence;
	next_start_at: number;
	seats?: number;
	field?: number;
	buy_in?: number;
	level_seconds?: number;
	structure?: TournamentStructure;
	ante_mode?: AnteMode;
	bots?: string | null;
	late_reg_levels?: number;
	reentry_allowed?: boolean;
	addon_allowed?: boolean;
	pko?: boolean;
	break_every_levels?: number;
	club_id?: string | null;
}

export interface TournamentReentryResponse {
	table_id: string;
	seat: number;
}

export interface TournamentAddonResponse {
	chips: number;
	cost: number;
}

export const TOURNAMENT_NOTE =
	'Sit & Go and multi-table tournaments: everyone starts with the same tournament chips and the blinds go up every few minutes until one player has them all. The buy-in and prizes are play chips.';
export const TOURNAMENT_FILL_NOTE =
	'Starting early fills the empty seats with these bots; they are labelled, and a place a bot takes pays nothing.';
export const TOURNAMENT_LEAVE_NOTE =
	'Leaving a tournament under way forfeits your seat; sitting out keeps it, folding for you.';

const commas = (n: number): string => n.toLocaleString('en-US');

/** 1st, 2nd, 3rd, 4th… */
export function ordinal(n: number): string {
	const tens = n % 100;
	if (tens >= 11 && tens <= 13) return `${n}th`;
	return `${n}${['th', 'st', 'nd', 'rd'][n % 10] ?? 'th'}`;
}

export function blindsText(small: number, big: number, ante: number): string {
	return ante > 0
		? `${commas(small)}/${commas(big)} ante ${commas(ante)}`
		: `${commas(small)}/${commas(big)}`;
}

/** Minutes and seconds left until `at`, as m:ss. */
export function clockText(at: number, now: number): string {
	const left = Math.max(0, Math.ceil(at - now));
	return `${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')}`;
}

/** The first line about a tournament: where it stands. */
export function statusLine(info: TournamentInfo): string {
	const mtt = info.kind === 'mtt';
	switch (info.status) {
		case 'registering':
			return mtt
				? `Registering · ${info.entrants} of ${info.field ?? info.entrants} players`
				: `Registering · ${info.entrants} of ${info.seats} seats taken`;
		case 'running': {
			const tables =
				mtt && info.tables ? ` at ${info.tables} ${info.tables === 1 ? 'table' : 'tables'}` : '';
			return `Level ${info.level} · ${blindsText(info.small_blind, info.big_blind, info.ante)} · ${info.left} of ${info.entrants} left${tables}`;
		}
		case 'finished':
			return 'Finished';
		default:
			return 'Cancelled: every entry was given back';
	}
}

/** When the blinds next go up, or null. */
export function nextLevelLine(info: TournamentInfo, now: number): string | null {
	if (info.status !== 'running' || info.next === null || info.next_level_at === null) return null;
	const { small_blind, big_blind, ante } = info.next;
	return `Next ${blindsText(small_blind, big_blind, ante)} in ${clockText(info.next_level_at, now)}`;
}

/** The buy-in and what it pays. */
export function prizeLine(info: TournamentInfo): string {
	if (info.buy_in === 0) return 'Free entry · plays for places, not chips';
	const paid = info.payouts.length
		? info.payouts.map((prize, i) => `${ordinal(i + 1)} ${commas(prize)}`).join(', ')
		: 'set at the start';
	return `Buy-in ${commas(info.buy_in)} · pool ${commas(info.pool)} · pays ${paid}`;
}

/** A place, as the results list it. */
export function placeLine(place: TournamentPlace): string {
	const who = place.you ? `${place.name} (you)` : place.name;
	const prize = place.prize > 0 ? ` · ${commas(place.prize)} chips` : '';
	return `${ordinal(place.place)} ${who}${prize}`;
}

/** What the viewer finished, once they have a place. */
export function yourResult(info: TournamentInfo): string | null {
	const mine = info.places.find((p) => p.you);
	if (!mine) return null;
	if (mine.place === 1) return mine.prize > 0 ? `You won ${commas(mine.prize)} chips!` : 'You won!';
	const prize = mine.prize > 0 ? `, winning ${commas(mine.prize)} chips` : '';
	return `You finished ${ordinal(mine.place)} of ${info.entrants}${prize}.`;
}

/** The lobby's button for a tournament, by where it stands and the viewer's place in it. */
export function lobbyAction(t: TableSummary): 'register' | 'open' | 'watch' | 'registered' {
	const info = t.tournament;
	if (info?.kind === 'mtt') {
		if (info.status === 'registering')
			return t.seated ? 'registered' : t.free_seats > 0 ? 'register' : 'watch';
		return t.seated && info.your_table ? 'open' : 'watch';
	}
	if (t.seated) return 'open';
	return t.tournament?.status === 'registering' && t.free_seats > 0 ? 'register' : 'watch';
}

/** A buy-in choice's label. */
export function buyInChoice(chips: number): string {
	return chips === 0 ? 'Free' : `${commas(chips)} chips`;
}

/** A level length's label. */
export function speedChoice(seconds: number): string {
	if (seconds <= 90) return `Hyper-Turbo · ${seconds}-second levels`;
	return seconds <= 180
		? `Turbo · ${seconds / 60}-minute levels`
		: `Regular · ${seconds / 60}-minute levels`;
}

/** Whether the host may start now: two players, counting the bots that would fill the seats. */
export function canStart(info: TournamentInfo): boolean {
	if (info.status !== 'registering' || !info.host) return false;
	if (info.kind === 'mtt') return info.fill !== null || info.entrants >= 2;
	return info.entrants + (info.fill ? info.seats - info.entrants : 0) >= 2;
}

/** The table a player following a tournament should be at, if not the one shown (MTT moves). */
export function tableToFollow(
	info: TournamentInfo | null | undefined,
	shown: string
): string | null {
	const yours = info?.your_table ?? null;
	return yours !== null && yours !== shown ? yours : null;
}

/** A field size's label for an MTT. */
export function fieldChoice(players: number, seats: number): string {
	const tables = Math.ceil(players / seats);
	return `${players} players · ${tables} tables of ${seats}`;
}

/** The table's button for its tournament. */
export function tournamentTag(info: TournamentInfo): string {
	if (info.status === 'registering') {
		return info.kind === 'mtt'
			? `Tournament · ${info.entrants}/${info.field ?? info.seats}`
			: `Sit & Go · ${info.entrants}/${info.seats}`;
	}
	if (info.status === 'running' && info.kind === 'mtt') {
		return `Level ${info.level} · ${info.tables ?? 1} ${info.tables === 1 ? 'table' : 'tables'}`;
	}
	if (info.status === 'running') return `Level ${info.level}`;
	return 'Results';
}

/** A player's tournament record in one line, or null before their first. */
export function trophiesLine(t: TournamentTrophies | null | undefined): string | null {
	if (!t || t.played === 0) return null;
	const net = t.net > 0 ? `+${commas(t.net)}` : commas(t.net);
	return `Tournaments: ${t.played} played, ${t.wins} ${t.wins === 1 ? 'win' : 'wins'}, ${t.cashes} in the money, prizes less entries ${net}`;
}

/** Human-readable structure preset label (P16.2). */
export function structureLabel(structure: TournamentStructure): string {
	switch (structure) {
		case 'standard':
			return 'Standard';
		case 'turbo':
			return 'Turbo';
		case 'hyper':
			return 'Hyper-Turbo';
		case 'shootout':
			return 'Heads-Up Shootout';
	}
}

/** Human-readable recurrence label for scheduled MTTs (P16.2). */
export function recurrenceLabel(recurrence: ScheduledRecurrence): string {
	switch (recurrence) {
		case 'daily':
			return 'Daily';
		case 'weekly':
			return 'Weekly';
		case 'once':
			return 'One-time';
	}
}

/** Short level duration label for blind schedules (P16.1). */
export function durationText(seconds: number): string {
	if (seconds < 120 || seconds % 60 !== 0) return `${seconds} s`;
	return `${seconds / 60} min`;
}

/** Compact countdown label for scheduled tournaments (P16.2). */
export function countdownText(seconds: number): string {
	const left = Math.max(0, Math.ceil(seconds));
	if (left === 0) return 'Starting now';
	if (left < 3600) {
		return `${Math.floor(left / 60)}:${String(left % 60).padStart(2, '0')}`;
	}
	const hours = Math.floor(left / 3600);
	const mins = Math.floor((left % 3600) / 60);
	if (hours < 24) return mins > 0 ? `${hours}h ${mins}m` : `${hours}h`;
	const days = Math.floor(hours / 24);
	const remHours = hours % 24;
	return remHours > 0 ? `${days}d ${remHours}h` : `${days}d`;
}

export type TournamentHudBadgeKind = 'break' | 'h4h' | 'bubble' | 'itm';

/** Highest-priority tournament status badge for the live HUD and lobby (P16.1). */
export function hudStatusBadge(
	detail: Pick<
		TournamentDetailResponse,
		| 'status'
		| 'on_break'
		| 'hand_for_hand'
		| 'bubble'
		| 'paid_places'
		| 'remaining_count'
		| 'late_reg_open'
	> | null
): { label: string; kind: TournamentHudBadgeKind } | null {
	if (!detail || detail.status !== 'running') return null;
	if (detail.on_break) return { label: 'On break', kind: 'break' };
	if (detail.hand_for_hand) return { label: 'Hand-for-hand', kind: 'h4h' };
	if (detail.bubble) return { label: 'Bubble', kind: 'bubble' };
	if (
		detail.paid_places > 0 &&
		!detail.late_reg_open &&
		detail.remaining_count <= detail.paid_places
	) {
		return { label: 'ITM', kind: 'itm' };
	}
	return null;
}

/** Map seat index -> live PKO play-chip bounty for a table from `TournamentDetailResponse` (P16.2). */
export function seatBountyMap(
	detail: TournamentDetailResponse | null,
	tableId: string
): ReadonlyMap<number, number> {
	const map = new Map<number, number>();
	if (!detail || !detail.pko) return map;
	for (const row of detail.leaderboard) {
		if (row.table_id === tableId && row.seat !== null && row.bounty !== null && row.bounty > 0) {
			map.set(row.seat, row.bounty);
		}
	}
	return map;
}

/** Crisp per-seat PKO play-chip bounty label (P16.2). */
export function bountyText(amount: number): string {
	return `KO ${commas(amount)}`;
}

/** Immediate table-level average stack and viewer rank fallback before detail loads (P16.1). */
export function liveTableMetrics(
	seats: readonly ({ stack: number; bet: number } | null)[],
	yourSeat: number | null
): { avgStack: number; rank: number | null; count: number } {
	const stacks: { seat: number; chips: number }[] = [];
	for (let i = 0; i < seats.length; i++) {
		const s = seats[i];
		if (!s) continue;
		const chips = s.stack + s.bet;
		if (chips > 0) stacks.push({ seat: i, chips });
	}
	if (!stacks.length) return { avgStack: 0, rank: null, count: 0 };
	const total = stacks.reduce((sum, s) => sum + s.chips, 0);
	const avgStack = Math.round(total / stacks.length);
	let rank: number | null = null;
	if (yourSeat !== null) {
		const mine = stacks.find((s) => s.seat === yourSeat);
		if (mine) {
			rank = 1 + stacks.filter((s) => s.chips > mine.chips).length;
		}
	}
	return { avgStack, rank, count: stacks.length };
}
