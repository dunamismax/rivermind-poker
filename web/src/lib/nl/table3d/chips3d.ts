// 3D clay chip denomination palette and deterministic stack decomposition (P12.2).
// Palette hex values match web/src/styles/theme.css and web/scripts/art/ui.js verbatim.

import { CHIP_DIMENSIONS } from './layout3d.ts';

export type ChipTier = 'white' | 'red' | 'blue' | 'green' | 'black' | 'violet' | 'gold';

export interface ChipColors {
	tier: ChipTier;
	/** Primary clay disc color (hex number). */
	body: number;
	/** Eight molded edge spots (hex number). */
	stripe: number;
	/** Recessed center inlay (hex number). */
	inlay: number;
}

/** Seven clay casino denominations matching web/scripts/art/ui.js & theme.css. */
export const CHIP_PALETTE: Record<ChipTier, ChipColors> = {
	white: { tier: 'white', body: 0xeceff4, stripe: 0x3b7be0, inlay: 0xcdd3de },
	red: { tier: 'red', body: 0xd9474f, stripe: 0xeceff4, inlay: 0xbd3a44 },
	blue: { tier: 'blue', body: 0x3b7be0, stripe: 0xeceff4, inlay: 0x2d67cc },
	green: { tier: 'green', body: 0x2fa065, stripe: 0xeceff4, inlay: 0x1f7a4c },
	black: { tier: 'black', body: 0x232935, stripe: 0xcdd3de, inlay: 0x687186 },
	violet: { tier: 'violet', body: 0x4b3c96, stripe: 0xeceff4, inlay: 0x211b3d },
	gold: { tier: 'gold', body: 0xf0bd4f, stripe: 0x3e2710, inlay: 0xa8601f }
};

/** Ordered from highest denomination to lowest (multiples of the table's big blind). */
const TIER_MULTIPLES: readonly { tier: ChipTier; mult: number }[] = [
	{ tier: 'gold', mult: 100 },
	{ tier: 'violet', mult: 50 },
	{ tier: 'black', mult: 20 },
	{ tier: 'green', mult: 5 },
	{ tier: 'blue', mult: 2 },
	{ tier: 'red', mult: 1 },
	{ tier: 'white', mult: 0.25 }
];

export interface ChipPlacement {
	x: number;
	y: number;
	z: number;
	yaw: number;
	tier: ChipTier;
}

/** Fast deterministic hash in [-1, 1] so stacked chips look natural without flickering. */
function jitter(seed: number): number {
	const x = Math.sin(seed * 12.9898 + 78.233) * 43758.5453;
	return (x - Math.floor(x)) * 2 - 1;
}

/**
 * Break an integer chip amount into clay chip tiers relative to `bigBlind`, capped to
 * `maxChips` so a full 9-max table stays well within a single instanced buffer.
 */
export function decomposeAmountToTiers(
	amount: number,
	bigBlind: number,
	maxChips: number
): ChipTier[] {
	if (amount <= 0 || maxChips <= 0) return [];
	const bb = Math.max(1, bigBlind);
	let remaining = amount;
	const chips: ChipTier[] = [];

	for (const { tier, mult } of TIER_MULTIPLES) {
		const unit = Math.max(1, Math.round(bb * mult));
		const count = Math.floor(remaining / unit);
		if (count <= 0) continue;
		const take = Math.min(count, maxChips - chips.length);
		for (let i = 0; i < take; i++) chips.push(tier);
		remaining -= count * unit;
		if (chips.length >= maxChips) break;
	}

	if (chips.length === 0) chips.push('white');
	return chips;
}

/**
 * Lay out a chip amount as 1..3 neat vertical columns centered at `(originX, originZ)`
 * along the seat's local orientation `yaw`.
 */
export function layoutChipCluster(options: {
	amount: number;
	bigBlind: number;
	originX: number;
	originZ: number;
	yaw: number;
	maxChips: number;
	maxPerColumn?: number;
	seed: number;
}): ChipPlacement[] {
	const tiers = decomposeAmountToTiers(options.amount, options.bigBlind, options.maxChips);
	if (tiers.length === 0) return [];

	const maxPerColumn = options.maxPerColumn ?? 10;
	const cols = Math.ceil(tiers.length / maxPerColumn);
	const spacing = CHIP_DIMENSIONS.diameter * 1.12;
	const cosY = Math.cos(options.yaw);
	const sinY = Math.sin(options.yaw);

	const out: ChipPlacement[] = [];
	for (let i = 0; i < tiers.length; i++) {
		const col = Math.floor(i / maxPerColumn);
		const row = i % maxPerColumn;
		// Arrange columns side-by-side in a tight triangle / row around origin
		let localX = 0;
		let localZ = 0;
		if (cols === 2) {
			localX = (col - 0.5) * spacing;
		} else if (cols >= 3) {
			const angle = (col / cols) * Math.PI * 2 + 0.3;
			localX = Math.cos(angle) * spacing * 0.62;
			localZ = Math.sin(angle) * spacing * 0.62;
		}
		// Subtle human stack imperfections (~0.6 mm)
		const jSeed = options.seed * 97 + col * 31 + row * 7;
		const jx = jitter(jSeed) * 0.0006;
		const jz = jitter(jSeed + 1) * 0.0006;
		const rot = jitter(jSeed + 2) * Math.PI;

		const wx = options.originX + (localX + jx) * cosY + (localZ + jz) * sinY;
		const wz = options.originZ - (localX + jx) * sinY + (localZ + jz) * cosY;
		const wy = row * CHIP_DIMENSIONS.thickness;
		out.push({ x: wx, y: wy, z: wz, yaw: rot, tier: tiers[i] });
	}
	return out;
}
