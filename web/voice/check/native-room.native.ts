// The browsers' side of the app's native voice check (P8.2 slice 2): a person in
// Chromium and a person in Firefox sit at a table and are in its voice room on the
// voice service, from the source, and the app's native session (ios/voice/swift,
// RiverMindVoice's NativeRoomTests, in the Simulator) joins them as the third seat.
// ios/voice/test.sh room runs both sides; this one serves the app what it needs on
// NATIVE_ROOM_PORT and checks, step by step, what the browsers see of it:
//
//   joined     one group, one epoch and one voice code on all three; each browser
//              hears the app's audio, opened under the group's keys, and refuses nothing
//   muted      the app muted itself: the browsers show it muted and get no more of it
//   unmuted    and heard again
//   deafened   the browsers show the app deafened (the app checks it hears nothing)
//   listening  the app chose to listen only: shown as not sending, and silent
//   talking    and heard again
//   restart    the voice service restarts, as a deploy does
//   back       everyone is in a new group with a new code, and hears everyone again
//
// The app's own checks (its deafen, its mute of one browser, a browser's volume) are
// in the Swift test. Nothing here is part of `pnpm voice:check`: it needs the app.
import { createServer, type IncomingMessage, type ServerResponse } from 'node:http';
import { expect, test } from '@playwright/test';
import { canTransform, launch } from './browsers.ts';
import {
	identity,
	joining,
	newTable,
	none,
	open,
	report,
	startVoice,
	stopVoice,
	token,
	type Person
} from './people.ts';
import type { RoomReport } from './room.ts';
import { ORIGIN, RESTART_PORT } from './vite.config.ts';

export const NATIVE_ROOM_PORT = Number(process.env.NATIVE_ROOM_PORT ?? 4390);
const APP_SEAT = 2;
const VOICE = `ws://127.0.0.1:${RESTART_PORT}/voice`;
const APP_ORIGINS = { VOICE_ORIGINS: `${ORIGIN},rivermind-voice://app` };

// What the app posts of itself (NativeVoiceReport in ios/voice/swift).
type NativeReport = {
	epoch: number | null;
	leaf: number | null;
	code: string[];
	seatsOk: boolean;
	heard: { leaf: number; opened: number }[];
};

// What the two sides say to each other: the app posts its report at each step and
// waits for this side's verdict on it.
class Board {
	#posted = new Map<string, NativeReport>();
	#verdicts = new Map<string, { ok: boolean; error?: string }>();
	#waiting: (() => void)[] = [];
	#ready = false;
	table = newTable();
	server = createServer((request, response) => void this.#serve(request, response));

	#wake() {
		for (const wake of this.#waiting.splice(0)) wake();
	}

	async #until<T>(read: () => T | undefined, ms: number): Promise<T> {
		const deadline = Date.now() + ms;
		for (;;) {
			const value = read();
			if (value !== undefined) return value;
			if (Date.now() > deadline) throw new Error('timed out');
			await new Promise<void>((resolve) => {
				this.#waiting.push(resolve);
				setTimeout(resolve, 500);
			});
		}
	}

	async #serve(request: IncomingMessage, response: ServerResponse) {
		const send = (status: number, body: unknown) => {
			response.writeHead(status, { 'content-type': 'application/json' });
			response.end(JSON.stringify(body));
		};
		const path = request.url ?? '';
		try {
			if (path === '/join') {
				await this.#until(() => (this.#ready ? true : undefined), 180_000);
				send(200, {
					url: VOICE,
					table: this.table,
					seated: [0, 1, APP_SEAT].map(identity),
					...identity(APP_SEAT)
				});
			} else if (path === '/token') {
				send(200, { token: token(this.table, APP_SEAT) });
			} else if (path.startsWith('/native/') && request.method === 'POST') {
				let text = '';
				for await (const chunk of request) text += chunk;
				this.#posted.set(path.slice('/native/'.length), JSON.parse(text));
				this.#wake();
				send(200, {});
			} else if (path.startsWith('/verdict/')) {
				const step = path.slice('/verdict/'.length);
				send(200, await this.#until(() => this.#verdicts.get(step), 180_000));
			} else send(404, {});
		} catch (error) {
			send(500, { error: String(error) });
		}
	}

	ready() {
		this.#ready = true;
		this.#wake();
	}

	posted(step: string): Promise<NativeReport> {
		return this.#until(() => this.#posted.get(step), 180_000);
	}

	verdict(step: string, ok: boolean, error?: string) {
		this.#verdicts.set(step, { ok, error });
		this.#wake();
	}

	// Wait for the app at this step, check what the browsers see, and tell the app.
	async step(step: string, check: (native: NativeReport) => Promise<void>): Promise<NativeReport> {
		const native = await this.posted(step);
		console.log(`[native room] ${step}: ${JSON.stringify(native)}`);
		try {
			await check(native);
		} catch (error) {
			this.verdict(step, false, String(error));
			throw error;
		}
		this.verdict(step, true);
		return native;
	}
}

// What one browser hears of the app.
const ofApp = (mine: RoomReport, leaf: number | null) =>
	mine.heard.find((one) => one.leaf === leaf);
