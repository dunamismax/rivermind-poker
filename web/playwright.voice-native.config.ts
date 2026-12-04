import { defineConfig, devices } from '@playwright/test';
import { launch } from './voice/check/browsers.ts';
import { ORIGIN } from './voice/check/vite.config.ts';

// The browsers' side of the app's native voice check (P8.2), run by
// `ios/voice/test.sh room` beside the app's NativeRoomTests in the Simulator:
// voice/check/native-room.native.ts puts a person in Chromium and one in Firefox
// in a table's voice room and checks what they see of the app. It starts its own
// voice service, which takes the app's origin; this config serves the check page.
const config = 'voice/check/vite.config.ts';

export default defineConfig({
	testDir: 'voice/check',
	testMatch: '**/*.native.ts',
	outputDir: 'test-results-voice-native',
	workers: 1,
	timeout: 600_000,
	reporter: 'list',
	use: { baseURL: ORIGIN, trace: 'off' },
	webServer: [
		{
			command: `pnpm exec vite build --config ${config} && pnpm exec vite preview --config ${config}`,
			url: ORIGIN,
			reuseExistingServer: false,
			timeout: 120_000
		}
	],
	projects: [
		{
			name: 'chromium',
			// No permissions here: Playwright would give them to the Firefox person's
			// context too, which refuses `microphone` (people.ts gives Chromium its own).
			use: { ...devices['Desktop Chrome'], launchOptions: launch.chromium }
		}
	]
});
