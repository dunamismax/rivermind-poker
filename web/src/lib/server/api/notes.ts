/**
 * Private per-opponent player notes and color tags (P14.2, Q-4).
 *
 * Every note is keyed by `(author_id, target_ref)` where `target_ref` is the opponent's
 * 16-char hex public reference (`publicRef(playerId)`). Notes and tags are strictly private
 * to their author and never visible to the target or anyone else. Erased cleanly in
 * `Site.erase` on author or target deletion (both `author_id` and `target_ref`).
 */
import { and, desc, eq, or, sql } from 'drizzle-orm';
import type { Database } from '../db/index.ts';
import { PLAYER_NOTE_TAGS, playerNotes, type PlayerNoteTag } from '../db/schema.ts';
import { publicRef } from './auth.ts';
import { epochOf } from './time.ts';

export { PLAYER_NOTE_TAGS, type PlayerNoteTag };

/** Maximum length of a private note in Unicode code points. */
export const MAX_NOTE_LENGTH = 500;
/** Maximum notes one player may keep stored. */
export const MAX_NOTES_PER_PLAYER = 2_000;
/** Maximum notes accepted in one bulk-claim import request. */
export const MAX_NOTE_IMPORT = 500;

const PUBLIC_REF_RE = /^[0-9a-f]{16}$/i;

export function isValidPublicRef(value: string): boolean {
	return PUBLIC_REF_RE.test(value);
}

export function normalizePublicRef(value: string): string {
	return value.toLowerCase();
}

export function isPlayerNoteTag(value: unknown): value is PlayerNoteTag {
	return typeof value === 'string' && (PLAYER_NOTE_TAGS as readonly string[]).includes(value);
}

/** One private note as exposed over `/api/notes`. */
export interface PlayerNoteItem {
	ref: string;
	tag: PlayerNoteTag | null;
	note: string;
	/** Seconds since the epoch. */
	updated_at: number;
}

export interface NoteImportInput {
	ref: string;
	tag: PlayerNoteTag | null;
	note: string;
}

export type SetNoteResult =
	{ ok: true; record: PlayerNoteItem | null } | { ok: false; reason: 'full' };

export interface NoteStore {
	/** All notes authored by `authorId`, newest first. */
	list(authorId: string): Promise<PlayerNoteItem[]>;
	/** One note authored by `authorId` about `targetRef`, or null. */
	get(authorId: string, targetRef: string): Promise<PlayerNoteItem | null>;
	/** Create, update, or (when both `tag` is null and `note` is empty) delete a note. */
	set(
		authorId: string,
		targetRef: string,
		tag: PlayerNoteTag | null,
		note: string,
		now: number
	): Promise<SetNoteResult>;
	/** Delete one note authored by `authorId` about `targetRef`. True if it existed. */
	remove(authorId: string, targetRef: string): Promise<boolean>;
	/**
	 * Bulk-claim local guest notes after Google sign-in. Preserves existing server notes by
	 * default (`overwrite = false`) and stops cleanly at {@link MAX_NOTES_PER_PLAYER}.
	 */
	importMany(
		authorId: string,
		items: readonly NoteImportInput[],
		now: number,
		overwrite?: boolean
	): Promise<PlayerNoteItem[]>;
	/** Erase all notes authored by `playerId` or targeting their public ref (`Site.erase`). */
	erase(playerId: string): Promise<void>;
}

/** In-memory private notes for a server without a database. */
export class MemoryNotes implements NoteStore {
	private readonly byAuthor = new Map<string, Map<string, PlayerNoteItem>>();

	async list(authorId: string): Promise<PlayerNoteItem[]> {
		const mine = this.byAuthor.get(authorId);
		if (!mine) return [];
		return [...mine.values()]
			.map((n) => ({ ...n }))
			.sort((a, b) => b.updated_at - a.updated_at || (a.ref < b.ref ? -1 : a.ref > b.ref ? 1 : 0));
	}

	async get(authorId: string, targetRef: string): Promise<PlayerNoteItem | null> {
		const found = this.byAuthor.get(authorId)?.get(normalizePublicRef(targetRef));
		return found ? { ...found } : null;
	}

	async set(
		authorId: string,
		targetRef: string,
		tag: PlayerNoteTag | null,
		note: string,
		now: number
	): Promise<SetNoteResult> {
		const ref = normalizePublicRef(targetRef);
		if (tag === null && note === '') {
			await this.remove(authorId, ref);
			return { ok: true, record: null };
		}
		let mine = this.byAuthor.get(authorId);
		if (!mine) this.byAuthor.set(authorId, (mine = new Map()));
		if (!mine.has(ref) && mine.size >= MAX_NOTES_PER_PLAYER) {
			return { ok: false, reason: 'full' };
		}
		const record: PlayerNoteItem = { ref, tag, note, updated_at: now };
		mine.set(ref, record);
		return { ok: true, record: { ...record } };
	}

	async remove(authorId: string, targetRef: string): Promise<boolean> {
		const ref = normalizePublicRef(targetRef);
		const mine = this.byAuthor.get(authorId);
		if (!mine) return false;
		const deleted = mine.delete(ref);
		if (mine.size === 0) this.byAuthor.delete(authorId);
		return deleted;
	}

	async importMany(
		authorId: string,
		items: readonly NoteImportInput[],
		now: number,
		overwrite = false
	): Promise<PlayerNoteItem[]> {
		let mine = this.byAuthor.get(authorId);
		if (!mine) this.byAuthor.set(authorId, (mine = new Map()));
		const selfRef = publicRef(authorId);
		for (const item of items) {
			const ref = normalizePublicRef(item.ref);
			if (ref === selfRef) continue;
			if (item.tag === null && item.note === '') continue;
			const exists = mine.has(ref);
			if (exists && !overwrite) continue;
			if (!exists && mine.size >= MAX_NOTES_PER_PLAYER) break;
			mine.set(ref, { ref, tag: item.tag, note: item.note, updated_at: now });
		}
		return this.list(authorId);
	}

