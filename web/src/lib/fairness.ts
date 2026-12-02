// The exact odds /fairness quotes (P7.9), from fairness-odds.json, which
// `node scripts/fairness.ts odds` writes. Safe for browsers.
import ODDS from './fairness-odds.json' with { type: 'json' };

/** "221" for 1/221, "25" for 49/1207: one in how many hands, as people say it. */
export function oneIn(fraction: string): string {
	const [num, den] = fraction.split('/').map(Number);
	const n = den / num;
	return n >= 10
		? Math.round(n).toLocaleString('en-US')
		: n.toLocaleString('en-US', { maximumFractionDigits: 1 });
}

const sevenCards = (name: string): string => {
	const i = ODDS.sevenCards.names.indexOf(name);
	return `${ODDS.sevenCards.counts[i]}/${ODDS.sevenCards.total}`;
};

/** The figures the page quotes, each "one in N hands". */
export const QUOTED = {
	givenPair: oneIn(ODDS.pocketPair.given),
	anyPair: oneIn(ODDS.pocketPair.any),
	acesAtNine: oneIn(ODDS.anyone[9].aces),
	acesAtSix: oneIn(ODDS.anyone[6].aces),
	quadsForYou: oneIn(sevenCards('Four of a Kind')),
	straightFlushForYou: oneIn(sevenCards('Straight Flush')),
	quadsAtNine: oneIn(ODDS.anyone[9].anyQuads),
	quadAcesAtNine: oneIn(ODDS.anyone[9].quadsOfRank),
	quadsAtTwo: oneIn(ODDS.anyone[2].anyQuads)
} as const;
