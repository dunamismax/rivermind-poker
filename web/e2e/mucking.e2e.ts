import { expect, nameOf, row, seated, sitDown, stranger, tableIdOf, test } from './fixtures.ts';

// Voluntary mucking (P8.1): when a player wins an uncontested pot, their cards stay
// hidden from the opponent unless they click "Show cards" during the hand pause,
// and the "Auto-muck losing hands" setting persists across reloads.

test('uncontested winner can show cards to the table, and auto-muck preference persists', async ({
	page,
	browser,
	cspViolations
}) => {
	test.setTimeout(90_000);

	// Check the Showdown -> Auto-muck losing hands setting persists across reload.
	await page.goto('/settings');
	const autoMuck = page.getByRole('checkbox', { name: 'Auto-muck losing hands' });
	await expect(autoMuck).toBeChecked();
	await autoMuck.uncheck();
	await page.reload();
	await expect(page.getByRole('checkbox', { name: 'Auto-muck losing hands' })).not.toBeChecked();
	await page.getByRole('checkbox', { name: 'Auto-muck losing hands' }).check();

	// Start a 2-seat people-only table so Alice and Bob play directly heads-up.
	await sitDown(page, 2, { bots: /No bots/ });
	const tableId = await tableIdOf(page);

	const bob = await stranger(browser);
	await bob.goto('/');
	await row(bob, tableId).getByRole('button', { name: 'Sit down' }).click();
	await expect(seated(bob)).toBeVisible();

	// Wait until one player has a Fold button on their turn pre-flop (the small blind / button).
	let folder = page;
	let winner = bob;
	await expect(async () => {
		const aliceFold = page.getByRole('button', { name: 'Fold' });
		const bobFold = bob.getByRole('button', { name: 'Fold' });
		if (await aliceFold.isVisible()) {
			folder = page;
			winner = bob;
			return;
		}
		if (await bobFold.isVisible()) {
			folder = bob;
			winner = page;
			return;
		}
		throw new Error('waiting for pre-flop fold turn');
	}).toPass({ timeout: 15_000 });

	const winnerName = await nameOf(winner);
	const winnerSeatAtFolder = folder.locator('.seat').filter({ hasText: winnerName });

	// Have Bob sit out after this hand so the table pauses on Hand #1's result
	// instead of immediately dealing Hand #2 after the test server's 0.4s pause.
	await bob.getByRole('button', { name: 'Sit out next hand' }).click();
	await expect(bob.getByRole('button', { name: 'I’m back' })).toBeVisible();

	// Folder folds -> winner wins uncontested pot, cards stay hidden by default!
	await folder.getByRole('button', { name: 'Fold' }).click();

	const showBtn = winner.getByRole('button', { name: 'Show cards' });
	const muckBtn = winner.getByRole('button', { name: 'Muck' });
	await expect(showBtn).toBeVisible({ timeout: 10_000 });
	await expect(muckBtn).toBeVisible();

	// Before clicking Show cards, folder sees only card backs (zero revealed face-up cards).
	await expect(winnerSeatAtFolder.locator('.hand')).toHaveClass(/backs/);

	// Winner clicks Show cards -> folder sees winner's 2 cards face up and hand log says "shows".
	await showBtn.click();
	await expect(showBtn).toBeHidden();
	await expect(winnerSeatAtFolder.locator('.hand')).not.toHaveClass(/backs/, { timeout: 10_000 });
	await expect(winnerSeatAtFolder.locator('.hand img')).toHaveCount(2);
	await expect(folder.getByRole('region', { name: 'Hand log' })).toContainText(
		`${winnerName} shows`,
		{ timeout: 10_000 }
	);

	await bob.context().close();
	expect(cspViolations).toEqual([]);
});
