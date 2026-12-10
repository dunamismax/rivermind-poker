import type { Page } from '@playwright/test';
import {
	expect,
	handNumber,
	leaveTable,
	openNewTableForm,
	noOverflow,
	playUntil,
	seated,
	showLobbyTab,
	test
} from './fixtures.ts';

// The evaluated heads-up opponent (P5.7a): a guest can practise against
// RiverMind Hard, the trained bot, as well as RiverMind Easy, change between
// them at the practice table, and choose it for a two-seat table. Its label
// links to the published evaluation. The test server serves a small champion
// written by global-setup.

const bot = (page: Page) => page.locator('.seat[data-seat="1"]');

async function balance(page: Page): Promise<number> {
	return page.evaluate(async () => {
		const response = await fetch('/api/wallet');
		return ((await response.json()) as { balance: number }).balance;
	});
}

/**
 * Play to hand number `target`. The test server's practice stack is three big
 * blinds and the test champion bets at random, so the guest often runs out:
 * a fresh practice stack is one click.
 */
async function playToHand(page: Page, target: number): Promise<void> {
	const again = page.getByRole('button', { name: /^Play again with/ });
	await playUntil(
		page,
		async () => {
			if (await again.isVisible()) await again.click({ timeout: 1000 }).catch(() => {});
			return (await handNumber(page)) >= target;
		},
		60_000
	);
}

/** Choose a practice opponent from the table's own control. */
async function playAgainst(page: Page, label: string): Promise<void> {
	await page.getByRole('button', { name: 'Opponent', exact: true }).click();
	const choices = page.getByRole('group', { name: 'Practice opponent' });
	await choices.getByRole('button', { name: label, exact: true }).click();
	await expect(choices).toHaveCount(0);
}

test('a guest practises against RiverMind Hard and changes opponents between hands', async ({
	page,
	cspViolations
}) => {
	test.setTimeout(180_000);
	await page.goto('/');
	// One click still starts practice against RiverMind Easy.
	await expect(page.getByRole('button', { name: 'Practice vs bots' })).toBeVisible();
	const before = await balance(page);
	// The trained bot is offered in the Practice tab, with its measured result and a link to how it was measured.
	await showLobbyTab(page, 'Practice');
	const trained = page.getByRole('group', { name: 'RiverMind Hard' });
	await expect(trained).toContainText(
		'Over 40,000 hands it won +58.8 big blinds per 100 hands against RiverMind Easy (95% interval +50.1 to +67.5).'
	);
	await expect(trained.getByRole('link', { name: 'How it was measured' })).toHaveAttribute(
		'href',
		/\/bots$/
	);
	await noOverflow(page);
	await trained.getByRole('button', { name: 'Practice vs RiverMind Hard' }).click();
	await expect(seated(page)).toBeVisible();
	await expect(page.getByText('Practice', { exact: true })).toBeVisible();
	await expect(bot(page)).toContainText('RiverMind Hard');
	// Its own avatar (phones show names only).
	await expect(bot(page).locator('.avatar-hard')).toHaveCount(1);
	await noOverflow(page);
	// Whole hands against it.
	await playToHand(page, 3);

	// Change to RiverMind Easy: at once between hands, else when the hand ends.
	await playAgainst(page, 'RiverMind Easy');
	const changed = await handNumber(page);
	await playToHand(page, changed + 1);
	await expect(bot(page)).toContainText('RiverMind Easy');
	await expect(page.getByText(/sits down after this hand/)).toHaveCount(0);
	await playToHand(page, changed + 2);

	// And back, after a reload, which keeps the table and its opponent.
	await page.reload();
	await expect(seated(page)).toBeVisible();
	await expect(bot(page)).toContainText('RiverMind Easy');
	await playAgainst(page, 'RiverMind Hard');
	const again = await handNumber(page);
	await playToHand(page, again + 1);
	await expect(bot(page)).toContainText('RiverMind Hard');
	await noOverflow(page);

	// Practice never touches the wallet, whoever the opponent is.
	await leaveTable(page);
	await expect(page.getByRole('button', { name: 'Practice vs bots' })).toBeVisible();
	expect(await balance(page)).toBe(before);
	// The stored hands name the bot each was played against.
	await page.goto('/hands');
	const rows = page.getByRole('region', { name: 'Hands' }).getByRole('listitem');
	await expect(rows.first()).toContainText('Practice');
	await expect(rows.filter({ hasText: 'RiverMind Hard' }).first()).toBeVisible();
	await expect(rows.filter({ hasText: 'RiverMind Easy' }).first()).toBeVisible();
	expect(cspViolations).toEqual([]);
});

