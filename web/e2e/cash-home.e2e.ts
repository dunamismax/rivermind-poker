import {
	expect,
	leaveTable,
	newTableForm,
	noOverflow,
	openNewTableForm,
	playUntil,
	row,
	seated,
	sitDown,
	startButton,
	stranger,
	tableIdOf,
	test
} from './fixtures.ts';
import { ourTurn, panel } from './review.ts';

// P13.1 c4 (Sit out next BB), P13.3 (Auto-top-up, 200 BB deep cash, cash antes,
// 30-min public rat-holing notice), and P14.1 (Custom private-table setup, live
// host controls, Run It Twice unanimous consent + dual boards, Rabbit Hunting).

test('toggles Sit out next BB and configures cash Auto-top-up (hidden on practice)', async ({
	page,
	cspViolations
}) => {
	await sitDown(page, 3, { buyIn: /40 big blinds/ });
	await expect(page.getByRole('group', { name: 'Your action' })).toBeVisible({ timeout: 15_000 });

	// Sit out next BB toggle in cash table tools reflects server view & shows seat badge.
	const sitOutNextBb = page.getByRole('checkbox', { name: 'Sit out next BB' });
	await expect(sitOutNextBb).toBeVisible();
	await expect(sitOutNextBb).not.toBeChecked();
	await sitOutNextBb.check();
	await expect(sitOutNextBb).toBeChecked();
	await expect(page.locator('.seat.me [data-sit-out-bb-badge]')).toHaveText('Next BB');
	await sitOutNextBb.uncheck();
	await expect(sitOutNextBb).not.toBeChecked();
	await expect(page.locator('.seat.me [data-sit-out-bb-badge]')).toHaveCount(0);

	// Auto-top-up drawer persists full_stack mode through server state and survives reload.
	const autoBtn = page.locator('.auto-rebuy-open');
	await expect(autoBtn).toBeVisible();
	await autoBtn.click();
	const autoPanel = page.locator('#auto-rebuy-panel');
	await expect(autoPanel).toBeVisible();
	await autoPanel.getByRole('combobox', { name: 'Auto-top-up mode' }).selectOption('full_stack');
	await autoPanel.getByRole('button', { name: 'Save' }).click();
	await expect(autoPanel).toBeHidden();
	await expect(autoBtn).toHaveAttribute('data-auto-rebuy-mode', 'full_stack');
	await expect(autoBtn).toContainText('Full');

	await page.reload();
	await expect(seated(page)).toBeVisible();
	await expect(page.locator('.auto-rebuy-open')).toHaveAttribute(
		'data-auto-rebuy-mode',
		'full_stack'
	);

	// Practice tables never show Sit out next BB or Auto-top-up.
	await leaveTable(page);
	await page.getByRole('button', { name: 'Practice vs bots' }).click();
	await expect(seated(page)).toBeVisible();
	await expect(page.getByRole('checkbox', { name: 'Sit out next BB' })).toHaveCount(0);
	await expect(page.locator('.auto-rebuy-open')).toHaveCount(0);
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});

