import type { Server } from 'node:http';
import AxeBuilder from '@axe-core/playwright';
import type { Page } from '@playwright/test';
import { FakeProvider } from '../src/lib/server/api/oidc.testing.ts';
import {
	expect,
	leaveTable,
	noOverflow,
	seated,
	showLobbyTab,
	test as defaultTest,
	withCsp
} from './fixtures.ts';
import { ourTurn, panel } from './review.ts';
import { TableServer } from './server.ts';

// P15.3 & P14.3 end-to-end verification:
// - Multi-format practice (2/6/9 seats, 20/40/100/200 BB)
// - All 10 strategy drill packs + persistent SM-2 mastery indicators
// - Upgraded CoachCard with exact postflop EV, EV-loss in BB, interactive 13x13 range matrix & D-7 caveats
// - /stats Automated Leak Finder + 1-click drill launch
// - /hands Ephemeral external hand import (Q-18)
// - /clubs Home-Game Clubs hub (guest gate, Google sign-in, create/join, club cash & SNG, roles, leaderboards)
// - /settings opt-in Club push notification toggle

async function expectAccessible(page: Page, context: string) {
	const results = await new AxeBuilder({ page })
		.withTags(['wcag2a', 'wcag2aa', 'wcag21aa', 'wcag22aa'])
		.analyze();
	const severe = results.violations.filter(
		(v) => v.impact === 'critical' || v.impact === 'serious'
	);
	expect(severe, context).toEqual([]);
}

