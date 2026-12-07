// Private per-opponent player notes and 6 color tags (P14.2, Q-4).
//
// Notes are keyed by the opponent's 16-char hex public reference (`SeatInfo.ref`),
// strictly private to their author, and never visible to the target or anyone else.
// Pure helpers live here so they are unit-tested without browser or DOM globals;
// `notes.svelte.ts` wraps them in a reactive Svelte 5 store backed by `/api/notes`
// for signed-in accounts and `localStorage` for guests.

export const PLAYER_NOTE_TAGS = ['tag', 'lag', 'nit', 'station', 'maniac', 'friend'] as const;
export type PlayerNoteTag = (typeof PLAYER_NOTE_TAGS)[number];

/** Maximum private note length in Unicode code points (matches server `MAX_NOTE_LENGTH`). */
export const MAX_NOTE_LENGTH = 500;
/** Maximum notes sent in one guest-to-account import batch (matches server `MAX_NOTE_IMPORT`). */
export const MAX_NOTE_IMPORT = 500;

export const GUEST_NOTES_KEY = 'rivermind.playerNotes.v1';
export const NOTE_NAMES_KEY = 'rivermind.noteNames.v1';

const PUBLIC_REF_RE = /^[0-9a-f]{16}$/i;
/** Matches a chosen custom username (3..20 letters/digits/underscore, starts with letter). */
const NAMED_ACCOUNT_RE = /^[A-Za-z][A-Za-z0-9_]{2,19}$/;

export interface PlayerNoteRecord {
	ref: string;
	tag: PlayerNoteTag | null;
	note: string;
	/** Seconds since the epoch. */
	updated_at: number;
}

export interface NoteImportItem {
	ref: string;
	tag: PlayerNoteTag | null;
	note: string;
}

export interface NoteTagMeta {
	id: PlayerNoteTag;
	label: string;
	description: string;
	/** Solid swatch dot on dark surfaces. */
	dotClass: string;
	/** Accent bar / indicator on seat plate. */
	barClass: string;
	/** WCAG 2.2 AA badge pill for replay & popovers. */
	badgeClass: string;
}

export const NOTE_TAG_META: Readonly<Record<PlayerNoteTag, NoteTagMeta>> = {
	tag: {
		id: 'tag',
		label: 'TAG',
		description: 'Tight-aggressive regular',
		dotClass: 'bg-blue-light',
		barClass: 'bg-blue-light',
		badgeClass: 'border-blue bg-blue-deep text-blue-light'
	},
	lag: {
		id: 'lag',
		label: 'LAG',
		description: 'Loose-aggressive player',
		dotClass: 'bg-amber',
		barClass: 'bg-amber',
		badgeClass: 'border-amber bg-amber-deep text-gold-light'
	},
	nit: {
		id: 'nit',
		label: 'Nit',
		description: 'Very tight player',
		dotClass: 'bg-paper-shade',
		barClass: 'bg-paper-shade',
		badgeClass: 'border-dusk bg-slate text-paper'
	},
	station: {
		id: 'station',
		label: 'Station',
		description: 'Calling station',
		dotClass: 'bg-violet-light',
		barClass: 'bg-violet-light',
		badgeClass: 'border-violet bg-violet-deep text-violet-light'
	},
	maniac: {
		id: 'maniac',
		label: 'Maniac',
		description: 'Hyper-aggressive player',
		dotClass: 'bg-red-light',
		barClass: 'bg-red-light',
		badgeClass: 'border-red bg-red-deep text-red-light'
	},
	friend: {
		id: 'friend',
		label: 'Friend',
		description: 'Friendly regular',
		dotClass: 'bg-green-light',
		barClass: 'bg-green-light',
		badgeClass: 'border-green bg-green-deep text-green-light'
	}
};

export type StorageLike = Pick<globalThis.Storage, 'getItem' | 'setItem' | 'removeItem'>;

export function isValidPublicRef(value: string | null | undefined): value is string {
	return typeof value === 'string' && PUBLIC_REF_RE.test(value.trim());
}

export function normalizePublicRef(value: string): string {
	return value.trim().toLowerCase();
}

export function isPlayerNoteTag(value: unknown): value is PlayerNoteTag {
	return typeof value === 'string' && (PLAYER_NOTE_TAGS as readonly string[]).includes(value);
}

/** True when a seat's display name is a custom account username (not a guest handle with spaces). */
export function isNamedAccount(name: string | null | undefined): boolean {
	return typeof name === 'string' && NAMED_ACCOUNT_RE.test(name.trim());
}

/** Unicode code point length (matches server `[...note].length`). */
export function noteCharCount(text: string): number {
	return [...text].length;
}

