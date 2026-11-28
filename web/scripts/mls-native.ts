// The iPhone app's MLS member against the site's (P5D.9): mls-rs, through the
// app's own crate (`ios/mls`), and ts-mls, through `group.ts`, in one table's
// voice group, under the voice service's own delivery rules (`delivery.ts`).
//
// It builds the crate's driver (`rivermind-mls-peer`) with cargo, then plays
// scripted rooms and seeded random ones in which people of either kind create
// the group, join it by external commit, leave it by the service's removal
// and commit those removals, with commits from the same epoch racing. After
// every step each member, of either kind, must hold the same epoch, the same
// tree (leaf by leaf, who each says they are), the same pending removals, the
// same epoch authenticator (the voice code's source) and the same SFrame base
// key, and the one each design names must commit. Exits 1 on any difference.
//
//   node scripts/mls-native.ts [--rooms 40] [--steps 30] [--seed 1]
//
// It found three places where ts-mls 1.6.4 departs from RFC 9420 and mls-rs
// does not: the external_senders and external_pub extensions' encodings, and
// the commit secret when the root is not on the committer's filtered direct
// path. `patches/ts-mls@1.6.4.patch` mends all three, as ts-mls 2 does
// (docs/voice.md). RIVERMIND_MLS_DEBUG=1 has the driver say why mls-rs
// rejected a message.
//
// Needs Rust's cargo (rustup.rs). Run by hand, and in CI's web job.
import { spawn, spawnSync } from 'node:child_process';
import { createInterface } from 'node:readline';
import { fileURLToPath } from 'node:url';
import { parseArgs } from 'node:util';
import { Delivery, type Outcome } from '../src/lib/voice/delivery.ts';
import {
	Member,
	decodeIdentity,
	encodeIdentity,
	type Identity,
	type Received
} from '../src/lib/voice/group.ts';

const { values } = parseArgs({
	options: {
		rooms: { type: 'string', default: '40' },
		steps: { type: 'string', default: '30' },
		seed: { type: 'string', default: '1' }
	}
});
const ROOMS = Number(values.rooms);
const STEPS = Number(values.steps);
const SEED = Number(values.seed);

const crate = fileURLToPath(new URL('../../ios/mls/', import.meta.url));

const hex = (bytes: Uint8Array): string => Buffer.from(bytes).toString('hex');
const unhex = (text: string): Uint8Array => new Uint8Array(Buffer.from(text, 'hex'));

// --- the native side -----------------------------------------------------

function build(): string {
	const built = spawnSync(
		'cargo',
		['build', '--release', '--locked', '--bin', 'rivermind-mls-peer'],
		{
			cwd: crate,
			stdio: ['ignore', 'inherit', 'inherit']
		}
	);
	if (built.status !== 0) throw new Error('cargo build failed');
	return `${crate}target/release/rivermind-mls-peer`;
}

class Peer {
	#child;
	#waiting: ((line: string) => void)[] = [];

	constructor(binary: string) {
		this.#child = spawn(binary, [], { stdio: ['pipe', 'pipe', 'inherit'] });
		createInterface({ input: this.#child.stdout! }).on('line', (line) =>
			this.#waiting.shift()?.(line)
		);
	}

	async run(...fields: string[]): Promise<string[]> {
		const line = await new Promise<string>((resolve) => {
			this.#waiting.push(resolve);
			this.#child.stdin!.write(`${fields.join('\t')}\n`);
		});
		const [status, ...rest] = line.split('\t');
		if (status !== 'ok') throw new Error(`native ${fields[0]}: ${rest.join(' ')}`);
		return rest;
	}

	close(): void {
		this.#child.stdin!.end();
	}
}

// --- one person, of either kind -------------------------------------------

type State = {
	epoch: bigint;
	leaf: number;
	active: boolean;
	authenticator: string;
	baseKey: string;
	roster: string;
	pending: string;
	rank: number | null;
};

type Made = { commit: Uint8Array; groupInfo: Uint8Array };

interface Person {
	readonly name: string;
	readonly kind: 'ts' | 'rs';
	readonly identity: Identity;
	create(groupId: Uint8Array, service: Uint8Array): Promise<Uint8Array>;
	join(groupInfo: Uint8Array, service: Uint8Array): Promise<Made>;
	commit(): Promise<Made>;
	accept(): Promise<void>;
	drop(): Promise<void>;
	receive(message: Uint8Array): Promise<Received>;
	state(): Promise<State>;
}

const rosterText = (leaves: { leaf: number; identity: Identity | null }[]): string =>
	leaves
		.map(
			({ leaf, identity }) => `${leaf}=${identity ? `${identity.seat}:${identity.player}` : '?'}`
		)
		.join(';');

class TsPerson implements Person {
	readonly kind = 'ts';
	readonly name: string;
	readonly identity: Identity;
	#member: Member | null = null;
	#candidate: Member | null = null;
	constructor(name: string, identity: Identity) {
		this.name = name;
		this.identity = identity;
	}

