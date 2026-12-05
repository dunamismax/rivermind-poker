import { execFileSync } from 'node:child_process';
import { existsSync, writeFileSync } from 'node:fs';
import { expect, test, type Page, type TestInfo } from '@playwright/test';
import { AUDIO_LEVEL_URI } from '../src/lib/server/voice/media.ts';
import { LAYOUT, TAG_BYTES, decodeHeader, partsOf } from '../src/lib/voice/sframe.ts';
import { fromBase64 } from '../src/lib/voice/signalling.ts';
import { Relay } from '../voice/check/relay.ts';
import type { TapCapture } from '../voice/check/tap-server.ts';
import { handNumber, nameOf, playUntil, row, seated, sitDown, tableIdOf } from './fixtures.ts';
import {
	card,
	closePanel,
	diagnostics,
	openPanel,
	person,
	type Diagnostics,
	type Engine,
	type Person
} from './voice.ts';

// Table voice between the app and browsers (P5D.10), run by ios/voice-crossplay.sh: people
// in Firefox and WebKit, whose fake microphones send tones here, and one in Chromium, which
// cannot capture on a Mac and listens, sit at a table with no bots and join voice, and
// the table goes to CROSSPLAY_TABLE_FILE. The app then takes the fourth seat and joins
// voice on a tone of its own. Once all four share one voice code and Firefox hears the
// app, WebKit leaves voice, and the three left must share a new code; the script checks
// that the app showed both. The voice service is the test build with a listener at the
// SFU that holds no key (voice/check/tap-server.ts): once the app is done, whatever it
// kept must be ciphertext, with no audio level on any packet and no tone in it.
// Everything found goes to CROSSPLAY_RESULTS.

// Which run of the script this is: `call`, `unreachable`, `controls`, `background`, `network` or `full`.
const MODE = process.env.CROSSPLAY_MODE ?? 'call';

// Between the harmonics of the 50 Hz frame rate (decodeTone).
const TONE_HZ = Number(process.env.CROSSPLAY_TONE ?? 733);

/** The code every page in `pages` shows, once they agree and it holds for three seconds. */
async function sharedCode(people: Page[], unlike: string | null = null): Promise<string> {
	let held = null as { code: string; since: number } | null;
	const deadline = Date.now() + 180_000;
	while (Date.now() < deadline) {
		const seen = await Promise.all(people.map((page) => diagnostics(page)));
		const codes = new Set(seen.map((one) => (one.phase === 'in' ? one.code?.join(' ') : null)));
		const [code] = codes;
		if (codes.size === 1 && code && code !== unlike) {
			if (held?.code !== code) held = { code, since: Date.now() };
			else if (Date.now() - held.since > 3000) return code;
		} else {
			held = null;
		}
		await people[0].waitForTimeout(250);
	}
	throw new Error(`no shared voice code: ${JSON.stringify(held)}`);
}

async function join(one: Person): Promise<void> {
	await expect(card(one.page)).toBeVisible({ timeout: 60_000 });
	await card(one.page).getByRole('button', { name: 'Join voice' }).click();
	await expect
		.poll(async () => (await diagnostics(one.page)).phase, { timeout: 60_000 })
		.toBe('in');
	await closePanel(one.page);
}

