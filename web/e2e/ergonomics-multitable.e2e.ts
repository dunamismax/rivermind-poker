import {
	expect,
	nameOf,
	noOverflow,
	openNewTableForm,
	playUntil,
	row,
	seated,
	sitDown,
	stranger,
	tableIdOf,
	test
} from './fixtures.ts';
import { ourTurn, panel } from './review.ts';

// P13.1 (Display-in-BB mode, street-aware & customizable bet presets, ±BB steppers,
// mouse-wheel slider, safer pre-actions) and P13.4 (per-tab isolation, deep-link
// `/?table=<id>` routing, multi-table switcher strip & 2-up/2×2 desktop tiles).

test('switches to BB mode, uses street-aware presets, ±BB steppers, mouse wheel and custom presets (P13.1)', async ({
	page,
	cspViolations
}) => {
	test.setTimeout(120_000);
	await sitDown(page, 2);
	await ourTurn(page);
	const action = panel(page);

	// Preflop offers BB-based presets distinct from postflop pot fractions.
	await expect(action.getByRole('button', { name: /^2× BB:/ })).toBeVisible();
	await expect(action.getByRole('button', { name: /^2\.5× BB:/ })).toBeVisible();
	await expect(action.getByRole('button', { name: /^3× BB:/ })).toBeVisible();
	await expect(action.getByRole('button', { name: /^4× BB:/ })).toBeVisible();

	// ±1 BB stepper buttons and mouse wheel adjust the raise size by 1 BB (100 chips).
	const raiseBtn = action.getByRole('button', { name: /^(Bet|Raise to) / });
	await action.getByRole('button', { name: /^2× BB:/ }).click();
	await expect(raiseBtn).toHaveText(/^Raise to 200$/);
	await action.getByRole('button', { name: 'Increase by 1 big blind' }).click();
	await expect(raiseBtn).toHaveText(/^Raise to 300$/);
	await action.getByRole('button', { name: 'Decrease by 1 big blind' }).click();
	await expect(raiseBtn).toHaveText(/^Raise to 200$/);

	const slider = action.locator('.slider');
	await slider.dispatchEvent('wheel', { deltaY: -120 });
	await expect(raiseBtn).toHaveText(/^Raise to 300$/);
	await slider.dispatchEvent('wheel', { deltaY: 120 });
	await expect(raiseBtn).toHaveText(/^Raise to 200$/);

	// 1-click BB bar toggle switches blinds, pot, stacks and action labels to BB and persists.
	const bbToggle = page.getByRole('button', { name: 'BB: display amounts in big blinds' });
	await expect(bbToggle).toHaveAttribute('aria-pressed', 'false');
	await bbToggle.click();
	await expect(bbToggle).toHaveAttribute('aria-pressed', 'true');
	await expect(page.locator('.bar .stakes')).toContainText('0.5/1 BB');
	await expect(page.locator('.pot')).toContainText(/Pot [\d.,]+ BB/);
	await expect(page.getByRole('group', { name: /^Your seat/ }).locator('.stack')).toContainText(
		/[\d.,]+ BB/
	);
	await expect(raiseBtn).toHaveText(/^Raise to 2 BB$/);
	await noOverflow(page);

	// Raise to 3 BB preflop (Calling bot calls -> 6 BB flop pot so all 6 postflop presets are distinct).
	await action.getByRole('button', { name: /^3× BB:/ }).click();
	await expect(raiseBtn).toHaveText(/^Raise to 3 BB$/);
	await raiseBtn.click();
	await ourTurn(page);
	await expect(page.locator('.bar .meta')).toContainText(/flop/i);
	await expect(action.getByRole('button', { name: /^⅓ pot:/ })).toBeVisible();
	await expect(action.getByRole('button', { name: /^½ pot:/ })).toBeVisible();
	await expect(action.getByRole('button', { name: /^¾ pot:/ })).toBeVisible();
	await expect(action.getByRole('button', { name: /^Pot:/ })).toBeVisible();
	await expect(action.getByRole('button', { name: /^1\.25× pot:/ })).toBeVisible();
	await expect(action.getByRole('button', { name: /^All-in:/ })).toBeVisible();
	const presetLabels = await action
		.locator('.presets button')
		.evaluateAll((btns) => btns.map((b) => b.getAttribute('aria-label') ?? ''));
	const presetAmounts = presetLabels.map((l) => l.split(': ')[1]);
	expect(new Set(presetAmounts).size).toBe(presetAmounts.length);

	// Settings persists Display in BB and lets players customize presets.
	await page.goto('/settings');
	const bbCheck = page.getByRole('checkbox', { name: 'Show amounts in big blinds (BB)' });
	await expect(bbCheck).toBeChecked();
	const pre1 = page.getByLabel('Preflop preset 1 in big blinds');
	await pre1.fill('2.5');
	await pre1.blur();
	await expect(pre1).toHaveValue('2.5');
	await page.getByRole('button', { name: 'Reset presets' }).click();
	await expect(pre1).toHaveValue('2');
	await bbCheck.uncheck();
	await expect(bbCheck).not.toBeChecked();

	expect(cspViolations).toEqual([]);
});

