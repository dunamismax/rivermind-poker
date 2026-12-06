import { expect, noOverflow, startButton, stranger, test } from './fixtures.ts';

// Tournaments from the lobby (P11.6, P12.2): Sit & Go and multi-table tournaments,
// forfeit confirmation on Leave, Escape focus return, spectator join dock guard, and
// private MTT invite link display.

test('a guest makes a Sit & Go, starts it with bots, follows its level and gets a forfeit guard on leave', async ({
	page,
	browser,
	cspViolations
}) => {
	await page.goto('/');
	const wallet = page.getByRole('status').filter({ hasText: 'Your play chips' });
	await expect(wallet).toContainText('20,000');
	const section = page.getByRole('region', { name: 'Tournaments' });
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
	await expect(panel).toBeFocused();
	await expect(panel).toContainText('Registering · 1 of 6 seats taken');
	await expect(panel).toContainText('Buy-in 1,000 · pool 1,000');
	await panel.getByRole('button', { name: 'Start now' }).click();

	const levelTag = table.getByRole('button', { name: 'Level 1' });
	await expect(levelTag).toBeVisible();
	await expect(panel).toContainText('Level 1 · 10/20 · 6 of 6 left');
	await expect(panel).toContainText(/Next 15\/30 in \d:\d\d/);
	await expect(panel).toContainText('pays 1st 3,900, 2nd 2,100');

	// Escape closes the tournament dialog and returns focus to its button (P12.2).
	await page.keyboard.press('Escape');
	await expect(panel).toHaveCount(0);
	await expect(levelTag).toBeFocused();

	// A spectator watching the running tournament never sees Sit down or Join the waitlist.
	const watcher = await stranger(browser);
	try {
		await watcher.goto('/');
		const watcherSection = watcher.getByRole('region', { name: 'Tournaments' });
		await watcherSection.getByRole('button', { name: 'Watch' }).first().click();
		const watchDock = watcher.getByRole('group', { name: 'Watching tournament' });
		await expect(watchDock).toBeVisible();
		await expect(watchDock.getByRole('button', { name: 'Sit down' })).toHaveCount(0);
		await expect(watchDock.getByRole('button', { name: 'Join the waitlist' })).toHaveCount(0);
	} finally {
		await watcher.context().close();
	}

	// Leaving a running tournament requires an explicit forfeit confirmation (P12.2).
	await table.getByRole('button', { name: /Leave table/ }).click();
	const confirm = page.getByRole('alertdialog', { name: 'Leave table' });
	await expect(confirm).toBeVisible();
	await expect(confirm).toContainText(/forfeits your seat/);
	await confirm.getByRole('button', { name: 'Stay' }).click();
	await expect(confirm).toHaveCount(0);
	await expect(table).toBeVisible();

	await table.getByRole('button', { name: /Leave table/ }).click();
	await confirm.getByRole('button', { name: 'Forfeit and leave' }).click();
	await expect(startButton(page)).toBeVisible();
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});

test('unregistering before the start gives the buy-in back', async ({ page }) => {
	await page.goto('/');
	const wallet = page.getByRole('status').filter({ hasText: 'Your play chips' });
	await expect(wallet).toContainText('20,000');
	const section = page.getByRole('region', { name: 'Tournaments' });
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
	const section = page.getByRole('region', { name: 'Tournaments' });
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
	await expect(panel.getByRole('heading', { name: 'Multi-table tournament' })).toBeVisible();
	await expect(panel).toContainText(/Level 1 · 10\/20 · 12 of 12 left at 2 tables/);
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});

test('a private multi-table tournament displays and copies its invite link', async ({
	page,
	cspViolations
}) => {
	await page.goto('/');
	const section = page.getByRole('region', { name: 'Tournaments' });
	await section.getByRole('button', { name: 'New tournament' }).click();
	await section.getByLabel('Kind').selectOption('mtt');
	await section.getByLabel('Players').selectOption({ label: '12 players · 2 tables of 6' });
	await section.getByLabel('Seats a table').selectOption('6');
	await section.getByRole('checkbox', { name: /Private/ }).check();
	await section.getByRole('button', { name: 'Make it and take a seat' }).click();

	const inviteGroup = section.getByRole('group', { name: 'Tournament invite link' });
	await expect(inviteGroup).toBeVisible();
	const field = inviteGroup.getByRole('textbox', { name: 'Tournament invite link' });
	await expect(field).toHaveValue(/\/\?invite=[\w-]+$/);
	await expect(inviteGroup.getByRole('button', { name: 'Copy' })).toBeVisible();
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});
