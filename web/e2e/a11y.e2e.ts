// Accessibility (P6.6): axe finds nothing serious or critical against WCAG 2.2 AA on every
// page and in the table's states (the turn, the settings, the hand review, a replay, a
// guest invited to a table, the voice card and panel); a hand is played with the keyboard
// alone, the turn and the table's events reach a screen reader, and the keyboard is given
// the action panel when the turn comes and kept in the dock when it ends; the voice
// controls work from the keyboard; and reduced motion stills the table.
import AxeBuilder from '@axe-core/playwright';
import { expect, test as base, type Locator, type Page } from '@playwright/test';
import { canCapture, canTransform } from '../voice/check/browsers.ts';
import { playUntil, seated, sitDown, test } from './fixtures.ts';
import { PUBLIC_PAGES } from '../src/lib/nl/pages.ts';
import { TableServer } from './server.ts';
import { card, engineOf, person, voiceButton, type Engine } from './voice.ts';

const WCAG = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'];

/** axe's serious and critical findings on the page as it stands, one line each. */
async function axe(page: Page): Promise<string[]> {
	// An entrance (the action panel fades in) is judged where it lands, not on its way.
	await page.evaluate(() =>
		Promise.all(
			document
				.getAnimations()
				.filter((a) => a.effect?.getComputedTiming().iterations !== Infinity)
				.map((a) => a.finished.catch(() => null))
		)
	);
	const result = await new AxeBuilder({ page }).withTags(WCAG).analyze();
	return result.violations
		.filter((v) => v.impact === 'serious' || v.impact === 'critical')
		.map((v) => `${v.id} (${v.impact}): ${v.nodes.map((n) => n.target.join(' ')).join(', ')}`);
}

/** No serious or critical finding. The table plays on, so a scan that lands on a panel
 *  fading in is taken again: a real finding stays, an entrance does not. */
async function expectClean(page: Page, what: string): Promise<void> {
	await expect(async () => expect(await axe(page), what).toEqual([])).toPass({ timeout: 20_000 });
}

/** Tab (Option-Tab in WebKit on a Mac, which otherwise skips buttons and links, as Safari does) until `target` has the keyboard. */
async function tabTo(page: Page, target: Locator, most = 80): Promise<void> {
	const key =
		engineOf(page.context().browser()!) === 'webkit' && process.platform === 'darwin'
			? 'Alt+Tab'
			: 'Tab';
	for (let i = 0; i < most; i++) {
		if (await target.evaluate((el) => el === document.activeElement).catch(() => false)) return;
		await page.keyboard.press(key);
	}
	await expect(target).toBeFocused();
}

const panelOf = (page: Page) => page.getByRole('group', { name: 'Your action' });
const inDock = (page: Page) =>
	page.evaluate(() => Boolean(document.activeElement?.closest('.dock')));

test('every page has no serious or critical issue', async ({ page }) => {
	test.setTimeout(120_000);
	for (const path of [
		...PUBLIC_PAGES.map((p) => p.path),
		'/hands',
		'/guest',
		'/profile',
		'/settings',
		'/style',
		'/tournaments'
	]) {
		await page.goto(path);
		await page.waitForLoadState('networkidle');
		await expect(page.locator('h1, h2').first()).toBeVisible();
		await expectClean(page, path);
	}
	// The lobby's form, which opens under its button (P6A.1), and a closed invite (P6.7a).
	await page.goto('/');
	await page.getByRole('button', { name: 'Start a table', exact: true }).click();
	await expect(page.getByRole('button', { name: 'Sit down' })).toBeVisible();
	await expectClean(page, 'the new-table form');
	// The lobby's other two tabs: the practice choices and the tournaments.
	await page.getByRole('tab', { name: 'Practice', exact: true }).click();
	await expect(page.getByLabel('Practice seats')).toBeVisible();
	await expectClean(page, 'the practice tab');
	await page.getByRole('tab', { name: 'Tournaments', exact: true }).click();
	await expect(page.getByRole('region', { name: 'Tournaments' })).toBeVisible();
	await page.waitForLoadState('networkidle');
	await expectClean(page, 'the tournaments tab');
	await page.goto('/?invite=no-such-invite-00');
	await expect(page.getByRole('region', { name: 'Invite closed' })).toBeVisible();
	// Playwright's Firefox crashed this page under axe every time (2026-11-29), as it does the
	// invited guest's below; the other two engines read the same document.
	if (engineOf(page.context().browser()!) !== 'firefox') await expectClean(page, 'a closed invite');
});

