/**
 * Play-chip wallets and their ledger (P4.2), ported from
 * `rivermind/server/wallet.py` (P4B.5a).
 *
 * Chips are play money only, forever (D-1): they can never be bought, sold,
 * cashed out or transferred for value. Each player's balance changes only
 * together with a ledger entry, so the entries always add up to it, and a
 * balance can never go negative.
 *
 * - A player's first visit pays a starting grant. Later visits top a balance
 *   below {@link TOP_UP_FLOOR} back up to it, at most once a day.
 * - Reloads (P11.2): a daily bonus a player claims once a day, and a bust reload
 *   back to the starting grant when the wallet and every wallet table together
 *   hold less than the smallest buy-in, a few times a day. Each is free play
 *   money with its own ledger kind, and the player's row counts the free chips
 *   (top-ups and reloads alike), so that what play won or lost
 *   ({@link netOf}) stays apart from them.
 * - Sitting down and rebuying are paid from the wallet before the chips reach
 *   the table, and refunded if the table refuses them.
 * - Chips come back when the player leaves (`cash_out`) and when a waiting
 *   rebuy no longer fits (`refund`). With a database, the table store writes
 *   those in the same transaction as the table save that removed the chips
 *   (P4B.5b), through {@link applyEntry}.
 *
 * {@link MemoryWallet} keeps balances for a server without a database and
 * {@link DatabaseWallet} keeps them in `players.balance` and `ledger_entries`.
 */
import { and, desc, eq, gt, inArray, sql } from 'drizzle-orm';
import type { Database } from '../db/index.ts';
import { ledgerEntries, players, type LedgerKind } from '../db/schema.ts';
import { commas, epochOf, wallClock } from './time.ts';

/** Chips a new player starts with: 100 big blinds at 100/200. */
export const STARTING_GRANT = 20_000;
/** A visit tops a balance below this back up to it, once a day. */
export const TOP_UP_FLOOR = 10_000;
export const TOP_UP_SECONDS = 24 * 3600;
/** The daily bonus (P11.2): free play chips, claimed from the wallet once every 24 hours. */
export const DAILY_BONUS = 2_000;
export const DAILY_BONUS_SECONDS = 24 * 3600;
/**
 * A player is bust when their wallet and their chips at wallet tables together are below
 * this: the smallest buy-in anywhere (40 big blinds at 25/50).
 */
export const BUST_BELOW = 2_000;
/** A bust reload brings the wallet back to the starting grant, at most this often a day. */
export const BUST_RELOADS_PER_DAY = 3;
export const BUST_RELOAD_SECONDS = 24 * 3600;
/** The free chips counted as reloads: the visit top-up and the two reloads (P11.2). */
export const RELOAD_KINDS: ReadonlySet<LedgerKind> = new Set([
	'top_up',
	'reload_daily',
	'reload_bust'
]);
export const CREDIT_KINDS: ReadonlySet<LedgerKind> = new Set([
	'grant',
	'top_up',
	'cash_out',
	'refund',
	'reload_daily',
	'reload_bust',
	'tourney_prize',
	'tourney_refund',
	'tourney_bounty'
]);
export const DEBIT_KINDS: ReadonlySet<LedgerKind> = new Set([
	'buy_in',
	'rebuy',
	'tourney_entry',
	'tourney_reentry',
	'tourney_addon'
]);
export const PLAY_MONEY_NOTICE =
	'Play money only: chips can never be bought, sold or cashed out, and have no value.';

export class InsufficientChips extends Error {
	readonly balance: number;
	readonly amount: number;

	constructor(balance: number, amount: number) {
		super(`You have ${commas(balance)} chips; that needs ${commas(amount)}.`);
		this.balance = balance;
		this.amount = amount;
	}
}

export class UnknownPlayer extends Error {}

/** A reload that is not available now, with the reason in words. */
export class ReloadRefused extends Error {}

export type ReloadKind = 'daily' | 'bust';

/** The free chips a player has had since their starting grant (P11.2). */
export interface Reloads {
	count: number;
	total: number;
}

/** Whether each reload is available, and when it next is (P11.2). */
export interface ReloadState extends Reloads {
	/** Seconds since the epoch the daily bonus is next due; null when it is due now. */
	dailyAt: number | null;
	/** Bust reloads left in the last 24 hours. */
	bustLeft: number;
	/** When the oldest of the last day's bust reloads ages out; null while one is left. */
	bustAt: number | null;
}

/**
 * What play has won or lost: everything the player holds (wallet and wallet tables), less
 * the starting grant and every free chip since (P11.2).
 */
export function netOf(balance: number, chipsInPlay: number, reloaded: number): number {
	return balance + chipsInPlay - STARTING_GRANT - reloaded;
}

