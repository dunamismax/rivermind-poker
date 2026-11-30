import { execSync } from 'node:child_process';
import type { Page } from '@playwright/test';
import {
	expect,
	handNumber,
	nameOf,
	noOverflow,
	playUntil,
	playUntilHand,
	row,
	seated,
	sitDown,
	startButton,
	stranger,
	tableIdOf,
	withCsp as test
} from './fixtures.ts';

// Runs against a deployed site; see playwright.live.config.ts. Live hands are
// slower (a 3 s pause between hands, 0.6 s per bot action), so waits are longer.

const LIVE_HAND_MS = 150_000;

test.afterEach(({ cspViolations }) => {
	expect(cspViolations).toEqual([]);
});

async function leave(page: Page): Promise<void> {
	await page.getByRole('button', { name: 'Leave table' }).click();
	await expect(startButton(page)).toBeVisible();
}

async function myCards(page: Page): Promise<(string | null)[]> {
	return page
		.getByRole('group', { name: /^Your seat/ })
		.locator('img')
		.evaluateAll((cards) => cards.map((card) => card.getAttribute('alt')));
}

test('serves the client with the site headers', async ({ page, request }) => {
	const html = await request.get('/');
	expect(html.status()).toBe(200);
	expect(html.headers()['cache-control']).toBe('no-cache');
	// The page's own policy: 'self' plus the hash of SvelteKit's start-up script.
	const policy = html.headers()['content-security-policy'];
	expect(policy).toMatch(/script-src 'self'( 'wasm-unsafe-eval')? 'sha256-[^']+';/);
	// A reload's 304 must not bring a different policy: Chromium would apply it to
	// the cached page and block the start-up script.
	const again = await request.get('/', { headers: { 'if-none-match': html.headers()['etag'] } });
	expect(again.status()).toBe(304);
	expect(again.headers()['content-security-policy'] ?? policy).toBe(policy);
	expect((await request.get('/some/route')).status()).toBe(404);
	const asset = (await html.text()).match(/\/_app\/immutable\/[^"']+\.js/)?.[0];
	expect(asset).toBeTruthy();
	const script = await request.get(asset!);
	expect(script.status()).toBe(200);
	expect(script.headers()['cache-control']).toMatch(/^public, ?max-age=31536000, ?immutable$/);
	expect((await request.get('/_app/immutable/missing.js')).status()).toBe(404);
	const config = await request.get('/api/config');
	expect(config.ok()).toBe(true);
	expect((await config.json()).protocol).toBe(2);
	await page.goto('/');
	await expect(page.getByRole('heading', { name: 'No-limit hold’em' })).toBeVisible();
	await expect(startButton(page)).toBeVisible();
});

for (const seats of [2, 6, 9]) {
	test(`plays a hand at ${seats} seats`, async ({ page }) => {
		await sitDown(page, seats, { bots: /RiverMind Easy/ });
		await expect(page.locator('.seat[data-seat]')).toHaveCount(seats);
		await expect(page.locator('.seat .bot')).toHaveCount(seats - 1);
		await playUntilHand(page, 2, LIVE_HAND_MS);
		await noOverflow(page);
		await leave(page);
	});
}

test('sits out, comes back and rebuys', async ({ page }) => {
	await sitDown(page, 3, { bots: /Calling bot/, buyIn: /40 big blinds/ });
	await expect(page.locator('.seat.acting .clock')).toHaveCount(1); // a turn clock is running
	await page.getByRole('button', { name: 'Sit out next hand' }).click();
	const sittingOut = page.getByText('You are sitting out.');
	await playUntil(page, () => sittingOut.isVisible(), LIVE_HAND_MS);
	await page.getByRole('button', { name: 'I’m back' }).click();
	await expect(page.getByRole('group', { name: 'Your action' })).toBeVisible({ timeout: 60_000 });
	await page.getByRole('spinbutton', { name: 'Rebuy amount' }).fill('25');
	await page.getByRole('button', { name: 'Rebuy' }).click();
	await expect(
		page
			.getByText(/^\+25 after this hand$/)
			.or(page.getByRole('region', { name: 'Hand log' }).getByText(/adds 25/))
	).toBeVisible();
	await leave(page);
});

test('a guest practises against RiverMind Easy in one click and resumes after a reload', async ({
	page
}) => {
	// P6.0b: no buy-in, a labelled bot, the same table after a reload, and the wallet untouched.
	await page.goto('/');
	const wallet = () =>
		page.evaluate(
			async () => ((await (await fetch('/api/wallet')).json()) as { balance: number }).balance
		);
	await expect(page.getByRole('button', { name: 'Practice vs bots' })).toBeVisible();
	const before = await wallet();
	await page.getByRole('button', { name: 'Practice vs bots' }).click();
	await expect(seated(page)).toBeVisible();
	await expect(page.getByText('Practice', { exact: true })).toBeVisible();
	await expect(page.locator('.seat[data-seat="1"]')).toContainText('RiverMind Easy');
	await expect.poll(() => handNumber(page), { timeout: 30_000 }).toBeGreaterThanOrEqual(1);
	await noOverflow(page);
	const tableId = await tableIdOf(page);
	await page.reload();
	await expect(seated(page)).toBeVisible();
	expect(await tableIdOf(page)).toBe(tableId);
	const resumed = await handNumber(page);
	await playUntilHand(page, resumed + 1, LIVE_HAND_MS);
	expect(await wallet()).toBe(before);
	await page.getByRole('button', { name: 'Leave table' }).click();
	await expect(page.getByRole('button', { name: 'Practice vs bots' })).toBeVisible();
	expect(await wallet()).toBe(before);
});

test('two people play together from the lobby', async ({ page, browser }) => {
	await sitDown(page, 3, { bots: /RiverMind Easy/ });
	const tableId = await tableIdOf(page);
	const bob = await stranger(browser);
	await bob.goto('/');
	await row(bob, tableId).getByRole('button', { name: 'Sit down' }).click();
	// The bot whose seat Bob takes finishes its hand first; then Bob sits.
	await playUntil(page, async () => seated(bob).isVisible(), LIVE_HAND_MS);
	await expect(page.locator('.seat').filter({ hasText: await nameOf(bob) })).toBeVisible();
	await expect(page.locator('.seat .bot')).toHaveCount(1);
	const target = (await handNumber(page)) + 1;
	await Promise.all([
		playUntilHand(page, target, LIVE_HAND_MS),
		playUntilHand(bob, target, LIVE_HAND_MS)
	]);
	await leave(bob);
	await bob.context().close();
	await leave(page);
});

test('continues a hand across a service restart', async ({ page }) => {
	const restart = process.env.LIVE_RESTART_COMMAND;
	test.skip(!restart, 'set LIVE_RESTART_COMMAND to check a live restart');
	await sitDown(page, 6, { bots: /Calling bot/ });
	const panel = page.getByRole('group', { name: 'Your action' });
	await expect(panel).toBeVisible({ timeout: 60_000 }); // mid-hand, our turn
	const hand = await handNumber(page);
	const cards = await myCards(page);
	const call = await panel.getByRole('button', { name: /^(Check|Call \d+)$/ }).textContent();
	// The connection's own status, the table's lamp: the page's header shows the same one,
	// a seat has a `.status` label too, and for a moment after rejoining the player's own
	// seat reads "Away", until the server sees them connected.
	const status = page.getByRole('region', { name: 'Table' }).locator('.status[data-state]');
	// Note every state it passes through: a restart command that waits for the service to
	// answer can return after the page has already lost the connection and found it again.
	// Each change is timed too, on the page's clock, for the restart time P7.2 records.
	await status.evaluate((lamp) => {
		const seen: string[] = [];
		const at: number[] = [];
		Object.assign(window, { __states: seen, __stateTimes: at });
		new MutationObserver(() => {
			seen.push((lamp as HTMLElement).dataset.state ?? '');
			at.push(Date.now());
		}).observe(lamp, { attributes: true, attributeFilter: ['data-state'] });
	});
	const asked = await page.evaluate(() => Date.now());
	execSync(restart!, { stdio: 'inherit' });
	await expect
		.poll(() => page.evaluate(() => (window as unknown as { __states: string[] }).__states), {
			timeout: 30_000
		})
		.toContain('closed');
	await expect(status).toHaveAttribute('data-state', 'open', { timeout: 120_000 });
	const { states, times } = await page.evaluate(() => {
		const held = window as unknown as { __states: string[]; __stateTimes: number[] };
		return { states: [...held.__states], times: [...held.__stateTimes] };
	});
	const lost = states.indexOf('closed');
	const back = states.indexOf('open', lost);
	const timing = `connection lost ${times[lost] - asked} ms after the restart was asked for, open again ${times[back] - times[lost]} ms later (${states.join(' > ')})`;
	test.info().annotations.push({ type: 'restart', description: timing });
	console.log(`restart: ${timing}`);
	// The same hand, the same cards, and still our turn with the same choice.
	expect(await handNumber(page)).toBe(hand);
	expect(await myCards(page)).toEqual(cards);
	await expect(panel.getByRole('button', { name: /^(Check|Call \d+)$/ })).toHaveText(call ?? '');
	await playUntilHand(page, hand + 1, LIVE_HAND_MS);
	await leave(page);
});

test('names the iPhone app for invites, and has the privacy policy, terms and support (P5D.8a, P5D.15)', async ({
	request
}) => {
	const association = await request.get('/.well-known/apple-app-site-association', {
		maxRedirects: 0
	});
	expect(association.status()).toBe(200);
	expect(association.headers()['content-type']).toMatch(/^application\/json/);
	expect(association.headers()['content-security-policy']).toBeUndefined();
	const details = (await association.json()).applinks.details;
	expect(details[0].appIDs).toEqual(['D9QMP3LP8H.com.rivermindpoker.app']);
	expect(details[0].components).toEqual([
		{ '/': '/', '?': { invite: '?*' }, comment: 'A private table’s invite' }
	]);
	for (const path of ['/privacy', '/terms', '/support']) {
		expect((await request.get(path)).status(), path).toBe(200);
	}
});