	async erase(playerId: string): Promise<void> {
		this.byAuthor.delete(playerId);
		const ref = publicRef(playerId);
		for (const [author, mine] of this.byAuthor) {
			mine.delete(ref);
			if (mine.size === 0) this.byAuthor.delete(author);
		}
	}
}

/** Private notes in PostgreSQL (`player_notes`). */
export class DatabaseNotes implements NoteStore {
	readonly db: Database;

	constructor(db: Database) {
		this.db = db;
	}

	async list(authorId: string): Promise<PlayerNoteItem[]> {
		const rows = await this.db
			.select({
				ref: playerNotes.targetRef,
				tag: playerNotes.tag,
				note: playerNotes.note,
				updatedAt: epochOf(playerNotes.updatedAt)
			})
			.from(playerNotes)
			.where(eq(playerNotes.authorId, authorId))
			.orderBy(desc(playerNotes.updatedAt), playerNotes.targetRef);
		return rows.map((r) => ({
			ref: r.ref,
			tag: r.tag,
			note: r.note,
			updated_at: r.updatedAt ?? 0
		}));
	}

	async get(authorId: string, targetRef: string): Promise<PlayerNoteItem | null> {
		const ref = normalizePublicRef(targetRef);
		const [row] = await this.db
			.select({
				ref: playerNotes.targetRef,
				tag: playerNotes.tag,
				note: playerNotes.note,
				updatedAt: epochOf(playerNotes.updatedAt)
			})
			.from(playerNotes)
			.where(and(eq(playerNotes.authorId, authorId), eq(playerNotes.targetRef, ref)));
		return row
			? { ref: row.ref, tag: row.tag, note: row.note, updated_at: row.updatedAt ?? 0 }
			: null;
	}

	async set(
		authorId: string,
		targetRef: string,
		tag: PlayerNoteTag | null,
		note: string,
		now: number
	): Promise<SetNoteResult> {
		const ref = normalizePublicRef(targetRef);
		if (tag === null && note === '') {
			await this.remove(authorId, ref);
			return { ok: true, record: null };
		}
		const existing = await this.get(authorId, ref);
		if (!existing) {
			const countRes = await this.db.execute<{ n: number }>(
				sql`SELECT count(*)::int AS n FROM player_notes WHERE author_id = ${authorId}`
			);
			if ((countRes.rows[0]?.n ?? 0) >= MAX_NOTES_PER_PLAYER) {
				return { ok: false, reason: 'full' };
			}
		}
		const updatedAt = new Date(now * 1000);
		await this.db
			.insert(playerNotes)
			.values({
				authorId,
				targetRef: ref,
				tag,
				note,
				createdAt: updatedAt,
				updatedAt
			})
			.onConflictDoUpdate({
				target: [playerNotes.authorId, playerNotes.targetRef],
				set: { tag, note, updatedAt }
			});
		return { ok: true, record: { ref, tag, note, updated_at: now } };
	}

	async remove(authorId: string, targetRef: string): Promise<boolean> {
		const ref = normalizePublicRef(targetRef);
		const gone = await this.db
			.delete(playerNotes)
			.where(and(eq(playerNotes.authorId, authorId), eq(playerNotes.targetRef, ref)))
			.returning({ ref: playerNotes.targetRef });
		return gone.length > 0;
	}

	async importMany(
		authorId: string,
		items: readonly NoteImportInput[],
		now: number,
		overwrite = false
	): Promise<PlayerNoteItem[]> {
		const selfRef = publicRef(authorId);
		const existing = new Set((await this.list(authorId)).map((r) => r.ref));
		let count = existing.size;
		const updatedAt = new Date(now * 1000);
		const toWrite: { ref: string; tag: PlayerNoteTag | null; note: string }[] = [];
		const seen = new Set<string>();
		for (const item of items) {
			const ref = normalizePublicRef(item.ref);
			if (ref === selfRef || seen.has(ref)) continue;
			if (item.tag === null && item.note === '') continue;
			seen.add(ref);
			const has = existing.has(ref);
			if (has && !overwrite) continue;
			if (!has) {
				if (count >= MAX_NOTES_PER_PLAYER) break;
				count += 1;
			}
			toWrite.push({ ref, tag: item.tag, note: item.note });
		}
		if (toWrite.length) {
			const values = toWrite.map((r) => ({
				authorId,
				targetRef: r.ref,
				tag: r.tag,
				note: r.note,
				createdAt: updatedAt,
				updatedAt
			}));
			if (overwrite) {
				await this.db
					.insert(playerNotes)
					.values(values)
					.onConflictDoUpdate({
						target: [playerNotes.authorId, playerNotes.targetRef],
						set: {
							tag: sql`excluded.tag`,
							note: sql`excluded.note`,
							updatedAt: sql`excluded.updated_at`
						}
					});
			} else {
				await this.db
					.insert(playerNotes)
					.values(values)
					.onConflictDoNothing({ target: [playerNotes.authorId, playerNotes.targetRef] });
			}
		}
		return this.list(authorId);
	}

	async erase(playerId: string): Promise<void> {
		const ref = publicRef(playerId);
		await this.db
			.delete(playerNotes)
			.where(or(eq(playerNotes.authorId, playerId), eq(playerNotes.targetRef, ref)));
	}
}