/** What a reload of `kind` would pay now, or why it cannot (a {@link ReloadRefused}'s words). */
export function reloadAmount(
	kind: ReloadKind,
	state: ReloadState,
	balance: number,
	chipsInPlay: number
): number | string {
	if (kind === 'daily') {
		return state.dailyAt === null ? DAILY_BONUS : 'You have had today’s bonus.';
	}
	if (balance + chipsInPlay >= BUST_BELOW) {
		return `A reload is for a player with less than ${commas(BUST_BELOW)} chips, at tables included.`;
	}
	if (state.bustLeft <= 0) {
		return `You have had ${BUST_RELOADS_PER_DAY} reloads in the last 24 hours.`;
	}
	return STARTING_GRANT - balance;
}

/** When reloads are due, from the times of the reload entries in the last day. */
function stateOf(
	reloads: Reloads,
	lastDaily: number | null,
	busts: readonly number[],
	now: number
): ReloadState {
	const dailyDue = lastDaily === null ? null : lastDaily + DAILY_BONUS_SECONDS;
	const recent = busts.filter((at) => now - at < BUST_RELOAD_SECONDS).sort((a, b) => a - b);
	const bustLeft = Math.max(0, BUST_RELOADS_PER_DAY - recent.length);
	return {
		...reloads,
		dailyAt: dailyDue === null || dailyDue <= now ? null : dailyDue,
		bustLeft,
		bustAt: bustLeft > 0 ? null : recent[recent.length - BUST_RELOADS_PER_DAY] + BUST_RELOAD_SECONDS
	};
}

export interface Entry {
	kind: LedgerKind;
	/** Positive for chips paid in, negative for chips paid out. */
	amount: number;
	balanceAfter: number;
	tableId: string | null;
	/** Seconds since the epoch. */
	at: number;
}

/** Chips going back from a table to a person's wallet. */
export interface Credit {
	playerId: string;
	amount: number;
	kind: 'cash_out' | 'refund' | 'tourney_prize' | 'tourney_refund' | 'tourney_bounty';
	tableId: string;
}

/** Chips a table hands back: a player who left, or a waiting rebuy that no longer fit. */
export interface Departure {
	playerId: string;
	chips: number;
	bot: boolean;
	/** True when the player left; false for a dropped rebuy. */
	left: boolean;
}

/** What a table owes people for its departures. Bots have no wallet. */
export function creditsFor(tableId: string, departures: Iterable<Departure>): Credit[] {
	const credits: Credit[] = [];
	for (const d of departures) {
		if (d.bot || d.chips <= 0) continue;
		credits.push({
			playerId: d.playerId,
			amount: d.chips,
			kind: d.left ? 'cash_out' : 'refund',
			tableId
		});
	}
	return credits;
}

function check(amount: number, kind: string): void {
	if (!Number.isSafeInteger(amount) || amount <= 0) {
		throw new RangeError(`an amount is a positive whole number of chips, not ${amount}`);
	}
	if (!CREDIT_KINDS.has(kind as LedgerKind) && !DEBIT_KINDS.has(kind as LedgerKind)) {
		throw new RangeError(`unknown ledger entry kind ${JSON.stringify(kind)}`);
	}
}

export interface Wallet {
	/** Pay the starting grant or a due top-up. Returns the balance. */
	visit(playerId: string, now: number): Promise<number>;
	balance(playerId: string): Promise<number>;
	/** Take chips, or throw {@link InsufficientChips}. Returns the balance. */
	debit(
		playerId: string,
		amount: number,
		kind: LedgerKind,
		tableId?: string | null
	): Promise<number>;
	credit(
		playerId: string,
		amount: number,
		kind: LedgerKind,
		tableId?: string | null
	): Promise<number>;
	/** The newest entries first. */
	entries(playerId: string, limit?: number): Promise<Entry[]>;
	/** The free chips so far, and when each reload is next due (P11.2). */
	reloads(playerId: string, now: number): Promise<ReloadState>;
	/**
	 * Pay a reload (P11.2), or throw {@link ReloadRefused}. `chipsInPlay` is what the
	 * player has at wallet tables, for whether they are bust. Returns the balance.
	 */
	reload(playerId: string, kind: ReloadKind, chipsInPlay: number, now: number): Promise<number>;
	/**
	 * Forget a deleted guest's wallet and its entries together (P5D.11). In the
	 * database they go with the guest's row, by ON DELETE CASCADE.
	 */
	erase(playerId: string): Promise<void>;
}

/** Wallets for a server without a database: they last as long as the process. */
export class MemoryWallet implements Wallet {
	private readonly balances = new Map<string, number>();
	private readonly granted = new Map<string, number>();
	private readonly kept = new Map<string, Entry[]>();
	private readonly counted = new Map<string, Reloads>();
	private readonly clock: () => number;