test('a guest practises against RiverMind Medium, offered before Hard with its own result', async ({
	page,
	request,
	cspViolations
}) => {
	test.setTimeout(120_000);
	const config = (await (await request.get('/api/config')).json()) as {
		bots: { kind: string; champion?: unknown; seats?: number[] }[];
	};
	const hasLifelike = config.bots.some((b) => b.kind === 'lifelike');
	await page.goto('/');
	await showLobbyTab(page, 'Practice');
	const groups = page.locator('.trained');
	await expect(groups).toHaveCount(hasLifelike ? 3 : 2);
	await expect(groups.first()).toHaveAttribute('aria-label', 'RiverMind Medium');
	const medium = page.getByRole('group', { name: 'RiverMind Medium' });
	await expect(medium).toContainText(
		'plays a coherent intermediate strategy built on RiverMind’s blueprints. Over 40,000 hands it won +29.4 big blinds per 100 hands against RiverMind Easy (95% interval +20.1 to +38.7).'
	);
	await noOverflow(page);
	await medium.getByRole('button', { name: 'Practice vs RiverMind Medium' }).click();
	await expect(seated(page)).toBeVisible();
	await expect(bot(page)).toContainText('RiverMind Medium');
	await expect(bot(page).locator('.avatar-medium')).toHaveCount(1);
	await playToHand(page, 3);
	// The table's own control offers all trained bots, from the easiest up.
	await page.getByRole('button', { name: 'Opponent', exact: true }).click();
	const choices = page.getByRole('group', { name: 'Practice opponent' });
	await expect(choices.getByRole('button')).toHaveText(
		hasLifelike
			? ['RiverMind Easy', 'RiverMind Medium', 'RiverMind Hard', 'RiverMind Lifelike']
			: ['RiverMind Easy', 'RiverMind Medium', 'RiverMind Hard']
	);
	await choices.getByRole('button', { name: 'RiverMind Hard', exact: true }).click();
	const changed = await handNumber(page);
	await playToHand(page, changed + 1);
	await expect(bot(page)).toContainText('RiverMind Hard');
	expect(cspViolations).toEqual([]);
});

test('RiverMind Hard takes tables of two to nine seats', async ({ page, cspViolations }) => {
	await page.goto('/');
	await expect(page.getByText('Looking for tables…')).toHaveCount(0);
	const form = await openNewTableForm(page);
	const hard = form.getByRole('radio', { name: /RiverMind Hard/ });
	// Six seats by default, which the six-seat champion plays (P5.7); RiverMind Easy stays the default.
	await expect(form.getByRole('radio', { name: /RiverMind Easy/ })).toBeChecked();
	await expect(hard).toHaveCount(1);
	await expect(form.getByText('Trained by self-play. 2 to 9 seats.')).toBeVisible();
	await hard.evaluate((input: HTMLInputElement) => input.click());
	await expect(hard).toBeChecked();
	// At seven seats the nine-seat model plays (P5.6), and the choice stays.
	const seven = form.getByRole('radio', { name: '7', exact: true });
	await seven.evaluate((input: HTMLInputElement) => input.click());
	await expect(hard).toHaveCount(1);
	await expect(hard).toBeChecked();
	const two = form.getByRole('radio', { name: '2', exact: true });
	await two.evaluate((input: HTMLInputElement) => input.click());
	await hard.evaluate((input: HTMLInputElement) => input.click());
	const before = await balance(page);
	await form.getByRole('button', { name: 'Sit down' }).click();
	await expect(seated(page)).toBeVisible();
	await expect(bot(page)).toContainText('RiverMind Hard');
	// A wallet-backed table: the buy-in left the wallet, and its opponent cannot be changed.
	expect(await balance(page)).toBeLessThan(before);
	await expect(page.getByRole('button', { name: 'Opponent', exact: true })).toHaveCount(0);
	await playToHand(page, 2);
	expect(cspViolations).toEqual([]);
});

