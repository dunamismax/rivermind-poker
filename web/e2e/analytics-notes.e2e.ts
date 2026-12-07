import AxeBuilder from '@axe-core/playwright';
import type { Server } from 'node:http';
import type { Page } from '@playwright/test';
import { FakeProvider } from '../src/lib/server/api/oidc.testing.ts';
import { TableServer } from './server.ts';
import {
	expect,
	nameOf,
	noOverflow,
	playUntil,
	playUntilHand,
	row,
	seated,
	sitDown,
	stranger,
	tableIdOf,
	test,
	withCsp
} from './fixtures.ts';

// Deep Leak Analytics (P15.2) + Private Player Notes, 6 Color Tags & Social Shortcuts (P14.2).

const WCAG = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'];

async function expectA11yClean(page: Page, label: string): Promise<void> {
	await expect(async () => {
		await page.evaluate(() =>
			Promise.all(
				document
					.getAnimations()
					.filter((a) => a.effect?.getComputedTiming().iterations !== Infinity)
					.map((a) => a.finished.catch(() => null))
			)
		);
		const result = await new AxeBuilder({ page }).withTags(WCAG).analyze();
		const severe = result.violations
			.filter((v) => v.impact === 'serious' || v.impact === 'critical')
			.map((v) => `${v.id} (${v.impact}): ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`);
		expect(severe, label).toEqual([]);
	}).toPass({ timeout: 10_000 });
}

test('stats page plots EV/redline/blueline curves, all 10 leak metrics, HU split and filters', async ({
	page,
	cspViolations
}) => {
	test.setTimeout(90_000);
	await sitDown(page, 2);
	await playUntilHand(page, 4);
	await page.goto('/stats');

	// EV / Showdown / Non-showdown summary tiles.
	const evSummary = page.locator('.ev-summary');
	await expect(evSummary).toBeVisible({ timeout: 15_000 });
	await expect(evSummary).toContainText('All-in EV');
	await expect(evSummary).toContainText('Showdown');
	await expect(evSummary).toContainText('Non-showdown');

	// Multi-series graph: Net, All-in EV, Showdown (blue), Non-showdown (red).
	const graph = page.getByRole('region', { name: 'Won from play' });
	await expect(graph).toBeVisible();
	for (const id of ['net', 'ev', 'showdown', 'non_showdown']) {
		await expect(graph.locator(`[data-series="${id}"]`)).toHaveAttribute('aria-pressed', 'true');
		await expect(graph.locator(`[data-series-line="${id}"]`)).toHaveAttribute('d', /^M/);
	}
	await graph.locator('[data-series="ev"]').click();
	await expect(graph.locator('[data-series="ev"]')).toHaveAttribute('aria-pressed', 'false');
	await expect(graph.locator('[data-series-line="ev"]')).toHaveCount(0);
	await graph.locator('[data-series="ev"]').click();
	await expect(graph.locator('[data-series-line="ev"]')).toHaveCount(1);

	// Keyboard scrubbing updates live readout & crosshair markers.
	await graph.locator('svg').focus();
	await page.keyboard.press('Home');
	await expect(graph.locator('.readout')).toContainText('After 0 hands: 0 chips');
	await expect(graph.locator('[data-series-marker="net"]')).toHaveCount(1);

	// All 10 expanded leak metrics rendered.
	const leaks = page.getByRole('region', { name: 'Leak metrics' });
	await expect(leaks).toBeVisible();
	for (const key of [
		'cbet',
		'fold_to_cbet',
		'fold_to_three_bet',
		'four_bet',
		'steal',
		'fold_to_steal',
		'wwsf',
		'limp',
		'check_raise',
		'afq'
	]) {
		await expect(leaks.locator(`.leak-${key}`)).toBeVisible();
	}

	// HU positional split table is shown for heads-up play.
	const huTable = page.locator('[data-positions="hu"]');
	await expect(huTable).toBeVisible();
	await expect(huTable).toContainText('Button (SB)');
	await expect(huTable).toContainText('Big blind');

	// Tournament history section present.
	await expect(page.getByRole('region', { name: 'Tournament history' })).toBeVisible();
	await expectA11yClean(page, 'populated /stats');

	// Filters: 9-max returns empty filtered state, Clear filters restores hands.
	await page.getByLabel('Table size').selectOption('9max');
	await expect(page.getByText('No wallet hands match the current filters')).toBeVisible();
	await page.getByRole('button', { name: 'Clear filters' }).first().click();
	await expect(graph).toBeVisible();

	await page.getByLabel('Time window').selectOption('24h');
	await expect(graph).toBeVisible();
	await page.getByLabel('Opponents').selectOption('bots');
	await expect(graph).toBeVisible();

	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});

