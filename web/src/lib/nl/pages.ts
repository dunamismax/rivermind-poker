// The site's public pages (P6.7): what each is called, what it says it is, and where
// it lives for good. Every public page takes its title, description and social card
// from here (`PageMeta.svelte`, or `hooks.server.ts` for the lobby, which renders in
// the browser alone), and the sitemap lists exactly these.

/** Where the site lives: canonical addresses and social cards name it, whatever host served the page. */
export const SITE_URL = 'https://rivermindpoker.com';

/** The site's name, as titles and social cards end. */
export const SITE_NAME = 'RiverMind Poker';

/** The social card's image (`pnpm art` draws it), and its size. */
export const SOCIAL_CARD = { path: '/social-card.png', width: 1200, height: 630 } as const;

export interface PublicPage {
	path: string;
	/** The page's own title, before “· RiverMind Poker”. */
	title: string;
	/** What a search result or a shared link says under the title. */
	description: string;
	/** Its name in the content pages' links, where it has one. */
	link?: string;
}

/** Every public page, the lobby first, then the learning pages and the rest. */
export const PUBLIC_PAGES = [
	{
		path: '/',
		title: 'Free no-limit hold’em',
		description:
			'Play no-limit Texas hold’em free, for play chips only, at 2 to 9 seats against people and labelled bots, with end-to-end encrypted table voice. No sign-up.'
	},
	{
		path: '/learn',
		title: 'How to play no-limit hold’em',
		description:
			'A beginner’s guide to no-limit Texas hold’em: the button and the blinds, the four betting rounds, what you can do on your turn, the showdown, and a hand played through.',
		link: 'How to play'
	},
	{
		path: '/hand-rankings',
		title: 'Poker hand rankings',
		description:
			'Every Texas hold’em hand from the straight flush down to high card, with an example of each, and how ties and kickers are settled.',
		link: 'Hand rankings'
	},
	{
		path: '/rules',
		title: 'Table rules',
		description:
			'The rules at RiverMind Poker’s no-limit hold’em tables: the order of play, when you can fold, check, bet and raise, side pots, who shows first at showdown and when hands are mucked.',
		link: 'Rules'
	},
	{
		path: '/fairness',
		title: 'Rules and fair dealing',
		description:
			'How RiverMind Poker shuffles and deals, keeps every hand private, and runs its no-limit hold’em tables.',
		link: 'Fair dealing'
	},
	{
		path: '/bots',
		title: 'The bots',
		description:
			'The bots at RiverMind Poker: how each one plays, and the published measurement behind every claim about how well the trained ones play.',
		link: 'The bots'
	},
	{
		path: '/privacy',
		title: 'Privacy',
		description:
			'What RiverMind Poker keeps about you, in the browser and in the iPhone app, how long, and how to delete it: optional accounts, no ads and no trackers.'
	},
	{
		path: '/terms',
		title: 'Terms',
		description:
			'The terms of play at RiverMind Poker: play chips only, forever; voice for adults; how reports are handled.'
	},
	{
		path: '/support',
		title: 'Support',
		description:
			'Help with RiverMind Poker: your guest and chips, table voice, the iPhone app, and how to report a problem.'
	}
] as const satisfies readonly PublicPage[];

export type PublicPath = (typeof PUBLIC_PAGES)[number]['path'];

/** A public page's entry. */
export function publicPage(path: PublicPath): PublicPage {
	return PUBLIC_PAGES.find((page) => page.path === path)!;
}

/** The learning pages, as each content page links them at its foot. */
export const LEARN_LINKS = PUBLIC_PAGES.filter(
	(page): page is (typeof PUBLIC_PAGES)[number] & { link: string } => 'link' in page
);

/** The full title a page shows in a tab and a search result. */
export function fullTitle(page: PublicPage): string {
	return `${page.title} · ${SITE_NAME}`;
}

/**
 * Pages that are a guest's own or no one's to find: personal hand histories, the
 * guest's page, their settings (P6.5) and the design reference. They answer with `noindex`, as does a
 * private table's invite (`/?invite=…`), and none is in the sitemap.
 */
export const PRIVATE_PATHS = [
	'/hands',
	'/guest',
	'/profile',
	'/settings',
	'/style',
	'/stats',
	'/leaderboard',
	'/player',
	'/friends',
	'/clubs',
	'/tournaments'
] as const;

/** The sitemap: every public page, by its canonical address. */
export function sitemap(): string {
	const urls = PUBLIC_PAGES.map((page) => `\t<url><loc>${SITE_URL}${page.path}</loc></url>`);
	return (
		'<?xml version="1.0" encoding="UTF-8"?>\n' +
		'<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">\n' +
		urls.join('\n') +
		'\n</urlset>\n'
	);
}

/** One element of a page's head: a `<meta>` by name or property, or the canonical `<link>`. */
export type HeadTag =
	{ kind: 'name' | 'property'; key: string; content: string } | { kind: 'canonical'; href: string };

/**
 * The head's metadata for a page: its description, canonical address and social card.
 * The content pages render it through `PageMeta.svelte`; the lobby renders in the
 * browser alone and link previews never run its script, so the server writes the
 * lobby's into its page (`headHtml`, `hooks.server.ts`).
 */
export function headTags(page: PublicPage, { noindex = false } = {}): HeadTag[] {
	const title = fullTitle(page);
	const url = `${SITE_URL}${page.path}`;
	const tags: HeadTag[] = [
		{ kind: 'name', key: 'description', content: page.description },
		{ kind: 'property', key: 'og:type', content: 'website' },
		{ kind: 'property', key: 'og:site_name', content: SITE_NAME },
		{ kind: 'property', key: 'og:title', content: title },
		{ kind: 'property', key: 'og:description', content: page.description },
		{ kind: 'property', key: 'og:url', content: url },
		{ kind: 'property', key: 'og:image', content: `${SITE_URL}${SOCIAL_CARD.path}` },
		{ kind: 'property', key: 'og:image:width', content: String(SOCIAL_CARD.width) },
		{ kind: 'property', key: 'og:image:height', content: String(SOCIAL_CARD.height) },
		{
			kind: 'property',
			key: 'og:image:alt',
			content: 'The RiverMind mark, a gold spade crossed by a river'
		},
		{ kind: 'name', key: 'twitter:card', content: 'summary_large_image' },
		{ kind: 'name', key: 'twitter:title', content: title },
		{ kind: 'name', key: 'twitter:description', content: page.description }
	];
	// A page kept out of search names no canonical address: it has none to give.
	if (noindex) return [{ kind: 'name', key: 'robots', content: 'noindex' }, ...tags];
	return [...tags, { kind: 'canonical', href: url }];
}

/** Escapes text for an HTML attribute. */
function attribute(text: string): string {
	return text.replace(/&/g, '&amp;').replace(/"/g, '&quot;').replace(/</g, '&lt;');
}

/** `headTags` as HTML, for a page the server writes them into. */
export function headHtml(tags: HeadTag[]): string {
	return tags
		.map((tag) =>
			tag.kind === 'canonical'
				? `<link rel="canonical" href="${attribute(tag.href)}" />`
				: `<meta ${tag.kind}="${tag.key}" content="${attribute(tag.content)}" />`
		)
		.join('\n');
}