test('a practice hand is played with the keyboard alone, and the table speaks', async ({
	page
}) => {
	test.setTimeout(150_000);
	await page.goto('/');
	await tabTo(page, page.getByRole('button', { name: 'Practice vs bots' }));
	await page.keyboard.press('Enter');
	await expect(seated(page)).toBeVisible();

	const panel = panelOf(page);
	const turn = page.locator('.nl-table [aria-live="assertive"]');
	const events = page.getByRole('log', { name: 'Table events' });
	const call = panel.getByRole('button', { name: /^(Check|Call [\d,]+)$/ });
	// Until a hand has finished: the first, or the next if the first was under way.
	const reviewButton = page.getByRole('button', { name: 'Review last hand' });
	const deadline = Date.now() + 90_000;
	let turns = 0;
	while (!(turns > 0 && (await reviewButton.isEnabled())) && Date.now() < deadline) {
		if (!(await call.isEnabled({ timeout: 500 }).catch(() => false))) continue;
		// The turn gives the panel the keyboard, and says what it costs.
		await expect(panel).toBeFocused();
		await expect(turn).toHaveText(/^Your turn: (.+ to call|you can check), .+ in your stack\.$/);
		if (turns === 0) await expectClean(page, 'the turn');
		await tabTo(page, call, 12);
		await page.keyboard.press('Enter');
		turns++;
		// The turn over, the keyboard stays in the dock (the panel is in it, and may stay up
		// when the next turn comes at once), so the next turn finds it.
		await expect.poll(() => inDock(page)).toBe(true);
	}
	expect(turns).toBeGreaterThan(0);
	await expect(events.locator('p').first()).toHaveText(/\S/);

	// The settings, by the keyboard: they take it, and Escape gives it back.
	const settingsButton = page.getByRole('button', { name: 'Settings' });
	await settingsButton.focus();
	await page.keyboard.press('Enter');
	const settings = page.getByRole('dialog', { name: 'Settings' });
	await expect(settings).toBeFocused();
	await expectClean(page, 'the settings');
	await page.keyboard.press('Escape');
	await expect(settings).toHaveCount(0);
	await expect(settingsButton).toBeFocused();

	// The last hand's review: it takes the keyboard too, and gives it back on closing.
	await expect(reviewButton).toBeEnabled();
	await reviewButton.focus();
	await page.keyboard.press('Enter');
	const review = page.getByRole('region', { name: 'Hand review' });
	await expect(review).toBeFocused();
	await expectClean(page, 'the hand review');
	await review.getByRole('button', { name: 'Close' }).focus();
	await page.keyboard.press('Enter');
	await expect(reviewButton).toBeFocused();

	// Your hands, with a hand's replay open.
	await page.goto('/hands');
	const row = page.getByRole('region', { name: 'Hands' }).getByRole('listitem').first();
	await row.getByRole('button').focus();
	await page.keyboard.press('Enter');
	await expect(page.getByRole('region', { name: /^Hand \d+ at / })).toBeVisible();
	await expectClean(page, 'a replay on Your hands');
});

test.describe('reduced motion', () => {
	test.use({ reducedMotion: 'reduce' });

	test('stills the table and says so in the settings', async ({ page }) => {
		await page.goto('/settings');
		await expect(page.getByText('This device asks for reduced motion')).toBeVisible();
		await page.goto('/');
		await page.getByRole('button', { name: 'Practice vs bots' }).click();
		await expect(seated(page)).toBeVisible();
		const reviewable = page.getByRole('button', { name: 'Review last hand' });
		await playUntil(page, () => reviewable.isEnabled(), 90_000);
		// Nothing moves for longer than a moment, nothing loops, and no chip slides.
		const moving = await page.evaluate(
			() =>
				document
					.getAnimations()
					.map((a) => a.effect?.getComputedTiming())
					.filter((t) => t && (Number(t.duration) > 1 || t.iterations === Infinity)).length
		);
		expect(moving).toBe(0);
		await expect(page.locator('.ghost')).toHaveCount(0);
	});
});