// How a run of Opus frames decodes, by Chromium's own decoder as one stream (a frame it
// refuses closes the decoder, so a run with any refused is decoded a frame at a time): how
// many it refused, and how far `hz` stands above the rest of the speech band (dB). `hz` and
// the band's frequencies sit between the harmonics of the 50 Hz frame rate, where a frame
// boundary's click lands. With no frames, it measures a control instead: two seconds of a
// tone at `hz`, encoded by Chromium's own encoder, which must stand out.
function decodeTone(page: Page, frames: string[] | null, hz: number) {
	return page.evaluate(
		async ([given, at]) => {
			const config = { codec: 'opus', sampleRate: 48000, numberOfChannels: 1 };
			let chunks: Uint8Array[];
			if (given) {
				chunks = given.map((text) => Uint8Array.from(atob(text), (c) => c.charCodeAt(0)));
			} else {
				chunks = [];
				const encoder = new AudioEncoder({
					output: (chunk) => {
						const bytes = new Uint8Array(chunk.byteLength);
						chunk.copyTo(bytes);
						chunks.push(bytes);
					},
					error: (error) => {
						throw error;
					}
				});
				encoder.configure({ ...config, bitrate: 64000 });
				for (let i = 0; i < 200; i++) {
					const samples = Float32Array.from(
						{ length: 960 },
						(_, n) => 0.25 * Math.sin((2 * Math.PI * at * (i * 960 + n)) / 48000)
					);
					encoder.encode(
						new AudioData({
							format: 'f32',
							sampleRate: 48000,
							numberOfFrames: 960,
							numberOfChannels: 1,
							timestamp: i * 20_000,
							data: samples
						})
					);
				}
				await encoder.flush();
			}
			const decode = async (run: Uint8Array[]) => {
				const pcm: number[] = [];
				const decoder = new AudioDecoder({
					output: (data) => {
						const out = new Float32Array(data.numberOfFrames);
						data.copyTo(out, { planeIndex: 0, format: 'f32-planar' });
						for (const x of out) pcm.push(x);
						data.close();
					},
					error: () => {}
				});
				decoder.configure(config);
				run.forEach((data, i) =>
					decoder.decode(new EncodedAudioChunk({ type: 'key', timestamp: i * 20_000, data }))
				);
				await decoder.flush();
				return pcm;
			};
			let pcm: number[];
			let failed = 0;
			try {
				pcm = await decode(chunks);
			} catch {
				pcm = [];
				for (const chunk of chunks) {
					try {
						pcm.push(...(await decode([chunk])));
					} catch {
						failed += 1;
					}
				}
			}
			const power = (window: number[], f: number) => {
				const w = (2 * Math.PI * f) / 48000;
				let s1 = 0;
				let s2 = 0;
				for (const x of window) [s1, s2] = [x + 2 * Math.cos(w) * s1 - s2, s1];
				return s1 * s1 + s2 * s2 - 2 * Math.cos(w) * s1 * s2;
			};
			const middle = (values: number[]) => {
				const sorted = [...values].sort((a, b) => a - b);
				const half = sorted.length / 2;
				return Number.isInteger(half)
					? (sorted[half - 1] + sorted[half]) / 2
					: sorted[Math.floor(half)];
			};
			// Each half second's prominence, and their median, so one loud stretch decides
			// nothing; with fewer than four windows there is too little sound to judge.
			const each: number[] = [];
			for (let start = 0; start + 24000 <= pcm.length; start += 24000) {
				const window = pcm.slice(start, start + 24000);
				const band: number[] = [];
				for (let f = 325; f <= 2975; f += 50) {
					if (Math.abs(f - at) > 60) band.push(power(window, f));
				}
				each.push(10 * Math.log10((power(window, at) || 1e-12) / (middle(band) || 1e-12)));
			}
			if (each.length < 4) return { failed, samples: pcm.length, prominence: null };
			return { failed, samples: pcm.length, prominence: middle(each) };
		},
		[frames, hz] as [string[] | null, number]
	);
}