test('guest saves private color tag and note with zero seat shift, visible in replay and hidden from opponent', async ({
	page,
	browser,
	cspViolations
}) => {
	test.setTimeout(120_000);
	await sitDown(page, 3);
	const tableId = await tableIdOf(page);
	const bob = await stranger(browser);
	await bob.goto('/');
	await row(bob, tableId).getByRole('button', { name: 'Sit down' }).click();
	await playUntil(page, async () => seated(bob).isVisible());
	const bobName = await nameOf(bob);

	// Play until Bob has finished a hand at this table so Hand Replay includes Bob, then sit out.
	// Throttle, deduplicate and latch the poll so two concurrent playUntil loops never trip
	// /api/hands rate limits (429 Too Many Requests) on slower CI engines.
	let bobDone = false;
	let lastPoll = 0;
	let inflight: Promise<boolean> | null = null;
	const bobFinishedHand = async () => {
		if (bobDone) return true;
		if (inflight) return inflight;
		const now = Date.now();
		if (now - lastPoll < 500) return false;
		lastPoll = now;
		inflight = bob.request
			.get('/api/hands')
			.then(async (res) => {
				if (!res.ok()) return false;
				const data = (await res.json()) as { hands: { table_id: string }[] };
				if (data.hands.some((h) => h.table_id === tableId)) bobDone = true;
				return bobDone;
			})
			.finally(() => {
				inflight = null;
			});
		return inflight;
	};
	await Promise.all([
		playUntil(page, bobFinishedHand, 60_000),
		playUntil(bob, bobFinishedHand, 60_000)
	]);
	for (const p of [page, bob]) await p.getByRole('button', { name: 'Sit out next hand' }).click();
	const out = (p: Page) => async () => p.getByText('You are sitting out.').isVisible();
	await Promise.all([playUntil(page, out(page), 60_000), playUntil(bob, out(bob), 60_000)]);

	const bobAtAlice = page.locator('.seat').filter({ hasText: bobName });
	const beforeBox = await bobAtAlice.locator('.plate').boundingBox();
	expect(beforeBox).not.toBeNull();

	// Open Bob's seat menu and set LAG color tag + private note.
	await page.getByRole('button', { name: `${bobName}: mute, block or report` }).click();
	const menu = page.getByRole('dialog', { name: `Player ${bobName}` });
	await expect(menu.locator('[data-note-tag-option]')).toHaveCount(6);
	await menu.locator('[data-note-tag-option="lag"]').click();
	await expect(menu.locator('[data-note-tag-option="lag"]')).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	await menu.getByPlaceholder('Private note (only you see this)').fill('3-bets light on BTN');
	await menu.getByRole('button', { name: 'Save note' }).click();
	await expect(menu.getByRole('status')).toHaveText('Private note saved.');
	await expectA11yClean(page, 'seat popover with note and color tag');
	await menu.getByRole('button', { name: 'Close' }).click();

	// Color tag indicator appears on Bob's seat plate with ZERO height shift.
	await expect(bobAtAlice.locator('[data-note-tag="lag"]')).toBeVisible();
	const afterBox = await bobAtAlice.locator('.plate').boundingBox();
	expect(afterBox).not.toBeNull();
	expect(Math.abs(afterBox!.height - beforeBox!.height)).toBeLessThanOrEqual(0.5);

	// Strict privacy (Q-4): Bob never sees Alice's tag or note.
	await expect(bob.locator('[data-note-tag]')).toHaveCount(0);
	await expect(bob.getByText('3-bets light on BTN')).toHaveCount(0);

	// Persists across reload for guests via localStorage.
	await page.reload();
	await expect(bobAtAlice.locator('[data-note-tag="lag"]')).toBeVisible({ timeout: 15_000 });

	// Visible inside Hand Replay (in-table review).
	await page.getByRole('button', { name: 'Review last hand' }).click();
	const review = page.getByRole('region', { name: 'Hand review' });
	await expect(review).toBeVisible();
	await expect(review.locator('[data-note-tag="lag"]')).toBeVisible();
	await review.getByRole('button', { name: 'Close' }).click();

	// Clear note removes tag cleanly.
	await page.getByRole('button', { name: `${bobName}: mute, block or report` }).click();
	await expect(menu.getByPlaceholder('Private note (only you see this)')).toHaveValue(
		'3-bets light on BTN'
	);
	await menu.getByRole('button', { name: 'Clear note' }).click();
	await expect(bobAtAlice.locator('[data-note-tag]')).toHaveCount(0);
	await menu.getByRole('button', { name: 'Close' }).click();

	await bob.context().close();
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});

const accountTest = withCsp.extend<
	object,
	{ site: { server: TableServer; provider: FakeProvider; http: Server } }
>({
	site: [
		// eslint-disable-next-line no-empty-pattern
		async ({}, use, workerInfo) => {
			const provider = new FakeProvider();
			const { server: http } = await provider.serve();
			const port = 8890 + workerInfo.parallelIndex;
			const server = new TableServer(port, { env: provider.env(`http://127.0.0.1:${port}`) });
			await server.start();
			await use({ server, provider, http });
			await server.dispose();
			await new Promise((done) => http.close(done));
		},
		{ scope: 'worker', timeout: 90_000 }
	],
	baseURL: async ({ site }, use) => use(site.server.url)
});

