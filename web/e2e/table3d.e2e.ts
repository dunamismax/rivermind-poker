// Interactive 3D table mode end-to-end checks (Phase 12 · D-36):
// - Zero 3D script/asset bytes downloaded in default 2D mode (P12.1)
// - Live 2D <-> 3D switching, localStorage persistence, instanced card/chip rendering within
//   the <= 35 draw-call budget, camera presets, keyboard play, GPU disposal on switch back
// - Automatic fallback to 2D when WebGPU and WebGL2 are unavailable
// - WCAG 2.2 AA accessibility & strict CSP compliance (zero inline styles, zero blob: workers)

import AxeBuilder from '@axe-core/playwright';
import { expect, playUntilHand, seated, sitDown, test } from './fixtures.ts';
import { ourTurn, panel } from './review.ts';
import { engineOf } from './voice.ts';

const WCAG = ['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa', 'wcag22aa'];

type Diag3D = {
	ready: boolean;
	backend: string;
	drawCalls: number;
	cardsVisible: number;
	chipsVisible: number;
	quality: string;
	fps: number;
	preset: string;
	peeking: boolean;
	fidgetCount: number;
} | null;

async function diag3d(page: import('@playwright/test').Page): Promise<Diag3D> {
	return page.evaluate(() => {
		const fn = (window as unknown as { rivermind3d?: () => Diag3D }).rivermind3d;
		return fn ? fn() : null;
	});
}

test('downloads zero 3D scripts or assets in default 2D mode', async ({ page, cspViolations }) => {
	const requested3d: string[] = [];
	page.on('request', (req) => {
		const url = req.url();
		if (url.includes('/3d/') || /three|rapier|NlTable3D|table3d/i.test(url)) {
			requested3d.push(url);
		}
	});

	await sitDown(page, 6);
	await expect(page.locator('.felt')).toBeVisible();
	await expect(page.locator('.stage-3d')).toHaveCount(0);
	expect(requested3d).toEqual([]);
	expect(cspViolations).toEqual([]);
});

test('switches cleanly between 2D and 3D, renders within draw-call budget, plays via keyboard, and disposes GPU on switch back', async ({
	page,
	cspViolations
}) => {
	test.setTimeout(120_000);
	await sitDown(page, 6);
	await expect(page.locator('.felt')).toBeVisible();

	// Toggle 3D mode from the table bar (desktop) or hand log header (phone)
	const toggle = page.locator('button.mode-toggle:visible').first();
	await expect(toggle).toHaveText('2D');
	await toggle.click();

	// Wait for 3D scene to initialize or gracefully fall back if this CI runner lacks WebGL2
	await expect
		.poll(
			async () => {
				const stage = await page.locator('.stage-3d[data-loading="false"]').count();
				const fallbackNotice = await page.getByText(/3D mode unavailable on this browser/).count();
				return stage > 0 ? '3d' : fallbackNotice > 0 ? 'fallback' : 'loading';
			},
			{ timeout: 60_000 }
		)
		.not.toBe('loading');

	const in3d = (await page.locator('.stage-3d[data-loading="false"]').count()) > 0;
	if (!in3d) {
		// Headless environment without GPU: verify graceful fallback kept the table playable
		await expect(page.locator('.felt')).toBeVisible();
		expect(cspViolations).toEqual([]);
		return;
	}

	await expect(toggle).toHaveText('3D');
	await expect(toggle).toHaveAttribute('aria-pressed', 'true');
	expect(
		await page.evaluate(() => JSON.parse(localStorage.getItem('rivermind.settings') ?? '{}'))
	).toMatchObject({ tableMode: '3d' });

	// Verify instanced cards/chips, WebGPU/WebGL2 backend, and <= 35 draw-call budget
	await expect
		.poll(
			async () => {
				const d = await diag3d(page);
				return d && d.ready && d.drawCalls > 0 && d.cardsVisible >= 2 && d.chipsVisible > 0
					? d
					: null;
			},
			{ timeout: 15_000 }
		)
		.not.toBeNull();

	const d = await diag3d(page);
	expect(d).not.toBeNull();
	expect(['webgpu', 'webgl2']).toContain(d!.backend);
	expect(d!.drawCalls).toBeGreaterThan(0);
	expect(d!.drawCalls).toBeLessThanOrEqual(35);

	// Camera preset controls
	const camGroup = page.getByRole('group', { name: '3D camera view' });
	await camGroup.getByRole('button', { name: 'Wide' }).click();
	await expect(camGroup.getByRole('button', { name: 'Wide' })).toHaveAttribute(
		'aria-pressed',
		'true'
	);
	await expect.poll(async () => (await diag3d(page))?.preset).toBe('wide9');
	await camGroup.getByRole('button', { name: 'Auto' }).click();

	// Keyboard shortcut play in 3D mode + honest Bot labels in accessible mirror
	await expect(page.locator('.stage-3d .seat .bot')).toHaveCount(5);
	await ourTurn(page);
	await page.keyboard.press('c');
	await playUntilHand(page, 2);

	// WCAG 2.2 AA scan in 3D mode (Chromium & WebKit; Firefox axe crashes on live tables per web/AGENTS.md)
	if (engineOf(page.context().browser()!) !== 'firefox') {
		const axe = await new AxeBuilder({ page }).withTags(WCAG).analyze();
		const serious = axe.violations.filter((v) => v.impact === 'serious' || v.impact === 'critical');
		expect(serious).toEqual([]);
	}

	// Switch back to 2D -> GPU disposes cleanly and 2D felt returns
	await toggle.click();
	await expect(page.locator('.felt')).toBeVisible();
	await expect(page.locator('.stage-3d')).toHaveCount(0);
	expect(await diag3d(page)).toBeNull();
	expect(cspViolations).toEqual([]);
});

