// Real-world metric 3D seat anchors, board/pot spots, and camera presets for RiverMind
// Poker's interactive 3D table mode (Phase 12 · D-36), matching docs/design-3d.md exactly.
// Right-handed Y-up meters: Y = 0 is the felt top plane, +Z toward hero (Place 0), -Z away.

import { placeOf } from '../layout.ts';
import type { Street } from '../../protocol-v2.ts';

export type Vec3Tuple = readonly [number, number, number];

export interface SeatAnchor3D {
	place: number;
	/** Outer rail center for seat nameplate & 3D spatial audio PannerNode. */
	railPos: Vec3Tuple;
	/** Hole-card center resting on the felt (Y = 0.0006 m). */
	cardsPos: Vec3Tuple;
	/** Player chip stack center on the felt, clockwise of hole cards. */
	stackPos: Vec3Tuple;
	/** Street bet chip cluster inside the brass betting line. */
	betPos: Vec3Tuple;
	/** Dealer button rest position beside the seat's cards. */
	dealerPos: Vec3Tuple;
	/** Rotation around +Y (radians) so local -Z points toward the table center (0, 0, 0). */
	yaw: number;
}

export type CameraPresetId = 'hero' | 'wide9' | 'flop' | 'turn' | 'river' | 'showdown' | 'peek';

export interface CameraPreset {
	id: CameraPresetId;
	position: Vec3Tuple;
	target: Vec3Tuple;
	fov: number;
}

export const CARD_DIMENSIONS = {
	width: 0.066,
	thickness: 0.00032,
	height: 0.0883
} as const;

export const CHIP_DIMENSIONS = {
	diameter: 0.039,
	radius: 0.0195,
	thickness: 0.0033
} as const;

export const DEALER_BUTTON_DIMENSIONS = {
	diameter: 0.052,
	thickness: 0.0065
} as const;

/** Card shoe / deal origin on the top dealer side (meters). */
export const SHOE_ORIGIN: Vec3Tuple = [0.0, 0.042, -0.32];

/** Muck pile origin just in front of the shoe. */
export const MUCK_ORIGIN: Vec3Tuple = [0.0, 0.003, -0.245];

/** Five community card centers on the felt (0.084 m pitch). */
export const BOARD_POSITIONS: readonly Vec3Tuple[] = [
	[-0.168, 0.0008, -0.025],
	[-0.084, 0.0008, -0.025],
	[0.0, 0.0008, -0.025],
	[0.084, 0.0008, -0.025],
	[0.168, 0.0008, -0.025]
];

/** Center pot and up to two side pot cluster centers. */
export const POT_POSITIONS: readonly Vec3Tuple[] = [
	[0.0, 0.0, -0.145],
	[-0.16, 0.0, -0.145],
	[0.16, 0.0, -0.145]
];

/** Canonical rail (x, z) positions per table size (2..9) from docs/design-3d.md. */
const RAIL_RING: Record<number, readonly (readonly [number, number])[]> = {
	2: [
		[0.0, 0.55],
		[0.0, -0.55]
	],
	3: [
		[0.0, 0.55],
		[-0.88, -0.42],
		[0.88, -0.42]
	],
	4: [
		[0.0, 0.55],
		[-1.14, 0.0],
		[0.0, -0.55],
		[1.14, 0.0]
	],
	5: [
		[0.0, 0.55],
		[-1.08, 0.22],
		[-0.56, -0.53],
		[0.56, -0.53],
		[1.08, 0.22]
	],
	6: [
		[0.0, 0.55],
		[-1.02, 0.29],
		[-0.92, -0.38],
		[0.0, -0.55],
		[0.92, -0.38],
		[1.02, 0.29]
	],
	7: [
		[0.0, 0.55],
		[-0.78, 0.47],
		[-1.14, -0.06],
		[-0.42, -0.55],
		[0.42, -0.55],
		[1.14, -0.06],
		[0.78, 0.47]
	],
	8: [
		[0.0, 0.55],
		[-0.68, 0.51],
		[-1.14, 0.0],
		[-0.74, -0.49],
		[0.0, -0.55],
		[0.74, -0.49],
		[1.14, 0.0],
		[0.68, 0.51]
	],
	9: [
		[0.0, 0.55],
		[-0.62, 0.52],
		[-1.14, 0.08],
		[-0.88, -0.45],
		[-0.32, -0.55],
		[0.32, -0.55],
		[0.88, -0.45],
		[1.14, 0.08],
		[0.62, 0.52]
	]
};