test('RiverMind Hard fills a six-seat table and plays its hands', async ({
	page,
	cspViolations
}) => {
	await page.goto('/');
	await expect(page.getByText('Looking for tables…')).toHaveCount(0);
	const form = await openNewTableForm(page);
	await form
		.getByRole('radio', { name: /RiverMind Hard/ })
		.evaluate((input: HTMLInputElement) => input.click());
	await form.getByRole('button', { name: 'Sit down' }).click();
	await expect(seated(page)).toBeVisible();
	const pods = page.locator('.avatar-hard');
	await expect(pods).toHaveCount(5);
	await playToHand(page, 3);
	await expect(pods).toHaveCount(5);
	expect(cspViolations).toEqual([]);
});

test('RiverMind Hard fills a nine-seat table and plays its hands', async ({
	page,
	cspViolations
}) => {
	await page.goto('/');
	await expect(page.getByText('Looking for tables…')).toHaveCount(0);
	const form = await openNewTableForm(page);
	await form
		.getByRole('radio', { name: '9', exact: true })
		.evaluate((input: HTMLInputElement) => input.click());
	await form
		.getByRole('radio', { name: /RiverMind Hard/ })
		.evaluate((input: HTMLInputElement) => input.click());
	await form.getByRole('button', { name: 'Sit down' }).click();
	await expect(seated(page)).toBeVisible();
	const pods = page.locator('.avatar-hard');
	await expect(pods).toHaveCount(8);
	await playToHand(page, 3);
	await expect(pods).toHaveCount(8);
	expect(cspViolations).toEqual([]);
});

test('the bots page shows the published evaluation', async ({ page, cspViolations }) => {
	await page.goto('/');
	await page.getByRole('link', { name: 'The bots' }).click();
	await expect(page).toHaveURL(/\/bots$/);
	await expect(page.getByRole('heading', { name: 'The bots' })).toBeVisible();
	// The registry this build was made with: the heads-up champion's served strategy and its gate, with intervals.
	const hard = page.getByRole('region', { name: 'RiverMind Hard, heads-up' });
	const served = hard.getByRole('table').first();
	const easy = served.getByRole('row', { name: /RiverMind Easy\* 100 bb/ });
	// Its hands, as the served report counts them (40,000 for hu-m1, 100,000 for hu-m2 since D-38).
	await expect(easy).toContainText(/\d{2,3},000/);
	await expect(easy).toContainText(/\+\d+\.\d to \+\d+\.\d/);
	await expect(served.getByRole('row', { name: /Calling bot\* 100 bb/ })).toBeVisible();
	await expect(
		hard.getByText(/They measure play against these bots, not against people/)
	).toBeVisible();
	await expect(hard.getByRole('link', { name: 'The full report' }).first()).toHaveAttribute(
		'href',
		/docs\/evaluations\/.+-served\.md$/
	);
	await expect(hard.getByRole('link', { name: 'The model registry' })).toHaveAttribute(
		'href',
		/docs\/models\.md$/
	);
	// Its Medium, with its own evaluation, against Hard itself among the rest (P5.7, P10.2).
	const medium = page.getByRole('region', { name: 'RiverMind Medium, heads-up' });
	await expect(medium.getByRole('row', { name: /RiverMind Hard/ })).toContainText(/−\d+\.\d/);
	await expect(
		medium.getByRole('link', { name: /The full (Easy & Medium )?report/ })
	).toHaveAttribute('href', /docs\/evaluations\/(easy-medium-v2|.+-medium(-\d+)?)\.md$/);
	// The six-seat champion is served too (P5.7), with the hands of two left to the heads-up one.
	const six = page.getByRole('region', { name: 'RiverMind Hard, 6-max' });
	await expect(six.getByText(/Not offered at the tables yet/)).toHaveCount(0);
	await expect(six.getByText('The strategy this site serves')).toBeVisible();
	await expect(six.getByText(/goes to the heads-up model instead/)).toBeVisible();
	await expect(hard.getByText(/the hands at bigger tables where only two are left/)).toBeVisible();
	// The native nine-seat model (D-40), which plays every hand with seven to nine dealt in.
	const nine = page.getByRole('region', { name: 'RiverMind Hard, 9-max' });
	await expect(
		nine.getByText(/plays every hand with seven to nine players dealt in/)
	).toBeVisible();
	await expect(nine.getByText('The strategy this site serves')).toBeVisible();
	await expect(nine.getByText(/Its strategy file’s SHA-256/)).toBeVisible();
	// Promoted by the owner although even with the model before it (D-40), with its open defects.
	await expect(nine.getByText(/Served by the owner’s decision \(D-40\)/)).toBeVisible();
	await expect(nine.getByText(/under-calls early shoves/)).toBeVisible();
	// RiverMind Lifelike (P10.3/P10.4): honest human-data + piKL explanation and evaluation links (D-7).
	const lifelike = page.getByRole('region', { name: 'RiverMind Lifelike' });
	await expect(lifelike).toBeVisible();
	await expect(lifelike).toContainText(/CC-BY-4\.0/);
	await expect(lifelike).toContainText(/Bot badge/);
	await expect(lifelike.getByRole('link', { name: 'The full Lifelike report' })).toHaveAttribute(
		'href',
		/docs\/evaluations\/pikl-lifelike-v2\.md$/
	);
	// Its matchups are the report's, on the models the site serves: one table a format, each
	// against Easy, Medium, Hard's model alone, the Calling bot and the Shove probe, and
	// heads-up also against RiverMind Hard as it is served, searching.
	for (const format of ['hu', '6max', '9max']) {
		const rows = lifelike.locator(`[data-lifelike="${format}"] tbody tr`);
		await expect(rows).toHaveCount(format === 'hu' ? 6 : 5);
		await expect(rows.first()).toContainText('RiverMind Easy');
		await expect(rows.first()).toContainText(/\+\d+\.\d to \+\d+\.\d/);
	}
	await expect(lifelike.getByRole('row', { name: /RiverMind Hard’s model alone/ })).toHaveCount(3);
	const searching = lifelike.getByRole('row', {
		name: /RiverMind Hard as it plays here, searching/
	});
	await expect(searching).toHaveCount(1);
	await expect(searching).toContainText(/[+−]\d+\.\d to [+−]\d+\.\d/);
	await expect(lifelike).toContainText(/does not show either bot to be\s+the stronger heads-up/);
	await noOverflow(page);
	await page.getByRole('link', { name: 'Play', exact: true }).click();
	await expect(page.getByRole('button', { name: 'Practice vs bots' })).toBeVisible();
	expect(cspViolations).toEqual([]);
});

