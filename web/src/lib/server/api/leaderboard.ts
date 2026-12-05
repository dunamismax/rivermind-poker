/**
 * The leaderboards (P11.3): accounts ranked by what play won them at wallet tables, over
 * the last 24 hours, the last 7 days or all time, by chips or by big blinds per 100 hands.
 *
 * Fair by construction: the sums are hands' results (`hand_players.net`), so free chips
 * (P11.2: top-ups, daily bonuses, bust reloads) never count, and practice hands never
 * do either. Bots have no player and guests no username, so neither is listed; an
 * account may hide itself (`players.listed`), and a deleted one is gone. A player needs
 * {@link MIN_HANDS} in the period, so a lucky hand or two never tops a board.
 */
import type {
	LeaderboardEntry,
	LeaderboardPeriod,
	LeaderboardRank,
	LeaderboardResponse,
	LeaderboardYou
} from '../../protocol-v2.ts';
import type { TotalsGroup } from './hands.ts';
import { statsFromGroups } from './stats.ts';

export const PERIODS: readonly LeaderboardPeriod[] = ['day', 'week', 'all'];
export const RANKS: readonly LeaderboardRank[] = ['net', 'bb'];

/** How far back each period looks, in seconds; null for all time. */
export const PERIOD_SECONDS: Readonly<Record<LeaderboardPeriod, number | null>> = {
	day: 86_400,
	week: 7 * 86_400,
	all: null
};

/** The hands a player needs in a period to be listed. */
export const MIN_HANDS: Readonly<Record<LeaderboardPeriod, number>> = {
	day: 20,
	week: 50,
	all: 100
};

export const PAGE_SIZE = 25;

/** One player's results over a period. */
export interface Standing {
	playerId: string;
	name: string;
	hands: number;
	net: number;
	bbPer100: number | null;
}

/** Sum each player's groups into one standing, with big blinds per 100 hands worked out as the stats do. */
export function standings(
	groups: readonly TotalsGroup[],
	names: ReadonlyMap<string, string>
): Standing[] {
	const byPlayer = new Map<string, TotalsGroup[]>();
	for (const group of groups) {
		let mine = byPlayer.get(group.playerId);
		if (!mine) byPlayer.set(group.playerId, (mine = []));
		mine.push(group);
	}
	const found: Standing[] = [];
	for (const [playerId, mine] of byPlayer) {
		const name = names.get(playerId);
		if (name === undefined) continue;
		const stats = statsFromGroups(
			mine.map((g) => ({ bigBlind: g.bigBlind, hands: g.hands, net: g.net, vpip: 0, pfr: 0 })),
			0
		);
		found.push({ playerId, name, hands: stats.hands, net: stats.net, bbPer100: stats.bb_per_100 });
	}
	return found;
}

/** The order of a board: best first, then more hands, then by name. */
export function ranked(
	found: readonly Standing[],
	rank: LeaderboardRank,
	minHands: number
): Standing[] {
	const key = (s: Standing) => (rank === 'net' ? s.net : (s.bbPer100 ?? 0));
	return found
		.filter((s) => s.hands >= minHands)
		.sort(
			(a, b) =>
				key(b) - key(a) || b.hands - a.hands || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0)
		);
}

/** Why the asking player is not on a board, in words. */
export const UNLISTED = {
	guest: 'Guests are not listed. Sign in and choose a username to appear.',
	username: 'Choose a username on your profile to appear.',
	hidden: 'You chose not to be listed. Change it on your profile.',
	hands: (needed: number) =>
		`Play ${needed.toLocaleString('en-US')} hands in this period to be listed.`
};

/** A board's page, and where the asking player stands. */
export function boardPage(
	board: readonly Standing[],
	options: {
		period: LeaderboardPeriod;
		rank: LeaderboardRank;
		page: number;
		viewer: string;
		/** The asking player's own results in the period, listed or not. */
		mine: Standing | null;
		/** Why they cannot be listed at all, whatever their hands; null when they can. */
		barred: string | null;
	}
): LeaderboardResponse {
	const { period, rank, viewer, mine, barred } = options;
	const minHands = MIN_HANDS[period];
	const pages = Math.max(1, Math.ceil(board.length / PAGE_SIZE));
	const page = Math.min(Math.max(1, options.page), pages);
	const entries: LeaderboardEntry[] = board
		.slice((page - 1) * PAGE_SIZE, page * PAGE_SIZE)
		.map((s, i) => ({
			place: (page - 1) * PAGE_SIZE + i + 1,
			name: s.name,
			hands: s.hands,
			net: s.net,
			bb_per_100: s.bbPer100,
			you: s.playerId === viewer
		}));
	const at = board.findIndex((s) => s.playerId === viewer);
	const hands = mine?.hands ?? 0;
	const you: LeaderboardYou = {
		place: at === -1 ? null : at + 1,
		hands,
		net: mine?.net ?? 0,
		bb_per_100: mine?.bbPer100 ?? null,
		unlisted: at !== -1 ? null : (barred ?? UNLISTED.hands(minHands - hands))
	};
	return { period, rank, min_hands: minHands, page, pages, total: board.length, entries, you };
}
