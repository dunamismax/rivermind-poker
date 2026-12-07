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

test('the settings page exposes opt-in tournament and waitlist push toggles when subscribed (P16.2)', async ({
	page,
	cspViolations
}) => {
	const savedPayloads: Array<Record<string, unknown>> = [];
	await page.route('**/api/push', async (route) => {
		const latest = savedPayloads.at(-1);
		await route.fulfill({
			status: 200,
			contentType: 'application/json',
			body: JSON.stringify({
				web_key: 'BTestKeyForSettingsToggleCheck',
				apns: false,
				subscriptions: 1,
				preferences: {
					turn: true,
					friends: true,
					invites: true,
					club: false,
					tournament: Boolean(latest?.tournament),
					waitlist: Boolean(latest?.waitlist)
				}
			})
		});
	});
	await page.route('**/api/push/preferences', async (route) => {
		const payload = route.request().postDataJSON() as Record<string, unknown>;
		savedPayloads.push(payload);
		await route.fulfill({
			status: 200,
			contentType: 'application/json',
			body: JSON.stringify({
				web_key: 'BTestKeyForSettingsToggleCheck',
				apns: false,
				subscriptions: 1,
				preferences: payload
			})
		});
	});

	await page.goto('/settings');
	const section = page.getByRole('region', { name: 'Notifications' });
	const tournamentBox = section.getByRole('checkbox', {
		name: /scheduled tournament starts in 5 minutes or moves my table/i
	});
	const waitlistBox = section.getByRole('checkbox', {
		name: /waitlisted seat opens for me/i
	});
	await expect(tournamentBox).toBeVisible();
	await expect(waitlistBox).toBeVisible();
	await expect(tournamentBox).not.toBeChecked();
	await expect(waitlistBox).not.toBeChecked();

	await tournamentBox.check();
	await expect(tournamentBox).toBeChecked();
	expect(savedPayloads.at(-1)?.tournament).toBe(true);

	await waitlistBox.check();
	await expect(waitlistBox).toBeChecked();
	expect(savedPayloads.at(-1)?.waitlist).toBe(true);
	expect(cspViolations).toEqual([]);
});
