import { defineConfig } from 'vite';

// Bundles the custom server (server/index.ts), the migrator
// (scripts/db-migrate.ts), the moderator's commands (scripts/moderation.ts) and
// the shuffle's audit (scripts/fairness.ts, P7.9) with their dependencies into
// build/start.js, build/migrate.js, build/moderation.js and build/fairness.js,
// beside the adapter-node output, so a release needs no node_modules:
// `node build/start.js` serves, `node build/migrate.js` applies the release's
// drizzle/ (deploy/update.sh), `node build/moderation.js` lists reports and
// signals, and `node build/fairness.js audit` tests the stored deals.
export default defineConfig({
	build: {
		ssr: true,
		outDir: 'build',
		emptyOutDir: false,
		target: 'node26',
		minify: false,
		rollupOptions: {
			input: {
				start: 'server/index.ts',
				migrate: 'scripts/db-migrate.ts',
				moderation: 'scripts/moderation.ts',
				fairness: 'scripts/fairness.ts'
			},
			// ws loads these native speed-ups only if they are installed.
			external: ['bufferutil', 'utf-8-validate'],
			output: {
				entryFileNames: '[name].js',
				chunkFileNames: 'server-chunks/[name]-[hash].js',
				format: 'esm'
			}
		}
	},
	ssr: { noExternal: true, target: 'node' }
});
