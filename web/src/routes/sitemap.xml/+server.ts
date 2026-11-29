// The sitemap (P6.7): every public page by its canonical address, from pages.ts. A
// guest's own pages and invites are never in it.
import { sitemap } from '#lib/nl/pages.ts';

export function GET(): Response {
	return new Response(sitemap(), {
		headers: { 'content-type': 'application/xml; charset=utf-8', 'cache-control': 'max-age=3600' }
	});
}
