// A deal anyone can verify (P7.9): commit and reveal. Safe for browsers.
//
// When a hand is dealt, the server draws a secret 16-byte salt for each of the
// deck's 52 places and commits to the deck with
//
//   leaf[k]    = SHA-256("rivermind-deal-v1:" + k + ":" + card + ":" + salt[k])
//   commitment = SHA-256(leaf[0] + ":" + leaf[1] + ":" + … + ":" + leaf[51])
//
// (hex digests, cards as text such as "As"). Every seat sees the commitment for as
// long as the hand is on the table. After the hand, a player's hand history gives
// all 52 leaves and opens only the places they were allowed to see: their own hole
// cards, the board dealt and the hands shown. An opened place shows that card was
// fixed in the deck from the deal on; an unopened leaf reveals nothing, since its
// salt is secret. docs/fairness.md explains the design and the command that checks
// a hand without this page.

import type { Card, DealProof, HandDetail } from './protocol-v2.ts';

export const DEAL_DOMAIN = 'rivermind-deal-v1';

/** What a place's leaf hashes. */
export function leafText(place: number, card: string, salt: string): string {
	return `${DEAL_DOMAIN}:${place}:${card}:${salt}`;
}

/** What the commitment hashes: the 52 leaves, joined. */
export function rootText(leaves: readonly string[]): string {
	return leaves.join(':');
}

/** SHA-256 of a text's UTF-8 bytes, as lowercase hex, with Web Crypto. */
export async function sha256Hex(text: string): Promise<string> {
	const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text));
	return [...new Uint8Array(digest)].map((b) => b.toString(16).padStart(2, '0')).join('');
}

export interface DealCheck {
	/** The 52 leaves hash to the commitment. */
	readonly commitment: boolean;
	/** Places whose opened card and salt hash to their leaf. */
	readonly matched: number[];
	/** Places whose opening does not match its leaf. */
	readonly mismatched: number[];
	/** Cards the hand shows that the proof does not open, or opens as a different card. */
	readonly unproved: string[];
	/** Whether everything checked. */
	readonly ok: boolean;
}

const HEX64 = /^[0-9a-f]{64}$/;

/**
 * Check a deal's proof: that its leaves make its commitment, that each opened card
 * and salt make its leaf, and that every card in `cards` (what the hand shows the
 * viewer) is opened.
 */
export async function checkDeal(
	proof: DealProof,
	cards: readonly string[],
	sha256: (text: string) => Promise<string> = sha256Hex
): Promise<DealCheck> {
	const wellFormed =
		HEX64.test(proof.commitment) &&
		proof.leaves.length === 52 &&
		proof.leaves.every((leaf) => HEX64.test(leaf));
	const commitment = wellFormed && (await sha256(rootText(proof.leaves))) === proof.commitment;
	const matched: number[] = [];
	const mismatched: number[] = [];
	for (const { place, card, salt } of proof.opened) {
		const leaf = proof.leaves[place];
		if (leaf !== undefined && (await sha256(leafText(place, card, salt))) === leaf)
			matched.push(place);
		else mismatched.push(place);
	}
	const proved = new Set(proof.opened.filter((o) => matched.includes(o.place)).map((o) => o.card));
	const unproved = cards.filter((c) => !proved.has(c));
	return {
		commitment,
		matched,
		mismatched,
		unproved,
		ok: commitment && mismatched.length === 0 && unproved.length === 0 && matched.length > 0
	};
}

// The commitments this browser saw at the tables, so a hand's history can say
// whether it is the one shown when the hand was dealt. Kept in localStorage, the
// newest 500.

const SEEN_KEY = 'rivermind.deals';
const SEEN_LIMIT = 500;

function seenDeals(): Record<string, string> {
	try {
		const value = JSON.parse(localStorage.getItem(SEEN_KEY) ?? '{}') as unknown;
		return value && typeof value === 'object' ? (value as Record<string, string>) : {};
	} catch {
		return {};
	}
}

/** Remember the commitment shown for a table's hand. */
export function rememberDeal(tableId: string, handNo: number, commitment: string): void {
	try {
		const seen = seenDeals();
		const key = `${tableId}#${handNo}`;
		if (seen[key] === commitment) return;
		delete seen[key];
		seen[key] = commitment;
		const keys = Object.keys(seen);
		for (const old of keys.slice(0, Math.max(0, keys.length - SEEN_LIMIT))) delete seen[old];
		localStorage.setItem(SEEN_KEY, JSON.stringify(seen));
	} catch {
		// Storage may be full or turned off; the check then says the browser did not see it.
	}
}

/** The commitment this browser saw for a table's hand, if it saw one. */
export function seenDeal(tableId: string, handNo: number): string | null {
	return seenDeals()[`${tableId}#${handNo}`] ?? null;
}

const RANK_TEXT = '23456789TJQKA';

/** A protocol card as text, such as `As`, the form the deal hashes. */
export function cardText(card: Card): string {
	return RANK_TEXT[card.rank - 2] + card.suit[0];
}

/** Every card a hand's history shows its viewer: their cards, the board and the hands shown. */
export function shownCards(detail: HandDetail): string[] {
	const out = [...detail.hand.cards, ...detail.hand.board];
	for (const seat of detail.seats) if (!seat.you && seat.cards) out.push(...seat.cards);
	return out.map(cardText);
}
