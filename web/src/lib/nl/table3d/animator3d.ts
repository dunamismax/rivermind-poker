// Pure-TypeScript GPL-3.0-compatible spline & critically damped spring animator (P12.3).
// Drives deterministic card deal/flip/muck arcs, corner-lift peeks, dealer button glides,
// chip-stack fidgets, and smooth camera transitions. Strictly honors preferences.speed
// (motionFactor: 1 normal, 0.5 fast, 0 off / prefers-reduced-motion).

import type { Vec3Tuple } from './layout3d.ts';

export interface CardPose {
	x: number;
	y: number;
	z: number;
	/** Rotation around X (radians): 0 = face-up (+Y normal), PI = face-down (-Y normal). */
	rx: number;
	/** Rotation around Y (radians): table yaw. */
	ry: number;
	/** Rotation around Z (radians): slight fan roll. */
	rz: number;
	/** Vertex-shader flex amount [0..1] for aerodynamic deal arch. */
	dealBend: number;
	/** Vertex-shader corner-lift peel [0..1] for hero hole-card peek. */
	peekLift: number;
}

export interface CardTween {
	from: CardPose;
	to: CardPose;
	/** Elapsed seconds since tween began. */
	elapsed: number;
	/** Delay before starting (staggered deals), in seconds. */
	delay: number;
	/** Duration in seconds (at motionFactor = 1). */
	duration: number;
	/** Parabolic peak lift in meters added at t = 0.5. */
	arcHeight: number;
	/** Peak deal-arch bend applied to vertex shader at mid-flight. */
	peakBend: number;
	/** Flip spin along X during flight (e.g. flop/turn/river reveal). */
	flipFlip: boolean;
}

export interface SpringScalar {
	value: number;
	velocity: number;
	target: number;
}

export function easeOutCubic(t: number): number {
	const u = Math.max(0, Math.min(1, t));
	return 1 - (1 - u) ** 3;
}

export function easeInOutCubic(t: number): number {
	const u = Math.max(0, Math.min(1, t));
	return u < 0.5 ? 4 * u * u * u : 1 - (-2 * u + 2) ** 3 / 2;
}

/** Shortest-angle interpolation in radians. */
export function lerpAngle(a: number, b: number, t: number): number {
	let diff = ((b - a + Math.PI) % (Math.PI * 2)) - Math.PI;
	if (diff < -Math.PI) diff += Math.PI * 2;
	return a + diff * t;
}

/** Advance a critically damped scalar spring (`omega` rad/s). Snaps when `motion === 0`. */
export function stepSpring(
	spring: SpringScalar,
	dt: number,
	omega: number,
	motion: number
): number {
	if (motion <= 0 || dt <= 0) {
		spring.value = spring.target;
		spring.velocity = 0;
		return spring.value;
	}
	const scaledDt = Math.min(0.05, dt / motion);
	const exp = Math.exp(-omega * scaledDt);
	const diff = spring.value - spring.target;
	const nextVal = spring.target + (diff + (spring.velocity + omega * diff) * scaledDt) * exp;
	const nextVel = (spring.velocity - omega * (spring.velocity + omega * diff) * scaledDt) * exp;
	spring.value =
		Math.abs(nextVal - spring.target) < 1e-4 && Math.abs(nextVel) < 1e-4 ? spring.target : nextVal;
	spring.velocity = spring.value === spring.target ? 0 : nextVel;
	return spring.value;
}

/** Advance a `CardTween` by `dt` seconds under `motion` (1 = normal, 0.5 = fast, 0 = instant). */
export function stepCardTween(
	tween: CardTween,
	dt: number,
	motion: number
): { pose: CardPose; done: boolean } {
	if (motion <= 0 || tween.duration <= 0) {
		tween.elapsed = tween.delay + tween.duration;
		return { pose: { ...tween.to }, done: true };
	}

	tween.elapsed += Math.min(0.05, dt) / motion;
	if (tween.elapsed <= tween.delay) {
		return { pose: { ...tween.from }, done: false };
	}

	const rawT = (tween.elapsed - tween.delay) / tween.duration;
	if (rawT >= 1) {
		return { pose: { ...tween.to }, done: true };
	}

	const e = easeOutCubic(rawT);
	const arc = Math.sin(rawT * Math.PI);
	const flipEase = easeInOutCubic(rawT);

	const pose: CardPose = {
		x: tween.from.x + (tween.to.x - tween.from.x) * e,
		y: tween.from.y + (tween.to.y - tween.from.y) * e + arc * tween.arcHeight,
		z: tween.from.z + (tween.to.z - tween.from.z) * e,
		rx: tween.flipFlip
			? tween.from.rx + (tween.to.rx - tween.from.rx) * flipEase
			: lerpAngle(tween.from.rx, tween.to.rx, e),
		ry: lerpAngle(tween.from.ry, tween.to.ry, e),
		rz: lerpAngle(tween.from.rz, tween.to.rz, e),
		dealBend: arc * tween.peakBend,
		peekLift: tween.from.peekLift + (tween.to.peekLift - tween.from.peekLift) * e
	};

	return { pose, done: false };
}

