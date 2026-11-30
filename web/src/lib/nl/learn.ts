// What the learning pages show (P6.7): the hand rankings with an example of each, and
// the beginner guide's worked hand. Kept out of the pages so `learn.spec.ts` can hold
// every example to the evaluator and every chip in the worked hand to the engine's rules.
import type { Card, Suit } from '../protocol-v2.ts';
import type { HandClass } from './hand-name.ts';

const SUIT: Record<string, Suit> = { s: 'spades', h: 'hearts', d: 'diamonds', c: 'clubs' };
const RANK: Record<string, number> = { T: 10, J: 11, Q: 12, K: 13, A: 14 };

/** Cards from text such as "As Td 7c". */
export function parseCards(text: string): Card[] {
	return text
		.split(/\s+/)
		.filter(Boolean)
		.map((c) => {
			const rank = RANK[c[0]] ?? Number(c[0]);
			const suit = SUIT[c[1]];
			if (!(rank >= 2 && rank <= 14) || !suit || c.length !== 2) throw new RangeError(c);
			return { rank, suit };
		});
}

export interface Ranking {
	class: HandClass;
	/** Its name as a heading. */
	title: string;
	text: string;
	/** Five cards that make it. */
	example: string;
}

/** The hands, best first. */
export const RANKINGS: readonly Ranking[] = [
	{
		class: 'straight flush',
		title: 'Straight flush',
		text: 'Five cards in a row, all of one suit. The best of all, ace to ten, is a royal flush.',
		example: '9h 8h 7h 6h 5h'
	},
	{
		class: 'four of a kind',
		title: 'Four of a kind',
		text: 'All four cards of one rank, with any fifth card.',
		example: 'Qs Qh Qd Qc 7s'
	},
	{
		class: 'full house',
		title: 'Full house',
		text: 'Three of one rank and two of another. Between two full houses, the three decide first.',
		example: 'Ks Kh Kd 4c 4h'
	},
	{
		class: 'flush',
		title: 'Flush',
		text: 'Any five cards of one suit. Between two flushes, the highest card decides, then the next.',
		example: 'Ad Jd 8d 6d 2d'
	},
	{
		class: 'straight',
		title: 'Straight',
		text: 'Five cards in a row, of any suits. The ace plays high (ace to ten) or low (five to ace, the lowest straight).',
		example: 'Tc 9d 8s 7h 6c'
	},
	{
		class: 'three of a kind',
		title: 'Three of a kind',
		text: 'Three cards of one rank, with two others.',
		example: '7s 7h 7d Kc 3s'
	},
	{
		class: 'two pair',
		title: 'Two pair',
		text: 'Two cards of one rank and two of another. The higher pair decides first, then the lower, then the fifth card.',
		example: 'Jc Jh 5s 5d Ac'
	},
	{
		class: 'pair',
		title: 'One pair',
		text: 'Two cards of one rank. Between two equal pairs, the other three cards decide, highest first.',
		example: 'Th Ts Ad 8c 4h'
	},
	{
		class: 'high card',
		title: 'High card',
		text: 'None of the above. The highest card plays, then the next, and so on.',
		example: 'As Qc 9d 6h 3s'
	}
];

/** The tie-break example: the board, and two players' hole cards. */
export const KICKER_EXAMPLE = {
	board: 'Ks Kh 7d 7c 2s',
	first: 'Ah 3d',
	second: 'Qc Jc',
	split: 'Ac 4c'
} as const;

/** One step of the worked hand: what happened, and the pot after it. */
export interface WorkedStep {
	street: 'Before the flop' | 'The flop' | 'The turn' | 'The river' | 'Showdown';
	/** The board after this street's cards, if any. */
	board?: string;
	text: string;
	pot: number;
}

/**
 * The beginner guide's hand: three players with 10,000 chips each, blinds of 50 and 100.
 * You are on the button with the ace and queen; the big blind bets the river with nothing
 * and, as the last to bet, shows first.
 */
export const WORKED_HAND = {
	blinds: [50, 100] as const,
	stack: 10_000,
	hole: 'As Qd',
	opponent: 'Jh Th',
	board: 'Qh 9c 4s 2d 7c',
	steps: [
		{
			street: 'Before the flop',
			text: 'The small blind posts 50 and the big blind 100, and everyone gets two cards. Three-handed, the button acts first before the flop. You raise to 300. The small blind folds, giving up the 50 already in. The big blind calls, putting in 200 more.',
			pot: 650
		},
		{
			street: 'The flop',
			board: 'Qh 9c 4s',
			text: 'Three cards are dealt face up for everyone. You have a pair of queens, with the best kicker, the ace. From now on the first player left of the button acts first, so the big blind does: they check. You bet 400, and they call.',
			pot: 1450
		},
		{
			street: 'The turn',
			board: 'Qh 9c 4s 2d',
			text: 'A fourth card. The big blind checks, and you check too.',
			pot: 1450
		},
		{
			street: 'The river',
			board: 'Qh 9c 4s 2d 7c',
			text: 'The fifth and last card. The big blind bets 900. You still have a pair of queens, and you call.',
			pot: 3250
		},
		{
			street: 'Showdown',
			text: 'The big blind made the last bet on the river, so they show first: the jack and ten of hearts, which missed their straight, for queen-high. Your pair of queens beats it, so you show and win the pot of 3,250. Had their hand beaten yours, yours would have been mucked unseen.',
			pot: 3250
		}
	] satisfies WorkedStep[]
} as const;