test('auto-cancels safer pre-actions when a bet or raise changes the price (P13.1)', async ({
	page,
	browser,
	cspViolations
}) => {
	test.setTimeout(180_000);
	await sitDown(page, 2);
	const tableId = await tableIdOf(page);
	const bob = await stranger(browser);
	await bob.goto('/');
	await row(bob, tableId).getByRole('button', { name: 'Sit down' }).click();
	await playUntil(page, async () => seated(bob).isVisible());
	const bobName = await nameOf(bob);
	const bobActs = page.locator('.seat.acting').filter({ hasText: bobName });
	const boxes = page.getByRole('group', { name: 'Before your turn' });
	const aliceCall = panel(page).getByRole('button', { name: /^(Check|Call [\d,]+)$/ });
	const bobCall = panel(bob).getByRole('button', { name: /^(Check|Call [\d,]+)$/ });
	const bobRaise = panel(bob).getByRole('button', { name: /^(Bet|Raise to) [\d,]+/ });

	// Play until Bob is to act while Alice faces a bet (or can check), then Bob bets/raises.
	const deadline = Date.now() + 90_000;
	let verifiedCancel = false;
	while (!verifiedCancel && Date.now() < deadline) {
		if ((await bobActs.isVisible()) && (await boxes.isVisible())) {
			const checkBox = boxes.getByRole('checkbox', { name: 'Check', exact: true });
			const callExact = boxes.getByRole('checkbox', { name: /^Call [\d,]+$/ });
			if (await checkBox.isVisible()) {
				await checkBox.check();
				await expect(checkBox).toBeChecked();
				if (await bobRaise.isEnabled({ timeout: 1000 }).catch(() => false)) {
					await bobRaise.click();
					// Because Bob bet into Alice, Alice's `Check` pre-action must auto-cancel
					// and present the action panel for manual choice rather than folding or calling.
					await expect(panel(page)).toBeVisible({ timeout: 10_000 });
					await expect(panel(page).getByRole('button', { name: /^Call [\d,]+$/ })).toBeVisible();
					verifiedCancel = true;
					break;
				}
			} else if (await callExact.isVisible()) {
				await callExact.check();
				await expect(callExact).toBeChecked();
				if (await bobRaise.isEnabled({ timeout: 1000 }).catch(() => false)) {
					await bobRaise.click();
					// Raising above the exact price auto-cancels `Call <exact>` and hands control back.
					await expect(panel(page)).toBeVisible({ timeout: 10_000 });
					verifiedCancel = true;
					break;
				}
			}
		}
		if (await aliceCall.isEnabled({ timeout: 400 }).catch(() => false)) {
			await aliceCall.click({ timeout: 1000 }).catch(() => {});
		} else if (await bobCall.isEnabled({ timeout: 400 }).catch(() => false)) {
			await bobCall.click({ timeout: 1000 }).catch(() => {});
		} else {
			await page.waitForTimeout(100);
		}
	}
	expect(verifiedCancel).toBe(true);
	await bob.context().close();
	expect(cspViolations).toEqual([]);
});

