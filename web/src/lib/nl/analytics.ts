// The words of the analytics and the leaderboards (P11.3), kept apart from the pages so
// the iPhone app can show the same ones (`AnalyticsWords.swift`, held by the display fixture).
import type {
	AnalyticsResponse,
	LeaderboardEntry,
	LeaderboardPeriod,
	LeaderboardRank,
	LeaderboardYou,
	Position,
	StatsStreet,
	Streaks
} from '../protocol-v2.ts';

export const ANALYTICS_TITLE = 'Your analytics';
export const ANALYTICS_NOTE =
	'From your newest 10,000 hands at tables played for your wallet’s chips. Practice hands and free chips never count.';
export const GRAPH_TITLE = 'Won from play';
export const GRAPH_CHIPS = 'Chips';
export const GRAPH_BB = 'Big blinds';
export const POSITIONS_TITLE = 'By position';
export const STREETS_TITLE = 'After the flop';
export const POTS_TITLE = 'Biggest pots won';
export const NO_POTS = 'No pot won yet.';
export const BADGES_TITLE = 'Milestones';
export const BADGES_NOTE = 'Play money only: a milestone is worth nothing but the fun of it.';

export const LEADERBOARD_TITLE = 'Leaderboards';
export const LEADERBOARD_NOTE =
	'Accounts ranked by what play won them at wallet tables. Free chips and practice hands never count; bots and guests are never listed.';
export const NO_ENTRIES = 'Nobody has played enough hands in this period yet.';

export const PERIOD_LABELS: Record<LeaderboardPeriod, string> = {
	day: 'Last 24 hours',
	week: 'Last 7 days',
	all: 'All time'
};
export const RANK_LABELS: Record<LeaderboardRank, string> = { net: 'Chips won', bb: 'BB/100' };

export const POSITION_NAMES: Record<Position, string> = {
	EP: 'Early',
	MP: 'Middle',
	CO: 'Cutoff',
	BTN: 'Button',
	SB: 'Small blind',
	BB: 'Big blind'
};
export const STREET_NAMES: Record<StatsStreet, string> = {
	flop: 'Flop',
	turn: 'Turn',
	river: 'River'
};

export interface AnalyticsLine {
	key: 'bb_won' | 'three_bet' | 'saw_flop' | 'wtsd' | 'wsd' | 'af';
	label: string;
	value: string;
	/** What the figure means, for a title and a screen reader. */
	about: string;
}

const count = (n: number) => n.toLocaleString('en-US');
const signed = (n: number) => (n > 0 ? `+${count(n)}` : count(n));
const rate = (n: number | null) => (n === null ? '–' : `${n.toFixed(1)}%`);
const factor = (n: number | null) => (n === null ? '–' : n.toFixed(2));

/** A number of chips or big blinds with its sign, as the figures show them. */
export function signedValue(n: number): string {
	return signed(n);
}

export function analyticsLines(a: AnalyticsResponse): AnalyticsLine[] {
	return [
		{
			key: 'bb_won',
			label: 'BB won',
			value: signed(a.bb_won),
			about: 'Big blinds won from play, each hand at its own big blind'
		},
		{
			key: 'three_bet',
			label: '3-bet',
			value: rate(a.three_bet),
			about: 'How often you re-raised a single raise before the flop, when you could'
		},
		{
			key: 'saw_flop',
			label: 'Saw flop',
			value: rate(a.saw_flop),
			about: 'How often you were still in the hand when the flop came'
		},
		{
			key: 'wtsd',
			label: 'WTSD',
			value: rate(a.wtsd),
			about: 'Went to showdown: how often a hand you saw the flop in reached a showdown'
		},
		{
			key: 'wsd',
			label: 'W$SD',
			value: rate(a.wsd),
			about: 'Won at showdown: how often you won chips at the showdowns you reached'
		},
		{
			key: 'af',
			label: 'AF',
			value: factor(a.af),
			about: 'Aggression factor: bets and raises for each call after the flop'
		}
	];
}

/** One row of the table by position. */
export interface PositionRow {
	position: Position;
	name: string;
	hands: string;
	vpip: string;
	pfr: string;
	bb: string;
}

export function positionRows(a: AnalyticsResponse): PositionRow[] {
	return a.positions.map((p) => ({
		position: p.position,
		name: POSITION_NAMES[p.position],
		hands: count(p.hands),
		vpip: rate(p.vpip),
		pfr: rate(p.pfr),
		bb: p.bb_per_100 === null ? '–' : signed(p.bb_per_100)
	}));
}

/** One row of the table by street. */
export interface StreetRow {
	street: StatsStreet;
	name: string;
	seen: string;
	af: string;
}

export function streetRows(a: AnalyticsResponse): StreetRow[] {
	return a.streets.map((s) => ({
		street: s.street,
		name: STREET_NAMES[s.street],
		seen: count(s.seen),
		af: factor(s.af)
	}));
}

const hands = (n: number) => `${count(n)} hand${n === 1 ? '' : 's'}`;

/** The runs of won and lost hands, in words. */
export function streakLines(s: Streaks): string[] {
	const now =
		s.current > 0
			? `On a run of ${hands(s.current)} won.`
			: s.current < 0
				? `On a run of ${hands(-s.current)} lost.`
				: 'On no run just now.';
	return [
		now,
		`Longest run won: ${hands(s.longest_won)}.`,
		`Longest run lost: ${hands(s.longest_lost)}.`
	];
}

/** A pot's size and what was won in it. */
export function potLine(pot: number, net: number, bigBlind: number): string {
	const bb = Math.round((pot / bigBlind) * 10) / 10;
	return `${count(pot)} chips (${count(bb)} BB), won ${signed(net)}`;
}

/** What a board shows for a player, by its rank. */
export function entryValue(
	entry: LeaderboardEntry | LeaderboardYou,
	rank: LeaderboardRank
): string {
	if (rank === 'net') return signed(entry.net);
	return entry.bb_per_100 === null ? '–' : signed(entry.bb_per_100);
}

/** Where the asking player stands, in words. */
export function youLine(you: LeaderboardYou, rank: LeaderboardRank): string {
	const figures = `${hands(you.hands)}, ${RANK_LABELS[rank].toLowerCase()} ${entryValue(you, rank)}`;
	if (you.place !== null) return `You are number ${count(you.place)}: ${figures}.`;
	return `You: ${figures}. ${you.unlisted ?? ''}`.trim();
}