async function signInAs(
	page: Page,
	provider: FakeProvider,
	subject: string,
	username: string
): Promise<void> {
	provider.tamper = { sub: subject };
	await page.getByRole('link', { name: 'Sign in with Google' }).click();
	await expect(page.getByRole('status').first()).toContainText('You are signed in');
	const field = page.getByRole('textbox', { name: 'Username' });
	await field.fill(username);
	await page.getByRole('button', { name: 'Choose username' }).click();
	await expect(page.locator('.who .name')).toHaveText(username);
	provider.tamper = null;
}

accountTest(
	'in-table View profile, one-tap Add friend by ref, note import and 1-click Watch / Join on /friends',
	async ({ page, browser, baseURL, site, cspViolations }) => {
		accountTest.setTimeout(120_000);
		const suffix = `${Date.now().toString(36).slice(-5)}${Math.floor(Math.random() * 90 + 10)}`;
		const aliceName = `AliceN${suffix}`;
		const bobName = `BobN${suffix}`;

		// Seed a guest note in localStorage before Alice signs in so we verify bulk import.
		const aliceSession = page.waitForResponse(
			(r) => new URL(r.url()).pathname === '/api/session' && r.request().method() === 'POST'
		);
		await page.goto('/profile');
		await aliceSession;
		await page.evaluate(() => {
			localStorage.setItem(
				'rivermind.playerNotes.v1',
				JSON.stringify([
					{ ref: '0123456789abcdef', tag: 'nit', note: 'Only raises AA/KK', updated_at: 100 }
				])
			);
		});
		await signInAs(page, site.provider, `alice-${suffix}`, aliceName);

		// Automatic guest note bulk-import lands in /api/notes and clears guest localStorage.
		await expect
			.poll(async () => {
				const res = await page.request.get('/api/notes');
				const json = (await res.json()) as { notes: { ref: string; tag: string; note: string }[] };
				return json.notes.find((n) => n.ref === '0123456789abcdef')?.note ?? null;
			})
			.toBe('Only raises AA/KK');
		expect(await page.evaluate(() => localStorage.getItem('rivermind.playerNotes.v1'))).toBeNull();

		// Sign in Bob as a second account in an isolated browser context.
		const bobCtx = await browser.newContext({ baseURL });
		const bob = await bobCtx.newPage();
		const bobSession = bob.waitForResponse(
			(r) => new URL(r.url()).pathname === '/api/session' && r.request().method() === 'POST'
		);
		await bob.goto('/profile');
		await bobSession;
		await signInAs(bob, site.provider, `bob-${suffix}`, bobName);

		// Alice starts a public table and Bob sits down with her.
		await sitDown(page, 3);
		const tableId = await tableIdOf(page);
		await bob.goto('/');
		await row(bob, tableId).getByRole('button', { name: 'Sit down' }).click();
		await playUntil(page, async () => seated(bob).isVisible());

		// Both sit out so the seat menu never moves under a turn.
		for (const p of [page, bob]) await p.getByRole('button', { name: 'Sit out next hand' }).click();
		const out = (p: Page) => async () => p.getByText('You are sitting out.').isVisible();
		await Promise.all([playUntil(page, out(page), 60_000), playUntil(bob, out(bob), 60_000)]);

		// Alice opens Bob's seat popover: sees View profile, one-tap Add friend (by ref), and saves a server note.
		await page.getByRole('button', { name: `${bobName}: mute, block or report` }).click();
		const menu = page.getByRole('dialog', { name: `Player ${bobName}` });
		await expect(menu.getByRole('link', { name: 'View profile' })).toHaveAttribute(
			'href',
			`/player?name=${encodeURIComponent(bobName)}`
		);
		await menu.locator('[data-note-tag-option="friend"]').click();
		await expect(menu.getByRole('status')).toHaveText('Private note saved.');
		await menu.getByRole('button', { name: 'Add friend' }).click();
		await expect(menu.getByRole('status')).toHaveText(`Friend request sent to ${bobName}.`);
		await menu.getByRole('button', { name: 'Close' }).click();

		// Bob leaves the table, accepts Alice's request on /friends, and sees 1-click Watch / Join for Alice's public table!
		await bob.goto('/friends');
		await expect(bob.getByText(aliceName)).toBeVisible();
		await bob.getByRole('button', { name: 'Accept' }).click();
		const watchLink = bob.getByRole('link', { name: 'Watch / Join' });
		await expect(watchLink).toBeVisible();
		await expect(watchLink).toHaveAttribute('href', `/?table=${encodeURIComponent(tableId)}`);
		await expectA11yClean(bob, '/friends with Watch / Join CTA');
		await noOverflow(bob);

		// Clicking Watch / Join opens Alice's table directly.
		await watchLink.click();
		await expect(bob.locator(`.nl-table[data-table-id="${tableId}"]`)).toBeVisible({
			timeout: 15_000
		});

		await bobCtx.close();
		await noOverflow(page);
		expect(cspViolations).toEqual([]);
	}
);
