import { describe, expect, it } from 'vitest';
import { cards } from '../engine/cards.ts';
import { evaluate, rankClass } from '../engine/evaluator.ts';
import { deal, play } from '../server/engine/testing.ts';
import { potTotal, type HandState } from '../server/engine/state.ts';
import { HAND_CLASSES, nameHand } from './hand-name.ts';
import { KICKER_EXAMPLE, parseCards, RANKINGS, WORKED_HAND } from './learn.ts';
import { headTags, PRIVATE_PATHS, PUBLIC_PAGES, sitemap, SITE_URL } from './pages.ts';

// The learning pages (P6.7) teach what the engine does: every example is held to the
// evaluator, and the worked hand is played through the engine chip for chip.
describe('the hand rankings', () => {
	it('lists every class once, best first, each with an example of that class', () => {
		expect(RANKINGS.map((r) => r.class)).toEqual([...HAND_CLASSES]);
		const values = RANKINGS.map((r) => evaluate(cards(r.example)));
		RANKINGS.forEach((r, i) => {
			expect(parseCards(r.example)).toHaveLength(5);
			expect(rankClass(values[i]), r.title).toBe(i + 1);
			expect(nameHand(parseCards(r.example)).class).toBe(r.class);
		});
	});

	it('settles the kicker example as the page says', () => {
		const { board, first, second, split } = KICKER_EXAMPLE;
		const value = (hole: string) => evaluate(cards(`${hole} ${board}`));
		// Lower is better: the ace kicker beats the queen, and a second ace splits.
		expect(value(first)).toBeLessThan(value(second));
		expect(value(split)).toBe(value(first));
	});
});

describe('the worked hand', () => {
	it('plays as the guide tells it, pot by pot', () => {
		const { stack, hole, opponent, board, steps } = WORKED_HAND;
		// You on the button (S0), the small blind (S1), the big blind (S2).
		let state: HandState = deal([stack, stack, stack], 0, { 0: hole, 2: opponent }, board);
		expect([state.smallBlindSeat, state.bigBlindSeat]).toEqual([1, 2]);
		const scripts = ['S0:r300 S1:f S2:c', 'S2:k S0:b400 S2:c', 'S2:k S0:k', 'S2:b900 S0:c'];
		scripts.forEach((script, i) => {
			state = play(state, script);
			if (state.result === null) expect(potTotal(state), steps[i].street).toBe(steps[i].pot);
			if (steps[i + 1].board)
				expect(state.board).toEqual(cards(steps[i + 1].board!).slice(0, state.board.length));
		});
		const result = state.result!;
		expect(result.showdown).toBe(true);
		// The last to bet on the river shows first, and loses.
		expect(result.shown).toEqual([2, 0]);
		expect(result.winnings[0]).toBe(steps.at(-1)!.pot);
		expect(nameHand(parseCards(`${hole} ${board}`)).class).toBe('pair');
		expect(nameHand(parseCards(`${opponent} ${board}`)).name).toBe('queen-high');
	});
});

describe('the public pages', () => {
	it('each has a title, a description and a canonical address, and the sitemap lists them all', () => {
		const xml = sitemap();
		for (const page of PUBLIC_PAGES) {
			expect(page.description.length, page.path).toBeGreaterThan(50);
			expect(page.description.length, page.path).toBeLessThanOrEqual(200);
			expect(xml).toContain(`<loc>${SITE_URL}${page.path}</loc>`);
			expect(headTags(page)).toContainEqual({ kind: 'canonical', href: `${SITE_URL}${page.path}` });
		}
		for (const path of PRIVATE_PATHS) expect(xml).not.toContain(`${SITE_URL}${path}<`);
		expect(xml).not.toContain('invite');
	});

	it('names no canonical address on a page kept out of search', () => {
		const tags = headTags(PUBLIC_PAGES[0], { noindex: true });
		expect(tags[0]).toEqual({ kind: 'name', key: 'robots', content: 'noindex' });
		expect(tags.some((t) => t.kind === 'canonical')).toBe(false);
	});
});
