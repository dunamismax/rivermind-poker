// The origins a page may open voice signalling from (`VOICE_ORIGINS`), as the
// handshake's `Origin` header writes them. A web origin is its scheme, host and
// port (`https://rivermindpoker.com`). The iPhone app's voice page (P5D.10) is
// served from the app's own files under a scheme of its own, and WebKit sends
// `rivermind-voice://app` for it; a URL parser makes every such origin the
// opaque "null", which would admit any sandboxed page, so those are kept as
// written. "null" itself is never an origin here.

const WEB = new Set(['http:', 'https:']);

export function originOf(text: string): string {
	const url = new URL(text);
	if (url.pathname.replace(/^\/$/, '') !== '' || url.search || url.hash || url.username) {
		throw new Error(`${text} is not an origin: it has more than a scheme and a host`);
	}
	if (WEB.has(url.protocol)) return url.origin;
	if (!/^[a-z][a-z0-9+.-]*:$/.test(url.protocol) || !url.hostname || url.port) {
		throw new Error(`${text} is not an origin a page can send`);
	}
	return `${url.protocol}//${url.hostname}`;
}

export function originsOf(texts: string[]): Set<string> {
	const origins = new Set(texts.map(originOf));
	origins.delete('null');
	return origins;
}
