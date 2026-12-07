import {
	expect,
	handNumber,
	leaveTable,
	newTableForm,
	openNewTableForm,
	noOverflow,
	playUntil,
	playUntilHand,
	sitDown,
	startButton,
	test
} from './fixtures.ts';

// The no-limit table (P3.6) against the Node table server, at 2, 6 and 9 seats.

for (const seats of [2, 6, 9]) {
	test(`plays hands at ${seats} seats`, async ({ page, cspViolations }) => {
		await sitDown(page, seats);
		await expect(page.locator('.seat[data-seat]')).toHaveCount(seats);
		await expect(page.locator('.seat .bot')).toHaveCount(seats - 1); // every bot is labelled
		await expect(page.getByRole('group', { name: /^Your seat/ }).locator('img')).toHaveCount(2);
		await expect(page.locator('.seat.acting .clock')).toHaveCount(1); // someone's clock is running
		await noOverflow(page); // the ring stays inside the page at the edge seats too
		await playUntilHand(page, 3);
		await expect(page.getByRole('region', { name: 'Hand log' })).toContainText(
			/Hand #\d+ · .+ has the button/
		);
		await noOverflow(page);
		expect(cspViolations).toEqual([]);
	});
}

// A phone's first screen is the whole game: the bar, every seat, the board, the viewer's cards
// and the action panel, with nothing under the panel and nothing to scroll for. The sizes are
// what an iPhone's browser leaves with its toolbars showing (402 × 677 is Brave on a 17 Pro).
for (const [seats, width, height] of [
	[9, 402, 677],
	[9, 440, 760],
	[6, 390, 664],
	[2, 402, 677]
]) {
	test(`shows a ${seats}-seat table and the action panel on one ${width} × ${height} screen`, async ({
		page,
		cspViolations
	}, testInfo) => {
		test.skip(!testInfo.project.name.endsWith('-phone'), 'the phone layout');
		await page.setViewportSize({ width, height });
		// The lobby's form is below its first screen, so the page is scrolled when the table opens.
		await sitDown(page, seats);
		await expect(page.getByRole('group', { name: 'Your action' })).toBeVisible({ timeout: 15_000 });
		await expect(page.locator('header.topbar')).toBeHidden();
		await expect(page.locator('.bar .lamp')).toBeVisible();
		const misplaced = () =>
			page.evaluate(() => {
				const out: string[] = [];
				if (scrollY !== 0) out.push(`scrolled to ${scrollY}`);
				const panel = document.querySelector('.panel')!.getBoundingClientRect();
				if (panel.bottom > innerHeight + 0.5) out.push('the panel is below the screen');
				const parts =
					'.bar, .felt, .board, .pot-line, .bet, .seat .plate, .seat .tags > *, .seat .clock, .seat.me .hand img, .seat .mini-cards';
				for (const part of document.querySelectorAll(parts)) {
					const box = part.getBoundingClientRect();
					if (box.width === 0 || box.height === 0) continue;
					const name = `${part.closest('.seat')?.getAttribute('aria-label') ?? ''} ${part.classList[0]}`;
					if (box.top < 0 || box.left < 0 || box.right > innerWidth + 0.5) {
						out.push(`${name} is off the screen`);
					}
					if (box.bottom > panel.top + 0.5) {
						out.push(`${name} is ${Math.round(box.bottom - panel.top)}px under the panel`);
					}
				}
				return out;
			});
		// Retried, while the panel slides into place and the bets land.
		await expect.poll(misplaced).toEqual([]);
		await noOverflow(page);
		// The seat tools, the hand log and the play-money note are below, a scroll away.
		const log = page.getByRole('region', { name: 'Hand log' });
		await expect(log).not.toBeInViewport();
		await log.scrollIntoViewIfNeeded();
		await expect(log).toBeInViewport();
		expect(cspViolations).toEqual([]);
	});
}