// Voice by the keyboard, at a private table of two, each in a browser of their own
// with a voice service beside the site (as voice.e2e.ts has it).
const voiceTest = base.extend<object, { voiceServer: TableServer }>({
	voiceServer: [
		// eslint-disable-next-line no-empty-pattern
		async ({}, use, workerInfo) => {
			const server = new TableServer(8700 + workerInfo.parallelIndex, {
				voicePort: 8720 + workerInfo.parallelIndex
			});
			await server.start();
			await use(server);
			await server.dispose();
		},
		{ scope: 'worker', timeout: 90_000 }
	],
	baseURL: async ({ voiceServer }, use) => use(voiceServer.url)
});

voiceTest(
	'an invited guest, the voice card and the voice panel, by the keyboard',
	async ({ browser, baseURL }, testInfo) => {
		voiceTest.setTimeout(240_000);
		// The guest is the project's browser, and does everything by the keyboard; the host
		// speaks from a browser that can fake a microphone here.
		const engine = engineOf(browser);
		const speaker: Engine = canCapture(engine) ? engine : 'firefox';
		const host = await person(speaker, testInfo, baseURL!, { mic: true });
		const guest = await person(engine, testInfo, baseURL!, { mic: canCapture(engine) });
		const page = guest.page;
		// Playwright's Firefox now and then crashes a page that axe reads while someone else
		// plays at the table; axe reads the same document in the other two engines.
		const scan = (what: string) =>
			engine === 'firefox' ? Promise.resolve() : expectClean(page, what);
		try {
			await sitDown(host.page, 3, { bots: /No bots/, privateTable: true });
			await host.page.getByRole('button', { name: 'Invite' }).click();
			// The invite's field takes the keyboard, its link selected to copy.
			const field = host.page.getByRole('textbox', { name: 'Invite link' });
			await expect(field).toBeFocused();
			const link = await field.inputValue();
			await host.page.getByRole('button', { name: 'Invite' }).click();

			await page.goto(link);
			const invited = page.getByRole('region', { name: 'You are invited' });
			await expect(invited).toBeVisible();
			await scan('an invited guest');
			await tabTo(page, invited.getByRole('button', { name: 'Take a seat' }));
			await page.keyboard.press('Enter');
			await expect(seated(page)).toBeVisible();

			// The card comes by itself, and is reached and answered by the keyboard.
			await expect(card(page)).toBeVisible();
			await scan('the voice card');
			if (!canTransform(engine)) return;
			if (canTransform(speaker)) {
				await card(host.page).getByRole('button', { name: 'Join voice' }).click();
			}
			// From the Voice button, just before it in the page: the turn may have taken the keyboard.
			await voiceButton(page).focus();
			await tabTo(page, card(page).getByRole('button', { name: 'Join voice' }), 20);
			await page.keyboard.press('Enter');
			await expect(async () => {
				const phase = await page.evaluate(
					() =>
						(window as unknown as { rivermindVoice: () => { phase: string } }).rivermindVoice()
							.phase
				);
				expect(phase).toBe('in');
			}).toPass({ timeout: 60_000 });

			if (await card(page).isVisible()) {
				await card(page).getByRole('button', { name: 'Close' }).click();
			}
			// The panel takes the keyboard when its button opens it; deafen from it and back
			// (the bar's own button is not on a phone); Escape gives the keyboard back.
			await voiceButton(page).focus();
			await page.keyboard.press('Enter');
			await expect(card(page)).toBeFocused();
			await scan('the voice panel');
			const deafen = card(page).getByRole('button', { name: /^Deafen/ });
			await tabTo(page, deafen, 60);
			await page.keyboard.press('Enter');
			await expect(deafen).toHaveAttribute('aria-pressed', 'true');
			await page.keyboard.press('Enter');
			await expect(deafen).toHaveAttribute('aria-pressed', 'false');
			await tabTo(page, card(page).getByRole('button', { name: 'Leave voice' }), 60);
			await page.keyboard.press('Escape');
			await expect(card(page)).toHaveCount(0);
			await expect(voiceButton(page)).toBeFocused();
		} finally {
			await host.close();
			await guest.close();
		}
	}
);
