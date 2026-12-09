import {
	expect,
	handNumber,
	leaveTable,
	noOverflow,
	seated,
	showLobbyTab,
	sitDown,
	tableIdOf,
	test
} from './fixtures.ts';
import { keepPlaying, ourTurn, panel } from './review.ts';

// Interactive strategy trainer ("Coach mode", P8.6, P10.6):
// - Strictly absent and forbidden on competitive wallet tables.
// - Live hints, auto-feedback and focused drills work on practice tables with zero CSP violations.
// - Replay coach ("What would Hard do?") and "Play it again from here" work in `/hands`.

test('coach is unavailable on wallet tables and gives live hints & auto-feedback in practice', async ({
	page,
	cspViolations
}) => {
	// 1. Wallet table: no Coach button in the bar, and API refuses with 403.
	await sitDown(page, 2);
	await expect(page.getByRole('button', { name: /^Coach/ })).toHaveCount(0);
	const walletTableId = await tableIdOf(page);
	const status = await page.evaluate(async (tableId) => {
		const res = await fetch('/api/practice/coach', {
			method: 'POST',
			headers: { 'content-type': 'application/json' },
			body: JSON.stringify({ table_id: tableId })
		});
		return res.status;
	}, walletTableId);
	expect(status).toBe(403);
	await leaveTable(page);
	await expect(page.getByRole('button', { name: 'Practice vs bots' })).toBeVisible();

	// 2. Practice table: open Coach, request a Hint, enable auto-feedback, and act.
	await page.getByRole('button', { name: 'Practice vs bots' }).click();
	await expect(seated(page)).toBeVisible();
	await ourTurn(page);
	const coachBtn = page.getByRole('button', { name: /^Coach/ });
	await expect(coachBtn).toBeVisible();
	await coachBtn.click();

	const dialog = page.getByRole('dialog', { name: 'Strategy coach' });
	await expect(dialog).toBeVisible();
	await dialog.getByRole('button', { name: 'Hint' }).click();
	await expect(dialog.locator('.coach-card')).toBeVisible();
	await noOverflow(page);

	// Enable auto-feedback, close dialog, take an action, and verify session accuracy tracks it.
	await dialog.getByLabel('Auto-feedback after each action').check();
	await dialog.getByRole('button', { name: 'Close' }).click();
	const call = panel(page)
		.getByRole('button', { name: /^(Check|Call [\d,]+|Fold)$/ })
		.first();
	await call.click();

	await expect(coachBtn).toContainText(/Solid line|Mixed spot|Unusual line/, { timeout: 10_000 });
	await expect(coachBtn.locator('.coach-verdict')).toBeVisible();
	await noOverflow(page);
	await coachBtn.click();
	await expect(dialog).toContainText(/1 of 1 decision|0 of 1 decision/);
	expect(cspViolations).toEqual([]);
});

test('focused strategy drills launch from the lobby and replay coach launches set-up hands', async ({
	page,
	cspViolations
}) => {
	await page.goto('/');
	await showLobbyTab(page, 'Practice');
	await expect(page.getByRole('button', { name: 'Strategy drills' })).toBeVisible();
	await page.getByRole('button', { name: 'Strategy drills' }).click();
	await page.getByRole('button', { name: /River bluff-catching/ }).click();

	await expect(seated(page)).toBeVisible();
	await expect(page.getByText('Practice', { exact: true })).toBeVisible();
	await ourTurn(page);
	// River drill opens with all 5 board cards dealt and facing a bet.
	await expect(page.locator('.centre .board img')).toHaveCount(5);

	// Play through at least one finished hand so `/hands` has a heads-up hand to coach.
	const firstHand = await handNumber(page);
	await keepPlaying(page, async () => (await handNumber(page)) > firstHand);

	// Visit `/hands`, open the finished hand, step to our own decision, ask Coach, and replay from here.
	await page.goto('/hands');
	const rows = page.getByRole('region', { name: 'Hands' }).getByRole('listitem');
	await expect(rows.first()).toBeVisible();
	await rows.first().getByRole('button').click();

	const replay = page.locator('.replay');
	await expect(replay).toBeVisible();

	// Step backwards from result until we land on a step with "What would Hard do?".
	const askBtn = replay.getByRole('button', { name: 'What would Hard do?' });
	const backBtn = replay.getByRole('button', { name: 'Back' });
	for (let i = 0; i < 20; i++) {
		if (await askBtn.isVisible()) break;
		if (await backBtn.isDisabled()) break;
		await backBtn.click();
	}
	await expect(askBtn).toBeVisible();
	await askBtn.click();
	await expect(replay.locator('.coach-card')).toBeVisible();

	// "Play it again from here" launches directly into a set-up practice hand.
	await replay.getByRole('button', { name: 'Play it again from here' }).click();
	await expect(seated(page)).toBeVisible({ timeout: 15_000 });
	await expect(page.getByText('Practice', { exact: true })).toBeVisible();
	expect(cspViolations).toEqual([]);
});
