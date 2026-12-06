import { defineConfig, type Plugin } from 'vitest/config';
import adapter from '@sveltejs/adapter-node';
import { sveltekit } from '@sveltejs/kit/vite';
import tailwindcss from '@tailwindcss/vite';
import { thirdPartyNotices } from './scripts/third-party.js';

// In development the Node server (`RIVERMIND_API=1 PORT=8000 node server/index.ts`
// after a build) on another port owns /api and /ws. In development and preview,
// Vite forwards both so the client stays same-origin.
const backend = process.env.RIVERMIND_BACKEND ?? 'http://127.0.0.1:8000';
const proxy = {
	'/api': { target: backend, changeOrigin: true },
	'/ws': { target: backend, ws: true, changeOrigin: true },
	// Table voice (P4C.6): the voice service, which checks the page's own origin.
	'/voice': { target: process.env.RIVERMIND_VOICE_BACKEND ?? 'http://127.0.0.1:4323', ws: true }
};

// SvelteKit's route announcer hides itself with an inline style attribute,
// which the site's CSP (`style-src 'self'`) blocks. Drop the attribute; the
// `#svelte-announcer` rule in app.css hides it instead. Fails loudly if a
// SvelteKit upgrade changes the markup, so the CSP is never silently broken.
function announcerWithoutInlineStyle(): Plugin {
	return {
		name: 'rivermind:announcer-without-inline-style',
		enforce: 'pre',
		transform(code, id) {
			if (!id.split('?')[0].endsWith('@sveltejs/kit/src/runtime/components/root.svelte')) return;
			const pattern = /(id="svelte-announcer"[^>]*?)\s+style="[^"]*"/;
			if (!pattern.test(code)) {
				throw new Error('SvelteKit root.svelte changed: re-check the announcer for inline styles.');
			}
			return code.replace(pattern, '$1');
		}
	};
}

export default defineConfig({
	plugins: [
		tailwindcss(),
		announcerWithoutInlineStyle(),
		// The notices of every package the pages bundle, at /third-party-notices.txt (P7.7).
		thirdPartyNotices(),
		sveltekit({
			compilerOptions: {
				// Force runes mode for the project, except for libraries. Can be removed in svelte 6.
				runes: ({ filename }) =>
					filename.split(/[/\\]/).includes('node_modules') ? undefined : true
			},
			// The Node build: server/index.ts mounts its handler.js beside the /ws socket.
			adapter: adapter(),
			// The push-only service worker (P11.5) is registered when a player turns
			// notifications on, never on its own.
			serviceWorker: { register: false },
			// The same policy Caddy and serve-nl send. SvelteKit adds the hash of the
			// inline script that starts the app, and src/hooks.server.ts adds the
			// page's own WebSocket origin to connect-src.
			csp: {
				mode: 'hash',
				directives: {
					'default-src': ['self'],
					'img-src': ['self', 'data:'],
					'style-src': ['self'],
					// WebAssembly for table voice's noise suppression (Q-11, P4C.6), and nothing else.
					'script-src': ['self', 'wasm-unsafe-eval'],
					'connect-src': ['self'],
					'object-src': ['none'],
					'frame-ancestors': ['none'],
					'base-uri': ['self'],
					'form-action': ['self']
				}
			}
		})
	],
	build: {
		// The CSP allows data: images but not data: scripts, so voice's noise
		// suppression worklet and its WebAssembly are always their own hashed
		// files; so is every SVG of the art, which then caches as immutable.
		assetsInlineLimit: (file) => (/\.(js|wasm|svg)$/.test(file) ? false : undefined)
	},
	server: { proxy },
	preview: { proxy },
	test: {
		expect: { requireAssertions: true },
		projects: [
			{
				extends: './vite.config.ts',
				test: {
					name: 'unit',
					environment: 'node',
					include: ['src/**/*.{test,spec}.{js,ts}', 'server/**/*.{test,spec}.ts'],
					exclude: ['src/**/*.db.spec.ts']
				}
			},
			{
				// Tests against RIVERMIND_TEST_DATABASE_URL (src/lib/server/db/testing.ts).
				// Each file resets its database, so each worker has a database of its own,
				// cloned from one migrated template per run (P6A.15). A few workers: a
				// file's pools hold up to 16 connections, and PostgreSQL allows 100.
				extends: './vite.config.ts',
				test: {
					name: 'db',
					environment: 'node',
					include: ['src/**/*.db.spec.ts'],
					globalSetup: ['src/lib/server/db/vitest-global.ts'],
					setupFiles: ['src/lib/server/db/vitest-worker.ts'],
					maxWorkers: 4,
					// After the unit files, as the files run one at a time used to be.
					sequence: { groupOrder: 1 },
					// Real saves and restores: a few seconds each on a busy machine.
					testTimeout: 30_000
				}
			}
		]
	}
});
