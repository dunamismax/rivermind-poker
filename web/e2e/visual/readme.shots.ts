// The README's screenshots of the site, into docs/screenshots (`pnpm readme:shots`).
//
// They are taken from the seeded test site (e2e/visual/server.ts), never the live one: the
// same cards, bots and handles every run, and nobody's real table. Chromium at 1.5 device
// pixels; the two tables at 1440 × 790, the pages at 1280 × 1050. Run it again after a
// change to the look, and look at every picture before committing it. The iPhone app's
// are half-size copies of ios/AppStore/screenshots, which ios/screenshots.sh makes.

import { spawn, type ChildProcess } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { expect, test, type Browser, type BrowserContext, type Page } from '@playwright/test';
import { leaveTable, newTableForm, playUntil, sitDown } from '../fixtures.ts';
import { FIXED_TIME } from './fixed.ts';

const WEB = resolve(import.meta.dirname, '..', '..');
const OUT = resolve(WEB, process.env.README_OUT ?? '../docs/screenshots');
const PORT = Number(process.env.README_PORT ?? 8990);
const URL = `http://127.0.0.1:${PORT}`;
const DENSITY = 1.5;
const PAGE = { width: 1280, height: 1050 };
const TABLE = { width: 1440, height: 790 };

/** A seeded test site, in its own process group. */
async function startSite(script: string, port: number): Promise<ChildProcess> {
	const url = `http://127.0.0.1:${port}`;
	const taken = await fetch(`${url}/healthz`).then(
		() => true,
		() => false
	);
	if (taken) throw new Error(`something is already listening on ${url}`);
	const child = spawn(process.execPath, [script], {
		cwd: WEB,
		stdio: 'ignore',
		detached: true,
		env: { ...process.env, PORT: String(port), ORIGIN: url, SEED: '31' }
	});
	const deadline = Date.now() + 120_000;
	while (Date.now() < deadline && child.exitCode === null) {
		const up = await fetch(`${url}/healthz`).then(
			(answer) => answer.ok,
			() => false
		);
		if (up) return child;
		await new Promise((r) => setTimeout(r, 250));
	}
	throw new Error(`${script} did not start`);
}

/** A person's browser, with its clock, time zone and locale pinned, as the comparison's. */
async function visitor(
	browser: Browser,
	viewport: { width: number; height: number }
): Promise<BrowserContext> {
	const context = await browser.newContext({
		baseURL: URL,
		viewport,
		deviceScaleFactor: DENSITY,
		timezoneId: 'UTC',
		locale: 'en-US'
	});
	await context.clock.setFixedTime(new Date(FIXED_TIME * 1000));
	return context;
}

/** What the window shows, once it stands still (or at once, where a clock is running). */
async function shoot(page: Page, name: string, still = true): Promise<void> {
	await page.mouse.move(1, 1);
	await page.evaluate(async () => {
		await document.fonts.ready;
		await Promise.all([...document.images].map((image) => image.decode().catch(() => undefined)));
	});
	const capture = () => page.screenshot({ animations: 'disabled', caret: 'hide', scale: 'device' });
	let last = await capture();
	mkdirSync(OUT, { recursive: true });
	if (!still) return writeFileSync(resolve(OUT, `${name}.png`), last);
	for (let i = 0; i < 20; i++) {
		await page.waitForTimeout(250);
		const next = await capture();
		if (next.equals(last)) {
			writeFileSync(resolve(OUT, `${name}.png`), next);
			return;
		}
		last = next;
	}
	throw new Error(`${name} never stood still`);
}

async function leave(page: Page): Promise<void> {
	await leaveTable(page);
	await expect(newTableForm(page)).toBeVisible();
}

