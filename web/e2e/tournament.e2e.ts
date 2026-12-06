import { expect, noOverflow, test } from './fixtures.ts';

// A Sit & Go from the lobby (P11.6): a guest makes a 1,000-chip one, sees the buy-in leave
// their wallet, starts it early with labelled bots, and follows its level and clock at the
// table; leaving before the start gives the entry back.

test('a guest makes a Sit & Go, starts it with bots and follows its level', async ({
	page,
	cspViolations
}) => {
	await page.goto('/');
	const wallet = page.getByRole('status').filter({ hasText: 'Your play chips' });
	await expect(wallet).toContainText('20,000');
	const section = page.getByRole('region', { name: 'Sit & Go' });
	await expect(section).toContainText('The buy-in and prizes are play chips.');
	await section.getByRole('button', { name: 'New tournament' }).click();
	await section.getByLabel('Buy-in').selectOption({ label: '1,000 chips' });
	await section.getByRole('button', { name: 'Make it and take a seat' }).click();

	const table = page.getByRole('region', { name: 'Table' });
	const tag = table.getByRole('button', { name: 'Sit & Go · 1/6' });
	await expect(tag).toBeVisible();
	// No rebuys and no empty seats to take at a tournament.
	await expect(table.getByRole('button', { name: 'Rebuy' })).toHaveCount(0);
	await tag.click();
	const panel = page.getByRole('dialog', { name: 'Tournament' });
	await expect(panel).toContainText('Registering · 1 of 6 seats taken');
	await expect(panel).toContainText('Buy-in 1,000 · pool 1,000');
	await panel.getByRole('button', { name: 'Start now' }).click();

	await expect(table.getByRole('button', { name: 'Level 1' })).toBeVisible();
	await expect(panel).toContainText('Level 1 · 10/20 · 6 of 6 left');
	await expect(panel).toContainText(/Next 15\/30 in \d:\d\d/);
	await expect(panel).toContainText('pays 1st 3,900, 2nd 2,100');
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});

test('unregistering before the start gives the buy-in back', async ({ page }) => {
	await page.goto('/');
	const wallet = page.getByRole('status').filter({ hasText: 'Your play chips' });
	await expect(wallet).toContainText('20,000');
	const section = page.getByRole('region', { name: 'Sit & Go' });
	await section.getByRole('button', { name: 'New tournament' }).click();
	await section.getByLabel('Buy-in').selectOption({ label: '5,000 chips' });
	await section
		.getByLabel('Empty seats at an early start')
		.selectOption({ label: 'Wait for people' });
	await section.getByRole('button', { name: 'Make it and take a seat' }).click();

	const table = page.getByRole('region', { name: 'Table' });
	await table.getByRole('button', { name: 'Sit & Go · 1/6' }).click();
	const panel = page.getByRole('dialog', { name: 'Tournament' });
	// Without bots to fill the seats, one player cannot start it.
	await expect(panel.getByRole('button', { name: 'Start now' })).toHaveCount(0);
	await panel.getByRole('button', { name: 'Unregister' }).click();
	// Nobody else was in it: its table closes, and the lobby shows the wallet whole again.
	await expect(wallet).toContainText('20,000');
});

test('a guest makes a multi-table tournament, starts it with bots and is taken to their table', async ({
	page,
	cspViolations
}) => {
	await page.goto('/');
	const section = page.getByRole('region', { name: 'Sit & Go' });
	await section.getByRole('button', { name: 'New tournament' }).click();
	await section.getByLabel('Kind').selectOption('mtt');
	await section.getByLabel('Players').selectOption({ label: '12 players · 2 tables of 6' });
	await section.getByLabel('Seats a table').selectOption('6');
	await section.getByRole('button', { name: 'Make it and take a seat' }).click();

	const entry = section.getByRole('listitem').filter({ hasText: 'Free 12-player tournament' });
	await expect(entry).toContainText('Registering · 1 of 12 players');
	await expect(entry).toContainText('Registered: your table opens at the start');
	await entry.getByRole('button', { name: 'Start now' }).click();

	// The lobby takes the player to the table the start dealt them at.
	const table = page.getByRole('region', { name: 'Table' });
	await expect(table.getByRole('button', { name: 'Level 1 · 2 tables' })).toBeVisible({
		timeout: 15_000
	});
	await table.getByRole('button', { name: 'Level 1 · 2 tables' }).click();
	const panel = page.getByRole('dialog', { name: 'Tournament' });
	await expect(panel).toContainText(/Level 1 · 10\/20 · 12 of 12 left at 2 tables/);
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});
