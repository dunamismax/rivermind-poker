// The lobby's words and what it works out only to show them: bot notes, the
// practice and wallet notes, a listed table's seats, and the buy-ins a wallet
// covers. NlLobby.svelte and LobbyTables.svelte show them, and the iPhone app's
// lobby (P5D.6) shows the same, held to this file by `pnpm ios:fixtures`
// (ios-display.spec.ts, DisplayParityTests.swift). A change to either side lands
// in both in the same commit.

import type { BotOption, TableSummary } from '../protocol-v2.ts';
import { seatsNote } from './faces.ts';

/** What each bot is, in a few words, on the new-table form. */
export const BOT_NOTES: Record<string, string> = {
	heuristic: 'Recreational opponent with readable leaks.',
	medium: 'Coherent intermediate regular.',
	hard: 'Trained by self-play.',
	lifelike: 'Human-like play with cardroom personas.',
	calling_station: 'Calls almost anything.',
	random: 'Does whatever it likes.'
};

/** A bot's note, with the table sizes it plays when it does not play them all. */
export function botNote(bot: BotOption): string {
	const note = BOT_NOTES[bot.kind] ?? '';
	return bot.seats ? `${note} ${seatsNote(bot.seats)}`.trim() : note;
}

/** What a trained bot is, before its published result (D-7). */
const TRAINED_NOTES: Record<string, string> = {
	medium: 'plays a coherent intermediate strategy built on RiverMind’s blueprints.',
	hard: 'is a trained bot.',
	lifelike:
		'plays human-like poker with distinct cardroom personas and names (always labelled Bot), combining RiverMind’s blueprints with open human hand histories.'
};

/** The words after a trained bot's name, before its published result (D-7). */
export function trainedNote(kind: string): string {
	return TRAINED_NOTES[kind] ?? TRAINED_NOTES.hard;
}

/** The trained bots to practise against: those that play two seats, from the easiest up. */
export function practiceBots(bots: readonly BotOption[]): BotOption[] {
	return bots.filter((b) => b.champion && (!b.seats || b.seats.includes(2)));
}

/** The bots that play a table of `seats` seats. */
export function botsFor(bots: readonly BotOption[], seats: number): BotOption[] {
	return bots.filter((b) => !b.seats || b.seats.includes(seats));
}

/** The note under the practice button. */
export function practiceNote(stack: number | undefined): string {
	return (
		`Heads-up against the RiverMind Easy bot with ${(stack ?? 10000).toLocaleString('en-US')} ` +
		'practice chips. Your wallet is not touched, and you get a fresh stack whenever you run out.'
	);
}

/**
 * The note under "Play now", the lobby's first button: one click to a seat at a real
 * table, with the wallet's play chips.
 */
export const PLAY_NOW_NOTE =
	'Seats you at the busiest open table with your play chips, or starts one with bots. Bots give up their seats to people.';

/** The note at the head of the practice choices, under the one-click practice above them. */
export const PRACTICE_SETUP_NOTE =
	'Choose the table and the stacks, then your opponent. Practice chips only: your wallet is never touched.';

/** The lobby's three ways to play, each a tab under the two one-click buttons. */
export type LobbyTab = 'cash' | 'practice' | 'tournaments';
export const LOBBY_TABS: readonly { id: LobbyTab; label: string }[] = [
	{ id: 'cash', label: 'Cash tables' },
	{ id: 'practice', label: 'Practice' },
	{ id: 'tournaments', label: 'Tournaments' }
];
/** Where a browser keeps the tab a guest last chose. */
export const LOBBY_TAB_KEY = 'rivermind.lobby.tab';

/** The tab a stored value names: the cash tables for none, or for one this build does not have. */
export function lobbyTab(stored: string | null | undefined): LobbyTab {
	return LOBBY_TABS.find((tab) => tab.id === stored)?.id ?? 'cash';
}

/** The tab an arrow, Home or End key moves to from `tab`, as a tab list's keys do; null for any other key. */
export function lobbyTabKey(tab: LobbyTab, key: string): LobbyTab | null {
	const at = LOBBY_TABS.findIndex((item) => item.id === tab);
	const last = LOBBY_TABS.length - 1;
	const to =
		key === 'ArrowRight'
			? at === last
				? 0
				: at + 1
			: key === 'ArrowLeft'
				? at === 0
					? last
					: at - 1
				: key === 'Home'
					? 0
					: key === 'End'
						? last
						: -1;
	return to < 0 ? null : LOBBY_TABS[to].id;
}

/** The note under "Start a table" (P6A.1). */
export const SETUP_NOTE = 'Choose the seats, the bots, the blinds and the buy-in.';

/** The note under "Play with a friend", which starts the form as a private table (P6.7a). */
export const FRIEND_NOTE =
	'A private table is not listed: copy its invite link and send it. Bots keep the seats until your friends come.';

/** The note beside the form's "Private table". */
export const PRIVATE_NOTE = 'Not listed; share its invite link.';

/** The wallet's top-up rules (`wallet.ts`), kept for iOS display parity. */
export const WALLET_HINT =
	'New players start with 20,000; below 10,000, a visit tops you up once a day.';

/** Web lobby wallet summary reflecting P11.2 free daily bonuses and bust reloads (P12.2). */
export const WALLET_RELOAD_HINT =
	'New players start with 20,000 play chips; free daily bonuses and bust reloads are below.';

