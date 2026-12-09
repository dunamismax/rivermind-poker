/**
 * Accounts (P11.1): a guest who signs in with Google (or, in the app, Apple: D-42) keeps playing as the same
 * player, now reachable from any device that signs in with that Google account.
 *
 * An account is a link from a provider's account number (Google's `sub`) to one
 * player, the row in `players` that already holds a guest's wallet, hands and
 * stats. Signing in on a device where the guest has no account yet links that
 * guest: nothing moves, the guest simply becomes the account (D-1: no chips change
 * hands). A device whose guest is someone else signs in as the account and leaves
 * its own guest as it was: two players are never merged. Sessions stay the signed
 * `rm_session` cookie of P4.1, naming the account's player, so every client, the
 * sockets and voice work unchanged.
 *
 * Usernames are chosen by people with an account. Guests keep their random handles,
 * which always hold a space, so a username, which never does, can be told from one.
 * A username is the player's handle: what others see at tables and in hands.
 */
import { createHmac } from 'node:crypto';
import { and, eq, isNull } from 'drizzle-orm';
import type { Database } from '../db/index.ts';
import { playerAccounts, players } from '../db/schema.ts';
import { sameText, type Secret } from './auth.ts';
import { handleAllowed } from './safety.ts';

export const PROVIDERS = ['google', 'apple'] as const;
export type Provider = (typeof PROVIDERS)[number];

export const USERNAME_MIN = 3;
export const USERNAME_MAX = 20;
/** Days between two changes of username; the first choice, and changes of case alone, are free. */
export const USERNAME_COOLDOWN_DAYS = 30;
export const USERNAME_COOLDOWN_SECONDS = USERNAME_COOLDOWN_DAYS * 24 * 3600;

/** Words a username may not be, nor start with before a digit or an underscore, so nobody passes for staff, a bot or a guest. */
const RESERVED_NAMES = [
	'bot',
	'deleted',
	'former',
	'guest',
	'mod',
	'official',
	'root',
	'staff',
	'support',
	'system'
];
/** Words a username may not hold anywhere. */
const RESERVED_WORDS = ['rivermind', 'admin', 'moderator'];

/** Why a username is refused, in the words the page and the app show; null when it may be used. */
export function usernameProblem(name: string): string | null {
	if (name.length < USERNAME_MIN || name.length > USERNAME_MAX) {
		return `A username has ${USERNAME_MIN} to ${USERNAME_MAX} characters.`;
	}
	if (!/^[A-Za-z][A-Za-z0-9_]*$/.test(name)) {
		return 'A username starts with a letter and has only letters, digits and underscores.';
	}
	if (name.includes('__') || name.endsWith('_')) {
		return 'A username cannot end with an underscore or have two in a row.';
	}
	const lower = name.toLowerCase();
	if (
		RESERVED_NAMES.some((word) => lower === word || new RegExp(`^${word}[0-9_]`).test(lower)) ||
		RESERVED_WORDS.some((word) => lower.includes(word))
	) {
		return 'That username is reserved. Try another.';
	}
	if (!handleAllowed(name) || !handleAllowed(name.replaceAll('_', ' '))) {
		return 'That username is not allowed. Try another.';
	}
	return null;
}

/** When a player with this record may next change their username, or null when they may now. */
export function usernameChangeAt(changedAt: number | null | undefined, now: number): number | null {
	if (changedAt === null || changedAt === undefined) return null;
	const at = changedAt + USERNAME_COOLDOWN_SECONDS;
	return at > now ? at : null;
}

// Signed values: the sign-in's state cookie and the app's hand-off code.

function mac(secret: Secret, purpose: string, payload: string): string {
	return createHmac('sha256', secret).update(`${purpose}:${payload}`, 'utf8').digest('base64url');
}

/** `payload` as JSON, signed for one purpose, valid until `expires` (seconds since the epoch). */
export function seal(secret: Secret, purpose: string, payload: object, expires: number): string {
	const body = Buffer.from(
		JSON.stringify({ ...payload, exp: Math.floor(expires) }),
		'utf8'
	).toString('base64url');
	return `${body}.${mac(secret, purpose, body)}`;
}

/** The payload {@link seal} signed for `purpose`, or null when forged, for another purpose or expired. */
export function unseal(
	secret: Secret,
	purpose: string,
	value: unknown,
	now: number
): Record<string, unknown> | null {
	if (typeof value !== 'string' || value.length > 2000) return null;
	const dot = value.indexOf('.');
	if (dot < 1) return null;
	const body = value.slice(0, dot);
	if (!sameText(value.slice(dot + 1), mac(secret, purpose, body))) return null;
	try {
		const payload = JSON.parse(Buffer.from(body, 'base64url').toString('utf8')) as unknown;
		if (typeof payload !== 'object' || payload === null || Array.isArray(payload)) return null;
		const record = payload as Record<string, unknown>;
		return typeof record.exp === 'number' && record.exp >= now ? record : null;
	} catch {
		return null;
	}
}

