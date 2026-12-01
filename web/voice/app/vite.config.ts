import path from 'node:path';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { defineConfig } from 'vite';
import { thirdPartyNotices } from '../../scripts/third-party.js';

// The iPhone app's voice page (P5D.10): bridge.svelte.ts and the site's voice
// code, built into the app's own files (`pnpm voice:bundle`). ios/test.sh and
// the release build run it; the output is not committed. The app serves it
// with the site's policy (`VoicePage.swift`).
export const OUT = path.resolve(import.meta.dirname, '../../../ios/RiverMind/Voice.bundle');

export default defineConfig({
	root: import.meta.dirname,
	// The notices of every package the voice page bundles, in Voice.bundle (P7.7).
	plugins: [svelte({ compilerOptions: { runes: true } }), thirdPartyNotices()],
	logLevel: 'warn',
	base: './',
	build: {
		outDir: OUT,
		emptyOutDir: true,
		// A worklet module is a file of its own: the CSP blocks a `data:` one.
		assetsInlineLimit: 0,
		target: 'es2022',
		reportCompressedSize: false
	},
	worker: { format: 'es' }
});
