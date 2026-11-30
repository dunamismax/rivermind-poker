// Table voice from the table server's side (P4C.5): who at a table may be in
// its voice room, the tokens that let them in, and the seat lists that tell
// the voice service whenever that changes (src/lib/server/voice/seats.ts).
//
// Voice is for the people seated at a table where someone else is too (Q-10):
// never a spectator, someone holding a seat they have not taken, a bot (D-7)
// or a practice table, and not someone who has gone bust. When the people a
// table has in voice change (someone stands up, busts, leaves, a table
// closes, or one of them blocks another), the table server sends the voice
// service the new list at once, and the voice service takes out whoever is
// no longer on it, which starts a new epoch of the group. A list also names
// whoever may not speak, because voice reports suspended them (P4C.8).
import { publicRef } from './auth.ts';
import { HttpError } from './errors.ts';
import type { Log, TableRunner } from '../table/runner.ts';
import { SEATS_PATH, signSeats, type SeatList } from '../voice/seats.ts';
import { issueToken, voiceKey } from '../voice/tokens.ts';

export interface VoiceLink {
	// Resolves once the voice service has taken the list, and rejects when it
	// did not (Voice sends it again).
	send(list: SeatList): Promise<void>;
}

// The voice service on loopback: a list has arrived only when it answers 204.
export function httpVoiceLink(base: string, key: Uint8Array): VoiceLink {
	const url = new URL(SEATS_PATH, base);
	return {
		async send(list) {
			const body = JSON.stringify(list);
			let response: Response;
			try {
				response = await fetch(url, {
					method: 'POST',
					headers: { 'content-type': 'application/json', ...signSeats(key, body, Date.now()) },
					body,
					signal: AbortSignal.timeout(2000)
				});
			} catch (error) {
				throw new Error(`could not reach the voice service: ${(error as Error).message}`, {
					cause: error
				});
			}
			if (response.status !== 204) {
				throw new Error(`the voice service refused a seat list: ${response.status}`);
			}
		}
	};
}

// How long to wait before sending a list that did not arrive again: one
// second, then twice as long each time, at most thirty (P6A.7).
export const RETRY_FIRST_MS = 1000;
export const RETRY_MOST_MS = 30_000;

export type VoicePerson = { seat: number; playerId: string };

// The people a table has in voice now: those seated who are not bots and not
// bust, at a table that is not a practice table, when there are two or more.
export function voicePeople(runner: TableRunner): VoicePerson[] {
	if (runner.practice !== null || runner.closed) return [];
	const table = runner.table;
	const people = table
		.players()
		.filter(
			([seat, player]) =>
				player.bot === null &&
				!(player.stack === 0 && player.pendingRebuy === 0 && !table.inHand(seat))
		)
		.map(([seat, player]) => ({ seat, playerId: player.playerId }));
	return people.length >= 2 ? people : [];
}

export type VoiceOptions = {
	// The site's session secret: tokens are signed under the voice key derived from it.
	secret: Uint8Array;
	link: VoiceLink;
	// The people a player has blocked or been blocked by (SafetyStore.blocksInvolving).
	blocksOf: (playerId: string) => Promise<Set<string>>;
	// When a player's speaking suspension ends, in seconds since the epoch, or
	// null without one (SafetyStore.speakingSuspendedUntil, P4C.8).
	silencedUntil?: (playerId: string) => Promise<number | null>;
	// Seconds since the epoch, for tokens; milliseconds order the lists.
	now: () => number;
	log: Log;
	// The waits before a list that did not arrive is sent again (for tests).
	retry?: { firstMs: number; mostMs: number };
};

// One list on its way to the voice service, made afresh for each try.
type Outgoing = { make: () => Promise<SeatList> };

export class Voice {
	#key: Buffer;
	#link: VoiceLink;
	#blocksOf: (playerId: string) => Promise<Set<string>>;
	#silencedUntil: (playerId: string) => Promise<number | null>;
	#now: () => number;
	#log: Log;
	#retry: { firstMs: number; mostMs: number };
	// The people each table's latest list names, so a change of stacks or turns
	// sends nothing. A list counts as sent only once the voice service has
	// answered 204: until then it is tried again, with a growing wait, until it
	// arrives or a newer list for the table replaces it.
	#wanted = new Map<string, string>();
	// Each table's newest list, and what wakes a list that is waiting to be tried again.
	#latest = new Map<string, Outgoing>();
	#wakes = new Map<string, () => void>();
	// Each table's lists go out one at a time, in the order they were made.
	#queues = new Map<string, Promise<void>>();
	#at = 0;
	#stopped = false;

	constructor({ secret, link, blocksOf, silencedUntil, now, log, retry }: VoiceOptions) {
		this.#key = voiceKey(secret);
		this.#link = link;
		this.#blocksOf = blocksOf;
		this.#silencedUntil = silencedUntil ?? (async () => null);
		this.#now = now;
		this.#log = log;
		this.#retry = retry ?? { firstMs: RETRY_FIRST_MS, mostMs: RETRY_MOST_MS };
	}

	// Follow a table from its first change: each change that alters who is in
	// voice sends the voice service the new list.
	watch(runner: TableRunner): void {
		runner.listeners.push((changed) => {
			this.#changed(changed, false);
		});
	}

	// Send the table's list again, as after a block or an unblock, whose pairs it carries.
	refresh(runner: TableRunner): Promise<void> {
		return this.#changed(runner, true);
	}