	constructor(clock: () => number = wallClock) {
		this.clock = clock;
	}

	private apply(
		playerId: string,
		amount: number,
		kind: LedgerKind,
		tableId: string | null,
		now: number
	): number {
		const before = this.balances.get(playerId) ?? 0;
		const balance = before + amount;
		if (balance < 0) throw new InsufficientChips(before, -amount);
		this.balances.set(playerId, balance);
		let mine = this.kept.get(playerId);
		if (!mine) this.kept.set(playerId, (mine = []));
		mine.push({ kind, amount, balanceAfter: balance, tableId, at: now });
		if (RELOAD_KINDS.has(kind)) {
			const counted = this.counted.get(playerId) ?? { count: 0, total: 0 };
			this.counted.set(playerId, { count: counted.count + 1, total: counted.total + amount });
		}
		return balance;
	}

	async visit(playerId: string, now: number): Promise<number> {
		const granted = this.granted.get(playerId);
		const balance = this.balances.get(playerId) ?? 0;
		if (granted === undefined) {
			this.granted.set(playerId, now);
			return this.apply(playerId, STARTING_GRANT, 'grant', null, now);
		}
		if (balance < TOP_UP_FLOOR && now - granted >= TOP_UP_SECONDS) {
			this.granted.set(playerId, now);
			return this.apply(playerId, TOP_UP_FLOOR - balance, 'top_up', null, now);
		}
		return balance;
	}

	async balance(playerId: string): Promise<number> {
		return this.balances.get(playerId) ?? 0;
	}

	async debit(playerId: string, amount: number, kind: LedgerKind, tableId: string | null = null) {
		check(amount, kind);
		return this.apply(playerId, -amount, kind, tableId, this.clock());
	}

	async credit(playerId: string, amount: number, kind: LedgerKind, tableId: string | null = null) {
		check(amount, kind);
		return this.apply(playerId, amount, kind, tableId, this.clock());
	}

	async entries(playerId: string, limit = 50): Promise<Entry[]> {
		return [...(this.kept.get(playerId) ?? [])].reverse().slice(0, limit);
	}

	async reloads(playerId: string, now: number): Promise<ReloadState> {
		const mine = this.kept.get(playerId) ?? [];
		const daily = mine.filter((e) => e.kind === 'reload_daily').map((e) => e.at);
		const busts = mine.filter((e) => e.kind === 'reload_bust').map((e) => e.at);
		const counted = this.counted.get(playerId) ?? { count: 0, total: 0 };
		return stateOf(counted, daily.length ? Math.max(...daily) : null, busts, now);
	}

	async reload(playerId: string, kind: ReloadKind, chipsInPlay: number, now: number) {
		const balance = this.balances.get(playerId) ?? 0;
		const amount = reloadAmount(kind, await this.reloads(playerId, now), balance, chipsInPlay);
		if (typeof amount === 'string') throw new ReloadRefused(amount);
		return this.apply(
			playerId,
			amount,
			kind === 'daily' ? 'reload_daily' : 'reload_bust',
			null,
			now
		);
	}

	async erase(playerId: string): Promise<void> {
		this.balances.delete(playerId);
		this.granted.delete(playerId);
		this.kept.delete(playerId);
		this.counted.delete(playerId);
	}
}

/** A database or an open transaction on it. */
export type Executor = Database | Parameters<Parameters<Database['transaction']>[0]>[0];

/**
 * Change a stored balance and record the entry, inside the caller's
 * transaction. The balance changes only if it stays at or above zero, in one
 * statement, so concurrent debits can never overdraw it.
 */
export async function applyEntry(
	tx: Executor,
	playerId: string,
	amount: number,
	kind: LedgerKind,
	tableId: string | null,
	/** When the entry was made, in seconds since the epoch; the database's clock by default. */
	at: number | null = null
): Promise<number> {
	const reload = RELOAD_KINDS.has(kind);
	const updated = await tx
		.update(players)
		.set({
			balance: sql`${players.balance} + ${amount}`,
			...(reload
				? {
						reloadCount: sql`${players.reloadCount} + 1`,
						reloaded: sql`${players.reloaded} + ${amount}`
					}
				: {})
		})
		.where(sql`${players.id} = ${playerId} AND ${players.balance} + ${amount} >= 0`)
		.returning({ balance: players.balance });
	if (!updated.length) {
		const current = await tx
			.select({ balance: players.balance })
			.from(players)
			.where(eq(players.id, playerId));
		if (!current.length) throw new UnknownPlayer(playerId);
		throw new InsufficientChips(current[0].balance, -amount);
	}
	const balance = updated[0].balance;
	await tx.insert(ledgerEntries).values({
		playerId,
		kind,
		amount,
		balanceAfter: balance,
		tableId,
		...(at === null ? {} : { createdAt: sql`to_timestamp(${at})` })
	});
	return balance;
}

