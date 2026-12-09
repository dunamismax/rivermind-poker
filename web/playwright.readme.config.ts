import { defineConfig, devices } from '@playwright/test';

// The README's screenshots of the site (`pnpm readme:shots`): scenes of the production
// build on the seeded test site, in Chromium at 1.5 device pixels, written into
// docs/screenshots. See e2e/visual/readme.shots.ts.
export default defineConfig({
	testDir: 'e2e/visual',
	testMatch: '**/readme.shots.ts',
	outputDir: 'test-results-readme',
	globalSetup: './e2e/global-setup.ts',
	forbidOnly: !!process.env.CI,
	timeout: 600_000,
	reporter: 'list',
	use: { trace: 'off' },
	projects: [{ name: 'chromium', use: { ...devices['Desktop Chrome'] } }]
});
