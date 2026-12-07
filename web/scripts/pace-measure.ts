// Measures the natural pace (P6A.16): how long a table of bots takes per hand and per
// orbit at 2, 6 and 9 seats, before (flat 0.6 s and 3 s) and after (pace.ts), by
// summing the waits a seeded table asks for. Run with `node scripts/pace-measure.ts`.
import { defaultBots } from '../src/lib/server/bots/champions.ts';
import { ManualClock } from '../src/lib/server/table/clock.ts';
import { NATURAL_BOT_PACE, NATURAL_HAND_PAUSE } from '../src/lib/server/table/pace.ts';
import { runnerOptions, TableManager } from '../src/lib/server/table/runner.ts';
import { seededDealer } from '../src/lib/server/table/dealer.testing.ts';
import { tableConfig } from '../src/lib/server/table/table.ts';

const tick = (): Promise<void> => new Promise((resolve) => setImmediate(resolve));
const silent = { info: () => {}, warn: () => {}, error: () => {} };

async function measure(seats: number, natural: boolean, hands = 200) {
	let bot = 0;
	let pause = 0;
	let actions = 0;
	const manager = new TableManager(
		defaultBots(),
		runnerOptions({
			handPause: natural ? NATURAL_HAND_PAUSE : 3,
			botDelay: natural ? NATURAL_BOT_PACE : 0.6,
			sleep: (seconds) => {
				if (seconds >= 3) pause += seconds;
				else bot += seconds;
				return tick();
			},
			clock: new ManualClock(),
			dealer: () => seededDealer(seats),
			log: silent
		})
	);
	const runner = manager.create(tableConfig({ seatCount: seats, smallBlind: 50, bigBlind: 100 }));
	runner.listeners.push((_r, events) => {
		actions += events.filter((e) => e.kind === 'action').length;
	});
	for (let seat = 0; seat < seats; seat++) await runner.seatBot(seat, 'heuristic');
	await runner.waitUntil((t) => t.handNo > hands && !t.handInProgress, 120);
	await manager.shutdown();
	return {
		seats,
		pace: natural ? 'natural' : 'flat',
		perAction: +(bot / actions).toFixed(2),
		perHand: +((bot + pause) / hands).toFixed(1),
		thinkingPerHand: +(bot / hands).toFixed(1),
		pausePerHand: +(pause / hands).toFixed(1)
	};
}

for (const seats of [2, 6, 9]) {
	console.log(JSON.stringify(await measure(seats, false)));
	console.log(JSON.stringify(await measure(seats, true)));
}
