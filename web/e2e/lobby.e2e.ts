import {
	expect,
	handNumber,
	leaveTable,
	nameOf,
	newTableForm,
	openNewTableForm,
	noOverflow,
	playNowButton,
	playUntil,
	playUntilHand,
	row,
	seated,
	sitDown,
	startButton,
	stranger,
	tableIdOf,
	test
} from './fixtures.ts';

// The lobby (P4.3): people find each other's tables in the live list, take a
// bot's seat, join a private table by its invite link and wait in line for a
// full table. Each person is a separate browser context, so a separate player.

test('two people find each other in the lobby and play together', async ({
	page,
	browser,
	cspViolations
}) => {
	// Two people take turns here, each in a browser of their own. In CI's WebKit, under
	// load, a third to a half of the clicks on the turn's button waited out their one
	// second for the panel to stand still, and two hands then took more than the default
	// minute (2026-11-29): the hands get 90 seconds, inside a test of two minutes.
	test.setTimeout(120_000);
	await sitDown(page, 3);
	const tableId = await tableIdOf(page);
	const bob = await stranger(browser);
	await bob.goto('/');
	const listed = row(bob, tableId);
	await expect(listed).toContainText('1 person · 2 bots');
	await noOverflow(bob);
	// Bob takes a bot's seat; the bot finishes its hand first, then Bob sits.
	await listed.getByRole('button', { name: 'Sit down' }).click();
	await expect(bob.getByRole('button', { name: 'Lobby' }).or(seated(bob))).toBeVisible();
	await playUntil(page, async () => seated(bob).isVisible());
	const bobName = await nameOf(bob);
	await expect(page.locator('.seat').filter({ hasText: bobName })).toBeVisible();
	await expect(page.locator('.seat .bot')).toHaveCount(1); // one bot left, still labelled
	// Both play on; each sees only their own cards.
	const target = (await handNumber(page)) + 2;
	await Promise.all([playUntilHand(page, target, 90_000), playUntilHand(bob, target, 90_000)]);
	await expect(seated(bob).locator('img')).toHaveCount(2);
	await bob.context().close();
	expect(cspViolations).toEqual([]);
});

test('joins a private table with its invite link', async ({ page, browser, cspViolations }) => {
	await sitDown(page, 2, { privateTable: true });
	const tableId = await tableIdOf(page);
	await page.getByRole('button', { name: 'Invite' }).click();
	const link = await page.getByRole('textbox', { name: 'Invite link' }).inputValue();
	expect(link).toMatch(/\/\?invite=[\w-]{16}$/);
	const bob = await stranger(browser);
	await bob.goto('/');
	await expect(
		bob.getByRole('list', { name: 'Open tables' }).or(bob.getByText(/^No tables match/))
	).toBeVisible();
	await expect(row(bob, tableId)).toHaveCount(0); // private tables are not listed
	await bob.goto(link);
	const invite = bob.getByRole('region', { name: 'You are invited' });
	await expect(invite).toContainText('2-seat table');
	// The invitation is what they came for: above practice, and written in light on its dark
	// panel. It sat a screen down on a phone, in ink on ink, until a look at a real Safari.
	const top = (await invite.boundingBox())!.y;
	expect(top).toBeLessThan(
		(await bob.getByRole('button', { name: 'Practice vs bots' }).boundingBox())!.y
	);
	const light = (locator: typeof invite) =>
		locator.evaluate((element) => {
			const [r, g, b] = getComputedStyle(element)
				.color.match(/[\d.]+/g)!
				.map(Number);
			return (r + g + b) / 3;
		});
	expect(await light(invite.getByRole('heading'))).toBeGreaterThan(128);
	expect(await light(invite.locator('p').first())).toBeGreaterThan(128);
	await invite.getByRole('button', { name: 'Take a seat' }).click();
	await expect(bob).toHaveURL(/\/$/); // the code leaves the address bar
	await playUntil(page, async () => seated(bob).isVisible());
	await expect(page.locator('.seat .bot')).toHaveCount(0); // the bot gave Bob its seat
	await bob.context().close();
	expect(cspViolations).toEqual([]);
});