/** Parabolic pot-sweep / chip-toss fallback trajectory (used when Rapier is loading or off). */
export interface ChipArc {
	from: Vec3Tuple;
	to: Vec3Tuple;
	elapsed: number;
	delay: number;
	duration: number;
	arcHeight: number;
	tier: 'white' | 'red' | 'blue' | 'green' | 'black' | 'violet' | 'gold';
	spin: number;
}

export function stepChipArc(
	arc: ChipArc,
	dt: number,
	motion: number
): { pos: Vec3Tuple; yaw: number; active: boolean; done: boolean } {
	if (motion <= 0 || arc.duration <= 0) {
		arc.elapsed = arc.delay + arc.duration;
		return { pos: arc.to, yaw: 0, active: false, done: true };
	}
	arc.elapsed += Math.min(0.05, dt) / motion;
	if (arc.elapsed < arc.delay) {
		return { pos: arc.from, yaw: 0, active: false, done: false };
	}
	const t = (arc.elapsed - arc.delay) / arc.duration;
	if (t >= 1) {
		return { pos: arc.to, yaw: arc.spin, active: false, done: true };
	}
	const e = easeOutCubic(t);
	const lift = Math.sin(t * Math.PI) * arc.arcHeight;
	return {
		pos: [
			arc.from[0] + (arc.to[0] - arc.from[0]) * e,
			arc.from[1] + (arc.to[1] - arc.from[1]) * e + lift,
			arc.from[2] + (arc.to[2] - arc.from[2]) * e
		],
		yaw: arc.spin * e,
		active: true,
		done: false
	};
}

/** Smoothly damp a 3D vector toward a target using frame-rate-independent exponential smoothing. */
export function dampVec3(
	current: [number, number, number],
	target: Vec3Tuple,
	lambda: number,
	dt: number,
	motion: number
): void {
	if (motion <= 0 || dt <= 0) {
		current[0] = target[0];
		current[1] = target[1];
		current[2] = target[2];
		return;
	}
	const alpha = 1 - Math.exp((-lambda * Math.min(0.05, dt)) / motion);
	current[0] += (target[0] - current[0]) * alpha;
	current[1] += (target[1] - current[1]) * alpha;
	current[2] += (target[2] - current[2]) * alpha;
}

export function dampScalar(
	current: number,
	target: number,
	lambda: number,
	dt: number,
	motion: number
): number {
	if (motion <= 0 || dt <= 0) return target;
	const alpha = 1 - Math.exp((-lambda * Math.min(0.05, dt)) / motion);
	return current + (target - current) * alpha;
}

const SOFTWARE_RENDERER_RE = /SwiftShader|llvmpipe|softpipe|Software|Microsoft Basic Render/i;

/** Detect CPU software WebGL rasterizers (e.g. SwiftShader, Mesa llvmpipe). */
export function isSoftwareRendererName(name: string | null | undefined): boolean {
	return Boolean(name && SOFTWARE_RENDERER_RE.test(name));
}

/**
 * Return a main-thread / GPU-queue cooldown (ms) after a slow 3D frame so clicks,
 * keyboard shortcuts, and compositor hit-testing are never starved on software
 * or constrained GPUs. Returns 0 for normal hardware-accelerated frames
 * (30/60/120 Hz: renderMs < 32 and busyFrameMs < 55, and not a software GPU).
 */
export function slowFrameCooldownMs(
	renderMs: number,
	busyFrameMs = 0,
	softwareGpu = false
): number {
	const r = Number.isFinite(renderMs) ? renderMs : 0;
	const b = Number.isFinite(busyFrameMs) ? busyFrameMs : 0;
	const cost = Math.max(r, b);
	if (softwareGpu) {
		return Math.min(400, Math.max(120, Math.round(cost)));
	}
	if (r < 32 && b < 55) return 0;
	return Math.min(400, Math.max(80, Math.round(cost)));
}