test('people in three browsers and the app talk in one voice group', async ({
	baseURL
}, testInfo) => {
	const tableFile = process.env.CROSSPLAY_TABLE_FILE;
	const resultsFile = process.env.CROSSPLAY_RESULTS;
	const doneFile = process.env.CROSSPLAY_DONE_FILE;
	const tapUrl = process.env.CROSSPLAY_TAP_URL;
	test.skip(!tableFile || !resultsFile || !doneFile, 'run by ios/voice-crossplay.sh');
	test.skip(MODE !== 'call', `the ${MODE} run`);
	const engines: [Engine, boolean][] = [
		['firefox', true],
		['webkit', true],
		['chromium', false]
	];
	const people = await Promise.all(
		engines.map(([engine, mic]) => person(engine, testInfo, baseURL!, { mic }))
	);
	const [fox, kit, chrome] = people;
	const results: Record<string, unknown> = {};
	const save = () => writeFileSync(resultsFile!, JSON.stringify(results, null, 1));
	try {
		await sitDown(fox.page, 4, { bots: /No bots/ });
		const tableId = await tableIdOf(fox.page);
		for (const other of [kit, chrome]) {
			await other.page.goto('/');
			await row(other.page, tableId).getByRole('button', { name: 'Sit down' }).click();
			await expect(seated(other.page)).toBeVisible();
		}
		const seats = await Promise.all(
			people.map(async (one) => Number(await seated(one.page).getAttribute('data-seat')))
		);
		for (const one of people) await join(one);
		results.before = await sharedCode(people.map((one) => one.page));
		const names = await Promise.all(people.map((one) => nameOf(one.page)));
		writeFileSync(tableFile!, JSON.stringify({ tableId, names }));

		// The app sits down and joins: Firefox hears a fourth seat, then speaking.
		const appSeat = async () =>
			(await diagnostics(fox.page)).heard.find(
				(one) => one.seat !== null && !seats.includes(one.seat)
			) ?? null;
		await expect.poll(appSeat, { timeout: 300_000, intervals: [500] }).not.toBeNull();
		results.appSeat = (await appSeat())!.seat;
		results.withApp = await sharedCode(
			people.map((one) => one.page),
			results.before as string
		);
		save();
		await expect
			.poll(async () => (await appSeat())?.speaking ?? false, { timeout: 60_000 })
			.toBe(true);
		results.heardApp = true;
		const heardBy = async (page: Page) =>
			(await diagnostics(page)).heard.some((one) => one.seat === results.appSeat);
		results.chromiumHearsApp = await heardBy(chrome.page);
		results.webkitHearsApp = await heardBy(kit.page);
		save();

		// WebKit leaves voice, and the three left move to a new code.
		await openPanel(kit.page);
		await card(kit.page).getByRole('button', { name: 'Leave voice' }).click();
		await expect.poll(async () => (await diagnostics(kit.page)).phase).toBe('out');
		results.afterLeave = await sharedCode([fox.page, chrome.page], results.withApp as string);
		save();

		// The app leaves voice and the table by itself (Firefox stops hearing it, or its test
		// ends); the two left move on without it.
		const started = Date.now();
		while (!existsSync(doneFile!) && (await appSeat()) && Date.now() - started < 540_000) {
			await fox.page.waitForTimeout(1000);
		}
		results.afterApp = await sharedCode([fox.page, chrome.page], results.afterLeave as string);
		results.csp = people.flatMap((one) => one.violations);
		save();

		// What the keyless listener kept: every packet a sealed frame, none with an audio
		// level, and no tone a listener could hear in any producer's copy.
		if (tapUrl) {
			const captures = (await (await fetch(`${tapUrl}/tap`)).json()) as TapCapture[];
			const tap = captures.map(({ producer, extensions, packets }) => {
				const frames = packets.map(({ payload }) => {
					const bytes = fromBase64(payload)!;
					const header = decodeHeader(bytes);
					const parts = header && partsOf(LAYOUT, header.kid);
					const sealed =
						header !== null && parts !== null && bytes.length >= header.length + TAG_BYTES;
					return { sealed, sender: parts?.sender ?? -1, payload };
				});
				return {
					producer,
					extensions,
					packets: packets.length,
					unsealed: frames.filter((one) => !one.sealed).length,
					senders: [...new Set(frames.map((one) => one.sender))],
					middle: frames.slice(Math.max(0, frames.length / 2 - 1500)).slice(0, 3000)
				};
			});
			// The measure finds a tone at that pitch when there is one to find.
			results.control = await decodeTone(chrome.page, null, TONE_HZ);
			save();
			const control = (results.control as { prominence: number | null }).prominence ?? 0;
			expect(control, 'the control: a tone in the clear').toBeGreaterThan(60);
			const decoded: Awaited<ReturnType<typeof decodeTone>>[] = [];
			for (const one of tap) {
				decoded.push(
					await decodeTone(
						chrome.page,
						one.middle.map((frame) => frame.payload),
						TONE_HZ
					)
				);
			}
			results.tap = tap.map((one, i) => ({
				producer: one.producer,
				extensions: one.extensions,
				packets: one.packets,
				unsealed: one.unsealed,
				senders: one.senders,
				decoded: decoded[i]
			}));
			save();
			expect(tap.length, 'producers the listener saw').toBeGreaterThanOrEqual(3);
			for (const [i, one] of tap.entries()) {
				expect(one.extensions).not.toContain(AUDIO_LEVEL_URI);
				expect(one.packets).toBeGreaterThan(100);
				expect(one.unsealed, `producer ${one.producer}: frames not sealed`).toBe(0);
				// Decoded ciphertext is noise, a few dB either way at any pitch (up to 10.6 seen);
				// the tone itself stands over 100 dB out in the control.
				const tapped = decoded[i].prominence ?? 0;
				expect(tapped, `producer ${one.producer}: a tone`).toBeLessThan(20);
				expect(control - tapped, `producer ${one.producer}: against the control`).toBeGreaterThan(
					40
				);
			}
		}
		const seen: Diagnostics[] = await Promise.all(
			[fox, chrome].map((one) => diagnostics(one.page))
		);
		results.final = seen.map((one) => ({ phase: one.phase, code: one.code }));
		save();
		expect(results.csp).toEqual([]);
	} finally {
		save();
		await Promise.all(people.map((one) => one.close()));
	}
});

