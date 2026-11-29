// What the server writes into a page's head (P6.7), at app.html's `%rivermind.head%`.
import {
	fullTitle,
	headHtml,
	headTags,
	PRIVATE_PATHS,
	PUBLIC_PAGES,
	publicPage,
	SITE_NAME
} from '../nl/pages.ts';

/** Where app.html leaves room for the head the server writes. */
export const HEAD = '%rivermind.head%';

/**
 * Whether a request is for a page no search engine should keep: a guest's own pages,
 * the design reference, and a private table's invite (P6.7, P6.7a).
 */
export function unlisted(url: URL): boolean {
	return (
		(PRIVATE_PATHS as readonly string[]).includes(url.pathname) ||
		(url.pathname === '/' && url.searchParams.has('invite'))
	);
}

/** The content pages, which render on the server with their own head (`PageMeta.svelte`). */
const RENDERED: ReadonlySet<string> = new Set(
	PUBLIC_PAGES.map((page) => page.path).filter((path) => path !== '/')
);

/**
 * The head the server writes for a page that renders in the browser alone. A link
 * preview never runs a page's script, so the lobby's title, description and social
 * card are written here; an invite gets the lobby's generic card and names no table.
 * A guest's own pages are marked `noindex`, and every other page has the site's name
 * as its title until its script names it.
 */
export function serverHead(url: URL): string {
	if (RENDERED.has(url.pathname)) return '';
	const hidden = unlisted(url);
	if (url.pathname === '/') {
		const lobby = publicPage('/');
		return `<title>${fullTitle(lobby)}</title>\n${headHtml(headTags(lobby, { noindex: hidden }))}`;
	}
	const robots = hidden
		? `\n${headHtml([{ kind: 'name', key: 'robots', content: 'noindex' }])}`
		: '';
	return `<title>${SITE_NAME}</title>${robots}`;
}