	async create(groupId: Uint8Array, service: Uint8Array) {
		const made = await Member.create(this.identity, groupId, service);
		this.#member = made.member;
		return made.groupInfo;
	}
	async join(groupInfo: Uint8Array, service: Uint8Array) {
		const made = await Member.join(this.identity, groupInfo, service);
		this.#candidate = made.member;
		return made;
	}
	async commit() {
		const made = await this.#member!.commit();
		this.#candidate = made.member;
		return made;
	}
	async accept() {
		this.#member = this.#candidate;
		this.#candidate = null;
	}
	async drop() {
		this.#candidate = null;
	}
	receive(message: Uint8Array) {
		return this.#member!.receive(message);
	}
	async state(): Promise<State> {
		const member = this.#member!;
		return {
			epoch: member.epoch,
			leaf: member.leaf,
			active: member.active,
			authenticator: hex(member.authenticator),
			baseKey: hex(await member.baseKey()),
			roster: rosterText(member.roster()),
			pending: member.pendingRemovals().join(','),
			rank: member.commitRank()
		};
	}
}

class RsPerson implements Person {
	readonly kind = 'rs';
	readonly name: string;
	readonly identity: Identity;
	readonly peer: Peer;
	constructor(name: string, identity: Identity, peer: Peer) {
		this.name = name;
		this.identity = identity;
		this.peer = peer;
	}

	async create(groupId: Uint8Array, service: Uint8Array) {
		const [info] = await this.peer.run(
			'create',
			this.name,
			hex(encodeIdentity(this.identity)),
			hex(groupId),
			hex(service)
		);
		return unhex(info);
	}
	async join(groupInfo: Uint8Array, service: Uint8Array) {
		const [commit, info] = await this.peer.run(
			'join',
			this.name,
			hex(encodeIdentity(this.identity)),
			hex(groupInfo),
			hex(service)
		);
		return { commit: unhex(commit), groupInfo: unhex(info) };
	}
	async commit() {
		const [commit, info] = await this.peer.run('commit', this.name);
		return { commit: unhex(commit), groupInfo: unhex(info) };
	}
	async accept() {
		await this.peer.run('accept', this.name);
	}
	async drop() {
		await this.peer.run('drop', this.name);
	}
	async receive(message: Uint8Array): Promise<Received> {
		const [kind, value] = await this.peer.run('receive', this.name, hex(message));
		if (kind === 'proposal') return { kind, removes: value ? value.split(',').map(Number) : [] };
		if (kind === 'commit') return { kind, epoch: BigInt(value) };
		return { kind: kind as 'removed' | 'rejected' };
	}
	async state(): Promise<State> {
		const [epoch, leaf, active, authenticator, baseKey, roster, pending, rank] =
			await this.peer.run('state', this.name);
		return {
			epoch: BigInt(epoch),
			leaf: Number(leaf),
			active: active === 'true',
			authenticator,
			baseKey,
			roster: rosterText(
				roster
					? roster.split(';').map((one) => {
							const [at, who] = one.split('=');
							return { leaf: Number(at), identity: who ? decodeIdentity(unhex(who)) : null };
						})
					: []
			),
			pending,
			rank: rank === '-' ? null : Number(rank)
		};
	}
}

// --- a room: the delivery service and the people in its group ---------------

const tally = {
	rooms: 0,
	steps: 0,
	epochs: 0,
	joins: { ts: 0, rs: 0 },
	commits: { ts: 0, rs: 0 },
	creates: { ts: 0, rs: 0 },
	races: 0,
	removed: { ts: 0, rs: 0 },
	refusedForeign: 0
};

class Room {
	delivery!: Delivery;
	members: Person[] = [];
	#label: string;
	constructor(label: string) {
		this.#label = label;
	}