// The run where voice cannot connect (`ios/voice-crossplay.sh unreachable`): the voice
// service announces an address nothing answers at, as a network that blocks voice's port
// leaves it. A person in Firefox sits at a table with no bots and stays out of voice, and
// the table goes to CROSSPLAY_TABLE_FILE; the app joins, tries voice, and must say why it
// cannot connect and play on. This side checks that the table kept dealing meanwhile.
test('the app says when voice cannot connect, and the table plays on', async ({
	baseURL
}, testInfo) => {
	const tableFile = process.env.CROSSPLAY_TABLE_FILE;
	const resultsFile = process.env.CROSSPLAY_RESULTS;
	const doneFile = process.env.CROSSPLAY_DONE_FILE;
	test.skip(
		!tableFile || !resultsFile || !doneFile || MODE !== 'unreachable',
		'run by ios/voice-crossplay.sh unreachable'
	);
	const fox = await person('firefox', testInfo, baseURL!, { mic: true });
	const results: Record<string, unknown> = {};
	try {
		await sitDown(fox.page, 3, { bots: /No bots/ });
		const tableId = await tableIdOf(fox.page);
		writeFileSync(tableFile!, JSON.stringify({ tableId, names: [await nameOf(fox.page)] }));
		// The card comes once the app sits down; this person stays out of voice.
		await expect(card(fox.page)).toBeVisible({ timeout: 300_000 });
		await card(fox.page).getByRole('button', { name: 'Not now' }).click();
		results.handBefore = await handNumber(fox.page);
		// Firefox checks or calls on its turns until the app is done, so the table never
		// waits on it.
		await playUntil(fox.page, async () => existsSync(doneFile!), 540_000);
		results.handAfter = await handNumber(fox.page);
		results.csp = fox.violations;
		expect(results.handAfter as number).toBeGreaterThan(results.handBefore as number);
		expect(fox.violations).toEqual([]);
	} finally {
		writeFileSync(resultsFile!, JSON.stringify(results, null, 1));
		await fox.close();
	}
});

// People in Firefox, on its fake microphone, and Chromium, listening, sit at a table with no
// bots and join voice, and the table goes to CROSSPLAY_TABLE_FILE.
async function twoInVoice(testInfo: TestInfo, baseURL: string) {
	const fox = await person('firefox', testInfo, baseURL, { mic: true });
	const chrome = await person('chromium', testInfo, baseURL, { mic: false });
	await sitDown(fox.page, 3, { bots: /No bots/ });
	const tableId = await tableIdOf(fox.page);
	await chrome.page.goto('/');
	await row(chrome.page, tableId).getByRole('button', { name: 'Sit down' }).click();
	await expect(seated(chrome.page)).toBeVisible();
	const seats = await Promise.all(
		[fox, chrome].map(async (one) => Number(await seated(one.page).getAttribute('data-seat')))
	);
	for (const one of [fox, chrome]) await join(one);
	const before = await sharedCode([fox.page, chrome.page]);
	const names = await Promise.all([fox, chrome].map((one) => nameOf(one.page)));
	return { fox, chrome, tableId, seats, before, names };
}

