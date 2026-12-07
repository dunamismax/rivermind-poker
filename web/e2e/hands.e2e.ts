import { readFileSync } from 'node:fs';
import type { Locator } from '@playwright/test';
import type { Card } from '../src/lib/protocol-v2.ts';
import { cardName } from '../src/lib/wording.ts';
import {
	expect,
	leaveTable,
	nameOf,
	noOverflow,
	playUntilHand,
	seated,
	sitDown,
	test
} from './fixtures.ts';
import { keepPlaying } from './review.ts';

// Fair dealing and transparency (P4.6): a player opens the hands they played,
// with their cards and the board, and reads how dealing works.

test('a player reviews the hands they played', async ({ page, cspViolations }) => {
	test.setTimeout(150_000);
	await sitDown(page, 2);
	const me = await nameOf(page);
	await playUntilHand(page, 3, 90_000);
	await page.goto('/hands');
	const hands = page.getByRole('region', { name: 'Hands' });
	const rows = hands.getByRole('listitem');
	await expect(rows.first()).toBeVisible();
	expect(await rows.count()).toBeGreaterThanOrEqual(2);
	await expect(rows.first()).toContainText(/hand #\d+/);
	// The stats (P6.2) count these wallet hands. The table deals on after the page leaves it,
	// and the figures are fetched just after the list, so they hold at least the hands listed.
	const stats = page.getByRole('region', { name: 'Your stats' });
	await expect(stats.locator('.stat-hands')).toHaveText(/^\d+$/);
	const counted = Number(await stats.locator('.stat-hands').textContent());
	expect(counted).toBeGreaterThanOrEqual(await rows.count());
	await expect(stats.locator('.stat-net')).toHaveText(/^[+-]?[\d,]+$/);
	await expect(stats.locator('.stat-vpip')).toHaveText(/^\d+\.\d%$/);
	await expect(stats.locator('.stat-pfr')).toHaveText(/^\d+\.\d%$/);
	await expect(stats.locator('.stat-bb')).toHaveText(/^[+-]?[\d,]+\.?\d*$/);
	await expect(stats).toContainText('Practice hands do not count');
	await noOverflow(page);

	await rows.first().getByRole('button').click();
	const detail = page.getByRole('region', { name: /^Hand \d+ at / });
	await expect(detail).toBeVisible();
	const mine = detail.getByRole('listitem').filter({ hasText: 'You' });
	await expect(mine).toContainText(me);
	await expect(mine.locator('img')).toHaveCount(2);
	await expect(detail.locator('pre')).toContainText(me);
	await expect(detail.locator('pre')).toContainText('*** Result ***');
	await noOverflow(page);

	// The deal checks in the browser (P7.9): the commitment the table showed makes the sealed
	// places, and every card seen matches its place. The newest hand may have been dealt after
	// the page left the table, so this browser saw its commitment or did not; never another.
	const deal = detail.getByRole('region', { name: "The deal's check" });
	await expect(deal.locator('.commitment')).toHaveText(/^\s*[0-9a-f]{64}\s*$/);
	await deal.getByRole('button', { name: 'Check the deal' }).click();
	const checked = deal.getByRole('status');
	await expect(checked).toContainText('The 52 sealed places make this commitment.');
	await expect(checked).toContainText(/All \d+ cards you saw match their sealed places\./);
	await expect(checked).toContainText(
		/This browser (saw the same commitment|did not see this hand dealt)/
	);

	// The hand opens on its result and steps back to the blinds and forward again (P6.1).
	const replay = detail.locator('.replay');
	const steps = await replay.getAttribute('data-steps');
	await expect(replay).toHaveAttribute('data-step', steps!);
	await expect(replay.getByRole('status')).toContainText(/the pot of [\d,]+/);
	await expect(mine.locator('.net')).toHaveText(/^[+-]?[\d,]+$/);
	await detail.getByRole('button', { name: 'First' }).click();
	await expect(replay).toHaveAttribute('data-step', '1');
	await expect(replay.getByRole('status')).toContainText(`posts the`);
	await expect(replay.locator('.board img.slot')).toHaveCount(5);
	await expect(mine.locator('img.face')).toHaveCount(2);
	await page.keyboard.press('ArrowRight');
	await expect(replay).toHaveAttribute('data-step', '2');
	await detail.getByRole('button', { name: 'Last' }).click();
	await expect(replay).toHaveAttribute('data-step', steps!);
	await noOverflow(page);

	// Another hand opened over this one shows its own board and cards, not the first hand's.
	const second = await page.evaluate(async () => {
		const list = (await (await fetch('/api/hands?limit=2')).json()) as {
			hands: { hand_id: string; hand_no: number }[];
		};
		const hand = list.hands[1];
		const stored = (await (await fetch(`/api/hands/${hand.hand_id}`)).json()) as {
			hand: { board: { rank: number; suit: string }[]; cards: { rank: number; suit: string }[] };
		};
		return { handNo: hand.hand_no, board: stored.hand.board, cards: stored.hand.cards };
	});
	await rows.nth(1).getByRole('button').click();
	const other = page.getByRole('region', { name: new RegExp(`^Hand ${second.handNo} at `) });
	await expect(other).toBeVisible();
	const alts = (cards: Locator) =>
		cards.evaluateAll((imgs) => imgs.map((img) => img.getAttribute('alt')));
	await expect
		.poll(() => alts(other.locator('.replay .board img.face')))
		.toEqual(second.board.map((card) => cardName(card as Card)));
	await expect
		.poll(() => alts(other.getByRole('listitem').filter({ hasText: 'You' }).locator('img')))
		.toEqual(second.cards.map((card) => cardName(card as Card)));

	// The link to a hand opens it again.
	const url = new URL(page.url());
	const handId = await page.evaluate(async () => {
		const response = await fetch('/api/hands?limit=1');
		return ((await response.json()) as { hands: { hand_id: string }[] }).hands[0].hand_id;
	});
	await page.goto(`/hands?hand=${handId}`);
	await expect(page.getByRole('region', { name: /^Hand \d+ at / })).toBeVisible();
	expect(url.pathname).toBe('/hands');

	await page.getByRole('link', { name: 'How dealing works' }).click();
	await expect(page.getByRole('heading', { name: 'Rules and fair dealing' })).toBeVisible();
	await expect(page.getByText('crypto.randomInt')).toBeVisible();
	await noOverflow(page);
	await page.getByRole('link', { name: 'Your hands' }).click();
	await expect(page).toHaveURL(/\/hands$/);
	expect(cspViolations).toEqual([]);
});

test('the lobby links to the hands and the rules', async ({ page }) => {
	await page.goto('/');
	await page.getByRole('link', { name: 'Fair dealing' }).click();
	await expect(page).toHaveURL(/\/fairness$/);
	await page.goBack();
	await page.getByRole('link', { name: 'Your hands' }).click();
	await expect(page.getByText(/No hands yet/)).toBeVisible();
});

test('hand history studio filters, bookmarks, personal exports and upgraded replay', async ({
	page,
	cspViolations
}) => {
	test.setTimeout(180_000);
	// Play one wallet cash hand and one practice hand so format filtering is real.
	await sitDown(page, 2);
	await playUntilHand(page, 2, 90_000);
	await leaveTable(page);

	await page.getByRole('button', { name: 'Practice vs bots' }).click();
	await expect(seated(page)).toBeVisible();
	await keepPlaying(page, async () => {
		const res = await page.evaluate(async () => {
			const r = await fetch('/api/hands?kind=practice&limit=1');
			const body = (await r.json()) as { hands: unknown[] };
			return body.hands.length;
		});
		return res >= 1;
	});
	// Leave the practice table so it stops dealing new hands in the background while we inspect /hands.
	await leaveTable(page);

	await page.goto('/hands');
	const studio = page.getByRole('region', { name: 'Filter and export' });
	const handsRegion = page.getByRole('region', { name: 'Hands' });
	const rows = handsRegion.getByRole('listitem');
	await expect(rows.first()).toBeVisible();
	const totalRows = await rows.count();
	expect(totalRows).toBeGreaterThanOrEqual(2);
	await noOverflow(page);

	// Format filter: practice only, then cash only, then Clear filters.
	await studio.getByLabel('Format', { exact: true }).selectOption('practice');
	await expect(studio.getByText('1 active')).toBeVisible();
	await expect(rows.first()).toContainText('Practice');
	const practiceCount = await rows.count();
	expect(practiceCount).toBeGreaterThanOrEqual(1);
	expect(practiceCount).toBeLessThan(totalRows);

	await studio.getByRole('button', { name: 'Clear filters' }).click();
	await expect(rows).toHaveCount(totalRows);

	// Pick a hand where hero actually made at least one decision (RiverMind Easy in practice can
	// occasionally fold SB preflop before hero acts in BB; the Calling bot cash hand always has one).
	const targetIndex = await page.evaluate(async () => {
		const list = (await (await fetch('/api/hands?limit=50')).json()) as {
			hands: { hand_id: string }[];
		};
		for (let i = 0; i < list.hands.length; i++) {
			const stored = (await (await fetch(`/api/hands/${list.hands[i].hand_id}`)).json()) as {
				seats: { seat: number; you: boolean }[];
				actions: { seat: number }[];
			};
			const mySeat = stored.seats.find((s) => s.you)?.seat;
			if (mySeat !== undefined && stored.actions.some((a) => a.seat === mySeat)) return i;
		}
		return 0;
	});
	const targetRow = rows.nth(targetIndex);

	// Open that hand and verify upgraded Replay (stacks, SPR, street jumps, Next decision, Play/Pause, Coach overview).
	await targetRow.getByRole('button').click();
	const detail = page.getByRole('region', { name: /^Hand \d+ at / });
	await expect(detail).toBeVisible();
	const replay = detail.locator('.replay');

	// Starting stacks and live stacks appear on every seat row.
	const seatStacks = replay.locator('.seat-stack');
	await expect(seatStacks.first()).toBeVisible();
	await expect(seatStacks.first()).toContainText(/Start [\d,]+/);

	// Jump to Pre-flop via street jump button and check live SPR.
	const preJump = replay.locator('[data-street-jump="pre"]');
	await preJump.click();
	await expect(replay).toHaveAttribute('data-step', '1');
	await expect(preJump).toHaveAttribute('aria-pressed', 'true');
	await expect(replay.locator('.spr')).toHaveText(/^SPR \d+(\.\d)?$/);

	// Next decision jumps to a hero decision step where Coach can be asked.
	const nextDecision = replay.locator('[data-next-decision]');
	await expect(nextDecision).toBeEnabled();
	await nextDecision.click();
	await expect(replay.getByRole('button', { name: 'What would Hard do?' })).toBeVisible();

	// Play / Pause auto-stepper advances the step and stops cleanly on Pause.
	const firstBtn = replay.getByRole('button', { name: 'First' });
	if (await firstBtn.isEnabled()) {
		await firstBtn.click();
	}
	await expect(replay).toHaveAttribute('data-step', '1');
	const playBtn = replay.locator('[data-replay-play]');
	await playBtn.click();
	await expect(playBtn).toHaveText('Pause');
	await expect(playBtn).toHaveAttribute('aria-pressed', 'true');
	await expect
		.poll(async () => Number(await replay.getAttribute('data-step')), {
			timeout: 5_000
		})
		.toBeGreaterThan(1);
	await playBtn.click();
	await expect(playBtn).toHaveText('Play');
	await expect(playBtn).toHaveAttribute('aria-pressed', 'false');

	// Full-hand Coach verdict overview strip loads non-blockingly and jumps straight to the clicked decision.
	const overview = replay.locator('.coach-overview');
	await expect(overview).toBeVisible({ timeout: 10_000 });
	const firstVerdict = overview.locator('[data-coach-jump]').first();
	await expect(firstVerdict).toContainText(/Solid|Mixed|Unusual/);
	await firstVerdict.click();
	await expect(replay.locator('.coach-card')).toBeVisible();
	await expect(firstVerdict).toHaveAttribute('aria-current', 'step');

	// Bookmarking UI: preset tags, custom tag, private study note, persistence & filtering.
	const bookmarkBox = detail.getByRole('group', { name: 'Study bookmark' });
	await bookmarkBox.getByRole('button', { name: 'Bluff', exact: true }).click();
	await bookmarkBox.getByRole('button', { name: 'Review', exact: true }).click();
	await bookmarkBox.getByLabel('Custom tag').fill('StudySpot');
	await bookmarkBox.getByRole('button', { name: 'Add tag' }).click();
	await bookmarkBox.getByLabel('Private study note').fill('Check river sizing and range balance.');
	await bookmarkBox.getByRole('button', { name: 'Save bookmark' }).click();
	await expect(bookmarkBox).toContainText('Bookmark saved.');
	await expect(detail.locator('.meta')).toContainText('Bookmarked');
	await expect(targetRow).toContainText('Saved');
	await expect(targetRow).toContainText('Bluff');

	// Filter by bookmarked + advanced tag filter and verify across reload.
	await studio.getByLabel('Bookmarks').selectOption('true');
	await studio.getByRole('button', { name: /^More filters/ }).click();
	await studio.getByLabel('Bookmark tag').fill('Bluff');
	await studio.getByRole('button', { name: 'Apply filters' }).click();
	await expect(rows).toHaveCount(1);
	await expect(rows.first()).toContainText('Saved');

	// Phone 375px zero horizontal overflow check with More filters + open detail + bookmark editor + Coach strip.
	const prevViewport = page.viewportSize();
	await page.setViewportSize({ width: 375, height: 812 });
	await noOverflow(page);
	if (prevViewport) await page.setViewportSize(prevViewport);

	// Personal single-hand downloads in PokerStars, PHH and JSON (zero public share URLs).
	const exportBar = detail.getByRole('group', { name: 'Export this hand' });
	for (const [format, ext, snippet] of [
		['pokerstars', '.txt', 'PokerStars Hand #'],
		['phh', '.phh', 'variant = "NT"'],
		['json', '.json', '"hand_id"']
	] as const) {
		await exportBar.getByLabel('Hand export format').selectOption(format);
		const [dl] = await Promise.all([
			page.waitForEvent('download'),
			exportBar.getByRole('button', { name: 'Download hand' }).click()
		]);
		expect(dl.suggestedFilename()).toContain(ext);
		const filePath = await dl.path();
		expect(filePath).toBeTruthy();
		expect(readFileSync(filePath!, 'utf8')).toContain(snippet);
	}

	// Personal filtered batch download in PHH format.
	await studio.getByLabel('Batch export format').selectOption('phh');
	const [batchDl] = await Promise.all([
		page.waitForEvent('download'),
		studio.getByRole('button', { name: 'Download filtered' }).click()
	]);
	expect(batchDl.suggestedFilename()).toBe('rivermind-hands.phhs');
	const batchPath = await batchDl.path();
	expect(readFileSync(batchPath!, 'utf8')).toContain('variant = "NT"');

	// Reload and confirm bookmark persisted, then remove it.
	await page.reload();
	await expect(targetRow).toContainText('Saved');
	await targetRow.getByRole('button').click();
	const reloadedDetail = page.getByRole('region', { name: /^Hand \d+ at / });
	await expect(reloadedDetail.getByLabel('Private study note')).toHaveValue(
		'Check river sizing and range balance.'
	);
	await reloadedDetail.getByRole('button', { name: 'Remove bookmark' }).click();
	await expect(reloadedDetail).toContainText('Bookmark removed.');
	await studio.getByLabel('Bookmarks').selectOption('true');
	await expect(handsRegion).toContainText('No hands match the current filters.');

	expect(cspViolations).toEqual([]);
});