// A phone held sideways (P6.0d): the table fills the screen's height on the left, with the bar,
// the seat tools and the action panel in a column on the right, and no site header. The sizes
// are what an iPhone 17 Pro and Pro Max leave sideways with Safari's toolbars showing, drawn at
// their three device pixels to a CSS pixel, since the cards snap to whole device pixels.
test.describe('sideways', () => {
	test.use({ deviceScaleFactor: 3 });
	for (const [seats, width, height] of [
		[9, 874, 360],
		[9, 956, 400],
		[6, 874, 360],
		[2, 956, 400]
	]) {
		test(`shows a ${seats}-seat table and the action panel on one sideways ${width} × ${height} screen`, async ({
			page,
			cspViolations
		}, testInfo) => {
			test.skip(!testInfo.project.name.endsWith('-phone'), 'the phone layout');
			await page.setViewportSize({ width, height });
			await sitDown(page, seats);
			await expect(page.getByRole('group', { name: 'Your action' })).toBeVisible({
				timeout: 15_000
			});
			await expect(page.locator('header.topbar')).toBeHidden();
			await expect(page.locator('.bar .lamp')).toBeVisible();
			const misplaced = () =>
				page.evaluate(() => {
					const out: string[] = [];
					if (scrollY !== 0) out.push(`scrolled to ${scrollY}`);
					const rect = (q: string) => document.querySelector(q)!.getBoundingClientRect();
					const panel = rect('.panel');
					if (panel.bottom > innerHeight + 0.5) out.push('the panel is below the screen');
					const felt = rect('.felt');
					if (felt.right > panel.left) out.push('the felt runs under the panel');
					const tools = rect('.tools');
					if (tools.bottom > rect('.dock').top + 0.5) out.push('the seat tools run into the dock');
					const parts =
						'.bar, .felt, .board, .pot-line, .bet, .seat .plate, .seat .tags > *, .seat .clock, .seat.me .hand img, .seat .mini-cards';
					const plates: DOMRect[] = [];
					for (const part of document.querySelectorAll(parts)) {
						const box = part.getBoundingClientRect();
						if (box.width === 0 || box.height === 0) continue;
						const name = `${part.closest('.seat')?.getAttribute('aria-label') ?? ''} ${part.classList[0]}`;
						if (box.top < -0.5 || box.left < -0.5 || box.right > innerWidth + 0.5) {
							out.push(`${name} is off the screen`);
						}
						if (box.bottom > innerHeight + 0.5) out.push(`${name} is below the screen`);
						if (part.closest('.bar')) continue;
						const under =
							box.right > panel.left + 0.5 &&
							box.left < panel.right - 0.5 &&
							box.bottom > panel.top + 0.5 &&
							box.top < panel.bottom - 0.5;
						if (under) out.push(`${name} is under the panel`);
						if (part.classList.contains('plate')) {
							for (const other of plates) {
								const overlap =
									Math.min(box.right, other.right) - Math.max(box.left, other.left) > 0.5 &&
									Math.min(box.bottom, other.bottom) - Math.max(box.top, other.top) > 0.5;
								if (overlap) out.push(`${name} overlaps another seat`);
							}
							plates.push(box);
						}
					}
					return out;
				});
			// Retried, while the panel fades into place and the bets land.
			await expect.poll(misplaced).toEqual([]);
			await noOverflow(page);
			// The hand log and the play-money note are below, a scroll away.
			const log = page.getByRole('region', { name: 'Hand log' });
			await expect(log).not.toBeInViewport();
			await log.scrollIntoViewIfNeeded();
			await expect(log).toBeInViewport();
			expect(cspViolations).toEqual([]);
		});
	}
});