test('multi-tables up to 3 tables with switcher, 2-up/2×2 desktop tiles and isolated deep-link tabs (P13.4)', async ({
	page,
	context,
	cspViolations
}, testInfo) => {
	test.setTimeout(150_000);
	const isPhone = testInfo.project.name.endsWith('-phone');

	// Open Table 1 (2-seat Calling bot).
	await sitDown(page, 2);
	const table1Id = await tableIdOf(page);
	expect(table1Id).toBeTruthy();

	// Add Table 2 from "+ Table" without leaving Table 1.
	const addBtn = page.locator('[data-add-table]:visible').first();
	await addBtn.scrollIntoViewIfNeeded();
	await addBtn.click();
	const switcher = page.getByRole('navigation', { name: 'Open tables' });
	await expect(switcher).toBeVisible();
	await expect(switcher.getByRole('button', { name: 'Back to table' })).toBeVisible();

	// Start a Practice table as Table 2.
	await page.getByRole('button', { name: 'Practice vs bots' }).click();
	await expect(switcher.locator('[data-switch-table]')).toHaveCount(2);
	await noOverflow(page);

	const table2Id = await switcher
		.locator('[data-switch-table]')
		.nth(1)
		.getAttribute('data-switch-table');
	expect(table2Id).toBeTruthy();
	expect(table2Id).not.toBe(table1Id);

	// Switch back to Table 1 and confirm mini hole cards appear in the switcher.
	await switcher.locator(`[data-switch-table="${table1Id}"]`).click();
	await expect(switcher.locator(`[data-switch-table="${table1Id}"]`)).toHaveAttribute(
		'aria-selected',
		'true'
	);
	await expect(switcher.locator('.mini-cards-pill').first()).toBeVisible({ timeout: 10_000 });
	await noOverflow(page);

	// Add Table 3 (another cash table) and verify 2-up and 2×2 tile modes on desktop.
	await switcher.locator('[data-add-table]').click();
	const form = await openNewTableForm(page);
	await form
		.getByRole('radio', { name: '2', exact: true })
		.evaluate((el: HTMLInputElement) => el.click());
	await form
		.getByRole('radio', { name: /Calling bot/ })
		.evaluate((el: HTMLInputElement) => el.click());
	await form.getByRole('button', { name: 'Sit down' }).click();
	await expect(switcher.locator('[data-switch-table]')).toHaveCount(3);
	await noOverflow(page);

	if (!isPhone) {
		await switcher.locator('[data-layout="split"]').click();
		await expect(page.locator('[data-tile-layout="split"]')).toBeVisible();
		await expect(page.locator('.nl-table[data-compact="true"]')).toHaveCount(2);
		await expect(page.locator('.nl-table[data-focused="true"]')).toHaveCount(1);
		await noOverflow(page);

		await switcher.locator('[data-layout="grid"]').click();
		await expect(page.locator('[data-tile-layout="grid"]')).toBeVisible();
		await expect(page.locator('.nl-table[data-compact="true"]')).toHaveCount(3);
		await expect(page.locator('.nl-table[data-focused="true"]')).toHaveCount(1);
		await noOverflow(page);

		// Clicking an unfocused tile focuses it cleanly (single active focus/voice target).
		const secondTile = page.locator('.nl-table[data-compact="true"]').nth(1);
		const secondTileId = await secondTile.getAttribute('data-table-id');
		await secondTile.locator('.bar').click();
		await expect(page.locator(`.nl-table[data-table-id="${secondTileId}"]`)).toHaveAttribute(
			'data-focused',
			'true'
		);
		await expect(page.locator('.nl-table[data-focused="true"]')).toHaveCount(1);

		await switcher.locator('[data-layout="single"]').click();
		await expect(page.locator('[data-tile-layout]')).toHaveCount(0);
	}

	// Deep-link `/?table=<table1Id>` in a second tab opens Table 1 directly without clobbering Tab 1.
	const tab2 = await context.newPage();
	await tab2.goto(`/?table=${encodeURIComponent(table1Id)}`);
	await expect(tab2.locator(`.nl-table[data-table-id="${table1Id}"]`)).toBeVisible({
		timeout: 15_000
	});
	// Tab 1 reloads and keeps all 3 of its own session tables intact.
	await page.reload();
	await expect(
		page.getByRole('navigation', { name: 'Open tables' }).locator('[data-switch-table]')
	).toHaveCount(3);
	await tab2.close();

	expect(cspViolations).toEqual([]);
});
