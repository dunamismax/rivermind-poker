// The server's half of a verifiable deal (P7.9, src/lib/deal.ts): a secret salt
// for each of the deck's places, drawn from the operating system's randomness
// when a hand is dealt, the commitment shown at the table, and a viewer's proof,
// which opens only the places they may see.

import { createHash, randomBytes } from 'node:crypto';
import { cardStr } from '../../engine/cards.ts';
import { leafText, rootText } from '../../deal.ts';
import type * as p from '../../protocol-v2.ts';
import type { JsonObject } from '../engine/history.ts';

const PLACES = 52;
const SALT = /^[0-9a-f]{32}$/;

/** 52 fresh salts of 16 random bytes, as hex. */
export function cryptoSalts(): string[] {
	return Array.from({ length: PLACES }, () => randomBytes(16).toString('hex'));
}

function sha256(text: string): string {
	return createHash('sha256').update(text, 'utf8').digest('hex');
}

/** Each place's leaf. */
export function dealLeaves(deck: readonly number[], salts: readonly string[]): string[] {
	return deck.map((c, place) => sha256(leafText(place, cardStr(c), salts[place])));
}

/** The commitment to a deck under its salts. */
export function dealCommitment(deck: readonly number[], salts: readonly string[]): string {
	return sha256(rootText(dealLeaves(deck, salts)));
}

/** Salts read back from a snapshot or a hand record, or null if they are not 52 salts. */
export function parseSalts(value: unknown): string[] | null {
	return Array.isArray(value) &&
		value.length === PLACES &&
		value.every((s) => typeof s === 'string' && SALT.test(s))
		? [...(value as string[])]
		: null;
}

/** A hand record with its deal's salts, so its proof can be given later. */
export function withDeal(
	record: JsonObject,
	salts: readonly string[] | null | undefined
): JsonObject {
	if (salts) record.deal = { format: 1, salts: [...salts] };
	return record;
}

/** The salts a hand record keeps, if it was dealt with a commitment. */
export function recordSalts(record: JsonObject): string[] | null {
	const deal = record.deal;
	if (deal === null || typeof deal !== 'object' || Array.isArray(deal)) return null;
	return deal.format === 1 ? parseSalts(deal.salts) : null;
}

/** The proof a viewer gets: every leaf, and the places of `visible` cards opened. */
export function dealProof(
	deck: readonly number[],
	salts: readonly string[],
	visible: Iterable<number>
): p.DealProof {
	const leaves = dealLeaves(deck, salts);
	const places = [...new Set([...visible].map((c) => deck.indexOf(c)))]
		.filter((place) => place >= 0)
		.sort((a, b) => a - b);
	return {
		commitment: sha256(rootText(leaves)),
		leaves,
		opened: places.map((place) => ({ place, card: cardStr(deck[place]), salt: salts[place] }))
	};
}
