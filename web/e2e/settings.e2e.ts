import type { Page } from '@playwright/test';
import {
	expect,
	handNumber,
	nameOf,
	playUntil,
	row,
	seated,
	sitDown,
	stranger,
	tableIdOf,
	test
} from './fixtures.ts';
import { ourTurn, panel } from './review.ts';

// The table's settings (P6.5): the card back, the speed, the sounds and the keys, on
// /settings and from the table's bar; and acting ahead of the turn with check/fold or
// call any, from boxes that never stand where Fold, Call or Raise land.

/** The backs of other seats' hidden cards: images on a wide table, a sprite on a phone's pods. */
async function hiddenBacks(page: Page): Promise<string[]> {
	return page.evaluate(() => {
		const images = [...document.querySelectorAll<HTMLImageElement>('.seat:not(.me) img.back')]
			.filter((img) => img.getBoundingClientRect().width > 0)
			.map((img) => /(lattice-[a-z]+)/.exec(img.src)?.[1] ?? img.src);
		const minis = [...document.querySelectorAll<HTMLElement>('.seat:not(.me) .mini-cards')]
			.filter((el) => el.getBoundingClientRect().width > 0)
			.map((el) => [...el.classList].find((c) => c.startsWith('lattice-')) ?? 'lattice-burgundy');
		return [...images, ...minis];
	});
}

test('keeps the card back, the speed, the sounds and the keys, and the table follows them', async ({
	page,
	cspViolations
}) => {
	await page.goto('/settings');
	await expect(page.getByRole('heading', { name: 'Settings' })).toBeVisible();
	await expect(page.locator('meta[name="robots"]').first()).toHaveAttribute('content', 'noindex');
	// The defaults: the burgundy lattice, normal speed, sounds and keys on.
	await expect(page.getByRole('radio', { name: 'Burgundy lattice' })).toBeChecked();
	await expect(page.getByRole('radio', { name: 'Normal' })).toBeChecked();
	await expect(page.getByRole('checkbox', { name: 'Sounds' })).toBeChecked();
	await expect(page.getByRole('checkbox', { name: 'Keyboard shortcuts' })).toBeChecked();
	await expect(page.locator('dl.shortcuts dt')).toHaveText([
		'F',
		'C',
		'R',
		'1 to 5',
		'M',
		'D',
		'V'
	]);
	// Voice's settings are here too, as the voice panel shows them.
	await expect(page.getByRole('checkbox', { name: /^Push to talk/ })).toBeVisible();

	await page.getByRole('radio', { name: 'Navy lattice' }).check();
	await page.getByRole('radio', { name: 'Fast' }).check();
	await page.getByRole('checkbox', { name: 'Sounds' }).uncheck();
	await page.getByRole('checkbox', { name: /^Push to talk/ }).check();
	await expect(page.locator('html')).toHaveAttribute('data-motion', 'fast');
	await page.reload();
	await expect(page.getByRole('radio', { name: 'Navy lattice' })).toBeChecked();
	await expect(page.getByRole('radio', { name: 'Fast' })).toBeChecked();
	await expect(page.getByRole('checkbox', { name: 'Sounds' })).not.toBeChecked();
	await expect(page.getByRole('checkbox', { name: /^Push to talk/ })).toBeChecked();
	expect(
		await page.evaluate(() => JSON.parse(localStorage.getItem('rivermind.voice') ?? '{}'))
	).toMatchObject({ pushToTalk: true });
	await expect(page.locator('html')).toHaveAttribute('data-motion', 'fast');

	// At a table every hidden card shows the navy lattice.
	await sitDown(page, 6);
	await expect.poll(() => hiddenBacks(page)).toContain('lattice-navy');
	expect(new Set(await hiddenBacks(page))).toEqual(new Set(['lattice-navy']));

	// The bar opens the same settings over the table, and a change shows at once.
	const open = page.getByRole('button', { name: 'Settings', exact: true });
	await open.click();
	const dialog = page.getByRole('dialog', { name: 'Settings' });
	await expect(dialog).toBeVisible();
	await expect(dialog.getByRole('radio', { name: 'Navy lattice' })).toBeChecked();
	await dialog.getByRole('radio', { name: 'Green lattice' }).check();
	await expect.poll(async () => [...new Set(await hiddenBacks(page))]).toEqual(['lattice-green']);
	await dialog.getByRole('radio', { name: 'Off' }).check();
	await expect(page.locator('html')).toHaveAttribute('data-motion', 'off');
	await page.keyboard.press('Escape');
	await expect(dialog).toBeHidden();
	await expect(open).toBeFocused();
	expect(cspViolations).toEqual([]);
});

