import { expect, noOverflow, seated, test } from './fixtures.ts';
import { PUBLIC_PAGES, SITE_URL } from '../src/lib/nl/pages.ts';

// The content pages (P6.7): rendered on the server with their title, description,
// canonical address and social card, linked to each other and the lobby, listed in the
// sitemap; a guest's own pages and invites kept out of search.

const CONTENT = PUBLIC_PAGES.filter((page) => page.path !== '/');

test('each content page arrives whole, with its metadata and social card', async ({ request }) => {
	for (const page of CONTENT) {
		const response = await request.get(page.path);
		expect(response.status(), page.path).toBe(200);
		expect(response.headers()['x-robots-tag'], page.path).toBeUndefined();
		expect(response.headers()['content-security-policy'], page.path).toMatch(/script-src 'self'/);
		const html = await response.text();
		// Rendered on the server: the page's text is in the HTML, before any script runs.
		expect(html, page.path).toMatch(/<h2[^>]*>[^<]+<\/h2>/);
		expect(html.match(/<title>/g), page.path).toHaveLength(1);
		expect(html).toContain(`<title>${page.title} · RiverMind Poker</title>`);
		expect(html).toContain(`<link rel="canonical" href="${SITE_URL}${page.path}"`);
		expect(html).toContain(`<meta property="og:image" content="${SITE_URL}/social-card.png"`);
		expect(html).toContain('<meta name="twitter:card" content="summary_large_image"');
		// No Smart App Banner: iOS 1.0 ships via TestFlight only, not the public App Store (D-34, P5D.17).
		expect(html).not.toContain('apple-itunes-app');
		// Links a crawler can follow back to the lobby and to the learning pages
		// (relative, as SvelteKit writes them).
		expect(html).toMatch(/<a [^>]*href="\.\/"/);
		expect(html).toContain('href="./learn"');
		expect(html).not.toContain('%rivermind.');
	}
	const card = await request.get('/social-card.png');
	expect(card.headers()['content-type']).toBe('image/png');
	// The web app manifest the head links (P7.7), and the icons it names.
	const manifest = await request.get('/manifest.webmanifest');
	expect(manifest.status()).toBe(200);
	expect(manifest.headers()['content-type']).toMatch(/^application\/manifest\+json/);
	for (const icon of ((await manifest.json()) as { icons: { src: string }[] }).icons)
		expect((await request.get(icon.src)).status(), icon.src).toBe(200); // The notices of the packages the pages bundle, which the terms link (P7.7).
	const notices = await request.get('/third-party-notices.txt');
	expect(notices.status()).toBe(200);
	expect(notices.headers()['content-type']).toMatch(/^text\/plain/);
	expect(await notices.text()).toContain('== svelte ');
	const terms = await (await request.get('/terms')).text();
	expect(terms).toContain('href="/third-party-notices.txt"');
});

test('the lobby’s own head names it for link previews, and an invite’s stays generic and unlisted', async ({
	request
}) => {
	const lobby = await request.get('/');
	const html = await lobby.text();
	expect(html).toContain('<title>Free no-limit hold’em · RiverMind Poker</title>');
	expect(html).toContain(`<link rel="canonical" href="${SITE_URL}/"`);
	expect(lobby.headers()['x-robots-tag']).toBeUndefined();
	// The lobby renders in the browser alone: a reader with no script gets what the site
	// is and links to the pages that read without it, and no page is left with the
	// template's placeholder in it.
	expect(html).toContain('<noscript><h1>RiverMind Poker</h1>');
	expect(html).toContain('<li><a href="/learn">How to play</a></li>');
	expect(html).not.toContain('%rivermind.');

	const invite = await request.get('/?invite=secret-code');
	expect(invite.headers()['x-robots-tag']).toBe('noindex');
	const shared = await invite.text();
	expect(shared).not.toContain('<noscript>');
	expect(shared).not.toContain('%rivermind.');
	expect(shared).toContain('<meta name="robots" content="noindex"');
	expect(shared).toContain('og:title');
	expect(shared).not.toContain('secret-code');
	for (const path of [
		'/hands',
		'/guest',
		'/profile',
		'/settings',
		'/style',
		'/clubs',
		'/tournaments'
	]) {
		const response = await request.get(path);
		expect(response.headers()['x-robots-tag'], path).toBe('noindex');
		const text = await response.text();
		expect(text, path).toContain('<meta name="robots" content="noindex"');
		expect(text, path).not.toContain('%rivermind.');
	}
});

test('the sitemap lists every public page and nothing personal, and robots.txt names it', async ({
	request
}) => {
	const sitemap = await request.get('/sitemap.xml');
	expect(sitemap.status()).toBe(200);
	expect(sitemap.headers()['content-type']).toMatch(/^application\/xml/);
	const xml = await sitemap.text();
	const listed = [...xml.matchAll(/<loc>([^<]+)<\/loc>/g)].map((m) => m[1]);
	expect(listed).toEqual(PUBLIC_PAGES.map((page) => `${SITE_URL}${page.path}`));
	for (const path of listed) {
		expect((await request.get(new URL(path).pathname)).status(), path).toBe(200);
	}
	expect(await (await request.get('/robots.txt')).text()).toContain(
		`Sitemap: ${SITE_URL}/sitemap.xml`
	);
});

test('from the guide, a visitor reaches the lobby and starts practice (P6.7)', async ({
	page,
	cspViolations
}) => {
	await page.goto('/learn');
	await expect(page.getByRole('heading', { name: 'How to play no-limit hold’em' })).toBeVisible();
	await expect(page.getByRole('group', { name: 'Your cards' })).toBeVisible();
	await noOverflow(page);
	for (const path of ['/hand-rankings', '/rules']) {
		await page.goto(path);
		await expect(page.getByRole('navigation', { name: 'Learn' })).toBeVisible();
		await noOverflow(page);
	}
	await page
		.getByRole('navigation', { name: 'Learn' })
		.getByRole('link', { name: 'How to play' })
		.click();
	await expect(page).toHaveURL(/\/learn$/);
	await page.getByRole('link', { name: 'Practice against bots' }).click();
	await expect(page).toHaveURL(/\/$/);
	await page.getByRole('button', { name: 'Practice vs bots' }).click();
	await expect(seated(page)).toBeVisible();
	await expect(page.getByText('Practice', { exact: true })).toBeVisible();
	expect(cspViolations).toEqual([]);
});

test('the lobby links to the guide', async ({ page }) => {
	await page.goto('/');
	await page
		.getByRole('navigation', { name: 'More' })
		.getByRole('link', { name: 'How to play' })
		.click();
	await expect(page).toHaveURL(/\/learn$/);
	await expect(page.getByRole('heading', { name: 'Four rounds of betting' })).toBeVisible();
});