/**
 * Exact canonical 9-max card and bet points from docs/design-3d.md; other seat counts derive
 * smoothly from the same inward radial projection along the stadium rail.
 */
const CANONICAL_9_CARDS: readonly (readonly [number, number])[] = [
	[0.0, 0.325],
	[-0.54, 0.335],
	[-0.915, 0.065],
	[-0.73, -0.31],
	[-0.295, -0.355],
	[0.295, -0.355],
	[0.73, -0.31],
	[0.915, 0.065],
	[0.54, 0.335]
];

const CANONICAL_9_BETS: readonly (readonly [number, number])[] = [
	[0.0, 0.215],
	[-0.42, 0.205],
	[-0.735, 0.045],
	[-0.56, -0.195],
	[-0.24, -0.215],
	[0.24, -0.215],
	[0.56, -0.195],
	[0.735, 0.045],
	[0.42, 0.205]
];

const clampFelt = (x: number, z: number): [number, number] => [
	Math.max(-0.92, Math.min(0.92, x)),
	Math.max(-0.365, Math.min(0.365, z))
];

function buildSeatAnchor(
	place: number,
	railX: number,
	railZ: number,
	overrideCards?: readonly [number, number],
	overrideBet?: readonly [number, number]
): SeatAnchor3D {
	// Facing vector from rail toward table center (0, 0)
	const len = Math.hypot(railX, railZ) || 1;
	const inX = -railX / len;
	const inZ = -railZ / len;
	// Clockwise tangent (player's right when facing center): cross(in, up) = (-inZ, inX)
	// Let's verify for hero (0, +0.55): in = (0, -1), right = (+1, 0) => (-inZ, inX) = (+1, 0). Exact!
	const rightX = -inZ;
	const rightZ = inX;

	// Yaw so local -Z points along (inX, inZ):
	// Under Ry(yaw), local (0, 0, -1) -> (-sin(yaw), 0, -cos(yaw)) = (inX, 0, inZ)
	// => sin(yaw) = -inX, cos(yaw) = -inZ => yaw = atan2(-inX, -inZ) = atan2(railX, railZ)
	// Wait: check Place 0 (0, +0.55): atan2(0, +0.55) = 0 rad (0 deg).
	// Check Place 1 (-0.62, +0.52): atan2(-0.62, +0.52) < 0 (faces center-right).
	// Check Place 7 (+1.14, +0.08): atan2(+1.14, +0.08) ~ +86 deg. Matches docs/design-3d.md!
	const yaw = Math.atan2(railX, railZ);

	let cx: number;
	let cz: number;
	let bx: number;
	let bz: number;
	if (overrideCards && overrideBet) {
		[cx, cz] = overrideCards;
		[bx, bz] = overrideBet;
	} else {
		// Smooth stadium inset keeping cards on the felt & bets strictly inside the brass betting line.
		const insetCards = place === 0 ? 0.225 : Math.abs(railX) > 0.7 ? 0.215 : 0.195;
		[cx, cz] = clampFelt(railX + inX * insetCards, railZ + inZ * insetCards);
		bx = Math.max(-0.74, Math.min(0.74, railX * 0.64));
		bz = Math.max(-0.22, Math.min(0.22, railZ * 0.395));
	}

	// Player chip stack sits 0.125 m to the player's right of their hole cards.
	const [sx, sz] = clampFelt(cx + rightX * 0.125, cz + rightZ * 0.125);
	// Dealer button sits slightly to the player's left and inward of their hole cards.
	const [dx, dz] = clampFelt(cx - rightX * 0.085 + inX * 0.03, cz - rightZ * 0.085 + inZ * 0.03);

	return {
		place,
		railPos: [railX, 0.08, railZ],
		cardsPos: [cx, 0.0008, cz],
		stackPos: [sx, 0.0, sz],
		betPos: [bx, 0.0, bz],
		dealerPos: [dx, 0.0033, dz],
		yaw
	};
}