defaultTest(
	'P15.3 multi-format practice, 10 drills with SM-2 mastery, Coach 13x13 matrix, Leak Finder & ephemeral import',
	async ({ page, cspViolations }) => {
		defaultTest.setTimeout(90_000);

		// 1. Multi-format practice: 6 seats at 200 BB deep stack
		await page.goto('/');
		await showLobbyTab(page, 'Practice');
		await expect(page.getByLabel('Practice seats')).toBeVisible();
		await page.getByLabel('Practice seats').selectOption('6');
		await page.getByLabel('Practice stack depth').selectOption('200');
		await page.getByRole('button', { name: 'Practice vs RiverMind Easy' }).click();

		await expect(seated(page)).toBeVisible({ timeout: 15_000 });
		await expect(page.getByText('Practice', { exact: true })).toBeVisible();
		// 6-seat practice table renders 6 seats (5 bots + viewer)
		await expect(page.locator('.seat')).toHaveCount(6);
		await noOverflow(page);

		// Leave back to lobby and check all 10 drills + SM-2 progress
		await leaveTable(page);
		// The browser comes back to the tab its guest chose.
		await expect(page.getByRole('tab', { name: 'Practice' })).toHaveAttribute(
			'aria-selected',
			'true'
		);
		await expect(page.getByRole('button', { name: /Strategy drills \(10\)/ })).toBeVisible();
		await page.getByRole('button', { name: /Strategy drills \(10\)/ }).click();

		const drillsRegion = page.getByRole('group', { name: 'Focused strategy drills' });
		await expect(drillsRegion.locator('button[data-drill]')).toHaveCount(10);
		for (const id of [
			'preflop_open',
			'facing_3bet',
			'short_stack',
			'river_bluff_catch',
			'cbet_ip',
			'facing_cbet',
			'bb_defense',
			'turn_barrel',
			'squeeze_spot',
			'icm_short_stack'
		]) {
			await expect(drillsRegion.locator(`button[data-drill="${id}"]`)).toBeVisible();
		}
		await noOverflow(page);

		// 2. Launch a new P15.3 drill (`cbet_ip`) and verify upgraded CoachCard with 13x13 range matrix
		const mockSolverMatrix = Array.from({ length: 169 }, (_, idx) => {
			const ranks = ['A', 'K', 'Q', 'J', 'T', '9', '8', '7', '6', '5', '4', '3', '2'];
			const row = Math.floor(idx / 13);
			const col = idx % 13;
			const label =
				row === col
					? `${ranks[row]}${ranks[col]}`
					: row < col
						? `${ranks[row]}${ranks[col]}s`
						: `${ranks[col]}${ranks[row]}o`;
			return {
				row,
				col,
				label,
				combo_count: row === col ? 6 : row < col ? 4 : 12,
				reach: idx < 60 ? 1.0 : 0.0,
				action_freqs: idx % 2 === 0 ? [0.25, 0.75] : [0.7, 0.3],
				ev_chips: idx === 0 ? 320 : 180,
				ev_bb: idx === 0 ? 3.2 : 1.8,
				equity: idx === 0 ? 0.84 : 0.56
			};
		});

		await page.route('**/api/practice/coach', async (route) => {
			const original = await route.fetch();
			const data = (await original.json()) as Record<string, unknown>;
			// Ensure deterministic solver payload for UI verification even when native addon is absent in dev test server
			if (!data.solver) {
				data.solver = {
					engine: 'rivermind-solver',
					street: 'flop',
					board: ['Jh', '7d', '2c'],
					line: 'check',
					line_matched: true,
					acting_position: 'IP',
					pot: 500,
					effective_stack: 9500,
					big_blind: 100,
					oop_range: '22+,A2s+',
					ip_range: '22+,A2s+',
					iterations: 80,
					exploitability_pct_of_pot: 0.45,
					reached_target: true,
					timed_out: false,
					elapsed_ms: 19,
					range_equity: 54.2,
					opponent_range_equity: 45.8,
					range_ev_chips: 270,
					range_ev_bb: 2.7,
					range_eqr: 1.05,
					actions: [
						{
							index: 0,
							label: 'check',
							text: 'Check',
							short_code: 'X',
							amount_to: null,
							percent_of_pot: null,
							range_frequency: 0.35,
							hero_frequency: 0.25,
							hero_ev_chips: 210,
							hero_ev_bb: 2.1,
							hero_ev_loss_bb: 1.1,
							hero_ev_loss_pct_of_pot: 22,
							grade: 'mistake'
						},
						{
							index: 1,
							label: 'bet',
							text: 'Bet 75%',
							short_code: 'B75',
							amount_to: 375,
							percent_of_pot: 75,
							range_frequency: 0.65,
							hero_frequency: 0.75,
							hero_ev_chips: 320,
							hero_ev_bb: 3.2,
							hero_ev_loss_bb: 0,
							hero_ev_loss_pct_of_pot: 0,
							grade: 'best'
						}
					],
					hero: {
						cards: 'AsKs',
						hand_class: 'AKs',
						reach: 1.0,
						equity: 0.71,
						eqr: 1.12,
						ev_chips: 320,
						ev_bb: 3.2,
						best_ev_chips: 320,
						best_ev_bb: 3.2,
						best_action_index: 1,
						made_hand: 'Ace High',
						draws: [],
						chosen_action: null
					},
					range_matrix: mockSolverMatrix,
					caveats: [
						'Computed by rivermind-solver (MIT) as a bounded heads-up subgame equilibrium.',
						'Uses only your own hole cards, visible board and public betting history (D-2).'
					]
				};
			}
			await route.fulfill({ response: original, json: data });
		});

		await drillsRegion.locator('button[data-drill="cbet_ip"]').click();
		await expect(seated(page)).toBeVisible({ timeout: 15_000 });
		await ourTurn(page);

		const coachBtn = page.getByRole('button', { name: /^Coach/ });
		await coachBtn.click();
		const dialog = page.getByRole('dialog', { name: 'Strategy coach' });
		await expect(dialog.locator('button[data-drill]')).toHaveCount(10);
		await dialog.getByRole('button', { name: 'Hint' }).click();

		const solverPanel = dialog.getByRole('region', { name: 'Exact postflop solver breakdown' });
		await expect(solverPanel).toBeVisible();
		await expect(solverPanel).toContainText('rivermind-solver');
		await expect(solverPanel).toContainText('+3.20 BB');

		// Open 13x13 range matrix, inspect cell tooltip/readout, verify zero inline styles
		await solverPanel.getByRole('button', { name: /13×13 range matrix/ }).click();
		await expect(solverPanel.locator('.matrix-cell')).toHaveCount(169);
		await solverPanel.locator('.matrix-cell[data-hand-class="AA"]').click();
		await expect(solverPanel.locator('.matrix-readout')).toContainText('AA');
		await expect(solverPanel.locator('.matrix-readout')).toContainText('+3.20 BB');
		const inlineStyledCells = await solverPanel.locator('.matrix-cell[style]').count();
		expect(inlineStyledCells).toBe(0);
		await noOverflow(page);
		await expectAccessible(page, 'CoachCard with 13x13 range matrix');

		// Close Coach and take an action so SM-2 drill progress records an attempt
		await dialog.getByRole('button', { name: 'Close' }).click();
		await panel(page)
			.getByRole('button', { name: /^(Check|Call [\d,]+|Bet [\d,]+|Fold)$/ })
			.first()
			.click();
		await expect(coachBtn).toContainText(/Solid line|Mixed spot|Unusual line/, { timeout: 10_000 });

		// Verify SM-2 drill progress persisted via API
		const progressRes = await page.request.get('/api/drills/progress');
		expect(progressRes.status()).toBe(200);
		const progressJson = (await progressRes.json()) as {
			drills: { id: string; progress: { attempts: number } }[];
		};
		const cbetProg = progressJson.drills.find((d) => d.id === 'cbet_ip');
		expect(cbetProg?.progress.attempts).toBeGreaterThanOrEqual(1);
		await page.unroute('**/api/practice/coach');

		// 3. Verify /stats Automated Leak Finder & 1-click drill launch
		await page.route('**/api/analytics/leaks**', async (route) => {
			await route.fulfill({
				status: 200,
				contentType: 'application/json',
				body: JSON.stringify({
					hands_analyzed: 45,
					min_sample_hands: 20,
					sufficient_sample: true,
					leaks: [
						{
							id: 'fold_to_3bet_high',
							metric: 'fold_to_three_bet',
							title: 'Over-folding against 3-bets',
							severity: 'high',
							observed: 74.0,
							baseline_min: 42,
							baseline_max: 58,
							unit: '%',
							explanation: 'You fold to 74% of 3-bets (baseline 42–58%).',
							recommended_drills: ['facing_3bet']
						}
					]
				})
			});
		});
		await page.route('**/api/analytics?*', (route) => route.continue());
		await page.route('**/api/analytics', async (route) => {
			const original = await route.fetch();
			const json = (await original.json()) as { stats: { hands: number } };
			if (json.stats.hands === 0) json.stats.hands = 45;
			await route.fulfill({ response: original, json });
		});

		await page.goto('/stats');
		const leakSection = page.getByRole('region', { name: 'Leak finder' });
		await expect(leakSection).toBeVisible();
		await expect(leakSection).toContainText('Over-folding against 3-bets');
		await expect(leakSection).toContainText('74.0%');
		await noOverflow(page);
		await expectAccessible(page, '/stats with Leak Finder');

		// 1-click drill launch from Leak Finder lands directly in the facing_3bet drill
		await page.unroute('**/api/analytics/leaks**');
		await page.unroute('**/api/analytics');
		await leakSection.locator('a.leak-drill-launch[data-drill="facing_3bet"]').click();
		await expect(seated(page)).toBeVisible({ timeout: 15_000 });
		await expect(page.getByText('Practice', { exact: true })).toBeVisible();

		// 4. Verify /hands Ephemeral External Hand Import (Q-18)
		await page.route('**/api/practice/import-hand', async (route) => {
			await route.fulfill({
				status: 200,
				contentType: 'application/json',
				body: JSON.stringify({
					ephemeral: true,
					notice:
						'Imported hand is parsed in memory for private Replay & Coach study only — never saved to hand history, stats, or bot training data (Q-18).',
					parsed: {
						format: 'pokerstars',
						hand_id: 'PS999',
						table_name: 'Sample Stars Table',
						is_tournament: false,
						unit_kind: 'chips',
						currency: null,
						small_blind: 50,
						big_blind: 100,
						ante: 0,
						player_count: 2,
						hero_name: 'Hero',
						hero_cards: 'As Ks',
						pot_type: 'single_raised',
						board: ['Jh', '7d', '2c'],
						seats: [
							{
								seat_number: 1,
								name: 'Hero',
								position: 'BB',
								starting_stack: 10000,
								hole_cards: 'As Ks',
								is_hero: true
							},
							{
								seat_number: 2,
								name: 'Villain',
								position: 'BTN/SB',
								starting_stack: 10000,
								hole_cards: null,
								is_hero: false
							}
						],
						actions: [
							{ street: 'preflop', player: 'Villain', kind: 'raise', amount: 250, all_in: false },
							{ street: 'preflop', player: 'Hero', kind: 'call', amount: 150, all_in: false }
						],
						spots: [
							{
								street: 'flop',
								board: 'Jh 7d 2c',
								board_cards: ['Jh', '7d', '2c'],
								active_players: 2,
								solvable_heads_up: true,
								unsolvable_reason: null,
								oop_position: 'BB',
								ip_position: 'BTN/SB',
								oop_player: 'Hero',
								ip_player: 'Villain',
								starting_pot_raw: 500,
								effective_stack_raw: 9750,
								starting_pot_bb: 5,
								effective_stack_bb: 97.5,
								pot_type: 'single_raised',
								preflop_aggressor: 'ip',
								suggested_ranges: { oop_range: '22+,A2s+', ip_range: '22+,A2s+' },
								street_summary: 'Flop Jh 7d 2c'
							}
						],
						warnings: []
					},
					spots: [
						{
							street: 'flop',
							board: 'Jh 7d 2c',
							board_cards: ['Jh', '7d', '2c'],
							active_players: 2,
							solvable_heads_up: true,
							unsolvable_reason: null,
							oop_position: 'BB',
							ip_position: 'BTN/SB',
							oop_player: 'Hero',
							ip_player: 'Villain',
							starting_pot_raw: 500,
							effective_stack_raw: 9750,
							starting_pot_bb: 5,
							effective_stack_bb: 97.5,
							pot_type: 'single_raised',
							preflop_aggressor: 'ip',
							suggested_ranges: { oop_range: '22+,A2s+', ip_range: '22+,A2s+' },
							street_summary: 'Flop Jh 7d 2c'
						}
					],
					solved_spot_index: 0,
					solved_spot: {
						engine: 'rivermind-solver',
						street: 'flop',
						board: ['Jh', '7d', '2c'],
						line: '',
						line_matched: true,
						acting_position: 'OOP',
						pot: 500,
						effective_stack: 9750,
						big_blind: 100,
						oop_range: '22+,A2s+',
						ip_range: '22+,A2s+',
						iterations: 80,
						exploitability_pct_of_pot: 0.4,
						reached_target: true,
						timed_out: false,
						elapsed_ms: 14,
						range_equity: 48.5,
						opponent_range_equity: 51.5,
						range_ev_chips: 240,
						range_ev_bb: 2.4,
						range_eqr: 0.99,
						actions: [
							{
								index: 0,
								label: 'check',
								text: 'Check',
								short_code: 'X',
								amount_to: null,
								percent_of_pot: null,
								range_frequency: 0.85,
								hero_frequency: 0.9,
								hero_ev_chips: 260,
								hero_ev_bb: 2.6,
								hero_ev_loss_bb: 0,
								hero_ev_loss_pct_of_pot: 0,
								grade: 'best'
							}
						],
						hero: {
							cards: 'AsKs',
							hand_class: 'AKs',
							reach: 1.0,
							equity: 0.62,
							eqr: 1.04,
							ev_chips: 260,
							ev_bb: 2.6,
							best_ev_chips: 260,
							best_ev_bb: 2.6,
							best_action_index: 0,
							made_hand: 'Ace High',
							draws: [],
							chosen_action: null
						},
						range_matrix: mockSolverMatrix,
						caveats: ['Bounded HU subgame equilibrium (D-7).']
					},
					caveats: ['Bounded HU subgame equilibrium (D-7).']
				})
			});
		});

		await page.goto('/hands');
		await page.getByRole('button', { name: 'Import external hand' }).click();
		const importSection = page.getByRole('region', {
			name: 'Import external hand (ephemeral study)'
		});
		await expect(importSection).toContainText('never saved to your hand history, stats');
		await importSection.locator('textarea[name="external_hand"]').fill('PokerStars Hand #999');
		await importSection.getByRole('button', { name: 'Parse & study' }).click();
		await expect(importSection.locator('.imported-study')).toBeVisible();
		await expect(importSection.locator('.replay')).toBeVisible();
		await expect(importSection.locator('.solver-breakdown')).toContainText('rivermind-solver');
		await expect(importSection.locator('.matrix-cell')).toHaveCount(169);
		await noOverflow(page);
		await expectAccessible(page, '/hands ephemeral external hand import');
		await page.unroute('**/api/practice/import-hand');

		expect(cspViolations).toEqual([]);
	}
);