test('creates 200 BB deep-stack ante cash table, filters in lobby, and shows 30-min public rat-holing notice', async ({
	page,
	browser,
	cspViolations
}) => {
	test.setTimeout(120_000);
	await page.goto('/');
	await expect(page.getByText('Looking for tables…')).toHaveCount(0);
	const form = await openNewTableForm(page);

	// House rules are strictly hidden on public tables (D-41).
	await expect(form.getByRole('checkbox', { name: /Run It Twice/ })).toHaveCount(0);
	await expect(form.getByRole('checkbox', { name: /Rabbit Hunting/ })).toHaveCount(0);

	// Select 3 seats, No bots, 50/100 blinds, 200 BB deep stack, 10 ante, 150 BB buy-in.
	for (const choice of [
		form.getByRole('radio', { name: '3', exact: true }),
		form.getByRole('radio', { name: /No bots/ })
	]) {
		await choice.evaluate((input: HTMLInputElement) => input.click());
		await expect(choice).toBeChecked();
	}
	await form.getByRole('combobox', { name: 'Stack depth' }).selectOption('200');
	await form.getByRole('combobox', { name: 'Ante' }).selectOption('10');
	const buyInSelect = form.getByRole('combobox', { name: 'Buy-in' });
	await expect(buyInSelect.getByRole('option', { name: /200 big blinds/ })).toHaveCount(1);
	await buyInSelect.selectOption('150');
	await form.getByRole('button', { name: 'Sit down' }).click();
	await expect(seated(page)).toBeVisible();
	await expect(page.locator('.bar .stakes')).toContainText('50/100 ante 10');
	const tableId = await tableIdOf(page);

	// Bob checks lobby pills & filters (`200 BB deep` and `Antes`), then sits down.
	const bob = await stranger(browser);
	await bob.goto('/');
	const tablesSection = bob.getByRole('region', { name: 'Tables' });
	await expect(row(bob, tableId)).toBeVisible();
	await expect(row(bob, tableId).locator('[data-deep-pill]')).toHaveText('200 BB');
	await expect(row(bob, tableId).locator('[data-ante-pill]')).toHaveText('Ante 10');

	await tablesSection.getByRole('checkbox', { name: '200 BB deep' }).check();
	await tablesSection.getByRole('checkbox', { name: 'Antes' }).check();
	await expect(row(bob, tableId)).toBeVisible();

	// Bob sits down with 12,000 via API/UI, plays or folds out cleanly, then watches & holds seat -> rat-holing floor!
	await row(bob, tableId).getByRole('button', { name: 'Sit down' }).click();
	await expect(seated(bob)).toBeVisible();
	// Wait for hand 1 to start, then Bob leaves so his cash-out stack triggers the 30-min public guard.
	await expect(bob.locator('.meta')).toContainText(/Hand #1/, { timeout: 15_000 });
	await leaveTable(bob);
	// Alice finishes hand 1 if still active so Bob's seat vacates cleanly.
	const alicePanel = panel(page);
	if (await alicePanel.isVisible({ timeout: 2000 }).catch(() => false)) {
		const btn = alicePanel.getByRole('button', { name: /^(Fold|Check|Call [\d,]+)$/ }).first();
		if (await btn.isEnabled({ timeout: 1000 }).catch(() => false)) await btn.click();
	}

	// Bob watches the same public table and clicks an open seat -> sees 30-min rat-holing notice & elevated buy-in!
	await expect(row(bob, tableId)).toBeVisible();
	await row(bob, tableId).getByRole('button', { name: 'Watch' }).click();
	const notice = bob.locator('[data-rat-hole-notice]');
	await expect(notice).toBeVisible({ timeout: 15_000 });
	await expect(notice).toContainText('30-minute public table rule');
	await bob
		.getByRole('button', { name: /^Sit here/ })
		.first()
		.click();
	const buyInInput = bob.getByRole('spinbutton', { name: 'Buy-in' });
	await expect(buyInInput).toBeVisible();
	const minAttr = Number(await buyInInput.getAttribute('min'));
	expect(minAttr).toBeGreaterThan(4000);
	expect(Number(await buyInInput.inputValue())).toBeGreaterThanOrEqual(minAttr);
	await noOverflow(bob);
	await noOverflow(page);

	await bob.context().close();
	expect(cspViolations).toEqual([]);
});

test('custom private table setup, host pause/bot/kick, Run It Twice consent + dual boards, and Rabbit Hunting', async ({
	page,
	browser,
	cspViolations
}) => {
	test.setTimeout(180_000);
	await page.goto('/');
	await expect(page.getByText('Looking for tables…')).toHaveCount(0);
	await newTableForm(page).getByRole('button', { name: 'Play with a friend' }).click();
	const form = await openNewTableForm(page);
	await expect(form.getByRole('checkbox', { name: /Private table/ })).toBeChecked();

	// Pick 3 seats, No bots, custom name, custom blinds/ante, 45s clock, 60s time bank, RIT + Rabbit Hunt.
	for (const choice of [
		form.getByRole('radio', { name: '3', exact: true }),
		form.getByRole('radio', { name: /No bots/ })
	]) {
		await choice.evaluate((input: HTMLInputElement) => input.click());
		await expect(choice).toBeChecked();
	}
	await form.getByRole('textbox', { name: 'Custom table name' }).fill('Friday Home Game');
	await form.getByRole('checkbox', { name: /Custom blinds/ }).check();
	await form.getByRole('spinbutton', { name: 'Small blind' }).fill('25');
	await form.getByRole('spinbutton', { name: 'Big blind' }).fill('50');
	await form.getByRole('spinbutton', { name: 'Custom ante' }).fill('5');
	await form.getByRole('combobox', { name: 'Action clock' }).selectOption('45');
	await form.getByRole('combobox', { name: 'Time bank' }).selectOption('60');
	await form.getByRole('checkbox', { name: 'Customize bots per seat' }).check();
	await form.getByRole('combobox', { name: 'Seat 2 bot' }).selectOption('');
	await form.getByRole('combobox', { name: 'Seat 3 bot' }).selectOption('calling_station');
	await form.getByRole('checkbox', { name: /Run It Twice/ }).check();
	await form.getByRole('checkbox', { name: /Rabbit Hunting/ }).check();
	await form.getByRole('button', { name: 'Sit down' }).click();
	await expect(seated(page)).toBeVisible();
	await expect(page.locator('.bar .stakes')).toContainText('25/50 ante 5');
	await expect(page.locator('.seat.me [data-host-badge]')).toHaveText('Host');
	await expect(page.locator('.seat .bot')).toHaveCount(1);

	// Grab invite link (auto-opened for private table creator).
	const inviteField = page.getByRole('textbox', { name: 'Invite link' });
	await expect(inviteField).toBeVisible();
	const link = await inviteField.inputValue();

	// Open Host popover -> verify mutual exclusion with Invite + Escape focus return.
	const hostBtn = page.getByRole('button', { name: /^Host/ });
	await hostBtn.click();
	const hostDialog = page.getByRole('dialog', { name: 'Host controls' });
	await expect(hostDialog).toBeVisible();
	await expect(inviteField).toHaveCount(0);
	await page.keyboard.press('Escape');
	await expect(hostDialog).toHaveCount(0);
	await expect(hostBtn).toBeFocused();

	// Pause dealing between hands, then finish Hand 1 (host may be SB with Fold or BB with Check).
	await hostBtn.click();
	await expect(hostDialog).toBeVisible();
	await hostDialog.getByRole('button', { name: 'Pause dealing' }).click();
	await expect(page.locator('[data-paused-banner]')).toHaveText('Dealing paused by host');
	await hostDialog.getByRole('button', { name: 'Close' }).click();
	const pausedWait = page.locator('.waiting').getByText('Dealing paused by host.');
	await playUntil(page, () => pausedWait.isVisible());

	// Between hands while paused: swap Seat 3 bot to RiverMind Easy, then remove it.
	await hostBtn.click();
	await expect(hostDialog).toBeVisible();
	await hostDialog.getByRole('combobox', { name: 'Seat 3 bot' }).selectOption('heuristic');
	await expect(page.locator('.seat .bot')).toHaveCount(1);
	await expect(page.locator('.seat')).toContainText(['RiverMind Easy']);
	await hostDialog.locator('[data-host-seat="2"]').getByRole('button', { name: 'Remove' }).click();
	await expect(page.locator('.seat .bot')).toHaveCount(0);
	await hostDialog.getByRole('button', { name: 'Close' }).click();

	// Bob joins via invite link -> also sees "Dealing paused by host" banner and has no Host button.
	const bob = await stranger(browser);
	await bob.goto(link);
	await expect(bob.getByRole('region', { name: 'You are invited' })).toContainText(
		'Friday Home Game'
	);
	await bob.getByRole('button', { name: 'Take a seat' }).click();
	await expect(seated(bob)).toBeVisible();
	await expect(bob.locator('[data-paused-banner]')).toHaveText('Dealing paused by host');
	await expect(bob.getByRole('button', { name: /^Host/ })).toHaveCount(0);

	// Host resumes dealing so Hand 2 starts, then immediately pauses again so Hand 2 stays visible after finishing!
	await hostBtn.click();
	await hostDialog.getByRole('button', { name: 'Resume dealing' }).click();
	await expect(page.locator('.meta')).toContainText(/Hand #2/, { timeout: 15_000 });
	await hostDialog.getByRole('button', { name: 'Pause dealing' }).click();
	await hostDialog.getByRole('button', { name: 'Close' }).click();

	// Hand 2: Uncontested preflop fold -> test Rabbit Hunting!
	await expect
		.poll(async () => (await panel(page).isVisible()) || (await panel(bob).isVisible()), {
			timeout: 15_000
		})
		.toBe(true);
	const firstActor = (await panel(page).isVisible()) ? page : bob;
	await panel(firstActor).getByRole('button', { name: 'Fold' }).click();
	const rabbitBtn = page.getByRole('button', { name: 'Rabbit hunt' });
	await expect(rabbitBtn).toBeVisible({ timeout: 15_000 });
	await rabbitBtn.click();
	const rabbitReveal = page.locator('[data-rabbit-hunt]');
	await expect(rabbitReveal).toBeVisible();
	await expect(rabbitReveal).toContainText('Rabbit hunt (Flop) · pot unchanged');
	await expect(rabbitReveal.locator('img')).toHaveCount(3);

	// Hand 3: Resume & re-pause, then both go all-in preflop -> Run It Twice vote + dual boards!
	await hostBtn.click();
	await hostDialog.getByRole('button', { name: 'Resume dealing' }).click();
	await expect(page.locator('.meta')).toContainText(/Hand #3/, { timeout: 15_000 });
	await hostDialog.getByRole('button', { name: 'Pause dealing' }).click();
	await hostDialog.getByRole('button', { name: 'Close' }).click();

	await expect
		.poll(async () => (await panel(page).isVisible()) || (await panel(bob).isVisible()), {
			timeout: 15_000
		})
		.toBe(true);
	const shoveFirst = (await panel(page).isVisible()) ? page : bob;
	const shoveSecond = shoveFirst === page ? bob : page;
	await panel(shoveFirst)
		.getByRole('button', { name: /^All-in/ })
		.click();
	await panel(shoveFirst)
		.getByRole('button', { name: /^(Bet|Raise to) .+ \(all-in\)$/ })
		.click();
	await ourTurn(shoveSecond);
	await panel(shoveSecond)
		.getByRole('button', { name: /^Call / })
		.click();

	// Both players see the Run It Twice consent prompt with countdown and vote progress!
	const ritPage = page.locator('[data-rit-offer]');
	const ritBob = bob.locator('[data-rit-offer]');
	await expect(ritPage).toBeVisible({ timeout: 15_000 });
	await expect(ritBob).toBeVisible({ timeout: 15_000 });
	await expect(ritPage).toContainText('Run it twice?');
	await ritPage.getByRole('button', { name: 'Yes' }).click();
	await expect(ritBob.locator('[data-rit-progress]')).toHaveText('1/2 accepted');
	await ritBob.getByRole('button', { name: 'Yes' }).click();

	// Both Board 1 and Board 2 render stacked inside the felt with Run 1 / Run 2 split readouts!
	await expect(page.locator('[data-rit-boards]')).toBeVisible({ timeout: 15_000 });
	await expect(page.locator('[data-board="1"] img')).toHaveCount(5);
	await expect(page.locator('[data-board="2"] img')).toHaveCount(5);
	await expect(page.locator('[data-rit-run="1"]')).toContainText('Run 1:');
	await expect(page.locator('[data-rit-run="2"]')).toContainText('Run 2:');
	await noOverflow(page);

	// Host kicks Bob cleanly (with confirmation).
	await hostBtn.click();
	const bobRow = hostDialog.locator('[data-host-seat="1"]');
	await bobRow.getByRole('button', { name: 'Kick' }).click();
	await bobRow.getByRole('button', { name: 'Confirm kick' }).click();
	await expect(hostDialog.locator('[data-host-seat="1"]')).toContainText('Empty');
	await expect(startButton(bob).or(bob.getByRole('button', { name: 'Sit down' }))).toBeVisible({
		timeout: 15_000
	});

	await bob.context().close();
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});