/** Buy-ins run from 40 to 100 big blinds, the server's default range. */
export const BUY_INS = [40, 70, 100];

/** The buy-ins, in big blinds, that a wallet of `balance` covers at `bigBlind` (all while unknown). */
export function affordableBuyIns(bigBlind: number, balance: number | null): number[] {
	return BUY_INS.filter((blinds) => balance === null || blinds * bigBlind <= balance);
}

/** A buy-in's choice on the form: "4,000 (40 big blinds)" when formatted with commas. */
export function buyInLabel(
	blinds: number,
	bigBlind: number,
	format: (n: number) => string = String
): string {
	return `${format(blinds * bigBlind)} (${blinds} big blinds)`;
}

/** Who sits at a listed table: "2 people · 3 bots · 1 empty · 1 waiting". */
export function seatsText(t: TableSummary): string {
	const parts = [`${t.people} ${t.people === 1 ? 'person' : 'people'}`];
	if (t.bots) parts.push(`${t.bots} ${t.bots === 1 ? 'bot' : 'bots'}`);
	if (t.free_seats) parts.push(`${t.free_seats} empty`);
	if (t.waitlist) parts.push(`${t.waitlist} waiting`);
	return parts.join(' · ');
}

export type Pip = 'person' | 'bot' | 'held' | 'empty';

/** One pip per seat: people, bots (a bot finishing its hand for a held seat included), held empty seats, empty seats. */
export function pips(t: TableSummary): Pip[] {
	const held = Math.max(0, t.seat_count - t.people - t.bots - t.free_seats);
	return [
		...Array<'person'>(t.people).fill('person'),
		...Array<'bot'>(t.bots).fill('bot'),
		...Array<'held'>(held).fill('held'),
		...Array<'empty'>(t.free_seats).fill('empty')
	];
}

/** A listed table's stakes: "Blinds 50/100 · buy-in 4,000 to 10,000". */
export function tableDetail(t: TableSummary, format: (n: number) => string = String): string {
	return (
		`Blinds ${format(t.small_blind)}/${format(t.big_blind)} · buy-in ${t.min_buy_in.toLocaleString('en-US')} to ` +
		t.max_buy_in.toLocaleString('en-US')
	);
}

/** Whether a listed table has a seat a person can take: an empty one, or a bot's. */
export function hasRoom(t: TableSummary): boolean {
	return t.free_seats + t.bot_seats > 0;
}

/** What the viewer can do at a listed table, and what its row says about them. */
export type TableChoice =
	| { kind: 'seated' }
	| { kind: 'ready'; note: string }
	| { kind: 'held'; note: string }
	| { kind: 'waiting'; note: string }
	| { kind: 'sit'; afford: boolean }
	| { kind: 'waitlist'; afford: boolean };

export function tableChoice(t: TableSummary, balance: number | null): TableChoice {
	if (t.seated) return { kind: 'seated' };
	if (t.hold?.ready) return { kind: 'ready', note: 'Your seat is ready' };
	if (t.hold) return { kind: 'held', note: 'Seat held: a bot is finishing its hand' };
	if (t.waitlist_position !== null)
		return { kind: 'waiting', note: `Number ${t.waitlist_position} in line` };
	const afford = balance === null || balance >= t.min_buy_in;
	return hasRoom(t) ? { kind: 'sit', afford } : { kind: 'waitlist', afford };
}

/** An invite's table, as the lobby offers it: "Ann's table: blinds 50/100, 1 person seated." */
export function inviteLine(t: TableSummary, format: (n: number) => string = String): string {
	return (
		`${t.name}: blinds ${format(t.small_blind)}/${format(t.big_blind)}, ${t.people} ` +
		`${t.people === 1 ? 'person' : 'people'} seated.`
	);
}

/**
 * Why an invited guest cannot sit (P6.7a): their wallet is short of the table's smallest
 * buy-in. Null when it covers it, or while the balance is unknown.
 */
export function inviteShort(t: TableSummary, balance: number | null): string | null {
	if (balance === null || balance >= t.min_buy_in) return null;
	return (
		`Its smallest buy-in is ${t.min_buy_in.toLocaleString('en-US')} play chips, and you have ` +
		`${balance.toLocaleString('en-US')}. Below 10,000, a visit tops you up once a day; ` +
		'practice needs no chips.'
	);
}

/** Updated web invite shortfall note mentioning P11.2 free daily bonuses and reloads (P12.2). */
export function inviteShortWeb(t: TableSummary, balance: number | null): string | null {
	const needed = t.tournament ? t.tournament.buy_in : t.min_buy_in;
	if (balance === null || balance >= needed) return null;
	const what = t.tournament ? 'Its buy-in' : 'Its smallest buy-in';
	return (
		`${what} is ${needed.toLocaleString('en-US')} play chips, and you have ` +
		`${balance.toLocaleString('en-US')}. Claim a free daily bonus or reload in the lobby, ` +
		'or practise with no chips needed.'
	);
}

/** What a guest can do instead when the invite they opened has closed (P6.7a). */
export const INVITE_CLOSED_NOTE =
	'Start a table of your own, sit at an open one, or practise against the bots now.';

/** A private table's invite link on the server at `origin`. */
export function inviteLink(origin: string, code: string): string {
	return `${origin}/?invite=${encodeURIComponent(code)}`;
}