// Dedicated auth-enabled test for P14.3 Home-Game Clubs hub & club push toggle
const clubTest = withCsp.extend<
	object,
	{ site: { server: TableServer; provider: FakeProvider; http: Server } }
>({
	site: [
		// eslint-disable-next-line no-empty-pattern
		async ({}, use, workerInfo) => {
			const provider = new FakeProvider();
			const { server: http } = await provider.serve();
			const port = 8890 + workerInfo.parallelIndex;
			const server = new TableServer(port, { env: provider.env(`http://127.0.0.1:${port}`) });
			await server.start();
			await use({ server, provider, http });
			await server.dispose();
			await new Promise((done) => http.close(done));
		},
		{ scope: 'worker', timeout: 90_000 }
	],
	baseURL: async ({ site }, use) => use(site.server.url)
});

async function signInWithUsername(
	page: Page,
	provider: FakeProvider,
	sub: string,
	username: string
) {
	provider.tamper = { sub };
	await page.goto('/profile');
	await page.getByRole('link', { name: 'Sign in with Google' }).click();
	await expect(page).toHaveURL(/\/profile$/);
	const field = page.getByRole('textbox', { name: 'Username' });
	await field.fill(username);
	await page.getByRole('button', { name: 'Choose username' }).click();
	await expect(page.locator('.who .name')).toHaveText(username);
}