const ANCHOR_CACHE = new Map<number, readonly SeatAnchor3D[]>();

/** All 3D seat anchors for a table of `count` (2..9) seats, ordered by Place `0 .. count - 1`. */
export function seatAnchors3D(count: number): readonly SeatAnchor3D[] {
	const cached = ANCHOR_CACHE.get(count);
	if (cached) return cached;
	const ring = RAIL_RING[count];
	if (!ring) throw new RangeError(`a table has 2 to 9 seats, not ${count}`);
	const anchors = ring.map(([rx, rz], place) =>
		count === 9
			? buildSeatAnchor(place, rx, rz, CANONICAL_9_CARDS[place], CANONICAL_9_BETS[place])
			: buildSeatAnchor(place, rx, rz)
	);
	ANCHOR_CACHE.set(count, anchors);
	return anchors;
}

/** 3D anchor for server seat index `seat`, rotated via `placeOf` so `anchor` sits at Place 0. */
export function seatAnchorFor(seat: number, anchor: number | null, count: number): SeatAnchor3D {
	const place = placeOf(seat, anchor, count);
	return seatAnchors3D(count)[place];
}

/** Canonical camera presets matching docs/design-3d.md section 4. */
export const CAMERA_PRESETS: Record<CameraPresetId, CameraPreset> = {
	hero: {
		id: 'hero',
		position: [0.0, 1.32, 1.72],
		target: [0.0, 0.0, -0.02],
		fov: 42
	},
	wide9: {
		id: 'wide9',
		position: [0.0, 1.46, 1.88],
		target: [0.0, 0.0, -0.02],
		fov: 43
	},
	flop: {
		id: 'flop',
		position: [0.0, 1.24, 1.62],
		target: [0.0, 0.0, -0.02],
		fov: 41
	},
	turn: {
		id: 'turn',
		position: [-0.04, 1.18, 1.54],
		target: [0.0, 0.01, -0.02],
		fov: 40
	},
	river: {
		id: 'river',
		position: [0.05, 1.12, 1.46],
		target: [0.0, 0.01, -0.02],
		fov: 39.5
	},
	showdown: {
		id: 'showdown',
		position: [0.22, 0.58, 0.92],
		target: [0.0, 0.02, -0.04],
		fov: 36
	},
	peek: {
		id: 'peek',
		position: [0.0, 0.72, 0.98],
		target: [0.0, 0.03, 0.28],
		fov: 38
	}
};

/** Choose the automatic camera preset for the current hand street, runout, peek, and seat count. */
export function autoCameraPreset(options: {
	seatCount: number;
	street: Street | null;
	isRunout: boolean;
	isShowdown: boolean;
	isPeeking: boolean;
}): CameraPresetId {
	if (options.isPeeking) return 'peek';
	if (options.isRunout || options.isShowdown) return 'showdown';
	if (options.seatCount >= 7) return 'wide9';
	if (options.street === 'river') return 'river';
	if (options.street === 'turn') return 'turn';
	if (options.street === 'flop') return 'flop';
	return 'hero';
}

/**
 * Adjust camera position & FOV cleanly for tall/mobile viewports (`aspect < 1.25`) so the
 * full table oval stays framed without cutting off side seats.
 */
export function framedCameraForAspect(preset: CameraPreset, aspect: number): CameraPreset {
	const safeAspect = Math.max(0.45, Math.min(3.0, aspect));
	if (safeAspect >= 1.25) return preset;
	// Pull camera back smoothly as viewport narrows toward phone portrait.
	const pull = 1 + (1.25 - safeAspect) * (preset.id === 'showdown' ? 0.55 : 0.82);
	const [px, py, pz] = preset.position;
	const [tx, ty, tz] = preset.target;
	return {
		...preset,
		position: [
			tx + (px - tx) * pull,
			ty + (py - ty) * (1 + (pull - 1) * 0.88),
			tz + (pz - tz) * pull
		],
		fov: Math.min(52, preset.fov + (1.25 - safeAspect) * 6)
	};
}

/** Spatial audio coordinates for a seat (listener rests at hero camera/head). */
export function seatAudioPosition(seat: number, anchor: number | null, count: number): Vec3Tuple {
	return seatAnchorFor(seat, anchor, count).railPos;
}