/** Clamp a note to `MAX_NOTE_LENGTH` Unicode code points. */
export function clampNoteText(text: string): string {
	const chars = [...text];
	return chars.length <= MAX_NOTE_LENGTH ? text : chars.slice(0, MAX_NOTE_LENGTH).join('');
}

/** Clean and normalize an unknown note entry, returning null if invalid or empty. */
export function sanitizeNoteRecord(raw: unknown): PlayerNoteRecord | null {
	if (typeof raw !== 'object' || raw === null || Array.isArray(raw)) return null;
	const obj = raw as Record<string, unknown>;
	if (typeof obj.ref !== 'string' || !isValidPublicRef(obj.ref)) return null;
	const ref = normalizePublicRef(obj.ref);
	const tag = isPlayerNoteTag(obj.tag) ? obj.tag : null;
	const note = typeof obj.note === 'string' ? clampNoteText(obj.note) : '';
	if (tag === null && note === '') return null;
	const updated_at =
		typeof obj.updated_at === 'number' && Number.isFinite(obj.updated_at) ? obj.updated_at : 0;
	return { ref, tag, note, updated_at };
}

/** Read guest notes from localStorage cleanly, ignoring malformed entries. */
export function readGuestNotes(storage: StorageLike | null): Record<string, PlayerNoteRecord> {
	if (!storage) return {};
	try {
		const raw = storage.getItem(GUEST_NOTES_KEY);
		if (!raw) return {};
		const parsed: unknown = JSON.parse(raw);
		const list = Array.isArray(parsed)
			? parsed
			: typeof parsed === 'object' && parsed !== null
				? Object.values(parsed as Record<string, unknown>)
				: [];
		const out: Record<string, PlayerNoteRecord> = {};
		for (const item of list) {
			const clean = sanitizeNoteRecord(item);
			if (clean) out[clean.ref] = clean;
		}
		return out;
	} catch {
		return {};
	}
}

/** Persist guest notes to localStorage, removing the key when empty. */
export function writeGuestNotes(
	storage: StorageLike | null,
	notes: Readonly<Record<string, PlayerNoteRecord>>
): void {
	if (!storage) return;
	const list = Object.values(notes).filter((n) => n.tag !== null || n.note !== '');
	try {
		if (list.length === 0) storage.removeItem(GUEST_NOTES_KEY);
		else storage.setItem(GUEST_NOTES_KEY, JSON.stringify(list));
	} catch {
		// Ignore quota / restricted-storage errors.
	}
}

/** Read remembered `lowercasedName -> ref` map for Hand Replay tag lookup. */
export function readNoteNames(storage: StorageLike | null): Record<string, string> {
	if (!storage) return {};
	try {
		const raw = storage.getItem(NOTE_NAMES_KEY);
		if (!raw) return {};
		const parsed: unknown = JSON.parse(raw);
		if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) return {};
		const out: Record<string, string> = {};
		for (const [name, ref] of Object.entries(parsed as Record<string, unknown>)) {
			if (typeof name === 'string' && name.trim() && isValidPublicRef(ref as string)) {
				out[name.toLowerCase()] = normalizePublicRef(ref as string);
			}
		}
		return out;
	} catch {
		return {};
	}
}

/** Persist remembered `lowercasedName -> ref` map, bounded to the newest 500 entries. */
export function writeNoteNames(
	storage: StorageLike | null,
	names: Readonly<Record<string, string>>
): void {
	if (!storage) return;
	try {
		const entries = Object.entries(names);
		if (entries.length === 0) {
			storage.removeItem(NOTE_NAMES_KEY);
			return;
		}
		const trimmed = entries.length > 500 ? Object.fromEntries(entries.slice(-500)) : names;
		storage.setItem(NOTE_NAMES_KEY, JSON.stringify(trimmed));
	} catch {
		// Ignore storage errors.
	}
}

/** Build the payload array for `POST /api/notes/import` from local guest notes. */
export function toImportPayload(
	notes: Readonly<Record<string, PlayerNoteRecord>>
): NoteImportItem[] {
	return Object.values(notes)
		.filter((n) => isValidPublicRef(n.ref) && (n.tag !== null || n.note !== ''))
		.sort((a, b) => b.updated_at - a.updated_at)
		.slice(0, MAX_NOTE_IMPORT)
		.map(({ ref, tag, note }) => ({
			ref: normalizePublicRef(ref),
			tag,
			note: clampNoteText(note)
		}));
}

/** Short tooltip text summarizing an opponent's private tag and/or note. */
export function noteTooltip(record: PlayerNoteRecord | null): string | null {
	if (!record) return null;
	const label = record.tag ? NOTE_TAG_META[record.tag].label : null;
	const text = record.note.trim();
	if (label && text) return `${label}: ${text}`;
	if (label) return `${label} (${NOTE_TAG_META[record.tag!].description})`;
	return text || null;
}
