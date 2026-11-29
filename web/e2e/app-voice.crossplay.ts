import { readFileSync, existsSync, writeFileSync } from 'node:fs';
import { expect, test } from '@playwright/test';
import { nameOf, sitDown, tableIdOf } from './fixtures.ts';
import { card, closePanel, diagnostics, person } from './voice.ts';

// Table voice between the app and a browser (P5D.10), by hand: a person in Firefox, whose
// fake microphone sends a tone here, sits at a table with no bots and joins voice, and
// writes the table to CROSSPLAY_TABLE_FILE. The app then joins that table in the
// Simulator and joins voice. Every two seconds the page's diagnostics go to
// CROSSPLAY_RESULTS, until CROSSPLAY_DONE_FILE exists.

test('a browser waits in voice for the app', async ({ baseURL }, testInfo) => {
	const tableFile = process.env.CROSSPLAY_TABLE_FILE;
	const resultsFile = process.env.CROSSPLAY_RESULTS;
	const doneFile = process.env.CROSSPLAY_DONE_FILE;
	test.skip(!tableFile || !resultsFile || !doneFile, 'run by hand, with the three files named');
	const alice = await person('firefox', testInfo, baseURL!, { mic: true });
	try {
		await sitDown(alice.page, 3, { bots: /No bots/ });
		const tableId = await tableIdOf(alice.page);
		writeFileSync(tableFile!, JSON.stringify({ tableId, names: [await nameOf(alice.page)] }));
		await expect(card(alice.page)).toBeVisible({ timeout: 300_000 });
		await card(alice.page).getByRole('button', { name: 'Join voice' }).click();
		await closePanel(alice.page).catch(() => {});
		const started = Date.now();
		while (!existsSync(doneFile!) && Date.now() - started < 540_000) {
			const seen = await diagnostics(alice.page).catch((error) => ({ error: String(error) }));
			writeFileSync(resultsFile!, JSON.stringify({ at: Date.now(), seen, csp: alice.violations }));
			await alice.page.waitForTimeout(2000);
		}
		expect(readFileSync(resultsFile!, 'utf8')).toContain('"phase"');
	} finally {
		await alice.close();
	}
});