const appSeat = (mine: RoomReport) => mine.people.find((one) => one.seat === APP_SEAT);

test('the app’s native voice shares a room with browsers', async ({ browser, playwright }) => {
	test.skip(!canTransform('chromium'), 'this Chromium has no RTCRtpScriptTransform');
	test.setTimeout(600_000);
	const board = new Board();
	await new Promise<void>((resolve) => board.server.listen(NATIVE_ROOM_PORT, '127.0.0.1', resolve));
	let service = await startVoice(RESTART_PORT, '../server.ts', APP_ORIGINS);
	const firefox = await playwright.firefox.launch(launch.firefox);
	const people: Person[] = [];
	try {
		for (const [seat, engine] of [
			[0, browser],
			[1, firefox]
		] as const) {
			const page = await open(engine);
			await page.exposeFunction('voiceToken', async () => token(board.table, seat));
			const options = joining(engine.browserType().name(), board.table, seat, [0, 1, APP_SEAT]);
			options.url = VOICE;
			options.refresh = true;
			await page.evaluate((given) => window.room.join(given), options);
			people.push({ page, seat });
		}
		board.ready();

		// Packets each browser has had from the app, and whether they still come.
		const packets = async (leaf: number | null) =>
			Promise.all(
				people.map(async (person) => ofApp(await report(person), leaf)?.packetsReceived ?? 0)
			);
		const flowing = async (leaf: number | null, yes: boolean) => {
			const before = await packets(leaf);
			await people[0].page.waitForTimeout(1500);
			const after = await packets(leaf);
			for (const [at, count] of after.entries()) {
				if (yes) expect(count - before[at], `seat ${at} hears the app`).toBeGreaterThan(25);
				else expect(count - before[at], `seat ${at} hears nothing of the app`).toBeLessThan(5);
			}
		};
		const together = async (native: NativeReport, unlike?: string[]) => {
			const reports = await Promise.all(people.map((person) => report(person, 1200)));
			expect(native.code).toHaveLength(4);
			if (unlike) expect(native.code).not.toEqual(unlike);
			for (const mine of reports) {
				expect(mine.connected).toBe(true);
				expect(mine.epoch).toBe(native.epoch);
				expect(mine.code).toEqual(native.code);
				expect(mine.seatsOk).toBe(true);
				const others = [
					native.leaf,
					...reports.filter((other) => other !== mine).map((one) => one.leaf)
				];
				expect(mine.heard.map(({ leaf }) => leaf)).toEqual(others.sort((a, b) => a! - b!));
				const app = ofApp(mine, native.leaf)!;
				if (app.rms !== null) expect(app.rms, 'the app’s tone').toBeGreaterThan(0.005);
				else expect(app.energy, 'the app’s tone').toBeGreaterThan(0.0001);
				expect(app.totalSamplesReceived).toBeGreaterThan(24_000);
				// Someone who joins can send a few frames under an epoch a page has not
				// been given yet; nothing else may be refused.
				for (const one of mine.transforms.filter(({ direction }) => direction === 'decrypt')) {
					expect({ ...one.refused, 'unknown-key': 0 }, one.id).toEqual(none);
					expect(one.refused['unknown-key']).toBeLessThan(50);
				}
			}
		};

		const joined = await board.step('joined', async (native) => {
			await expect(async () => together(native)).toPass({ timeout: 30_000 });
		});
		await board.step('muted', async (native) => {
			await expect(async () => {
				for (const person of people) expect(appSeat(await report(person))?.muted).toBe(true);
			}).toPass({ timeout: 10_000 });
			await flowing(native.leaf, false);
		});
		await board.step('unmuted', async (native) => {
			await expect(async () => {
				for (const person of people) expect(appSeat(await report(person))?.muted).toBe(false);
				await flowing(native.leaf, true);
			}).toPass({ timeout: 15_000 });
		});
		await board.step('deafened', async () => {
			await expect(async () => {
				for (const person of people) expect(appSeat(await report(person))?.deafened).toBe(true);
			}).toPass({ timeout: 10_000 });
		});
		await board.step('listening', async (native) => {
			await expect(async () => {
				for (const person of people) {
					expect(appSeat(await report(person))).toMatchObject({ deafened: false, sending: false });
				}
			}).toPass({ timeout: 10_000 });
			await flowing(native.leaf, false);
		});
		await board.step('talking', async (native) => {
			await expect(async () => {
				for (const person of people) expect(appSeat(await report(person))?.sending).toBe(true);
				await flowing(native.leaf, true);
			}).toPass({ timeout: 15_000 });
		});
		// The service restarts, as a deploy that changes it would.
		await board.step('restart', async () => {
			await stopVoice(service);
			service = await startVoice(RESTART_PORT, '../server.ts', APP_ORIGINS);
		});
		await board.step('back', async (native) => {
			await expect(async () => together(native, joined.code)).toPass({ timeout: 30_000 });
		});
		await board.posted('done');
	} finally {
		for (const person of people) await person.page.context().close();
		await firefox.close();
		await stopVoice(service);
		board.server.close();
	}
});
