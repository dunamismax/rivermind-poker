// The words of the stats panel (P6.2), kept apart from the page so the iPhone app
// can show the same ones.
import type { StatsResponse } from '../protocol-v2.ts';

export interface StatLine {
	key: 'hands' | 'net' | 'vpip' | 'pfr' | 'bb';
	label: string;
	value: string;
	/** What the figure means, for a title and a screen reader. */
	about: string;
}

export const STATS_TITLE = 'Your stats';
export const STATS_NOTE =
	'From hands at tables played for your wallet’s chips. Practice hands do not count.';
export const NO_STATS = 'No hands at a wallet table yet: your stats start with your first one.';

const count = (n: number) => n.toLocaleString('en-US');
const signed = (n: number) => (n > 0 ? `+${count(n)}` : count(n));
const rate = (n: number | null) => (n === null ? '–' : `${n.toFixed(1)}%`);

export function statLines(stats: StatsResponse): StatLine[] {
	return [
		{ key: 'hands', label: 'Hands', value: count(stats.hands), about: 'Hands you were dealt into' },
		{
			key: 'net',
			label: 'Net chips',
			value: signed(stats.net),
			about: 'Chips won less chips lost'
		},
		{
			key: 'vpip',
			label: 'VPIP',
			value: rate(stats.vpip),
			about: 'How often you put chips in before the flop by choice: a call, bet or raise'
		},
		{
			key: 'pfr',
			label: 'PFR',
			value: rate(stats.pfr),
			about: 'How often you raised before the flop'
		},
		{
			key: 'bb',
			label: 'BB/100',
			value: stats.bb_per_100 === null ? '–' : signed(stats.bb_per_100),
			about: 'Big blinds won per 100 hands'
		}
	];
}

/** The line under the figures about practice hands, or nothing when there are none. */
export function practiceLine(stats: StatsResponse): string | null {
	if (stats.practice_hands === 0) return null;
	const n = stats.practice_hands;
	return `${count(n)} practice hand${n === 1 ? '' : 's'} not counted.`;
}