/** Where a sign-in may send the browser back to: a path on this site, and nothing else. */
export function safeReturn(value: string | null | undefined): string {
	if (
		typeof value !== 'string' ||
		value.length > 200 ||
		!/^\/(?![/\\])[A-Za-z0-9\-._~/?=&%]*$/.test(value)
	) {
		return '/profile';
	}
	return value;
}

// The links themselves.

export interface Account {
	provider: Provider;
	/** When the account was made, in seconds since the epoch. */
	since: number;
}

export interface AccountStore {
	/** The player an identity signs in as, or null when it has no account yet. */
	find(provider: Provider, subject: string): Promise<string | null>;
	/**
	 * Make `playerId` the account of an identity. False, and nothing changed, when the
	 * identity already has an account or the player already is one.
	 */
	link(
		playerId: string,
		provider: Provider,
		subject: string,
		token?: string | null
	): Promise<boolean>;
	/** Keep a newer refresh token for an account (Apple's, D-42); no change for none. */
	keepToken(provider: Provider, subject: string, token: string | null): Promise<void>;
	/** The account's provider and refresh token, read before it is deleted to revoke the sign-in. */
	token(playerId: string): Promise<{ provider: Provider; token: string } | null>;
	/** The account a player is, or null for a guest. */
	of(playerId: string): Promise<Account | null>;
	/** Forget a player's account, as deleting them does: the identity can sign in afresh. */
	unlink(playerId: string): Promise<void>;
}

export class MemoryAccounts implements AccountStore {
	private readonly bySubject = new Map<string, string>();
	private readonly byPlayer = new Map<string, Account & { key: string; token: string | null }>();
	private readonly clock: () => number;

	constructor(clock: () => number) {
		this.clock = clock;
	}

	async find(provider: Provider, subject: string): Promise<string | null> {
		return this.bySubject.get(`${provider}:${subject}`) ?? null;
	}

	async link(
		playerId: string,
		provider: Provider,
		subject: string,
		token: string | null = null
	): Promise<boolean> {
		const key = `${provider}:${subject}`;
		if (this.bySubject.has(key) || this.byPlayer.has(playerId)) return false;
		this.bySubject.set(key, playerId);
		this.byPlayer.set(playerId, { provider, since: this.clock(), key, token });
		return true;
	}

	async keepToken(provider: Provider, subject: string, token: string | null): Promise<void> {
		const playerId = this.bySubject.get(`${provider}:${subject}`);
		const account = playerId ? this.byPlayer.get(playerId) : undefined;
		if (account && token) account.token = token;
	}

	async token(playerId: string): Promise<{ provider: Provider; token: string } | null> {
		const account = this.byPlayer.get(playerId);
		return account?.token ? { provider: account.provider, token: account.token } : null;
	}

	async of(playerId: string): Promise<Account | null> {
		const account = this.byPlayer.get(playerId);
		return account ? { provider: account.provider, since: account.since } : null;
	}

	async unlink(playerId: string): Promise<void> {
		const account = this.byPlayer.get(playerId);
		if (!account) return;
		this.bySubject.delete(account.key);
		this.byPlayer.delete(playerId);
	}
}

export class DatabaseAccounts implements AccountStore {
	readonly db: Database;

	constructor(db: Database) {
		this.db = db;
	}

	async find(provider: Provider, subject: string): Promise<string | null> {
		const rows = await this.db
			.select({ playerId: playerAccounts.playerId })
			.from(playerAccounts)
			.innerJoin(players, eq(players.id, playerAccounts.playerId))
			.where(
				and(
					eq(playerAccounts.provider, provider),
					eq(playerAccounts.subject, subject),
					isNull(players.deletedAt)
				)
			);
		return rows[0]?.playerId ?? null;
	}

	async link(
		playerId: string,
		provider: Provider,
		subject: string,
		token: string | null = null
	): Promise<boolean> {
		const made = await this.db
			.insert(playerAccounts)
			.values({ provider, subject, playerId, token })
			.onConflictDoNothing()
			.returning({ playerId: playerAccounts.playerId });
		return made.length > 0;
	}

	async keepToken(provider: Provider, subject: string, token: string | null): Promise<void> {
		if (!token) return;
		await this.db
			.update(playerAccounts)
			.set({ token })
			.where(and(eq(playerAccounts.provider, provider), eq(playerAccounts.subject, subject)));
	}

	async token(playerId: string): Promise<{ provider: Provider; token: string } | null> {
		const rows = await this.db
			.select({ provider: playerAccounts.provider, token: playerAccounts.token })
			.from(playerAccounts)
			.where(eq(playerAccounts.playerId, playerId));
		const row = rows[0];
		return row?.token ? { provider: row.provider, token: row.token } : null;
	}

	async of(playerId: string): Promise<Account | null> {
		const rows = await this.db
			.select({ provider: playerAccounts.provider, since: playerAccounts.createdAt })
			.from(playerAccounts)
			.where(eq(playerAccounts.playerId, playerId));
		return rows.length
			? { provider: rows[0].provider, since: rows[0].since.getTime() / 1000 }
			: null;
	}

	async unlink(playerId: string): Promise<void> {
		await this.db.delete(playerAccounts).where(eq(playerAccounts.playerId, playerId));
	}
}
