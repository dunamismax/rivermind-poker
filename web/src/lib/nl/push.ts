// Push notifications in this browser (P11.5): turning them on registers the push-only
// service worker and subscribes with the server's VAPID key; turning them off, or
// signing out, unsubscribes this browser and tells the server to forget it.

import { pushSubscribe, pushUnsubscribe } from './api.ts';

export const PUSH_NOTE =
	'Notifications come only to the browsers you turn them on in: when about 10 seconds of your turn are left while you are away from the table, when someone asks to be your friend, when a friend invites you to a table, and optionally for club games, scheduled tournaments (5 min before start & table moves), and waitlist seats. Nothing else, and nothing is ever sold or shown to anyone else.';
export const PUSH_UNSUPPORTED = 'This browser cannot show notifications from a site.';
export const PUSH_DENIED =
	'Notifications are blocked for this site in your browser’s settings; allow them there first.';
export const PUSH_OFF_HERE = 'Notifications are not offered here yet.';

const WORKER = '/service-worker.js';

export function pushSupported(): boolean {
	return (
		typeof navigator !== 'undefined' &&
		'serviceWorker' in navigator &&
		typeof window !== 'undefined' &&
		'PushManager' in window &&
		'Notification' in window
	);
}

/** This browser's subscription, if it has one. */
export async function currentSubscription(): Promise<PushSubscription | null> {
	if (!pushSupported()) return null;
	const registration = await navigator.serviceWorker.getRegistration('/');
	return (await registration?.pushManager.getSubscription()) ?? null;
}

/** Turn notifications on in this browser. Throws with a sentence to show if it cannot. */
export async function turnOn(webKey: string, moduleWorker: boolean): Promise<void> {
	if (!pushSupported()) throw new Error(PUSH_UNSUPPORTED);
	const permission = await Notification.requestPermission();
	if (permission !== 'granted') throw new Error(PUSH_DENIED);
	const registration = await navigator.serviceWorker.register(WORKER, {
		scope: '/',
		type: moduleWorker ? 'module' : 'classic'
	});
	await navigator.serviceWorker.ready;
	const key = Uint8Array.from(atob(webKey.replace(/-/g, '+').replace(/_/g, '/')), (c) =>
		c.charCodeAt(0)
	);
	const subscription =
		(await registration.pushManager.getSubscription()) ??
		(await registration.pushManager.subscribe({
			userVisibleOnly: true,
			applicationServerKey: key
		}));
	const json = subscription.toJSON();
	await pushSubscribe({
		kind: 'web',
		endpoint: subscription.endpoint,
		p256dh: json.keys?.p256dh ?? null,
		auth: json.keys?.auth ?? null
	});
}

/** Turn notifications off in this browser: forgotten here and on the server. */
export async function turnOff(): Promise<void> {
	const subscription = await currentSubscription();
	if (subscription === null) return;
	await pushUnsubscribe(subscription.endpoint).catch(() => null);
	await subscription.unsubscribe().catch(() => false);
}