test('waits in line for a full table', async ({ page, browser, cspViolations }) => {
	await sitDown(page, 2, { bots: /No bots/ });
	const tableId = await tableIdOf(page);
	const bob = await stranger(browser);
	const carol = await stranger(browser);
	await bob.goto('/');
	await row(bob, tableId).getByRole('button', { name: 'Sit down' }).click();
	await expect(seated(bob)).toBeVisible();
	await carol.goto('/');
	const line = row(carol, tableId);
	await expect(line).toContainText('2 people');
	await line.getByRole('button', { name: 'Join the waitlist' }).click();
	await expect(line).toContainText('Number 1 in line');
	// Bob leaves; when his hand ends the seat is held for Carol.
	await leaveTable(bob);
	await expect(newTableForm(bob)).toBeVisible();
	await playUntil(
		page,
		async () => (await line.textContent())?.includes('Your seat is ready') ?? false
	);
	await line.getByRole('button', { name: 'Sit down' }).click();
	await expect(seated(carol)).toBeVisible();
	await expect(page.locator('.seat').filter({ hasText: await nameOf(carol) })).toBeVisible();
	await bob.context().close();
	await carol.context().close();
	expect(cspViolations).toEqual([]);
});

test('deals a hand in one click from the top, with the ways to play in three tabs under it', async ({
	page,
	cspViolations
}) => {
	await page.goto('/');
	const play = playNowButton(page);
	const practice = page.getByRole('button', { name: 'Practice vs bots' });
	const tabs = page.getByRole('tablist', { name: 'Ways to play' });
	const start = startButton(page);
	const tables = page.getByRole('heading', { name: 'Tables', exact: true });
	await expect(tables).toBeVisible();
	const top = async (locator: typeof start) => (await locator.boundingBox())!.y;
	// The order is how soon it deals a hand, at a desktop's width and a phone's: the two
	// one-click buttons, the tabs, and the cash tables with "Start a table" at their head.
	expect(await top(play)).toBeLessThan(await top(practice));
	expect(await top(practice)).toBeLessThan(await top(tabs));
	expect(await top(tabs)).toBeLessThan(await top(start));
	expect(await top(start)).toBeLessThan(await top(tables));
	// Both buttons and the tabs are on the first screen, a phone's included.
	const box = (await tabs.boundingBox())!;
	expect(box.y + box.height).toBeLessThanOrEqual(page.viewportSize()!.height);
	// The form for a table of one's own waits behind its button (P6A.1).
	const sit = newTableForm(page).getByRole('button', { name: 'Sit down' });
	await expect(start).toHaveAttribute('aria-expanded', 'false');
	await expect(sit).toBeHidden();
	await start.click();
	await expect(sit).toBeVisible();
	await expect(
		newTableForm(page).getByRole('checkbox', { name: /Private table/ })
	).not.toBeChecked();
	await start.click();
	await expect(sit).toBeHidden();

	// One tab shows at a time, and the one-click buttons stay above whichever does.
	const tab = (name: string) => page.getByRole('tab', { name, exact: true });
	const panel = page.getByRole('tabpanel');
	await expect(tab('Cash tables')).toHaveAttribute('aria-selected', 'true');
	await expect(panel).toHaveCount(1);
	await expect(panel).toHaveAccessibleName('Cash tables');
	await tab('Practice').click();
	await expect(panel).toHaveAccessibleName('Practice');
	await expect(page.getByLabel('Practice seats')).toBeVisible();
	await expect(page.getByRole('button', { name: 'Practice vs RiverMind Easy' })).toBeVisible();
	await expect(tables).toHaveCount(0);
	await expect(start).toHaveCount(0);
	await expect(play).toBeVisible();
	await expect(practice).toBeVisible();
	await noOverflow(page);
	// A tab list's keys: the arrows move to a tab and show it, round the ends.
	await tab('Practice').focus();
	await page.keyboard.press('ArrowRight');
	await expect(tab('Tournaments')).toBeFocused();
	await expect(panel).toHaveAccessibleName('Tournaments');
	await expect(page.getByRole('region', { name: 'Tournaments' })).toBeVisible();
	await noOverflow(page);
	await page.keyboard.press('ArrowRight');
	await expect(tab('Cash tables')).toBeFocused();
	await expect(tables).toBeVisible();
	await page.keyboard.press('End');
	await expect(tab('Tournaments')).toHaveAttribute('aria-selected', 'true');
	// The browser comes back to the tab its guest chose.
	await page.reload();
	await expect(tab('Tournaments')).toHaveAttribute('aria-selected', 'true');
	await expect(page.getByRole('region', { name: 'Tournaments' })).toBeVisible();
	await page.keyboard.press('Home');
	await tab('Cash tables').click();
	await expect(tables).toBeVisible();
	expect(cspViolations).toEqual([]);
});

