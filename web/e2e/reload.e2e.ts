import { expect, noOverflow, test } from './fixtures.ts';

// Free play-chip reloads (P11.2): a guest claims the daily bonus from the lobby, cannot
// claim it twice, and finds it on their profile counted apart from what play won or lost.

test('a guest claims the daily bonus once and sees it kept apart on their profile', async ({
	page,
	cspViolations
}) => {
	await page.goto('/');
	const wallet = page.getByRole('status').filter({ hasText: 'Your play chips' });
	await expect(wallet).toContainText('20,000');
	const reloads = page.getByRole('region', { name: 'Free play chips' });
	await expect(reloads).toContainText('Nothing is ever bought.');

	await reloads.getByRole('button', { name: 'Claim your daily 2,000' }).click();
	await expect(wallet).toContainText('22,000');
	await expect(reloads.getByRole('button')).toHaveCount(0);
	await expect(reloads).toContainText(/Next daily bonus in 24 h\./);
	await noOverflow(page);

	await page
		.getByRole('navigation', { name: 'More' })
		.getByRole('link', { name: 'Your profile' })
		.click();
	const bankroll = page.getByRole('region', { name: 'Your bankroll' });
	await expect(bankroll).toContainText('Even at the tables');
	await expect(bankroll).toContainText('2,000 free chips since your first 20,000, reloaded once.');
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});
