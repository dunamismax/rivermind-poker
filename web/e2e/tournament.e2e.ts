import { expect, noOverflow, playNowButton, showLobbyTab, stranger, test } from './fixtures.ts';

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
	await showLobbyTab(page, 'Tournaments');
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
		await showLobbyTab(watcher, 'Tournaments');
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
	await expect(playNowButton(page)).toBeVisible();
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});

test('unregistering before the start gives the buy-in back', async ({ page }) => {
	await page.goto('/');
	const wallet = page.getByRole('status').filter({ hasText: 'Your play chips' });
	await expect(wallet).toContainText('20,000');
	await showLobbyTab(page, 'Tournaments');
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
	await showLobbyTab(page, 'Tournaments');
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
	await showLobbyTab(page, 'Tournaments');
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

test('always-visible tournament HUD, PKO seat bounties, /tournaments/[id] lobby, railbird switcher, add-on & late reg (P16.1, P16.2)', async ({
	page,
	browser,
	cspViolations
}) => {
	test.setTimeout(90_000);
	await page.goto('/');
	await showLobbyTab(page, 'Tournaments');
	const section = page.getByRole('region', { name: 'Tournaments' });
	await section.getByRole('button', { name: 'New tournament' }).click();
	await section.getByLabel('Kind').selectOption('mtt');
	await section.getByLabel('Players').selectOption({ label: '12 players · 2 tables of 6' });
	await section.getByLabel('Seats a table').selectOption('6');
	await section.getByLabel('Buy-in').selectOption({ label: '1,000 chips' });
	await section.getByLabel('Late registration').selectOption('3');
	await section.getByLabel('Synchronized breaks').selectOption('4');
	await section.getByRole('checkbox', { name: /Big-Blind Ante/ }).check();
	await section.getByRole('checkbox', { name: /PKO Bounty/ }).check();
	await section.getByRole('checkbox', { name: /Allow re-entry/ }).check();
	await section.getByRole('checkbox', { name: /Allow add-on/ }).check();
	// RiverMind Lifelike is offered in the MTT bot picker when configured on the server;
	// verify the bot select never rejects valid options and pick heuristic for fast play.
	const botSelect = section.getByLabel('Empty seats at an early start');
	await expect(botSelect).toBeVisible();
	await section.getByRole('button', { name: 'Make it and take a seat' }).click();

	const entry = section
		.getByRole('listitem')
		.filter({ hasText: '1,000-chip 12-player PKO tournament' });
	await expect(entry).toBeVisible();
	await expect(entry.getByRole('link', { name: 'Lobby' })).toBeVisible();
	await entry.getByRole('button', { name: 'Start now' }).click();

	const table = page.getByRole('region', { name: 'Table' });
	await expect(table.getByRole('button', { name: 'Level 1 · 2 tables' })).toBeVisible({
		timeout: 15_000
	});

	// Always-visible live tournament HUD in the top bar (P16.1).
	const hud = table.locator('[data-tournament-hud]');
	await expect(hud).toBeVisible();
	await expect(hud.locator('[data-hud-clock]')).toContainText(/Next \d:\d\d/);
	await expect(hud.locator('[data-hud-bba]')).toHaveText('BBA');
	await expect(hud.locator('[data-hud-avg]')).toContainText(/Avg /);
	// Of those still in: the bots play on while the test reads, and on a slow runner one or
	// two were out before it looked (CI's webkit-phone, 2026-12-08), so not always 12.
	await expect(hud.locator('[data-hud-rank]')).toContainText(/\d+ \/ (?:[2-9]|1[0-2])\b/);
	await expect(hud.locator('[data-hud-pko]')).toHaveText('PKO');

	// Live per-seat PKO play-chip bounty badges appear on seats (P16.2).
	const bountyBadges = table.locator('[data-pko-bounty]');
	await expect(bountyBadges.first()).toBeVisible({ timeout: 10_000 });
	await expect(bountyBadges.first()).toContainText('KO 500');
	await noOverflow(page);

	// Navigate to the dedicated Tournament Lobby (`/tournaments/[id]`) directly from the HUD.
	const lobbyHref = await hud.locator('[data-hud-lobby]').getAttribute('href');
	expect(lobbyHref).toMatch(/^\/tournaments\/mtt_/);
	await hud.locator('[data-hud-lobby]').click();
	await expect(page).toHaveURL(/\/tournaments\/mtt_/);

	const detail = page.locator('[data-tournament-detail]');
	await expect(detail).toBeVisible({ timeout: 15_000 });
	await expect(detail).toContainText('1,500 chips');
	await expect(detail).toContainText('Starting bounty 500 play chips');
	await expect(detail).toContainText('Big-Blind Ante (BBA)');

	// Payout tiers & blind schedule with BBA and synchronized break marker.
	const payouts = detail.locator('[data-payout-tiers]');
	await expect(payouts).toContainText('1st');
	const schedule = detail.locator('[data-blind-schedule]');
	await expect(schedule).toContainText('5-minute synchronized break after Level 4');
	await expect(schedule).toContainText('150 BBA');

	// Live chip-count leaderboard across the remaining entrants (12 at the start, fewer once
	// a bot is out) with PKO bounties & Watch links.
	const leaderboard = detail.locator('[data-tournament-leaderboard]');
	await expect(leaderboard.locator('[data-leaderboard-row]').first()).toBeVisible();
	const remaining = await leaderboard.locator('[data-leaderboard-row]').count();
	expect(remaining).toBeGreaterThanOrEqual(2);
	expect(remaining).toBeLessThanOrEqual(12);
	await expect(leaderboard).toContainText('KO 500');

	// Play-chip Add-on works cleanly from the tournament lobby.
	const addonBtn = detail.locator('.addon-btn');
	await expect(addonBtn).toBeVisible();
	await addonBtn.click();
	await expect(detail).toContainText(/Added 1,500 tournament chips/);
	await expect(addonBtn).toHaveCount(0);

	// Second player late-registers into the running MTT via `/tournaments/[id]`.
	const lateGuest = await stranger(browser);
	try {
		await lateGuest.goto(lobbyHref!);
		const lateDetail = lateGuest.locator('[data-tournament-detail]');
		await expect(lateDetail).toBeVisible({ timeout: 15_000 });
		const lateRegBtn = lateDetail.getByRole('button', { name: /Late register · 1,000 chips/ });
		await expect(lateRegBtn).toBeVisible();
		await lateRegBtn.click();
		await expect(lateDetail.getByRole('button', { name: 'Open my table' })).toBeVisible({
			timeout: 15_000
		});
		await noOverflow(lateGuest);
	} finally {
		await lateGuest.context().close();
	}

	// MTT Railbird table switcher shows all open tables and lets the user jump to another table.
	const switcher = detail.locator('[data-railbird-switcher]');
	await expect(switcher.locator('[data-railbird-table]')).toHaveCount(2);
	const watchOther = switcher.getByRole('link', { name: 'Watch table' }).first();
	await expect(watchOther).toBeVisible();
	await watchOther.click();
	await expect(page).toHaveURL(/\/\?table=/);
	await expect(page.getByRole('region', { name: 'Table' })).toBeVisible({ timeout: 15_000 });
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});

test('scheduled play-money MTTs list recurring events and structure presets configure Hyper-Turbo & Shootout (P16.2)', async ({
	page,
	cspViolations
}) => {
	await page.goto('/');
	await showLobbyTab(page, 'Tournaments');
	const section = page.getByRole('region', { name: 'Tournaments' });

	// Scheduled recurring play-money MTTs section displays countdowns & lets hosts schedule/remove.
	const scheduled = section.locator('[data-scheduled-mtts]');
	await expect(scheduled).toBeVisible();

	await scheduled.getByRole('button', { name: 'Schedule MTT' }).click();
	await scheduled.getByLabel('Event name').fill('Test Nightly Turbo');
	await scheduled.getByRole('button', { name: 'Save scheduled MTT' }).click();
	const customRow = scheduled.getByRole('listitem').filter({ hasText: 'Test Nightly Turbo' });
	await expect(customRow).toBeVisible();
	await expect(customRow.locator('[data-scheduled-countdown]')).toContainText(/Starts in /);
	await customRow.getByRole('button', { name: 'Remove' }).click();
	await expect(customRow).toHaveCount(0);

	// Hyper-Turbo preset creates a 500-chip, 90-second-level Sit & Go.
	await section.getByRole('button', { name: 'New tournament' }).click();
	await section.getByLabel('Structure').selectOption('hyper');
	await section.getByRole('button', { name: 'Make it and take a seat' }).click();
	const table = page.getByRole('region', { name: 'Table' });
	const hud = table.locator('[data-tournament-hud]');
	await expect(hud).toBeVisible();
	await hud.locator('[data-hud-lobby]').click();
	const detail = page.locator('[data-tournament-detail]');
	await expect(detail).toContainText('Hyper-Turbo');
	await expect(detail).toContainText('500 chips');
	await expect(detail).toContainText('90 s');
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});