/** Every action the page sends on its table socket, in order. */
function sentActions(page: Page): string[] {
	const sent: string[] = [];
	page.on('websocket', (socket) => {
		socket.on('framesent', ({ payload }) => {
			try {
				const message = JSON.parse(String(payload)) as { type?: string; action?: string };
				if (message.type === 'act' && message.action) sent.push(message.action);
			} catch {
				// Not a table message.
			}
		});
	});
	return sent;
}

test('plays the turn with the keys, and leaves the keys alone when they are off', async ({
	page,
	cspViolations
}) => {
	const sent = sentActions(page);
	await sitDown(page, 2);
	await ourTurn(page);
	// 5 picks all-in among the sizes, and 1 the minimum again.
	const allIn = panel(page).getByRole('button', { name: /^All-in/ });
	if (await allIn.isVisible()) {
		await page.keyboard.press('5');
		await expect(allIn).toHaveAttribute('aria-pressed', 'true');
		await page.keyboard.press('1');
		await expect(allIn).toHaveAttribute('aria-pressed', 'false');
	}
	// F folds only where Fold is offered, and C checks or calls.
	const canCheck = await panel(page)
		.getByRole('button', { name: 'Check', exact: true })
		.isVisible();
	await page.keyboard.press(canCheck ? 'f' : 'c');
	await expect.poll(() => sent.at(-1)).toBe(canCheck ? undefined : 'call');
	if (canCheck) {
		await page.keyboard.press('c');
		await expect.poll(() => sent.at(-1)).toBe('check');
	}

	// With the keys off, C does nothing on the next turn.
	await page.getByRole('button', { name: 'Settings', exact: true }).click();
	const dialog = page.getByRole('dialog', { name: 'Settings' });
	await dialog.getByRole('checkbox', { name: 'Keyboard shortcuts' }).uncheck();
	await dialog.getByRole('button', { name: 'Close' }).click();
	await ourTurn(page);
	const count = sent.length;
	await page.keyboard.press('c');
	await page.waitForTimeout(1500);
	expect(sent.length).toBe(count);
	await expect(panel(page).getByRole('button', { name: /^(Check|Call [\d,]+)$/ })).toBeEnabled();
	expect(cspViolations).toEqual([]);
});

