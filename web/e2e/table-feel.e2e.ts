import { expect, noOverflow, playUntil, sitDown, test } from './fixtures.ts';
import { ourTurn, panel } from './review.ts';

// P13.2 table feel: live made-hand readout, showdown winning-5 highlight, transient seat
// action badges without height shift, time-bank reserve, rich hand log (dealt board cards
// & pot winners), dynamic tab urgency title/favicon, continuous sound volume, 2-colour vs
// 4-colour deck, 4 clean-2D felt palettes, and selectable hand-drawn avatars.

test('persists clean-2D felt palettes, 2-colour deck, avatar and sound volume across settings and table', async ({
	page,
	cspViolations
}) => {
	await page.goto('/settings');
	await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible();
	await noOverflow(page);

	// Defaults stay unchanged (D-18 / D-36 / D-41).
	await expect(page.getByRole('radio', { name: 'Four-colour' })).toBeChecked();
	await expect(page.getByRole('radio', { name: 'Classic Emerald' })).toBeChecked();
	await expect(page.getByRole('radio', { name: 'Auto' })).toBeChecked();
	const volume = page.getByRole('slider', { name: /Sound volume/ });
	await expect(volume).toHaveValue('100');

	// Choose Two-colour deck, Midnight Navy felt, Avatar 4 (index 3), and 65% sound volume.
	await page.getByRole('radio', { name: 'Two-colour' }).check();
	await page.getByRole('radio', { name: 'Midnight Navy' }).check();
	await page.getByRole('radio', { name: 'Avatar 4' }).check();
	await volume.fill('65');
	await expect(page.locator('html')).toHaveAttribute('data-felt', 'navy');

	await page.reload();
	await expect(page.getByRole('radio', { name: 'Two-colour' })).toBeChecked();
	await expect(page.getByRole('radio', { name: 'Midnight Navy' })).toBeChecked();
	await expect(page.getByRole('radio', { name: 'Avatar 4' })).toBeChecked();
	await expect(page.getByRole('slider', { name: /Sound volume/ })).toHaveValue('65');
	await expect(page.locator('html')).toHaveAttribute('data-felt', 'navy');
	await noOverflow(page);

	// At the table, the felt, 2-colour deck and chosen avatar apply immediately.
	await sitDown(page, 6);
	await expect(page.locator('html')).toHaveAttribute('data-felt', 'navy');
	await expect(page.locator('.seat.me .avatar')).toHaveClass(/avatar-person-3/);
	await expect(page.locator('.seat.me img.face').first()).toHaveAttribute('data-deck', 'two');

	// Switching themes live in the table Settings dialog updates immediately.
	await page.getByRole('button', { name: 'Settings', exact: true }).click();
	const dialog = page.getByRole('dialog', { name: 'Settings' });
	await expect(dialog).toBeVisible();
	await dialog.getByRole('radio', { name: 'Cardroom Burgundy' }).check();
	await expect(page.locator('html')).toHaveAttribute('data-felt', 'burgundy');
	await dialog.getByRole('radio', { name: 'Slate Charcoal' }).check();
	await expect(page.locator('html')).toHaveAttribute('data-felt', 'slate');
	await dialog.getByRole('radio', { name: 'Four-colour' }).check();
	await expect(page.locator('.seat.me img.face').first()).toHaveAttribute('data-deck', 'four');
	await dialog.getByRole('radio', { name: 'Classic Emerald' }).check();
	await expect(page.locator('html')).not.toHaveAttribute('data-felt', /.+/);
	await dialog.getByRole('button', { name: 'Close' }).click();
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});

test('shows made-hand readout, stable seat plate on action pills, time bank, rich log, showdown highlight and tab alert', async ({
	page,
	cspViolations
}) => {
	await sitDown(page, 2, { bots: /Calling bot/ });
	await ourTurn(page);

	// Live made-hand readout appears on the viewer's seat.
	const madeHand = page.locator('.seat.me [data-made-hand]');
	await expect(madeHand).toBeVisible();
	await expect(madeHand).toHaveText(
		/(high|Pair|Two pair|Three of a kind|Straight|Flush|Full house|Four of a kind|Royal flush)/i
	);

	// Time-bank reserve is surfaced beside the active turn clock.
	await expect(page.locator('.seat.me .bank-reserve')).toContainText(/\+\d+s/);

	// Dynamic tab urgency alert updates <title> and SVG favicon while tabbed away, then restores cleanly.
	const originalTitle = await page.title();
	const originalIcon = await page
		.locator('link[rel="icon"][type="image/svg+xml"]')
		.getAttribute('href');
	await page.evaluate(() => {
		Object.defineProperty(document, 'visibilityState', {
			configurable: true,
			get: () => 'hidden'
		});
		document.dispatchEvent(new Event('visibilitychange'));
	});
	await expect.poll(() => page.title()).toBe('(!) Your turn · RiverMind Poker');
	await expect
		.poll(() => page.locator('link[rel="icon"][type="image/svg+xml"]').getAttribute('href'))
		.toMatch(/^data:image\/svg\+xml,/);
	await page.evaluate(() => {
		Object.defineProperty(document, 'visibilityState', {
			configurable: true,
			get: () => 'visible'
		});
		document.dispatchEvent(new Event('visibilitychange'));
	});
	await expect.poll(() => page.title()).toBe(originalTitle);
	await expect
		.poll(() => page.locator('link[rel="icon"][type="image/svg+xml"]').getAttribute('href'))
		.toBe(originalIcon);

	// Seat box height stays completely stable before and after acting (when transient action pill appears).
	const heightBefore = await page
		.locator('.seat.me .plate')
		.evaluate((el) => el.getBoundingClientRect().height);
	const callBtn = panel(page).getByRole('button', { name: /^(Check|Call [\d,]+)$/ });
	await callBtn.click();
	const heightAfter = await page
		.locator('.seat.me .plate')
		.evaluate((el) => el.getBoundingClientRect().height);
	expect(Math.abs(heightAfter - heightBefore)).toBeLessThanOrEqual(0.5);

	// Play through a full hand to showdown (Calling bot calls down every street).
	const result = page.locator('.result');
	await playUntil(page, async () => {
		const text = (await result.textContent()) ?? '';
		return /wins|split/.test(text);
	});

	// Showdown highlights the winning 5 cards (or 5–6 on split pots) across board and winner(s).
	await expect
		.poll(() => page.locator('img.face[data-winning="true"]').count())
		.toBeGreaterThanOrEqual(5);

	// Enriched hand log records dealt board cards (Flop: ...) and pot winner/amount lines.
	const log = page.getByRole('region', { name: 'Hand log' });
	await expect(log).toContainText(/Flop: (?:10|[2-9TJQKA])[♠♥♦♣]/);
	await expect(log).toContainText(/(wins|split) [\d,]+/);
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});
