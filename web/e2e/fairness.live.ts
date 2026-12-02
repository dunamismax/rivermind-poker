import { writeFileSync } from 'node:fs';
import type { HandDetail, HandListResponse } from '../src/lib/protocol-v2.ts';
import { expect, handNumber, playUntilHand, tableIdOf, withCsp as test } from './fixtures.ts';

// A deal anyone can verify, on a deployed site (P7.9): a new guest plays a practice hand,
// opens it in their hands and checks its deal in the browser, which saw the same
// commitment at the table. The proof is written to the test's output as proof.json, for
// the jq and shasum command on /fairness (docs/fairness.md).

test.afterEach(({ cspViolations }) => {
	expect(cspViolations).toEqual([]);
});

test("a guest checks a practice hand's deal", async ({ page }, testInfo) => {
	await page.goto('/');
	await page.getByRole('button', { name: 'Practice vs bots' }).click();
	await expect.poll(() => handNumber(page), { timeout: 30_000 }).toBeGreaterThanOrEqual(1);
	const tableId = await tableIdOf(page);
	// Hand 1 was dealt with this page at the table, so the page saw its commitment.
	await playUntilHand(page, 2, 150_000);

	const detail = await page.evaluate(async (table) => {
		const list = (await (await fetch('/api/hands?limit=20')).json()) as HandListResponse;
		const hand = list.hands.find((h) => h.table_id === table && h.hand_no === 1);
		if (!hand) throw new Error('hand 1 is not in the list');
		return (await (await fetch(`/api/hands/${hand.hand_id}`)).json()) as HandDetail;
	}, tableId);
	expect(detail.deal?.commitment).toMatch(/^[0-9a-f]{64}$/);
	const proof = testInfo.outputPath('proof.json');
	writeFileSync(proof, JSON.stringify({ hand_id: detail.hand.hand_id, ...detail.deal }, null, 2));
	console.log(`proof: ${proof}`);

	await page.goto(`/hands?hand=${detail.hand.hand_id}`);
	const open = page.getByRole('region', { name: /^Hand 1 at / });
	const deal = open.getByRole('region', { name: "The deal's check" });
	await expect(deal.locator('.commitment')).toHaveText(detail.deal!.commitment);
	await deal.getByRole('button', { name: 'Check the deal' }).click();
	const checked = deal.getByRole('status');
	await expect(checked).toContainText('The 52 sealed places make this commitment.');
	await expect(checked).toContainText(/All \d+ cards you saw match their sealed places\./);
	await expect(checked).toContainText(
		'This browser saw the same commitment when the hand was dealt.'
	);
});
