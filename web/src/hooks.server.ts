import type { Handle } from '@sveltejs/kit/hooks';
import { withSocketOrigin } from '#lib/server/csp.ts';
import { BODY, HEAD, serverBody, serverHead, unlisted } from '#lib/server/head.ts';

// Pages carry the policy from vite.config.ts (with the hash of SvelteKit's
// start-up script). Older Safari releases do not count ws:// or wss:// as
// 'self', so the page's own socket origin is named as well, as serve-nl does.
// The server writes the head of each page that renders in the browser alone, and
// keeps a guest's own pages and invites out of search (P6.7, `head.ts`). It also writes
// the lobby a few lines for a reader with no script, whose page was empty without them.
export const handle: Handle = async ({ event, resolve }) => {
	const head = serverHead(event.url);
	const body = serverBody(event.url);
	const response = await resolve(event, {
		transformPageChunk: ({ html }) => html.replace(HEAD, head).replace(BODY, body)
	});
	const policy = response.headers.get('content-security-policy');
	if (policy) {
		response.headers.set('content-security-policy', withSocketOrigin(policy, event.url));
	}
	if (unlisted(event.url)) response.headers.set('x-robots-tag', 'noindex');
	return response;
};
