import { expect, test } from './fixtures.ts';

// Push notifications (P11.5) on the settings page: the note says what they are, and a
// server with no VAPID keys (as the test server) offers none. No service worker is
// registered until a player turns them on.

test('the settings page explains notifications and offers none without keys', async ({
	page,
	cspViolations
}) => {
	await page.goto('/settings');
	const section = page.getByRole('region', { name: 'Notifications' });
	await expect(section).toContainText(
		'Notifications come only to the browsers you turn them on in'
	);
	await expect(section).toContainText(
		/Notifications are not offered here yet\.|cannot show notifications/
	);
	expect(
		await page.evaluate(
			async () => (await navigator.serviceWorker?.getRegistrations())?.length ?? 0
		)
	).toBe(0);
	// The worker is served, from the site, for when a player does turn them on.
	const worker = await page.request.get('/service-worker.js');
	expect(worker.status()).toBe(200);
	expect(await worker.text()).toContain('showNotification');
	expect(cspViolations).toEqual([]);
});
