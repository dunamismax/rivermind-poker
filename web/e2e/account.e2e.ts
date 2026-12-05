import type { Server } from 'node:http';
import type { Page } from '@playwright/test';
import { FakeProvider } from '../src/lib/server/api/oidc.testing.ts';
import { TableServer } from './server.ts';
import { expect, noOverflow, withCsp } from './fixtures.ts';

// Signing in (P11.1): a guest signs in with Google from their profile and keeps their
// player, chooses a username, signs in on a second browser as the same player, signs
// out everywhere, and deletes the account. Google is the tests' own provider on
// loopback (oidc.testing.ts), which approves every sign-in as one person.

const test = withCsp.extend<object, { site: { server: TableServer; provider: Server } }>({
	site: [
		// eslint-disable-next-line no-empty-pattern
		async ({}, use, workerInfo) => {
			const provider = new FakeProvider();
			const { server: http } = await provider.serve();
			const port = 8860 + workerInfo.parallelIndex;
			const server = new TableServer(port, { env: provider.env(`http://127.0.0.1:${port}`) });
			await server.start();
			await use({ server, provider: http });
			await server.dispose();
			await new Promise((done) => http.close(done));
		},
		{ scope: 'worker', timeout: 90_000 }
	],
	baseURL: async ({ site }, use) => use(site.server.url)
});

/**
 * Opens a page and waits for its own `POST /api/session`: without a cookie yet, a
 * request the test made beside it would make a second guest, and whichever cookie
 * landed last would win.
 */
async function visit(page: Page, path: string): Promise<void> {
	const own = page.waitForResponse(
		(response) =>
			new URL(response.url()).pathname === '/api/session' && response.request().method() === 'POST'
	);
	await page.goto(path);
	await own;
}

interface Session {
	player_id: string;
	name: string;
	signed_in: boolean;
	username: string | null;
}

test('a guest signs in with Google, keeps their player and plays as it on another browser', async ({
	page,
	browser,
	baseURL,
	cspViolations
}) => {
	test.setTimeout(60_000);
	await visit(page, '/');
	const guest = (await (await page.request.post('/api/session')).json()) as Session;
	expect(guest.signed_in).toBe(false);

	await page
		.getByRole('navigation', { name: 'More' })
		.getByRole('link', { name: 'Your profile' })
		.click();
	await expect(page.locator('.who .name')).toHaveText(guest.name);
	await page.getByRole('link', { name: 'Sign in with Google' }).click();
	await expect(page.getByRole('status').first()).toContainText('Your guest is now your account');
	await expect(page).toHaveURL(/\/profile$/);
	await expect(page.locator('.who .name')).toHaveText(guest.name);
	await noOverflow(page);
	const account = (await (await page.request.post('/api/session')).json()) as Session;
	expect(account).toMatchObject({ player_id: guest.player_id, signed_in: true });

	// A username, refused when not allowed, then chosen.
	const field = page.getByRole('textbox', { name: 'Username' });
	await field.fill('bot_1');
	await page.getByRole('button', { name: 'Choose username' }).click();
	await expect(page.locator('.username-error')).toContainText('reserved');
	const username = `Ace_${guest.player_id.slice(2, 8).replace(/[^A-Za-z0-9]/g, 'x')}`;
	await field.fill(username);
	await page.getByRole('button', { name: 'Choose username' }).click();
	await expect(page.getByRole('status').last()).toContainText(`You play as ${username}`);
	await expect(page.locator('.who .name')).toHaveText(username);

	// Another browser signs in as the same Google account: the same player.
	const other = await browser.newContext({ baseURL });
	const phone = await other.newPage();
	await visit(phone, '/profile');
	const phoneGuest = (await (await phone.request.post('/api/session')).json()) as Session;
	expect(phoneGuest.player_id).not.toBe(guest.player_id);
	await phone.getByRole('link', { name: 'Sign in with Google' }).click();
	await expect(phone.getByRole('status').first()).toContainText('You are signed in');
	await expect(phone.locator('.who .name')).toHaveText(username);
	const there = (await (await phone.request.post('/api/session')).json()) as Session;
	expect(there.player_id).toBe(guest.player_id);

	// Signing out everywhere ends the first browser's session too.
	await phone.getByRole('button', { name: 'Sign out everywhere' }).click();
	await expect(phone.getByRole('status').first()).toContainText('signed out on every device');
	await expect(phone.getByRole('link', { name: 'Sign in with Google' })).toBeVisible();
	expect((await page.request.get('/api/wallet')).status()).toBe(401);
	await other.close();

	// Signing in again, then deleting the account.
	await page.goto('/profile');
	await page.getByRole('link', { name: 'Sign in with Google' }).click();
	await expect(page.locator('.who .name')).toHaveText(username);
	await page.getByRole('button', { name: 'Delete my account' }).click();
	await page.getByRole('button', { name: 'Delete it for good' }).click();
	await expect(page.getByRole('status')).toContainText('Your account has been deleted.');
	expect((await page.request.get('/api/wallet')).status()).toBe(401);
	expect(cspViolations).toEqual([]);
});
