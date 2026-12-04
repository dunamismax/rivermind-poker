// Lookup helpers for the Phase 11 FeltPrep 3D card atlases (/3d/textures/cards-atlas.json).
// Maps protocol Card objects and CardBack preferences directly to UV offset/scale rectangles.

import type { CardBack } from '../../card-assets.ts';
import type { Card, Suit } from '../../protocol-v2.ts';

export interface AtlasUvRect {
	u0: number;
	v0: number;
	u1: number;
	v1: number;
}

export interface CardsAtlasJson {
	schemaVersion: number;
	cardAspect: { width: number; height: number };
	faces: {
		width: number;
		height: number;
		cell: [number, number];
		count: number;
		cards: Record<string, AtlasUvRect & { rank: number; suit: Suit; index: number }>;
	};
	backs: {
		width: number;
		height: number;
		cell: [number, number];
		count: number;
		cards: Record<string, AtlasUvRect & { index: number }>;
	};
}

const RANK_CHAR: Record<number, string> = {
	2: '2',
	3: '3',
	4: '4',
	5: '5',
	6: '6',
	7: '7',
	8: '8',
	9: '9',
	10: 'T',
	11: 'J',
	12: 'Q',
	13: 'K',
	14: 'A'
};

const SUIT_CHAR: Record<Suit, string> = {
	spades: 's',
	hearts: 'h',
	diamonds: 'd',
	clubs: 'c'
};

/** Protocol Card -> FeltPrep atlas key (e.g. `{ rank: 14, suit: 'spades' }` -> `'As'`). */
export function cardAtlasKey(card: Card): string {
	return `${RANK_CHAR[card.rank] ?? String(card.rank)}${SUIT_CHAR[card.suit]}`;
}

/**
 * Packed `[u0, vTop, uScale, vScale]` vector for KTX2 (`flipY = false`, top-down V)
 * sampling on glTF `TEXCOORD_0` (where v = 0 is the top of the card and v = 1 is the bottom).
 */
export type UvVec4 = readonly [number, number, number, number];

export function rectToKtx2UvVec4(rect: AtlasUvRect): UvVec4 {
	const vTop = 1 - rect.v1;
	const vBottom = 1 - rect.v0;
	return [rect.u0, vTop, rect.u1 - rect.u0, vBottom - vTop];
}

export function faceUvFor(atlas: CardsAtlasJson, card: Card | null): UvVec4 {
	if (!card) {
		const fallback = atlas.faces.cards['As'];
		return fallback ? rectToKtx2UvVec4(fallback) : [0, 0, 0.1, 0.1];
	}
	const entry = atlas.faces.cards[cardAtlasKey(card)];
	return entry ? rectToKtx2UvVec4(entry) : [0, 0, 0.1, 0.1];
}

export function backUvFor(atlas: CardsAtlasJson, back: CardBack | 'slot'): UvVec4 {
	const entry = atlas.backs.cards[back] ?? atlas.backs.cards['lattice-burgundy'];
	return entry ? rectToKtx2UvVec4(entry) : [0, 0, 0.25, 0.5];
}