	static async open(label: string): Promise<Room> {
		const room = new Room(label);
		room.delivery = await Delivery.create(crypto.getRandomValues(new Uint8Array(16)));
		return room;
	}

	log: string[] = [];

	fail(message: string): never {
		throw new Error(`${this.#label}: ${message}\n  ${this.log.join('\n  ')}`);
	}

	async note(what: string) {
		const states = await Promise.all(this.members.map((one) => one.state()));
		this.log.push(
			`${what} -> epoch ${states[0]?.epoch} tree ${states[0]?.roster} pending ${states[0]?.pending} kinds ${this.members.map((one, at) => `${states[at].leaf}${one.kind}`).join(',')}`
		);
	}

	get service() {
		return this.delivery.servicePublicKey;
	}

	async create(person: Person) {
		const info = await person.create(this.delivery.groupId, this.service);
		const outcome = await this.delivery.open(info, person.identity);
		if (!outcome.accepted) this.fail(`open refused ${person.kind}'s group: ${outcome.refusal}`);
		this.members = [person];
		tally.creates[person.kind]++;
	}

	// Pass an accepted commit to everyone but its author, then the removals proposed again.
	async #deliver(author: Person, commit: Uint8Array, outcome: Outcome & { accepted: true }) {
		const removed = new Set(outcome.removed);
		const staying: Person[] = [];
		for (const one of this.members) {
			if (one === author) continue;
			const received = await one.receive(commit);
			const wasRemoved = removed.has((await one.state()).leaf);
			if (received.kind === 'removed') {
				if (!wasRemoved) this.fail(`${one.kind} ${one.name} saw itself removed`);
				tally.removed[one.kind]++;
				continue;
			}
			if (received.kind !== 'commit' || received.epoch !== outcome.epoch) {
				this.fail(
					`${one.kind} ${one.name} did not apply ${author.kind}'s commit: ${received.kind}`
				);
			}
			staying.push(one);
		}
		this.members = [...staying, author];
		tally.epochs++;
		await this.note(`${author.kind} ${author.name} committed (removed ${[...removed].join(',')})`);
		for (const proposal of outcome.proposals) await this.#propose(proposal);
	}