	// The table closed: nobody is in its voice room any more.
	closed(tableId: string): Promise<void> {
		if (!this.#wanted.has(tableId)) return Promise.resolve();
		this.#wanted.delete(tableId);
		return this.#send(tableId, () => this.#list(tableId, []));
	}

	// Resolves once every list made so far has arrived or been replaced (for tests).
	async settled(): Promise<void> {
		while (this.#queues.size) await Promise.all([...this.#queues.values()]);
	}

	// The server is stopping: nothing is tried again.
	stop(): void {
		this.#stopped = true;
		for (const wake of [...this.#wakes.values()]) wake();
	}

	// A token for a person in the table's voice: the voice service admits it once,
	// within a minute. The table's list goes first, so a voice service that has
	// just started knows the room's people before the token reaches it.
	async token(runner: TableRunner, playerId: string): Promise<{ token: string; seat: number }> {
		if (runner.practice !== null) {
			throw new HttpError(403, 'Practice tables have no voice.');
		}
		const seat = runner.table.seatOf(playerId);
		if (seat === null) {
			throw new HttpError(403, 'Only people seated at the table can join its voice.');
		}
		const people = voicePeople(runner);
		if (!people.some((one) => one.playerId === playerId)) {
			throw new HttpError(409, 'Voice starts when someone else is seated and you have chips.');
		}
		await this.#changed(runner, true);
		const grant = { table: runner.tableId, seat, player: publicRef(playerId) };
		return { token: issueToken(this.#key, grant, this.#now()), seat };
	}

	#changed(runner: TableRunner, always: boolean): Promise<void> {
		const people = voicePeople(runner);
		const shape = JSON.stringify(people);
		if (!always && this.#wanted.get(runner.tableId) === (people.length ? shape : '[]')) {
			return Promise.resolve();
		}
		if (!always && !people.length && !this.#wanted.has(runner.tableId)) return Promise.resolve();
		this.#wanted.set(runner.tableId, people.length ? shape : '[]');
		return this.#send(runner.tableId, () => this.#list(runner.tableId, people));
	}

	// Queue a table's list. The promise resolves after its first try, whatever
	// came of it, so a token or a block never waits on a voice service that is
	// away; the tries after that go on in the table's queue.
	#send(tableId: string, make: () => Promise<SeatList>): Promise<void> {
		const outgoing: Outgoing = { make };
		this.#latest.set(tableId, outgoing);
		// A list waiting to be tried again gives way to this one.
		this.#wakes.get(tableId)?.();
		let tried!: () => void;
		const first = new Promise<void>((resolve) => (tried = resolve));
		const before = this.#queues.get(tableId) ?? Promise.resolve();
		const queued = before
			.then(() => this.#deliver(tableId, outgoing, tried))
			.catch((error: unknown) => {
				this.#log.warn(`A seat list failed: ${(error as Error).message}`);
			})
			.finally(tried);
		this.#queues.set(tableId, queued);
		void queued.then(() => {
			if (this.#queues.get(tableId) === queued) this.#queues.delete(tableId);
			if (this.#latest.get(tableId) === outgoing) this.#latest.delete(tableId);
		});
		return first;
	}

	// Send a list until the voice service takes it, a newer list for the table
	// replaces it, or the server stops.
	async #deliver(tableId: string, outgoing: Outgoing, tried: () => void): Promise<void> {
		let wait = this.#retry.firstMs;
		for (let tries = 1; ; tries += 1) {
			try {
				await this.#link.send(await outgoing.make());
				if (tries > 1) this.#log.info(`A seat list arrived after ${tries} tries.`);
				return;
			} catch (error) {
				if (tries === 1) {
					this.#log.warn(`A seat list did not arrive; trying again: ${(error as Error).message}`);
				}
			}
			tried();
			if (this.#stopped || this.#latest.get(tableId) !== outgoing) return;
			await this.#pause(tableId, wait);
			if (this.#stopped || this.#latest.get(tableId) !== outgoing) return;
			wait = Math.min(wait * 2, this.#retry.mostMs);
		}
	}

	// Wait `ms`, or less if a newer list comes or the server stops.
	#pause(tableId: string, ms: number): Promise<void> {
		if (this.#stopped) return Promise.resolve();
		return new Promise((resolve) => {
			const done = () => {
				clearTimeout(timer);
				if (this.#wakes.get(tableId) === done) this.#wakes.delete(tableId);
				resolve();
			};
			const timer = setTimeout(done, ms);
			timer.unref?.();
			this.#wakes.set(tableId, done);
		});
	}

	async #list(tableId: string, people: VoicePerson[]): Promise<SeatList> {
		const blocks: [string, string][] = [];
		for (const [at, one] of people.entries()) {
			const theirs = await this.#blocksOf(one.playerId);
			for (const other of people.slice(at + 1)) {
				if (theirs.has(other.playerId)) {
					blocks.push([publicRef(one.playerId), publicRef(other.playerId)]);
				}
			}
		}
		// Whoever may not speak, and until when: the voice service refuses their
		// audio until then by itself, so the end needs no list of its own.
		const silenced: [string, number][] = [];
		for (const one of people) {
			const until = await this.#silencedUntil(one.playerId);
			if (until !== null) silenced.push([publicRef(one.playerId), Math.ceil(until * 1000)]);
		}
		// Lists are ordered by when they were made, never twice at the same instant.
		this.#at = Math.max(this.#at + 1, Math.floor(this.#now() * 1000));
		return {
			table: tableId,
			at: this.#at,
			seats: people.map(({ seat, playerId }) => ({ seat, player: publicRef(playerId) })),
			blocks,
			...(silenced.length ? { silenced } : {})
		};
	}
}
