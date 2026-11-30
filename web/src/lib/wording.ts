// Card names, for alt text and the words a screen reader hears.

import type { Card } from './protocol-v2.ts';

const RANK_NAMES: Record<number, string> = { 11: 'Jack', 12: 'Queen', 13: 'King', 14: 'Ace' };

/** "Ace of spades", "10 of hearts": the card's name, for alt text. */
export function cardName(card: Card): string {
	return `${RANK_NAMES[card.rank] ?? String(card.rank)} of ${card.suit}`;
}