	async #propose(proposal: Uint8Array) {
		for (const one of this.members) {
			const received = await one.receive(proposal);
			if (received.kind !== 'proposal')
				this.fail(`${one.kind} ${one.name} refused the service's removal`);
		}
	}

	// A newcomer joins by external commit; a race is a member's commit from the same epoch first.
	async join(person: Person, raceFirst = false): Promise<void> {
		const made = await person.join(this.delivery.groupInfo!, this.service);
		if (raceFirst && (await this.#commitPending())) {
			tally.races++;
			const late = await this.delivery.submit(made.commit, made.groupInfo, person.identity);
			if (late.accepted || late.refusal !== 'epoch-taken')
				this.fail(`a stale external commit was not refused as epoch-taken`);
			await person.drop();
			return this.join(person);
		}
		const outcome = await this.delivery.submit(made.commit, made.groupInfo, person.identity);
		if (!outcome.accepted)
			this.fail(`${person.kind}'s external commit refused: ${outcome.refusal}`);
		await person.accept();
		tally.joins[person.kind]++;
		await this.#deliver(person, made.commit, outcome);
	}

	// The service asks for someone's removal; the member whose turn it is commits.
	async leave(person: Person) {
		const leaf = (await person.state()).leaf;
		const proposal = await this.delivery.remove(leaf);
		if (!proposal) this.fail(`no proposal for leaf ${leaf}`);
		await this.#propose(proposal);
		await this.note(`leaf ${leaf} (${person.kind}) asked to leave`);
	}

	// Whoever ranks first commits the pending removals, if any; with a race, the second first loses.
	async #commitPending(race = false): Promise<boolean> {
		const states = await Promise.all(
			this.members.map(async (one) => ({ one, state: await one.state() }))
		);
		const ranked = states
			.filter(({ state }) => state.rank !== null)
			.sort((a, b) => a.state.rank! - b.state.rank!);
		if (ranked.length === 0) return false;
		if (ranked[0].state.rank !== 0) this.fail('nobody ranks first to commit');
		const first = ranked[0].one;
		if (race && ranked.length > 1) {
			// The second in line commits too, and its commit arrives second.
			const second = ranked[1].one;
			const early = await first.commit();
			const lateMade = await second.commit();
			const winner = await this.delivery.submit(
				early.commit,
				early.groupInfo,
				first.identity,
				ranked[0].state.leaf
			);
			if (!winner.accepted) this.fail(`${first.kind}'s commit refused: ${winner.refusal}`);
			const loser = await this.delivery.submit(
				lateMade.commit,
				lateMade.groupInfo,
				second.identity,
				ranked[1].state.leaf
			);
			if (loser.accepted || loser.refusal !== 'epoch-taken')
				this.fail('a second commit of the epoch was not refused');
			await second.drop();
			await first.accept();
			tally.races++;
			tally.commits[first.kind]++;
			await this.#deliver(first, early.commit, winner);
			return true;
		}
		const made = await first.commit();
		const outcome = await this.delivery.submit(
			made.commit,
			made.groupInfo,
			first.identity,
			ranked[0].state.leaf
		);
		if (!outcome.accepted) this.fail(`${first.kind}'s commit refused: ${outcome.refusal}`);
		await first.accept();
		tally.commits[first.kind]++;
		await this.#deliver(first, made.commit, outcome);
		return true;
	}

	commitPending(race = false) {
		return this.#commitPending(race);
	}

	// Every member holds the same group.
	async check() {
		const states = await Promise.all(this.members.map((one) => one.state()));
		const [first] = states;
		for (const [at, state] of states.entries()) {
			const who = `${this.members[at].kind} ${this.members[at].name}`;
			if (!state.active) this.fail(`${who} is not active`);
			for (const key of ['epoch', 'authenticator', 'baseKey', 'roster', 'pending'] as const) {
				if (state[key] !== first[key])
					this.fail(`${who}'s ${key} differs: ${state[key]} against ${first[key]}`);
			}
			if (
				!state.roster
					.split(';')
					.some(
						(one) =>
							one ===
							`${state.leaf}=${this.members[at].identity.seat}:${this.members[at].identity.player}`
					)
			) {
				this.fail(`${who} is not at its own leaf`);
			}
		}
		if (first.epoch !== this.delivery.epoch)
			this.fail(`the service is at ${this.delivery.epoch}, members at ${first.epoch}`);
		const service = this.delivery
			.roster()
			.map(({ leaf, identity }) => `${leaf}=${identity!.seat}:${identity!.player}`)
			.join(';');
		if (service !== first.roster)
			this.fail(`the service's roster differs: ${service} against ${first.roster}`);
		tally.steps++;
	}
}

// --- what is played ----------------------------------------------------------

// Mulberry32: the same rooms for the same seed.
function random(seed: number) {
	let a = seed >>> 0;
	return () => {
		a = (a + 0x6d2b79f5) >>> 0;
		let t = a;
		t = Math.imul(t ^ (t >>> 15), t | 1);
		t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
		return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
	};
}

let named = 0;
function person(kind: 'ts' | 'rs', seat: number, peer: Peer): Person {
	named++;
	const identity = { seat, player: `p${named}-${kind}` };
	return kind === 'ts'
		? new TsPerson(`n${named}`, identity)
		: new RsPerson(`n${named}`, identity, peer);
}

