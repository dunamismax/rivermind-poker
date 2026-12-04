import { describe, expect, it } from 'vitest';
import { serverHead, unlisted } from './head.ts';

const at = (path: string) => new URL(path, 'http://127.0.0.1:4320');

// The head the server writes (P6.7): the lobby's card for link previews, noindex for a
// guest's own pages and invites, and nothing for a content page, which has its own.
describe('the server-written head', () => {
	it('gives the lobby its title, description, social card and canonical address', () => {
		const head = serverHead(at('/'));
		expect(head).toMatch(/^<title>Free no-limit hold’em · RiverMind Poker<\/title>/);
		expect(head).toContain(
			'<meta property="og:image" content="https://rivermindpoker.com/social-card.png" />'
		);
		expect(head).toContain('<link rel="canonical" href="https://rivermindpoker.com/" />');
		expect(head).not.toContain('noindex');
	});

	it('gives an invite the generic card, kept out of search and naming no table', () => {
		const head = serverHead(at('/?invite=abc123'));
		expect(head).toContain('<meta name="robots" content="noindex" />');
		expect(head).toContain('og:title');
		expect(head).not.toContain('abc123');
		expect(head).not.toContain('canonical');
		expect(unlisted(at('/?invite=abc123'))).toBe(true);
	});

	it('keeps a guest’s own pages and the design reference out of search', () => {
		for (const path of ['/hands', '/guest', '/profile', '/settings', '/style']) {
			expect(unlisted(at(path))).toBe(true);
			expect(serverHead(at(path))).toBe(
				'<title>RiverMind Poker</title>\n<meta name="robots" content="noindex" />'
			);
		}
	});

	it('leaves a content page’s head to the page, and lists it', () => {
		for (const path of ['/learn', '/hand-rankings', '/rules', '/fairness', '/bots', '/privacy']) {
			expect(serverHead(at(path))).toBe('');
			expect(unlisted(at(path))).toBe(false);
		}
		expect(serverHead(at('/missing'))).toBe('<title>RiverMind Poker</title>');
	});
});