// What Firefox shows of a seat in voice and hears of it, now.
type Sample = { t: number; state: string | null; speaking: boolean; code: string | null };
const sampleOf = (page: Page, seat: number): Promise<Sample> =>
	page.evaluate((seat) => {
		const shown = document.querySelector(`.seat[data-seat="${seat}"] .voice`);
		const seen = (window as unknown as { rivermindVoice: () => Diagnostics }).rivermindVoice();
		return {
			t: Date.now(),
			state: shown?.getAttribute('data-voice') ?? null,
			speaking: seen.heard.some((one) => one.seat === seat && one.speaking),
			code: seen.phase === 'in' ? (seen.code?.join(' ') ?? null) : null
		};
	}, seat);

// `ios/voice-crossplay.sh controls`: once the app is in voice with Firefox and Chromium and
// Firefox hears it, the voice service's media worker is killed (CROSSPLAY_VOICE_PID is the
// service), and everyone must be back in a new group, the app included. From then until the
// app is done, Firefox records what it shows of the app's seat and whether it hears the app,
// every quarter second; the script matches that with the app's VOICE-STEP lines.
test('the app comes back when the media worker dies, and its controls reach a browser', async ({
	baseURL
}, testInfo) => {
	const tableFile = process.env.CROSSPLAY_TABLE_FILE;
	const resultsFile = process.env.CROSSPLAY_RESULTS;
	const doneFile = process.env.CROSSPLAY_DONE_FILE;
	const service = process.env.CROSSPLAY_VOICE_PID;
	test.skip(
		!tableFile || !resultsFile || !doneFile || !service || MODE !== 'controls',
		'run by ios/voice-crossplay.sh controls'
	);
	const results: Record<string, unknown> = {};
	const save = () => writeFileSync(resultsFile!, JSON.stringify(results, null, 1));
	const { fox, chrome, tableId, seats, before, names } = await twoInVoice(testInfo, baseURL!);
	const timeline: Sample[] = [];
	let sampling = true;
	let sampler: Promise<void> = Promise.resolve();
	try {
		results.before = before;
		writeFileSync(tableFile!, JSON.stringify({ tableId, names }));
		const appSeat = async () =>
			(await diagnostics(fox.page)).heard.find(
				(one) => one.seat !== null && !seats.includes(one.seat)
			) ?? null;
		await expect.poll(appSeat, { timeout: 300_000, intervals: [500] }).not.toBeNull();
		const seat = (await appSeat())!.seat!;
		results.appSeat = seat;
		results.withApp = await sharedCode([fox.page, chrome.page], before);
		await expect
			.poll(async () => (await appSeat())?.speaking ?? false, { timeout: 60_000 })
			.toBe(true);
		save();
		sampler = (async () => {
			while (sampling) {
				timeline.push(await sampleOf(fox.page, seat));
				await fox.page.waitForTimeout(250);
			}
		})();
		await fox.page.waitForTimeout(3000);

		// The media worker is the service's one mediasoup-worker child.
		const worker = execFileSync('pgrep', ['-P', service!, '-f', 'mediasoup-worker'])
			.toString()
			.trim();
		expect(worker).toMatch(/^\d+$/);
		results.killedAt = Date.now();
		process.kill(Number(worker), 'SIGKILL');
		results.afterKill = await sharedCode([fox.page, chrome.page], results.withApp as string);
		await expect
			.poll(async () => (await appSeat())?.speaking ?? false, { timeout: 60_000 })
			.toBe(true);
		results.heardAgainAt = Date.now();
		save();

		// The app works its controls, then leaves.
		const started = Date.now();
		while (!existsSync(doneFile!) && Date.now() - started < 540_000) {
			await fox.page.waitForTimeout(1000);
		}
		sampling = false;
		await sampler;
		results.timeline = timeline;
		results.csp = [fox, chrome].flatMap((one) => one.violations);
		save();
		expect(results.csp).toEqual([]);
	} finally {
		sampling = false;
		await sampler.catch(() => {});
		results.timeline = timeline;
		save();
		await Promise.all([fox, chrome].map((one) => one.close()));
	}
});

