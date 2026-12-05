import { expect, noOverflow, playUntilHand, sitDown, test } from './fixtures.ts';

// Analytics, leaderboards and friends (P11.3, P11.4) as a guest sees them: their figures
// and graph after a few hands, a leaderboard that says why they are not listed, and a
// friends page that says how to have friends. Nothing breaks the CSP: the graph is SVG
// drawn from the page's own script, with no style attribute.

test('a guest reads their analytics, the leaderboards and the friends page', async ({
	page,
	cspViolations
}) => {
	await page.goto('/');
	const more = page.getByRole('navigation', { name: 'More' });
	await more.getByRole('link', { name: 'Your stats' }).click();
	await expect(page.getByRole('heading', { name: 'Your analytics' })).toBeVisible();
	await expect(page.getByText('No hands at a wallet table yet')).toBeVisible();
	await expect(page.getByRole('region', { name: 'Milestones' })).toContainText('Dealt in');
	await noOverflow(page);

	await page.getByRole('link', { name: 'Leaderboards' }).click();
	await expect(page.getByRole('heading', { name: 'Leaderboards' })).toBeVisible();
	await expect(page.locator('.you')).toContainText('Guests are not listed.');
	await page.getByRole('button', { name: 'All time' }).click();
	await expect(page.getByRole('button', { name: 'All time' })).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	await expect(page).toHaveURL(/period=all/);
	await page.getByRole('button', { name: 'BB/100' }).click();
	await expect(page).toHaveURL(/rank=bb/);
	await noOverflow(page);

	await page.goto('/friends');
	await expect(page.getByRole('heading', { name: 'Friends' })).toBeVisible();
	await expect(page.locator('.unable')).toContainText('Sign in to add friends');
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});

test('the graph draws a guest’s results after hands at a wallet table', async ({
	page,
	cspViolations
}) => {
	await sitDown(page, 2);
	await playUntilHand(page, 4);
	await page.goto('/stats');
	const graph = page.getByRole('region', { name: 'Won from play' });
	await expect(graph).toBeVisible({ timeout: 15_000 });
	await expect(graph.locator('svg path').first()).toHaveAttribute('d', /^M/);
	await expect(graph.locator('.readout')).toContainText(/After \d+ hands?:/);
	await graph.getByRole('button', { name: 'Big blinds' }).click();
	await expect(graph.locator('.readout')).toContainText('big blinds');
	await graph.locator('svg').focus();
	await page.keyboard.press('Home');
	await expect(graph.locator('.readout')).toContainText('After 0 hands: 0 big blinds');
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});
