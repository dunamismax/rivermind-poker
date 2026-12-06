/// <reference no-default-lib="true"/>
/// <reference lib="esnext" />
/// <reference lib="webworker" />
// Push notifications (P11.5), and nothing else: this worker caches no page and serves no
// request, so the site works as it always has. It is registered only when a player turns
// notifications on (`push.ts`), and shows what the server sealed to this browser: a turn
// about to run out, a friend request, or a friend's invite to a table.

const sw = self as unknown as ServiceWorkerGlobalScope;

interface Notice {
	title: string;
	body: string;
	url: string;
	tag: string;
}

sw.addEventListener('install', () => void sw.skipWaiting());
sw.addEventListener('activate', (event) => event.waitUntil(sw.clients.claim()));

sw.addEventListener('push', (event) => {
	let notice: Notice;
	try {
		notice = event.data?.json() as Notice;
	} catch {
		return;
	}
	if (!notice?.title) return;
	event.waitUntil(
		sw.registration.showNotification(notice.title, {
			body: notice.body,
			tag: notice.tag,
			icon: '/favicon.png',
			data: { url: notice.url }
		})
	);
});

sw.addEventListener('notificationclick', (event) => {
	event.notification.close();
	const path = (event.notification.data as { url?: string } | null)?.url ?? '/';
	const url = new URL(path, sw.location.origin);
	// Only ever a page of this site.
	if (url.origin !== sw.location.origin) return;
	event.waitUntil(
		(async () => {
			const open = await sw.clients.matchAll({ type: 'window', includeUncontrolled: true });
			for (const client of open) {
				if (new URL(client.url).origin === url.origin && 'focus' in client) {
					await client.focus();
					if ('navigate' in client) await client.navigate(url.href).catch(() => null);
					return;
				}
			}
			await sw.clients.openWindow(url.href);
		})()
	);
});