test('falls back automatically to 2D when WebGPU and WebGL are unavailable', async ({
	page,
	cspViolations
}) => {
	await page.addInitScript(() => {
		Object.defineProperty(navigator, 'gpu', {
			value: undefined,
			configurable: true
		});
		const orig = HTMLCanvasElement.prototype.getContext;
		HTMLCanvasElement.prototype.getContext = function (
			this: HTMLCanvasElement,
			kind: string,
			...rest: unknown[]
		) {
			if (kind === 'webgl' || kind === 'webgl2' || kind === 'experimental-webgl') return null;
			return orig.apply(this, [kind, ...rest] as never);
		} as typeof HTMLCanvasElement.prototype.getContext;
	});

	await sitDown(page, 2);
	await expect(page.locator('.felt')).toBeVisible();

	const toggle = page.locator('button.mode-toggle:visible').first();
	await toggle.click();

	await expect(page.getByText(/3D mode unavailable on this browser/)).toBeVisible({
		timeout: 15_000
	});
	await expect(page.locator('.felt')).toBeVisible();
	await expect(toggle).toHaveText('2D');
	expect(
		await page.evaluate(() => JSON.parse(localStorage.getItem('rivermind.settings') ?? '{}'))
	).toMatchObject({ tableMode: '2d' });
	expect(cspViolations).toEqual([]);
});

test('supports Practice mode with Coach in 3D view', async ({ page, cspViolations }) => {
	test.setTimeout(120_000);
	await page.goto('/');
	await page.getByRole('button', { name: 'Practice vs bots' }).click();
	await expect(seated(page)).toBeVisible();

	const toggle = page.locator('button.mode-toggle:visible').first();
	await toggle.click();

	await expect
		.poll(
			async () => {
				const stage = await page.locator('.stage-3d[data-loading="false"]').count();
				const fallbackNotice = await page.getByText(/3D mode unavailable on this browser/).count();
				return stage > 0 || fallbackNotice > 0;
			},
			{ timeout: 60_000 }
		)
		.toBe(true);

	await page.getByRole('button', { name: /^Coach/ }).click();
	const coachDialog = page.getByRole('dialog', { name: 'Strategy coach' });
	await expect(coachDialog).toBeVisible();
	await ourTurn(page);
	await expect(panel(page)).toBeVisible();
	expect(cspViolations).toEqual([]);
});