test('Play now seats a guest at a table in one click', async ({ page, cspViolations }) => {
	await page.goto('/');
	const wallet = page.getByRole('status').filter({ hasText: 'Your play chips' });
	await expect(wallet).toContainText('20,000');
	await playNowButton(page).click();
	// A table for the wallet's chips, never practice: a new one with bots, or the busiest
	// open one, where the seat is the guest's at once or as soon as the bot in it has
	// finished its hand (the test server keeps other tests' tables open).
	await expect(page.getByRole('region', { name: 'Table', exact: true })).toBeVisible();
	const held = page.getByRole('group', { name: 'Take a seat' });
	await expect(seated(page).or(held)).toBeVisible();
	await expect(page.getByText('Practice', { exact: true })).toHaveCount(0);
	if (await held.isVisible()) {
		await expect(held).toContainText(/is yours when the bot there finishes this hand/);
		await held.getByRole('button', { name: 'Give up the seat' }).click();
		await page.getByRole('button', { name: 'Lobby' }).click();
	} else {
		await leaveTable(page);
	}
	await expect(playNowButton(page)).toBeVisible();
	expect(cspViolations).toEqual([]);
});

test('makes a table for a friend, whose link waits in line at a full table and lapses when it closes', async ({
	page,
	browser,
	cspViolations
}) => {
	await page.goto('/');
	await expect(page.getByText('Looking for tables…')).toHaveCount(0);
	// "Play with a friend" is the same form, made private (P6.7a).
	await newTableForm(page).getByRole('button', { name: 'Play with a friend' }).click();
	const form = await openNewTableForm(page);
	await expect(form.getByRole('checkbox', { name: /Private table/ })).toBeChecked();
	for (const choice of [
		form.getByRole('radio', { name: '2', exact: true }),
		form.getByRole('radio', { name: /No bots/ })
	]) {
		await choice.evaluate((input: HTMLInputElement) => input.click());
		await expect(choice).toBeChecked();
	}
	await form.getByRole('button', { name: 'Sit down' }).click();
	await expect(page.getByRole('group', { name: /^Your seat/ })).toBeVisible();
	// The table opens with its link to copy, and leaves the keyboard where it was.
	const field = page.getByRole('textbox', { name: 'Invite link' });
	await expect(field).toBeVisible();
	await expect(field).not.toBeFocused();
	await expect(
		page.getByRole('group', { name: 'Invite link' }).getByRole('button', { name: 'Copy' })
	).toBeVisible();
	const link = await field.inputValue();
	expect(link).toMatch(/\/\?invite=[\w-]{16}$/);

	// A friend on a fresh browser sees the stakes and takes the free seat.
	const bob = await stranger(browser);
	await bob.goto(link);
	const invite = bob.getByRole('region', { name: 'You are invited' });
	await expect(invite).toContainText('blinds 50/100, 1 person seated');
	await invite.getByRole('button', { name: 'Take a seat' }).click();
	await expect(seated(bob)).toBeVisible();

	// A third opens it at a full table: the line, not a seat.
	const carol = await stranger(browser);
	await carol.goto(link);
	const full = carol.getByRole('region', { name: 'You are invited' });
	await expect(full).toContainText('2 people seated');
	await full.getByRole('button', { name: 'Join the waitlist' }).click();
	await expect(full).toContainText('You are number 1 in line for a seat.');

	// Everyone leaves and the table closes: the link says so, with practice a click away.
	// (Carol leaves the line first: a place in it would hold the table open for her.)
	const tableId = await tableIdOf(page);
	expect(
		await carol.evaluate(
			async (id) => (await fetch(`/api/tables/${id}/waitlist`, { method: 'DELETE' })).status,
			tableId
		)
	).toBeLessThan(300);
	await carol.context().close();
	await leaveTable(bob);
	await leaveTable(page);
	await expect(async () => {
		await bob.goto(link);
		await expect(bob.getByRole('region', { name: 'Invite closed' })).toBeVisible({ timeout: 2000 });
	}).toPass({ timeout: 15_000 });
	const closed = bob.getByRole('region', { name: 'Invite closed' });
	await expect(closed).toContainText('That invite has expired');
	await expect(bob.getByRole('region', { name: 'You are invited' })).toHaveCount(0);
	await closed.getByRole('button', { name: 'Practice now' }).click();
	await expect(bob.getByRole('group', { name: /^Your seat/ })).toBeVisible();
	await bob.context().close();
	expect(cspViolations).toEqual([]);
});