// `ios/voice-crossplay.sh background` (P8.2): once the app is in voice with Firefox and
// Chromium and Firefox hears it, Firefox records what it shows of the app's seat and whether
// it hears the app, every quarter second, while the app talks in front, goes to the
// background and stays there, comes back, and leaves voice; the script matches that with
// the app's VOICE-STEP lines.
test('the app talks on in the background, and its microphone stops when it leaves', async ({
	baseURL
}, testInfo) => {
	const tableFile = process.env.CROSSPLAY_TABLE_FILE;
	const resultsFile = process.env.CROSSPLAY_RESULTS;
	const doneFile = process.env.CROSSPLAY_DONE_FILE;
	test.skip(
		!tableFile || !resultsFile || !doneFile || MODE !== 'background',
		'run by ios/voice-crossplay.sh background'
	);
	const results: Record<string, unknown> = {};
	const save = () => writeFileSync(resultsFile!, JSON.stringify(results, null, 1));
	const { fox, chrome, tableId, seats, before, names } = await twoInVoice(testInfo, baseURL!);
	const timeline: Sample[] = [];
	let sampling = true;
	let sampler: Promise<void> = Promise.resolve();
	try {
		results.before = before;
		writeFileSync(tableFile!, JSON.stringify({ tableId, names }));
		const appSeat = async () =>
			(await diagnostics(fox.page)).heard.find(
				(one) => one.seat !== null && !seats.includes(one.seat)
			) ?? null;
		await expect.poll(appSeat, { timeout: 300_000, intervals: [500] }).not.toBeNull();
		const seat = (await appSeat())!.seat!;
		results.appSeat = seat;
		results.withApp = await sharedCode([fox.page, chrome.page], before);
		await expect
			.poll(async () => (await appSeat())?.speaking ?? false, { timeout: 60_000 })
			.toBe(true);
		results.heardAt = Date.now();
		save();
		sampler = (async () => {
			while (sampling) {
				timeline.push(await sampleOf(fox.page, seat));
				await fox.page.waitForTimeout(250);
			}
		})();
		const started = Date.now();
		while (!existsSync(doneFile!) && Date.now() - started < 540_000) {
			await fox.page.waitForTimeout(1000);
		}
		sampling = false;
		await sampler;
		results.timeline = timeline;
		results.after = await sharedCode([fox.page, chrome.page], results.withApp as string);
		results.csp = [fox, chrome].flatMap((one) => one.violations);
		save();
		expect(results.csp).toEqual([]);
	} finally {
		sampling = false;
		await sampler.catch(() => {});
		results.timeline = timeline;
		save();
		await Promise.all([fox, chrome].map((one) => one.close()));
	}
});

// `ios/voice-crossplay.sh full`: the voice service takes two people (VOICE_MAX_PEOPLE), and
// Firefox and Chromium are in voice before the app joins. The app is refused and says so;
// here, the two stay in their group, on the code they had, and the table deals on.
test('a full voice service refuses the app, and the people in voice stay in it', async ({
	baseURL
}, testInfo) => {
	const tableFile = process.env.CROSSPLAY_TABLE_FILE;
	const resultsFile = process.env.CROSSPLAY_RESULTS;
	const doneFile = process.env.CROSSPLAY_DONE_FILE;
	test.skip(
		!tableFile || !resultsFile || !doneFile || MODE !== 'full',
		'run by ios/voice-crossplay.sh full'
	);
	const results: Record<string, unknown> = {};
	const { fox, chrome, tableId, before, names } = await twoInVoice(testInfo, baseURL!);
	try {
		results.before = before;
		writeFileSync(tableFile!, JSON.stringify({ tableId, names }));
		results.handBefore = await handNumber(fox.page);
		// Both play their turns until the app is done, so the table never waits on them.
		await Promise.all(
			[fox, chrome].map((one) => playUntil(one.page, async () => existsSync(doneFile!), 540_000))
		);
		results.handAfter = await handNumber(fox.page);
		results.after = await sharedCode([fox.page, chrome.page]);
		results.csp = [fox, chrome].flatMap((one) => one.violations);
		expect(results.after).toBe(before);
		expect(results.handAfter as number).toBeGreaterThan(results.handBefore as number);
		expect(results.csp).toEqual([]);
	} finally {
		writeFileSync(resultsFile!, JSON.stringify(results, null, 1));
		await Promise.all([fox, chrome].map((one) => one.close()));
	}
});

