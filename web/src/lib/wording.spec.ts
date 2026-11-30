import { describe, expect, it } from 'vitest';
import { cardName } from './wording.ts';

describe('cardName', () => {
	it('names cards', () => {
		expect(cardName({ rank: 14, suit: 'spades' })).toBe('Ace of spades');
		expect(cardName({ rank: 11, suit: 'hearts' })).toBe('Jack of hearts');
		expect(cardName({ rank: 10, suit: 'clubs' })).toBe('10 of clubs');
	});
});