// A card's unit snaps to whole device pixels, so between whole densities a card is wider than
// asked: 94.7px for 71px at 1.5 (Windows at 150%), 81.1px at 1.75 and 2.625 (a Pixel). On a
// phone-width window the board's five places overlapped by a fixed 6px, so it was wider than
// the felt and the page scrolled sideways by up to 45px (P6A.19). Each phone width is checked
// at each density, with the five places at the start of a hand, so the board is at its widest.
test('the board stands inside the felt on a phone at every pixel density', async ({
	browser,
	baseURL
}, testInfo) => {
	test.skip(!testInfo.project.name.endsWith('-phone'), 'the phone layout');
	test.setTimeout(180_000);
	for (const deviceScaleFactor of [1.25, 1.5, 1.75, 2.625]) {
		const context = await browser.newContext({
			baseURL,
			viewport: { width: 390, height: 844 },
			deviceScaleFactor,
			hasTouch: true
		});
		const page = await context.newPage();
		await sitDown(page, 2);
		for (const width of [360, 375, 390, 412, 430]) {
			await page.setViewportSize({ width, height: 844 });
			const outside = () =>
				page.evaluate(() => {
					const felt = document.querySelector('.felt')!;
					const rail = parseFloat(getComputedStyle(felt).borderLeftWidth);
					const inner = felt.getBoundingClientRect();
					const board = document.querySelector('.centre .board')!;
					// Laid out, not as drawn: a winning card is drawn a little larger than its place.
					const first = board.firstElementChild as HTMLElement;
					const last = board.lastElementChild as HTMLElement;
					const at = board.getBoundingClientRect().left - (board as HTMLElement).offsetLeft;
					const left = at + first.offsetLeft;
					const right = at + last.offsetLeft + last.offsetWidth;
					return Math.max(0, inner.left + rail - left, right - (inner.right - rail));
				});
			await expect
				.poll(outside, { message: `${width}px at ${deviceScaleFactor}` })
				.toBeLessThanOrEqual(0.5);
			await expect(page.locator('.centre .board img')).toHaveCount(5);
			await noOverflow(page);
		}
		await context.close();
	}
});

test('bets with the presets and the slider', async ({ page, cspViolations }) => {
	await sitDown(page, 6);
	const panel = page.getByRole('group', { name: 'Your action' });
	const raise = panel.getByRole('button', { name: /^(Bet|Raise to) [\d,]+/ });
	await expect(raise).toBeVisible({ timeout: 15_000 });
	// Preflop offers BB-based presets (2×, 2.5×, 3×, 4× BB, All-in) (P13.1).
	const threeBb = panel.getByRole('button', { name: /^3× BB: [\d,]+$/ });
	const threeText = /([\d,]+)$/.exec((await threeBb.getAttribute('aria-label')) ?? '')?.[1] ?? '';
	await threeBb.click();
	await expect(raise).toHaveText(new RegExp(`^(Bet|Raise to) ${threeText}`));
	// A typed amount past the maximum is clamped to the all-in.
	const allIn = panel.getByRole('button', { name: /^All-in: [\d,]+$/ });
	const maxText = /([\d,]+)$/.exec((await allIn.getAttribute('aria-label')) ?? '')?.[1] ?? '';
	const max = Number(maxText.replace(/,/g, ''));
	const box = panel.getByRole('spinbutton');
	await box.fill(String(max + 5000));
	await box.blur();
	await expect(raise).toHaveText(new RegExp(`${maxText} \\(all-in\\)$`));
	await panel.getByRole('button', { name: /^2× BB: [\d,]+$/ }).click();
	const minText = /([\d,]+)$/.exec((await raise.textContent()) ?? '')?.[1] ?? '';
	await raise.click();
	await expect(page.getByRole('region', { name: 'Hand log' })).toContainText(
		new RegExp(`(bets|raises to) ${minText}`)
	);
	expect(cspViolations).toEqual([]);
});