test('a guest plays RiverMind Lifelike in practice and at a 6-seat cardroom table when native addon is active', async ({
	page,
	request,
	cspViolations
}) => {
	test.setTimeout(180_000);
	const config = (await (await request.get('/api/config')).json()) as {
		bots: { kind: string }[];
	};
	test.skip(
		!config.bots.some((b) => b.kind === 'lifelike'),
		'RiverMind Lifelike requires RIVERMIND_NATIVE'
	);

	await page.goto('/');
	await showLobbyTab(page, 'Practice');
	const group = page.getByRole('group', { name: 'RiverMind Lifelike' });
	await expect(group).toBeVisible();
	await expect(group).toContainText(/cardroom personas/);
	await group.getByRole('button', { name: 'Practice vs RiverMind Lifelike' }).click();
	await expect(seated(page)).toBeVisible();
	await expect(bot(page).locator('.avatar-lifelike')).toHaveCount(1);
	await expect(bot(page).locator('.bot')).toContainText('Bot');
	await noOverflow(page);
	await playToHand(page, 2);
	await leaveTable(page);

	const form = await openNewTableForm(page);
	await form
		.getByRole('radio', { name: /RiverMind Lifelike/ })
		.evaluate((input: HTMLInputElement) => input.click());
	await form.getByRole('button', { name: 'Sit down' }).click();
	await expect(seated(page)).toBeVisible();
	await expect(page.locator('.avatar-lifelike')).toHaveCount(5);
	const names = await page.locator('.seat:not(.me) .name').allInnerTexts();
	expect(names).toHaveLength(5);
	expect(new Set(names.map((n) => n.trim())).size).toBe(5);
	for (const n of names) expect(n.trim().length).toBeLessThanOrEqual(8);
	await playToHand(page, 2);
	expect(cspViolations).toEqual([]);
});