test('acts ahead of the turn, from boxes clear of Fold, Call and Raise', async ({
	page,
	browser,
	cspViolations
}, testInfo) => {
	test.setTimeout(240_000);
	const sent = sentActions(page);
	await sitDown(page, 3);
	const tableId = await tableIdOf(page);
	const bob = await stranger(browser);
	await bob.goto('/');
	await row(bob, tableId).getByRole('button', { name: 'Sit down' }).click();
	await playUntil(page, async () => seated(bob).isVisible());
	const bobName = await nameOf(bob);
	const boxes = page.getByRole('group', { name: 'Before your turn' });
	const bobActs = page.locator('.seat.acting').filter({ hasText: bobName });
	const bobCall = panel(bob).getByRole('button', { name: /^(Check|Call [\d,]+)$/ });
	const aliceCall = panel(page).getByRole('button', { name: /^(Check|Call [\d,]+)$/ });

	/** Bob checks or calls once, if it is his turn. */
	const bobPlays = async () => {
		if (await bobCall.isEnabled({ timeout: 1000 }).catch(() => false))
			await bobCall.click({ timeout: 1000 }).catch(() => {});
	};
	/** Both play on until Bob is to act with Alice still in the hand; then Bob waits. */
	const untilBobsTurn = async () => {
		const deadline = Date.now() + 120_000;
		while (Date.now() < deadline) {
			if ((await bobActs.isVisible()) && (await boxes.isVisible())) return;
			if (await aliceCall.isEnabled({ timeout: 500 }).catch(() => false))
				await aliceCall.click({ timeout: 1000 }).catch(() => {});
			else if (await bobActs.isVisible()) await bobPlays();
			else await page.waitForTimeout(100);
		}
		throw new Error('Bob never came to act with Alice in the hand');
	};

	// First, the boxes' places against the panel's: Alice ticks nothing, and when her turn
	// comes no part of Fold, Call or Raise stands where a box stood.
	await untilBobsTurn();
	const rects = (selector: string, root = page.locator('body')) =>
		root.locator(selector).evaluateAll((elements) =>
			elements.map((element) => {
				const r = element.getBoundingClientRect();
				return { left: r.left, right: r.right, top: r.top, bottom: r.bottom };
			})
		);
	const boxRects = await rects('label', boxes);
	expect(boxRects.length).toBeGreaterThanOrEqual(3);
	await bobPlays();
	await ourTurn(page);
	// Every move that ends, ended: the panel's slide, the bets' landing.
	await page.evaluate(() =>
		document
			.getAnimations()
			.filter((a) => a.effect?.getComputedTiming().endTime !== Infinity)
			.forEach((a) => a.finish())
	);
	const mainRects = await rects('.main button', panel(page));
	expect(mainRects.length).toBeGreaterThanOrEqual(2);
	for (const box of boxRects)
		for (const main of mainRects) {
			const overlaps =
				Math.min(box.right, main.right) - Math.max(box.left, main.left) > 0.5 &&
				Math.min(box.bottom, main.bottom) - Math.max(box.top, main.top) > 0.5;
			expect(
				overlaps,
				`${testInfo.project.name}: a box ${JSON.stringify(box)} stood where a main button is ${JSON.stringify(main)}`
			).toBe(false);
		}

	// Then “Call any”: ticked while Bob thinks, it checks or calls for Alice when her turn
	// comes, without her pressing anything. Bob may be the last to act on the street, and the
	// hand may end before Alice's turn comes again: then the choice goes with the hand, and
	// the next spot is tried.
	const callAny = boxes.getByRole('checkbox', { name: 'Call any' });
	const checkFold = boxes.getByRole('checkbox', { name: 'Check/fold' });
	const ahead = async (box: typeof callAny): Promise<string> => {
		for (let attempt = 0; attempt < 8; attempt++) {
			await untilBobsTurn();
			const handNo = await handNumber(page);
			await box.check();
			await expect(box).toBeChecked();
			const count = sent.length;
			const deadline = Date.now() + 30_000;
			while (Date.now() < deadline) {
				if (sent.length > count) {
					// Used once: if Alice is offered the boxes again, neither is ticked.
					expect(await box.isChecked({ timeout: 500 }).catch(() => false)).toBe(false);
					return sent[count];
				}
				if ((await handNumber(page)) !== handNo) break;
				if (await bobActs.isVisible()) await bobPlays();
				else await page.waitForTimeout(100);
			}
			// A new hand: the choice was for the last one alone.
			expect(await box.isChecked({ timeout: 500 }).catch(() => false)).toBe(false);
		}
		throw new Error('Alice never had a turn after Bob with a box ticked');
	};
	await untilBobsTurn();
	// One box at a time.
	await callAny.check();
	await checkFold.check();
	await expect(callAny).not.toBeChecked();
	await checkFold.uncheck();
	await expect(checkFold).not.toBeChecked();
	expect(['check', 'call']).toContain(await ahead(callAny));
	// And “Check/fold” checks, or folds to a bet.
	expect(['check', 'fold']).toContain(await ahead(checkFold));
	await bob.context().close();
	expect(cspViolations).toEqual([]);
});