// `ios/voice-crossplay.sh network`: the voice service listens on loopback and announces this
// Mac's LAN address, where a relay (voice/check/relay.ts, CROSSPLAY_RELAY) passes the audio
// on. Once the app is in voice with Firefox and Chromium and Firefox hears it, the network
// goes for CROSSPLAY_GAP_MS (6 s) and comes back as another: every page then reaches the
// service from an address it has not seen. Nobody is told the network changed (the
// Simulator never tells the app), so each page finds out from ICE: it starts ICE again, and
// makes a new session if that does not connect in time. Firefox records whether it hears the
// app every quarter second; the script checks that the app came back into the group the
// browsers are in.
test('the app comes back by itself after the network goes and returns as another', async ({
	baseURL
}, testInfo) => {
	const tableFile = process.env.CROSSPLAY_TABLE_FILE;
	const resultsFile = process.env.CROSSPLAY_RESULTS;
	const doneFile = process.env.CROSSPLAY_DONE_FILE;
	const relayAt = process.env.CROSSPLAY_RELAY;
	test.skip(
		!tableFile || !resultsFile || !doneFile || !relayAt || MODE !== 'network',
		'run by ios/voice-crossplay.sh network'
	);
	const [address, port] = relayAt!.split(':');
	const relay = await Relay.start(
		{ address, port: Number(port) },
		{ address: '127.0.0.1', port: Number(port) }
	);
	const results: Record<string, unknown> = {};
	const save = () => writeFileSync(resultsFile!, JSON.stringify(results, null, 1));
	const timeline: Sample[] = [];
	let sampling = true;
	let sampler: Promise<void> = Promise.resolve();
	const { fox, chrome, tableId, seats, before, names } = await twoInVoice(testInfo, baseURL!);
	try {
		results.before = before;
		writeFileSync(tableFile!, JSON.stringify({ tableId, names }));
		const appSeat = async () =>
			(await diagnostics(fox.page)).heard.find(
				(one) => one.seat !== null && !seats.includes(one.seat)
			) ?? null;
		await expect.poll(appSeat, { timeout: 300_000, intervals: [500] }).not.toBeNull();
		const seat = (await appSeat())!.seat!;
		results.appSeat = seat;
		results.withApp = await sharedCode([fox.page, chrome.page], before);
		await expect
			.poll(async () => (await appSeat())?.speaking ?? false, { timeout: 60_000 })
			.toBe(true);
		sampler = (async () => {
			while (sampling) {
				timeline.push(await sampleOf(fox.page, seat));
				await fox.page.waitForTimeout(250);
			}
		})();
		await fox.page.waitForTimeout(5000);
		// Everything went through the relay, both ways.
		results.relayed = { ...relay.counts };
		expect(relay.counts.up).toBeGreaterThan(100);
		expect(relay.counts.down).toBeGreaterThan(100);

		const gap = Number(process.env.CROSSPLAY_GAP_MS ?? 6000);
		results.gapMs = gap;
		results.goneAt = Date.now();
		relay.gap(gap);
		await fox.page.waitForTimeout(gap);
		await expect
			.poll(async () => (await appSeat())?.speaking ?? false, {
				timeout: 90_000,
				intervals: [250]
			})
			.toBe(true);
		results.heardAgainAt = Date.now();
		results.after = await sharedCode([fox.page, chrome.page]);
		results.relayedAfter = { ...relay.counts };
		save();

		const started = Date.now();
		while (!existsSync(doneFile!) && Date.now() - started < 540_000) {
			await fox.page.waitForTimeout(1000);
		}
		results.csp = [fox, chrome].flatMap((one) => one.violations);
		expect(results.csp).toEqual([]);
	} finally {
		sampling = false;
		await sampler.catch(() => {});
		results.timeline = timeline;
		save();
		relay.close();
		await Promise.all([fox, chrome].map((one) => one.close()));
	}
});
