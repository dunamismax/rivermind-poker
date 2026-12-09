// What the server writes into a page's head (P6.7), at app.html's `%rivermind.head%`, and
// into the lobby's body for a reader with no script, at `%rivermind.body%`.
import {
	fullTitle,
	headHtml,
	headTags,
	PRIVATE_PATHS,
	PUBLIC_PAGES,
	publicPage,
	SITE_NAME,
	type PublicPage
} from '../nl/pages.ts';

/** Where app.html leaves room for the head the server writes. */
export const HEAD = '%rivermind.head%';
/** Where app.html leaves room, after the app, for what the server writes for a reader with no script. */
export const BODY = '%rivermind.body%';

const escape = (text: string) =>
	text.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');

/**
 * What the lobby says to a reader that runs no script: a crawler that does not render,
 * a text browser, a person with scripts off. The lobby renders in the browser alone, so
 * without this its body was empty: now it says what the site is and links the pages that
 * do read without script. Plain elements only, since the stylesheet comes with the script
 * and the policy allows no inline style. Nothing for any other page, or for an invite.
 */
export function serverBody(url: URL): string {
	if (url.pathname !== '/' || unlisted(url)) return '';
	const lobby = publicPage('/');
	const pages: readonly PublicPage[] = PUBLIC_PAGES;
	const links = pages
		.filter((page) => page.path !== '/')
		.map((page) => `<li><a href="${page.path}">${escape(page.link ?? page.title)}</a></li>`)
		.join('');
	return (
		`<noscript><h1>${escape(SITE_NAME)}</h1><p>${escape(lobby.description)}</p>` +
		'<p>The tables need JavaScript: turn it on to play. These pages read without it:</p>' +
		`<ul>${links}</ul></noscript>`
	);
}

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
