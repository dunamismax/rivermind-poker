// What the lobby and the table say about a tournament (P11.6). Kept here, not in the
// components, so the app can port the same words (as table.ts and lobby.ts are).
// Play money only (D-1): a buy-in and a prize are play chips and nothing else.

import type {
	TableSummary,
	TournamentInfo,
	TournamentPlace,
	TournamentTrophies
} from '../protocol-v2.ts';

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
