// The facts that the privacy policy, the terms and the support page state (P5D.15),
// kept in one place so each page says the same and a test can hold them to the code
// they describe (`policies.spec.ts`).

/** When the privacy policy and the terms last changed. */
export const POLICIES_UPDATED = '5 December 2026';

/** How long the session cookie lasts after the last visit, in days (`SESSION_SECONDS`). */
export const SESSION_DAYS = 180;

/** Days between two changes of username (`USERNAME_COOLDOWN_DAYS`, P11.1). */
export const USERNAME_COOLDOWN_DAYS = 30;

/** How long a friend's invite to a table lasts, in minutes (`FRIEND_INVITE_SECONDS`, P11.4). */
export const FRIEND_INVITE_MINUTES = 15;

/** How long the web server's access log keeps a request (`roll_keep_for` in the Caddy site). */
export const ACCESS_LOG_DAYS = 7;

/** How soon the operator reviews an open report (Q-19). */
export const REPORT_REVIEW_DAYS = 7;

/** Where a person reaches the operator (Q-19): the project's public issue trackers. */
export const CONTACT: readonly { name: string; url: string }[] = [
	{ name: 'GitHub', url: 'https://github.com/dunamismax/rivermind-poker/issues' },
	{ name: 'Codeberg', url: 'https://codeberg.org/dunamismax/rivermind-poker/issues' }
];

/** The public source, under GPL-3.0-or-later. */
export const SOURCE = 'https://github.com/dunamismax/rivermind-poker';

/** The pages, as the lobby, the app and the other pages link them. */
export const POLICY_PAGES = [
	{ path: '/privacy', title: 'Privacy' },
	{ path: '/terms', title: 'Terms' },
	{ path: '/support', title: 'Support' }
] as const;