/** Wallets in `players.balance` with every change in `ledger_entries`. */
export class DatabaseWallet implements Wallet {
	readonly db: Database;

	constructor(db: Database) {
		this.db = db;
	}

	async visit(playerId: string, now: number): Promise<number> {
		return this.db.transaction(async (tx) => {
			const rows = await tx
				.select({ balance: players.balance, granted: epochOf(players.grantedAt) })
				.from(players)
				.where(eq(players.id, playerId))
				.for('update');
			if (!rows.length) throw new UnknownPlayer(playerId);
			const { balance, granted } = rows[0];
			let kind: LedgerKind;
			let amount: number;
			if (granted === null) {
				[kind, amount] = ['grant', STARTING_GRANT];
			} else if (balance < TOP_UP_FLOOR && now - granted >= TOP_UP_SECONDS) {
				[kind, amount] = ['top_up', TOP_UP_FLOOR - balance];
			} else {
				return balance;
			}
			await tx
				.update(players)
				.set({ grantedAt: sql`to_timestamp(${now})` })
				.where(eq(players.id, playerId));
			return applyEntry(tx, playerId, amount, kind, null);
		});
	}

	async balance(playerId: string): Promise<number> {
		const rows = await this.db
			.select({ balance: players.balance })
			.from(players)
			.where(eq(players.id, playerId));
		if (!rows.length) throw new UnknownPlayer(playerId);
		return rows[0].balance;
	}

	async debit(playerId: string, amount: number, kind: LedgerKind, tableId: string | null = null) {
		check(amount, kind);
		return this.db.transaction((tx) => applyEntry(tx, playerId, -amount, kind, tableId));
	}

	async credit(playerId: string, amount: number, kind: LedgerKind, tableId: string | null = null) {
		check(amount, kind);
		return this.db.transaction((tx) => applyEntry(tx, playerId, amount, kind, tableId));
	}

	async entries(playerId: string, limit = 50): Promise<Entry[]> {
		return this.db
			.select({
				kind: ledgerEntries.kind,
				amount: ledgerEntries.amount,
				balanceAfter: ledgerEntries.balanceAfter,
				tableId: ledgerEntries.tableId,
				at: epochOf(ledgerEntries.createdAt)
			})
			.from(ledgerEntries)
			.where(eq(ledgerEntries.playerId, playerId))
			.orderBy(desc(ledgerEntries.id))
			.limit(limit);
	}

	async reloads(playerId: string, now: number): Promise<ReloadState> {
		return stateIn(this.db, playerId, now);
	}

	async reload(playerId: string, kind: ReloadKind, chipsInPlay: number, now: number) {
		return this.db.transaction(async (tx) => {
			// The row's lock keeps two claims at once from both being paid.
			const rows = await tx
				.select({ balance: players.balance })
				.from(players)
				.where(eq(players.id, playerId))
				.for('update');
			if (!rows.length) throw new UnknownPlayer(playerId);
			const state = await stateIn(tx, playerId, now);
			const amount = reloadAmount(kind, state, rows[0].balance, chipsInPlay);
			if (typeof amount === 'string') throw new ReloadRefused(amount);
			return applyEntry(
				tx,
				playerId,
				amount,
				kind === 'daily' ? 'reload_daily' : 'reload_bust',
				null,
				now
			);
		});
	}

	/** Nothing to do here: the entries go with the guest's row (`PlayerStore.erase`). */
	async erase(): Promise<void> {}
}

/** A player's reloads, from their row and the last day's reload entries. */
async function stateIn(tx: Executor, playerId: string, now: number): Promise<ReloadState> {
	const rows = await tx
		.select({ count: players.reloadCount, total: players.reloaded })
		.from(players)
		.where(eq(players.id, playerId));
	if (!rows.length) throw new UnknownPlayer(playerId);
	const recent = await tx
		.select({ kind: ledgerEntries.kind, at: epochOf(ledgerEntries.createdAt) })
		.from(ledgerEntries)
		.where(
			and(
				eq(ledgerEntries.playerId, playerId),
				inArray(ledgerEntries.kind, ['reload_daily', 'reload_bust']),
				gt(
					ledgerEntries.createdAt,
					sql`to_timestamp(${now - Math.max(DAILY_BONUS_SECONDS, BUST_RELOAD_SECONDS)})`
				)
			)
		);
	const daily = recent.filter((r) => r.kind === 'reload_daily').map((r) => r.at);
	const busts = recent.filter((r) => r.kind === 'reload_bust').map((r) => r.at);
	return stateOf(rows[0], daily.length ? Math.max(...daily) : null, busts, now);
}