test('sits out, comes back, rebuys and leaves', async ({ page, cspViolations }) => {
	await sitDown(page, 3, { buyIn: /40 big blinds/ });
	await expect(page.getByRole('group', { name: /^Your seat/ })).toContainText(/3,9\d\d|4,000/);
	// The action panel opens above these buttons on the first turn and moves
	// them; click once it is open, while nothing moves until we act.
	await expect(page.getByRole('group', { name: 'Your action' })).toBeVisible({ timeout: 15_000 });
	await page.getByRole('button', { name: 'Sit out next hand' }).click();
	await expect(page.getByRole('button', { name: 'I’m back' })).toBeVisible();
	// The hand plays out; then no hand is dealt while the only person sits out.
	const sittingOut = page.getByText('You are sitting out.');
	await playUntil(page, () => sittingOut.isVisible());
	const hand = await handNumber(page);
	await page.waitForTimeout(1500);
	expect(await handNumber(page)).toBe(hand);
	await page.getByRole('button', { name: 'I’m back' }).click();
	await expect(page.getByRole('group', { name: 'Your action' })).toBeVisible({ timeout: 15_000 });
	// Down the blinds, there is room to rebuy, added when the hand ends.
	const rebuy = page.getByRole('spinbutton', { name: 'Rebuy amount' });
	await rebuy.fill('25');
	await page.getByRole('button', { name: 'Rebuy' }).click();
	await expect(
		page
			.getByText(/^\+25 after this hand$/)
			.or(page.getByRole('region', { name: 'Hand log' }).getByText(/adds 25/))
	).toBeVisible();
	await leaveTable(page);
	await expect(startButton(page)).toBeVisible();
	expect(cspViolations).toEqual([]);
});

test('rejoins the same table after a reload', async ({ page }) => {
	await sitDown(page, 9);
	await playUntilHand(page, 2);
	const names = await page.locator('.seat .name').allTextContents();
	const mine = await page
		.getByRole('group', { name: /^Your seat/ })
		.locator('img')
		.evaluateAll((cards) => cards.map((card) => card.getAttribute('alt')));
	const hand = await handNumber(page);
	await page.reload();
	await expect(page.getByRole('group', { name: /^Your seat/ })).toBeVisible();
	expect(await page.locator('.seat .name').allTextContents()).toEqual(names);
	if ((await handNumber(page)) === hand) {
		const again = await page
			.getByRole('group', { name: /^Your seat/ })
			.locator('img')
			.evaluateAll((cards) => cards.map((card) => card.getAttribute('alt')));
		expect(again).toEqual(mine); // the same hand, the same cards
	}
	await playUntilHand(page, hand + 1);
});

test('keeps the player in an HttpOnly session cookie', async ({ page, context, browser }) => {
	await page.goto('/');
	const me = page.locator('header .me');
	await expect(me).toHaveText(/^[A-Z][a-z]+ [A-Z][a-z]+ \d{1,2}$/);
	const name = await me.textContent();
	const [cookie] = (await context.cookies()).filter((c) => c.name === 'rm_session');
	expect(cookie).toMatchObject({ httpOnly: true, sameSite: 'Lax', path: '/' });
	expect(cookie.expires).toBeGreaterThan(Date.now() / 1000 + 170 * 24 * 3600);
	// The page can neither read the session nor keeps a token of its own.
	expect(await page.evaluate(() => document.cookie)).not.toContain('rm_session');
	expect(await page.evaluate(() => JSON.stringify({ ...localStorage }))).not.toMatch(/token|s1\./);
	// The same browser is the same player after a reload; another browser is someone else.
	await sitDown(page, 2);
	await expect(page.getByRole('group', { name: /^Your seat/ })).toContainText(name ?? '');
	await page.reload();
	await expect(me).toHaveText(name ?? '');
	const other = await browser.newContext();
	const stranger = await other.newPage();
	await stranger.goto(page.url());
	await expect(stranger.locator('header .me')).toHaveText(/^[A-Z][a-z]+ [A-Z][a-z]+ \d{1,2}$/);
	expect(await stranger.locator('header .me').textContent()).not.toBe(name);
	await other.close();
});