test('the README’s screenshots', async ({ browser }) => {
	const site = await startSite('e2e/visual/server.ts', PORT);
	// A tournament's first hand waits on the clock, which stands still on that site: its
	// picture is taken on the seeded site whose clock runs (e2e/seeded-server.ts).
	const running = await startSite('e2e/seeded-server.ts', PORT + 1);
	try {
		// Someone else's table, so the lobby has one to list.
		const other = await visitor(browser, PAGE);
		await sitDown(await other.newPage(), 6);

		const context = await visitor(browser, PAGE);
		const page = await context.newPage();
		const panel = page.getByRole('group', { name: 'Your action' });
		const result = page.locator('.result');

		// Hands for the stats and the graph: the hand pause never ends on this site (its
		// clock stands still), so each is a table of its own, played to its result.
		for (let hand = 0; hand < 12; hand++) {
			await sitDown(page, hand % 3 === 0 ? 6 : 2);
			await playUntil(page, () => result.isVisible(), 120_000);
			await leave(page);
		}

		await page.goto('/');
		await expect(page.locator('li[data-table]')).toHaveCount(1);
		await shoot(page, 'lobby');

		// Your hands, with the newest opened at its result.
		await page.goto('/hands');
		await page.getByRole('region', { name: 'Hands' }).getByRole('button').first().click();
		await expect(page.getByRole('heading', { name: 'Hand history' })).toBeVisible();
		await page.evaluate(() => window.scrollTo(0, 0));
		await shoot(page, 'replay');

		// The analytics: the graph of what play won, under the summary.
		await page.goto('/stats');
		const summary = page.locator('.ev-summary');
		await expect(summary).toBeVisible({ timeout: 15_000 });
		await summary.evaluate((node) => {
			window.scrollTo(0, node.getBoundingClientRect().top + window.scrollY - 24);
		});
		await shoot(page, 'stats');

		// The bots: how the heads-up champion was measured, with its first table of results.
		await page.goto('/bots');
		const results = page.locator('table').first();
		await expect(results).toBeVisible();
		await results.evaluate((node) => {
			window.scrollTo(0, node.getBoundingClientRect().top + window.scrollY - 260);
		});
		await shoot(page, 'bots');

		await page.goto('/hand-rankings');
		await expect(page.getByRole('heading', { level: 2 }).first()).toBeVisible();
		await page.evaluate(() => window.scrollTo(0, 0));
		await shoot(page, 'hand-rankings');

		// The tables, in a window of their own shape.
		await page.setViewportSize(TABLE);

		// Six seats on the flop, everyone still in.
		await page.goto('/');
		await sitDown(page, 6);
		await expect(panel).toBeVisible();
		await panel.getByRole('button', { name: /^(Check|Call [\d,]+)$/ }).click();
		await expect(page.getByText(/Hand #1 · flop/i).first()).toBeVisible();
		await expect(panel).toBeVisible();
		await shoot(page, 'table');
		await leave(page);

		await context.close();
		await other.close();

		// A twelve-player knockout tournament at the guest's first turn: the clock, the
		// places and each seat's bounty.
		const entrant = await browser.newContext({
			baseURL: `http://127.0.0.1:${PORT + 1}`,
			viewport: TABLE,
			deviceScaleFactor: DENSITY,
			timezoneId: 'UTC',
			locale: 'en-US'
		});
		const lobby = await entrant.newPage();
		await lobby.goto('/');
		await lobby.getByRole('tab', { name: 'Tournaments', exact: true }).click();
		const section = lobby.getByRole('region', { name: 'Tournaments' });
		await section.getByRole('button', { name: 'New tournament' }).click();
		await section.getByLabel('Kind').selectOption('mtt');
		await section.getByLabel('Players').selectOption({ label: '12 players · 2 tables of 6' });
		await section.getByLabel('Seats a table').selectOption('6');
		await section.getByLabel('Buy-in').selectOption({ label: '1,000 chips' });
		await section.getByRole('checkbox', { name: /Big-Blind Ante/ }).check();
		await section.getByRole('checkbox', { name: /PKO Bounty/ }).check();
		await section.getByRole('button', { name: 'Make it and take a seat' }).click();
		await section
			.getByRole('listitem')
			.filter({ hasText: '12-player PKO tournament' })
			.getByRole('button', { name: 'Start now' })
			.click();
		const table = lobby.getByRole('region', { name: 'Table' });
		await expect(table.locator('[data-tournament-hud]')).toBeVisible({ timeout: 15_000 });
		await expect(table.locator('[data-pko-bounty]').first()).toBeVisible({ timeout: 10_000 });
		await expect(lobby.getByRole('group', { name: 'Your action' })).toBeVisible({
			timeout: 60_000
		});
		await lobby.waitForTimeout(600);
		await shoot(lobby, 'tournament', false);
		await entrant.close();
	} finally {
		for (const child of [site, running]) if (child.pid) process.kill(-child.pid, 'SIGKILL');
	}
});
