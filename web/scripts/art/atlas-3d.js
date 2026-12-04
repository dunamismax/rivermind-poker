// Packs RiverMind's 52 FeltPrep SVG card faces and 3 lattice backs (+ empty slot)
// into crisp, power-of-two, mipmap-safe UV texture atlases for Phase 11/12 3D mode.
// Uses `renderDeck()` from `./deck.js` and `rsvg-convert` for deterministic,
// sub-pixel-exact SVG rasterization with zero browser or extra npm dependencies.
//
// Outputs:
//   assets-3d/raw/textures/cards-faces.png   (2048 x 2048, 8x7 grid, 3x FeltPrep 213x285 cells)
//   assets-3d/raw/textures/cards-backs.png   (1024 x 512, 4x1 grid, 3x FeltPrep 213x285 cells)
//   web/static/3d/textures/cards-atlas.json  (exact UV rects for InstancedMesh shader)

import { execFileSync } from 'node:child_process';
import { mkdirSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { BACKS, CARD_H as SRC_H, CARD_W as SRC_W, RANKS, SUITS, renderDeck } from './deck.js';

const REPO = resolve(import.meta.dirname, '../../..');
const RAW_TEX = resolve(REPO, 'assets-3d/raw/textures');
const STATIC_TEX = resolve(REPO, 'web/static/3d/textures');

const SUIT_CODE = { clubs: 'c', diamonds: 'd', hearts: 'h', spades: 's' };
const RANK_CODE = {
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

// Exact 3x integer multiple of FeltPrep's 71 x 95 card units -> zero aspect distortion
const SCALE = 3;
const CARD_W = SRC_W * SCALE; // 213
const CARD_H = SRC_H * SCALE; // 285

// Faces atlas: 2048 x 2048 (8 cols x 7 rows, cell 256 x 292)
const FACES_W = 2048;
const FACES_H = 2048;
const FACES_COLS = 8;
const FACES_CELL_W = 256;
const FACES_CELL_H = 292;

// Backs atlas: 1024 x 512 (4 cols x 1 row, cell 256 x 512)
const BACKS_W = 1024;
const BACKS_H = 512;
const BACKS_CELL_W = 256;
const BACKS_CELL_H = 512;

function innerSvg(svgText) {
	return svgText
		.replace(/^[\s\S]*?<svg[^>]*>/, '')
		.replace(/<\/svg>\s*$/, '')
		.replace(/<title>[\s\S]*?<\/title>/g, '')
		.trim();
}

function buildCompositeSvg(width, height, items) {
	const groups = items.map((item) => {
		const body = innerSvg(item.svg);
		const bleedScaleX = ((item.w + 4) / SRC_W).toFixed(6);
		const bleedScaleY = ((item.h + 4) / SRC_H).toFixed(6);
		return [
			// 2px mipmap bleed behind card, then exact 3x card on top
			`<g transform="translate(${item.x - 2} ${item.y - 2}) scale(${bleedScaleX} ${bleedScaleY})">${body}</g>`,
			`<g transform="translate(${item.x} ${item.y}) scale(${SCALE})">${body}</g>`
		].join('\n');
	});
	return (
		`<svg xmlns="http://www.w3.org/2000/svg" width="${width}" height="${height}" viewBox="0 0 ${width} ${height}">\n` +
		groups.join('\n') +
		'\n</svg>\n'
	);
}

function rasterizeSvg(svgText, outPngPath) {
	execFileSync('rsvg-convert', ['-f', 'png', '-o', outPngPath], {
		input: svgText,
		stdio: ['pipe', 'inherit', 'inherit']
	});
}

function toUvRect(x, y, w, h, atlasW, atlasH) {
	// Standard glTF/Three.js UV coordinates (v=0 at bottom, v=1 at top)
	return {
		u0: Number((x / atlasW).toFixed(6)),
		v0: Number((1 - (y + h) / atlasH).toFixed(6)),
		u1: Number(((x + w) / atlasW).toFixed(6)),
		v1: Number((1 - y / atlasH).toFixed(6)),
		px: [x, y, w, h]
	};
}

function main() {
	mkdirSync(RAW_TEX, { recursive: true });
	mkdirSync(STATIC_TEX, { recursive: true });

	const deck = renderDeck();
	const faceItems = [];
	const faceUvs = {};

	let idx = 0;
	for (const suit of SUITS) {
		for (const rank of RANKS) {
			const key = `src/lib/art/cards/faces/${rank}-${suit}.svg`;
			const svg = deck.get(key);
			if (!svg) throw new Error(`Missing card SVG: ${key}`);
			const col = idx % FACES_COLS;
			const row = Math.floor(idx / FACES_COLS);
			const x = col * FACES_CELL_W + Math.floor((FACES_CELL_W - CARD_W) / 2);
			const y = row * FACES_CELL_H + Math.floor((FACES_CELL_H - CARD_H) / 2);
			const code = `${RANK_CODE[rank]}${SUIT_CODE[suit]}`;
			faceItems.push({ code, svg, x, y, w: CARD_W, h: CARD_H });
			faceUvs[code] = {
				rank,
				suit,
				index: idx,
				...toUvRect(x, y, CARD_W, CARD_H, FACES_W, FACES_H)
			};
			idx += 1;
		}
	}

	const backItems = [];
	const backUvs = {};
	const backKeys = [
		...BACKS.map((b) => [b, `src/lib/art/cards/backs/${b}.svg`]),
		['slot', 'src/lib/art/cards/slot.svg']
	];
	backKeys.forEach(([name, key], col) => {
		const svg = deck.get(key);
		if (!svg) throw new Error(`Missing back SVG: ${key}`);
		const x = col * BACKS_CELL_W + Math.floor((BACKS_CELL_W - CARD_W) / 2);
		const y = Math.floor((BACKS_CELL_H - CARD_H) / 2);
		backItems.push({ name, svg, x, y, w: CARD_W, h: CARD_H });
		backUvs[name] = {
			index: col,
			...toUvRect(x, y, CARD_W, CARD_H, BACKS_W, BACKS_H)
		};
	});

	const facesSvg = buildCompositeSvg(FACES_W, FACES_H, faceItems);
	const backsSvg = buildCompositeSvg(BACKS_W, BACKS_H, backItems);

	const facesOut = resolve(RAW_TEX, 'cards-faces.png');
	const backsOut = resolve(RAW_TEX, 'cards-backs.png');
	rasterizeSvg(facesSvg, facesOut);
	rasterizeSvg(backsSvg, backsOut);

	const metadata = {
		schemaVersion: 1,
		cardAspect: { width: SRC_W, height: SRC_H },
		faces: {
			width: FACES_W,
			height: FACES_H,
			cell: [CARD_W, CARD_H],
			count: faceItems.length,
			cards: faceUvs
		},
		backs: {
			width: BACKS_W,
			height: BACKS_H,
			cell: [CARD_W, CARD_H],
			count: backItems.length,
			cards: backUvs
		}
	};
	writeFileSync(resolve(STATIC_TEX, 'cards-atlas.json'), JSON.stringify(metadata, null, 2) + '\n');
	console.log(`Packed ${faceItems.length} faces and ${backItems.length} backs cleanly.`);
}

main();