clubTest(
	'P14.3 /clubs hub: guest gate, create/join, club cash & SNG, roles, standings & club push pref',
	async ({ page, browser, baseURL, site, cspViolations }) => {
		clubTest.setTimeout(90_000);

		// 1. Guest sees sign-in gate & D-1 / Q-4 notice on /clubs
		await page.goto('/clubs');
		await expect(page.getByRole('heading', { name: 'Home-Game Clubs' })).toBeVisible();
		await expect(page.getByText('Play money only · No club chat')).toBeVisible();
		await expect(page.locator('.unable')).toContainText('Sign in to create or join clubs');
		await noOverflow(page);
		await expectAccessible(page, '/clubs guest view');

		// 2. Host signs in, creates a club, and opens a club cash table
		const suffix = String(Date.now()).slice(-4);
		const hostName = `ClubHost${suffix}`;
		const guestName = `ClubMate${suffix}`;
		await signInWithUsername(page, site.provider, `sub-host-${suffix}`, hostName);

		await page.goto('/clubs');
		await page.locator('input[name="club_name"]').fill('Friday Night Felt');
		await page.locator('input[name="club_tag"]').fill('FNF');
		await page.getByRole('button', { name: 'Create club' }).click();

		const detail = page.locator('.club-detail');
		await expect(detail).toBeVisible();
		await expect(detail).toContainText('Friday Night Felt');
		const inviteCode = (await detail.locator('.club-invite-code').textContent())?.trim() ?? '';
		expect(inviteCode.length).toBeGreaterThanOrEqual(8);

		// Open a club cash table directly from the hub
		await detail.getByRole('button', { name: 'Open club cash table' }).click();
		await detail.getByRole('button', { name: 'Launch club table' }).click();
		await expect(seated(page)).toBeVisible({ timeout: 15_000 });

		// 3. Second signed-in player joins via invite code, sees the live club table & standings
		const otherCtx = await browser.newContext({ baseURL });
		const otherPage = await otherCtx.newPage();
		await signInWithUsername(otherPage, site.provider, `sub-mate-${suffix}`, guestName);

		await otherPage.goto('/clubs');
		await otherPage.locator('input[name="club_invite_code"]').fill(inviteCode.toLowerCase());
		await otherPage.getByRole('button', { name: 'Join club' }).click();

		const otherDetail = otherPage.locator('.club-detail');
		await expect(otherDetail).toContainText('Friday Night Felt');
		await expect(otherDetail.locator('.club-table')).toHaveCount(1);
		await expect(otherDetail.locator('.club-table').first()).toContainText('[FNF]');
		await expect(otherDetail.locator('.club-member')).toHaveCount(2);
		await expect(otherDetail.locator('.club-leaderboard')).toContainText(hostName);
		await otherDetail.getByRole('button', { name: 'All time' }).click();
		await expect(otherDetail.getByRole('button', { name: 'All time' })).toHaveAttribute(
			'aria-pressed',
			'true'
		);
		await noOverflow(otherPage);
		await expectAccessible(otherPage, '/clubs member hub view');

		// 4. Host returns to /clubs, promotes ClubMate to Admin, then demotes back to Member, and opens a club SNG
		await page.goto('/clubs');
		const hostDetail = page.locator('.club-detail');
		await expect(hostDetail.locator('.club-member')).toHaveCount(2);
		const mateRow = hostDetail.locator('.club-member', { hasText: guestName });
		await mateRow.getByRole('button', { name: 'Make admin' }).click();
		await expect(mateRow).toHaveAttribute('data-member-role', 'admin');
		await mateRow.getByRole('button', { name: 'Remove admin' }).click();
		await expect(mateRow).toHaveAttribute('data-member-role', 'member');

		// Launch a free club SNG from the hub
		await hostDetail.getByRole('button', { name: 'Open club tournament' }).click();
		await hostDetail.getByRole('button', { name: 'Launch club tournament' }).click();
		await expect(seated(page)).toBeVisible({ timeout: 15_000 });
		await page.goto('/clubs');
		await expect(page.locator('.club-tournament')).toHaveCount(1);
		await expect(page.locator('.club-tournament').first()).toContainText('[FNF]');

		// 5. Verify opt-in Club push notification preference toggle on /settings
		await page.route('**/api/push', async (route) => {
			await route.fulfill({
				status: 200,
				contentType: 'application/json',
				body: JSON.stringify({
					web_key: 'fake-vapid-key',
					apns: false,
					subscriptions: 1,
					preferences: { turn: true, friends: true, invites: true, club: false }
				})
			});
		});
		let savedClubPref: boolean | null = null;
		await page.route('**/api/push/preferences', async (route) => {
			const payload = route.request().postDataJSON() as { club?: boolean };
			savedClubPref = Boolean(payload.club);
			await route.fulfill({
				status: 200,
				contentType: 'application/json',
				body: JSON.stringify({
					web_key: 'fake-vapid-key',
					apns: false,
					subscriptions: 1,
					preferences: { turn: true, friends: true, invites: true, club: savedClubPref }
				})
			});
		});
		await page.goto('/settings');
		const clubCheckbox = page.getByLabel('A member opens a game in one of my clubs');
		await expect(clubCheckbox).toBeVisible();
		await expect(clubCheckbox).not.toBeChecked();
		await clubCheckbox.check();
		await expect.poll(() => savedClubPref).toBe(true);
		await noOverflow(page);
		await page.unroute('**/api/push');
		await page.unroute('**/api/push/preferences');

		await otherCtx.close();
		expect(cspViolations).toEqual([]);
	}
);
