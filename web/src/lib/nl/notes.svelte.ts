// Reactive client store for private per-opponent player notes and 6 color tags (P14.2, Q-4).
//
// Signed-in accounts sync with `/api/notes` (`GET`/`PUT`/`DELETE`) and automatically
// bulk-import any local guest notes via `POST /api/notes/import` on Google sign-in.
// Guests persist notes in `localStorage` (`GUEST_NOTES_KEY`). Remembered opponent names
// (`NOTE_NAMES_KEY`) also let `HandReplay.svelte` show color tags on finished hands.

import { deletePlayerNote, fetchNotes, importPlayerNotes, savePlayerNote } from './api.ts';
import {
	clampNoteText,
	GUEST_NOTES_KEY,
	isValidPublicRef,
	NOTE_NAMES_KEY,
	normalizePublicRef,
	readGuestNotes,
	readNoteNames,
	toImportPayload,
	writeGuestNotes,
	writeNoteNames,
	type PlayerNoteRecord,
	type PlayerNoteTag,
	type StorageLike
} from './notes.ts';

function defaultStorage(): StorageLike | null {
	try {
		return globalThis.localStorage ?? null;
	} catch {
		return null;
	}
}

export interface PlayerNotesOptions {
	storage?: StorageLike | null;
	fetcher?: typeof fetch;
	now?: () => number;
}

export class PlayerNotesStore {
	byRef = $state<Record<string, PlayerNoteRecord>>({});
	signedIn = $state(false);
	loaded = $state(false);
	names = $state<Record<string, string>>({});

	#storage: StorageLike | null;
	#fetch: typeof fetch;
	#now: () => number;

	constructor(options: PlayerNotesOptions = {}) {
		this.#storage = options.storage === undefined ? defaultStorage() : options.storage;
		this.#fetch = options.fetcher ?? ((...args) => fetch(...args));
		this.#now = options.now ?? (() => Math.floor(Date.now() / 1000));
		this.byRef = readGuestNotes(this.#storage);
		this.names = readNoteNames(this.#storage);
	}

	/**
	 * Load notes for the active session. When `signedIn` is true, any local guest notes
	 * in `localStorage` are imported into the account via `POST /api/notes/import`
	 * (preserving existing server notes) and then cleared from guest storage.
	 */
	async sync(signedIn: boolean, fetcher: typeof fetch = this.#fetch): Promise<void> {
		this.signedIn = signedIn;
		this.names = readNoteNames(this.#storage);
		if (!signedIn) {
			this.byRef = readGuestNotes(this.#storage);
			this.loaded = true;
			return;
		}
		const localGuest = readGuestNotes(this.#storage);
		const payload = toImportPayload(localGuest);
		let list: PlayerNoteRecord[];
		if (payload.length > 0) {
			list = await importPlayerNotes(payload, false, fetcher);
			writeGuestNotes(this.#storage, {});
		} else {
			list = await fetchNotes(fetcher);
		}
		const next: Record<string, PlayerNoteRecord> = {};
		for (const item of list) next[item.ref] = item;
		this.byRef = next;
		this.loaded = true;
	}

	/** Look up a private note by 16-char hex public reference. */
	get(ref: string | null | undefined): PlayerNoteRecord | null {
		if (!isValidPublicRef(ref)) return null;
		return this.byRef[normalizePublicRef(ref)] ?? null;
	}

	/** Look up a private note by remembered display name (for Hand Replay rows without `ref`). */
	getByName(name: string | null | undefined): PlayerNoteRecord | null {
		if (!name) return null;
		const ref = this.names[name.trim().toLowerCase()];
		return ref ? (this.byRef[ref] ?? null) : null;
	}

	/** Look up the note for a table or replay seat (never bots, never the viewer themself). */
	forSeat(seat: {
		ref?: string | null;
		name: string;
		kind: string;
		you?: boolean;
	}): PlayerNoteRecord | null {
		if (seat.kind !== 'human' || seat.you) return null;
		return this.get(seat.ref) ?? this.getByName(seat.name);
	}

	/** Remember a human seat's `ref <-> name` link for Hand Replay tag display. */
	rememberName(ref: string | null | undefined, name: string | null | undefined): void {
		if (!isValidPublicRef(ref) || !name?.trim()) return;
		const key = name.trim().toLowerCase();
		const normalized = normalizePublicRef(ref);
		if (this.names[key] === normalized) return;
		const next = { ...this.names, [key]: normalized };
		this.names = next;
		writeNoteNames(this.#storage, next);
	}

	/** Save or update a private note & color tag; deletes cleanly if both are empty. */
	async save(
		ref: string,
		tag: PlayerNoteTag | null,
		rawNote: string,
		name?: string | null,
		fetcher: typeof fetch = this.#fetch
	): Promise<PlayerNoteRecord | null> {
		if (!isValidPublicRef(ref)) throw new Error('Invalid player reference.');
		const normalized = normalizePublicRef(ref);
		const note = clampNoteText(rawNote.trim());
		if (name) this.rememberName(normalized, name);
		if (tag === null && note === '') {
			await this.remove(normalized, fetcher);
			return null;
		}
		let saved: PlayerNoteRecord | null;
		if (this.signedIn) {
			saved = await savePlayerNote(normalized, tag, note, fetcher);
		} else {
			saved = { ref: normalized, tag, note, updated_at: this.#now() };
		}
		if (saved) {
			const next = { ...this.byRef, [normalized]: saved };
			this.byRef = next;
			if (!this.signedIn) writeGuestNotes(this.#storage, next);
		} else {
			const next = { ...this.byRef };
			delete next[normalized];
			this.byRef = next;
			if (!this.signedIn) writeGuestNotes(this.#storage, next);
		}
		return saved;
	}

	/** Delete a private note & color tag for `ref`. */
	async remove(ref: string, fetcher: typeof fetch = this.#fetch): Promise<void> {
		if (!isValidPublicRef(ref)) return;
		const normalized = normalizePublicRef(ref);
		if (this.signedIn) {
			await deletePlayerNote(normalized, fetcher);
		}
		if (normalized in this.byRef) {
			const next = { ...this.byRef };
			delete next[normalized];
			this.byRef = next;
			if (!this.signedIn) writeGuestNotes(this.#storage, next);
		}
	}

	/** Clear local guest notes & name cache (e.g., on guest/account deletion). */
	clearLocal(): void {
		this.byRef = {};
		this.names = {};
		this.signedIn = false;
		this.loaded = false;
		try {
			this.#storage?.removeItem(GUEST_NOTES_KEY);
			this.#storage?.removeItem(NOTE_NAMES_KEY);
		} catch {
			// Ignore storage errors.
		}
	}
}

export const playerNotes = new PlayerNotesStore();