test('pays buy-ins from the play-chip wallet and cashes out on leaving', async ({
	page,
	cspViolations
}) => {
	await page.goto('/');
	const wallet = page.getByRole('status').filter({ hasText: 'Your play chips' });
	await expect(wallet).toContainText('20,000');
	await expect(page.getByText(/^Play money only: chips can never be bought/)).toBeVisible();
	// Blinds of 500/1000 need at least 40,000.
	const blinds = (await openNewTableForm(page)).getByRole('combobox', { name: 'Blinds' });
	await blinds.selectOption('1000');
	await expect(page.getByText(/^Not enough play chips for these blinds/)).toBeVisible();
	await expect(newTableForm(page).getByRole('button', { name: 'Sit down' })).toBeDisabled();
	await blinds.selectOption('100');
	await sitDown(page, 2, { buyIn: /40 big blinds/ });
	await expect(page.getByText(/^Play chips only: they can never be bought/)).toBeVisible();
	await playUntilHand(page, 2);
	await leaveTable(page);
	await expect(startButton(page)).toBeVisible();
	// 16,000 stayed in the wallet; whatever the 4,000 became came back.
	const ledger = await page.evaluate(async () => (await fetch('/api/wallet')).json());
	const kinds = ledger.entries.map((e: { kind: string }) => e.kind).reverse();
	const cashOut = ledger.balance - 16_000;
	expect(kinds).toEqual(cashOut > 0 ? ['grant', 'buy_in', 'cash_out'] : ['grant', 'buy_in']);
	await expect(wallet).toContainText(ledger.balance.toLocaleString('en-US'));
	expect(cspViolations).toEqual([]);
});

test('confirms leaving mid-hand, keeps popovers exclusive and shows deal commitment', async ({
	page,
	cspViolations
}) => {
	await sitDown(page, 2);
	await expect(page.getByRole('group', { name: 'Your action' })).toBeVisible({ timeout: 15_000 });

	// Collapsible deal-commitment pill on the active hand matches /fairness (P12.2).
	const dealPill = page.locator('.deal-pill');
	await expect(dealPill).toBeVisible();
	await expect(dealPill).toHaveAttribute('aria-expanded', 'false');
	await dealPill.click();
	const drawer = page.getByRole('region', { name: 'Deal commitment' });
	await expect(drawer).toBeVisible();
	await expect(drawer.locator('.commitment')).toHaveText(/^[0-9a-f]{64}$/);
	await dealPill.click();
	await expect(drawer).toHaveCount(0);

	// Popover mutual exclusion and Escape focus return on a public table (no .share input).
	const inviteBtn = page.getByRole('button', { name: 'Invite' });
	if (await inviteBtn.isVisible()) {
		await inviteBtn.click();
		const share = page.locator('#table-share');
		await expect(share).toBeVisible();
		await expect(share).toBeFocused();
		const settingsBtn = page.getByRole('button', { name: 'Settings' });
		await settingsBtn.click();
		await expect(page.getByRole('dialog', { name: 'Settings' })).toBeVisible();
		await expect(share).toHaveCount(0);
		await page.keyboard.press('Escape');
		await expect(page.getByRole('dialog', { name: 'Settings' })).toHaveCount(0);
		await expect(settingsBtn).toBeFocused();

		await inviteBtn.click();
		await expect(share).toBeFocused();
		await page.keyboard.press('Escape');
		await expect(share).toHaveCount(0);
		await expect(inviteBtn).toBeFocused();
	}

	// Mid-hand with a blind in the pot: Leave table asks for confirmation first.
	await page.getByRole('button', { name: /Leave table/ }).click();
	const confirm = page.getByRole('alertdialog', { name: 'Leave table' });
	await expect(confirm).toBeVisible();
	await expect(confirm).toContainText(/chips in the pot/);
	await confirm.getByRole('button', { name: 'Stay' }).click();
	await expect(confirm).toHaveCount(0);
	await expect(page.getByRole('group', { name: /^Your seat/ })).toBeVisible();

	await page.getByRole('button', { name: /Leave table/ }).click();
	await expect(confirm).toBeVisible();
	await confirm.getByRole('button', { name: 'Leave anyway' }).click();
	await expect(startButton(page)).toBeVisible();
	await noOverflow(page);
	expect(cspViolations).toEqual([]);
});