async function scripted(peer: Peer) {
	// Each kind creates, the other joins, each removes and each is removed.
	for (const [maker, other] of [
		['rs', 'ts'],
		['ts', 'rs']
	] as const) {
		const room = await Room.open(`scripted ${maker} first`);
		const a = person(maker, 0, peer);
		await room.create(a);
		await room.check();
		const b = person(other, 1, peer);
		await room.join(b);
		await room.check();
		const c = person(maker, 2, peer);
		await room.join(c);
		await room.check();
		const d = person(other, 3, peer);
		await room.join(d);
		await room.check();
		// The creator leaves: the next lowest leaf, of the other kind, commits.
		await room.leave(a);
		await room.check();
		if (!(await room.commitPending())) room.fail('nothing committed');
		await room.check();
		// Two leave at once, and two commits race.
		await room.leave(b);
		await room.leave(d);
		await room.check();
		const e = person(other, 4, peer);
		await room.join(e);
		await room.check();
		await room.commitPending(true);
		await room.check();
		// A newcomer's external commit loses to a member's.
		await room.leave(c);
		await room.join(person(maker, 5, peer), true);
		await room.check();
		tally.rooms++;
	}

	// A member refuses a removal from another room's service, for another group.
	const room = await Room.open('foreign service');
	const ts = person('ts', 0, peer);
	const rs = person('rs', 1, peer);
	await room.create(ts);
	await room.join(rs);
	const other = await Room.open('other');
	const third = person('ts', 2, peer);
	await other.create(third);
	await other.join(person('rs', 3, peer));
	const foreign = await other.delivery.remove(0);
	for (const one of [ts, rs]) {
		if ((await one.receive(foreign!)).kind !== 'rejected')
			room.fail(`${one.kind} applied another group's removal`);
		tally.refusedForeign++;
	}
	await room.check();
	// And a GroupInfo naming another service is refused at join.
	let refused = false;
	try {
		await person('rs', 4, peer).join(room.delivery.groupInfo!, other.service);
	} catch {
		refused = true;
	}
	if (!refused) room.fail('the native member joined a group naming another service');
	tally.rooms++;
}

// A commit whose committer's filtered direct path leaves out the root: four
// leaves, the two of the root's left half removed, the third committing. Its
// commit secret is one derivation past the last path secret (RFC 9420 section
// 12.4.1); ts-mls 1.6 derived on to the root, so the two disagreed here until
// `patches/ts-mls@1.6.4.patch` gave it ts-mls 2's derivation.
async function rootFiltered(peer: Peer, committer: 'ts' | 'rs', others: 'ts' | 'rs') {
	const room = await Room.open(`root filtered, ${committer} committing to ${others}`);
	const people = [
		person(others, 0, peer),
		person(others, 1, peer),
		person(committer, 2, peer),
		person(others, 3, peer)
	];
	await room.create(people[0]);
	for (const one of people.slice(1)) await room.join(one);
	await room.check();
	await room.leave(people[0]);
	await room.leave(people[1]);
	await room.check();
	await room.commitPending();
	await room.check();
	tally.rooms++;
}

async function randomRoom(peer: Peer, index: number, next: () => number) {
	const kind = (): 'ts' | 'rs' => (next() < 0.5 ? 'ts' : 'rs');
	const room = await Room.open(`room ${index} (seed ${SEED})`);
	const free = new Set([0, 1, 2, 3, 4, 5, 6, 7, 8]);
	const take = () => {
		const seats = [...free];
		const seat = seats[Math.floor(next() * seats.length)];
		free.delete(seat);
		return seat;
	};
	await room.create(person(kind(), take(), peer));
	await room.check();
	for (let step = 0; step < STEPS; step++) {
		const roll = next();
		const pending = (await room.members[0].state()).pending !== '';
		if (pending && roll < 0.5) {
			await room.commitPending(next() < 0.3);
		} else if (free.size > 0 && (roll < 0.75 || room.members.length < 2)) {
			await room.join(person(kind(), take(), peer), pending && next() < 0.3);
		} else {
			const going = new Set((await room.members[0].state()).pending.split(','));
			const stayers: Person[] = [];
			for (const one of room.members)
				if (!going.has(String((await one.state()).leaf))) stayers.push(one);
			if (stayers.length > 1) {
				const going = stayers[Math.floor(next() * stayers.length)];
				await room.leave(going);
				free.add(going.identity.seat);
			}
		}
		await room.check();
	}
	tally.rooms++;
}

const binary = build();
const peer = new Peer(binary);
const started = performance.now();
try {
	for (const [a, b] of [
		['ts', 'ts'],
		['rs', 'rs'],
		['ts', 'rs'],
		['rs', 'ts']
	] as const) {
		await rootFiltered(peer, a, b);
	}
	await scripted(peer);
	const next = random(SEED);
	for (let index = 0; index < ROOMS; index++) await randomRoom(peer, index, next);
} finally {
	peer.close();
}
console.log(
	JSON.stringify({ ...tally, seconds: Math.round((performance.now() - started) / 100) / 10 })
);
console.log('mls-native: mls-rs and ts-mls agreed at every step');
