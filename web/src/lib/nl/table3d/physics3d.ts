// Optional lazy-loaded @dimforge/rapier3d-compat (Apache-2.0) rigid-body physics
// strictly for tactile chip tosses into the pot and all-in splashes (P12.3).
// Dealt cards stay 100% deterministic in animator3d.ts; if Rapier is still loading
// or motion === 0, tosses degrade cleanly to parabolic splines with zero stall.

import { CHIP_DIMENSIONS, type Vec3Tuple } from './layout3d.ts';
import type { ChipTier } from './chips3d.ts';

export interface PhysicsChipTransform {
	x: number;
	y: number;
	z: number;
	qx: number;
	qy: number;
	qz: number;
	qw: number;
	tier: ChipTier;
}

interface DynamicChipBody {
	body: {
		translation(): { x: number; y: number; z: number };
		rotation(): { x: number; y: number; z: number; w: number };
	};
	tier: ChipTier;
	age: number;
	ttl: number;
}

type RapierModule = typeof import('@dimforge/rapier3d-compat');

export class ChipPhysics3D {
	#rapier: RapierModule | null = null;
	#world: InstanceType<RapierModule['World']> | null = null;
	#chips: DynamicChipBody[] = [];
	#loading: Promise<void> | null = null;
	#disposed = false;
	#accumulator = 0;

	get ready(): boolean {
		return this.#world !== null && !this.#disposed;
	}

	get activeCount(): number {
		return this.#chips.length;
	}

	/** Lazily load and initialize Rapier in the background without blocking first render. */
	preload(): void {
		if (this.#loading || this.#disposed) return;
		this.#loading = (async () => {
			try {
				const mod = await import('@dimforge/rapier3d-compat');
				if (this.#disposed) return;
				await mod.init();
				if (this.#disposed) return;
				const world = new mod.World({ x: 0, y: -9.81, z: 0 });
				// Static felt tabletop collider at Y = 0 (thickness 0.04 m centered at Y = -0.02)
				const feltDesc = mod.ColliderDesc.cuboid(1.02, 0.02, 0.42)
					.setTranslation(0, -0.02, 0)
					.setFriction(0.72)
					.setRestitution(0.18);
				world.createCollider(feltDesc);
				this.#rapier = mod;
				this.#world = world;
			} catch {
				// Graceful fallback: spline arcs in animator3d.ts handle chip tosses instead.
			}
		})();
	}

	/**
	 * Spawn physical clay chips tossed from `from` toward `to` (`allIn` adds energetic scatter).
	 * Returns true if Rapier accepted the toss; false tells caller to use spline fallback.
	 */
	toss(from: Vec3Tuple, to: Vec3Tuple, tiers: readonly ChipTier[], allIn: boolean): boolean {
		const R = this.#rapier;
		const world = this.#world;
		if (!R || !world || this.#disposed || tiers.length === 0) return false;

		// Cap live dynamic bodies to keep physics cost negligible (<0.2 ms/frame).
		const cap = allIn ? 12 : 6;
		const count = Math.min(tiers.length, cap);
		while (this.#chips.length + count > 28) {
			const oldest = this.#chips.shift();
			if (oldest) world.removeRigidBody(oldest.body as never);
		}

		const dx = to[0] - from[0];
		const dz = to[2] - from[2];
		const flightTime = allIn ? 0.46 : 0.36;

		for (let i = 0; i < count; i++) {
			const spread = allIn ? 0.065 : 0.024;
			const angle = (i / Math.max(1, count)) * Math.PI * 2 + i * 0.7;
			const jitterX = Math.cos(angle) * spread * (0.4 + (i % 3) * 0.25);
			const jitterZ = Math.sin(angle) * spread * (0.4 + ((i + 1) % 3) * 0.25);

			const rbDesc = R.RigidBodyDesc.dynamic()
				.setTranslation(
					from[0] + jitterX * 0.35,
					0.032 + i * (CHIP_DIMENSIONS.thickness * 1.4),
					from[2] + jitterZ * 0.35
				)
				.setLinearDamping(1.8)
				.setAngularDamping(2.6);

			const body = world.createRigidBody(rbDesc);
			const colDesc = R.ColliderDesc.cylinder(
				CHIP_DIMENSIONS.thickness * 0.5,
				CHIP_DIMENSIONS.radius
			)
				.setFriction(0.68)
				.setRestitution(0.2)
				.setDensity(1.6);
			world.createCollider(colDesc, body);

			const vx = (dx + jitterX) / flightTime;
			const vz = (dz + jitterZ) / flightTime;
			const vy = (allIn ? 1.55 : 1.05) + (i % 4) * 0.09;
			body.setLinvel({ x: vx, y: vy, z: vz }, true);
			body.setAngvel(
				{
					x: (i % 2 === 0 ? 1 : -1) * (allIn ? 7.5 : 3.2),
					y: ((i % 3) - 1) * 4.0,
					z: (i % 2 === 0 ? -1 : 1) * (allIn ? 6.5 : 2.8)
				},
				true
			);

			this.#chips.push({
				body,
				tier: tiers[i],
				age: 0,
				ttl: allIn ? 1.25 : 0.95
			});
		}
		return true;
	}

	/** Step simulation and return active chip transforms to render inside the shared InstancedMesh. */
	step(dt: number, motion: number): PhysicsChipTransform[] {
		const world = this.#world;
		if (!world || this.#chips.length === 0) return [];
		if (motion <= 0) {
			this.clear();
			return [];
		}

		const scaledDt = Math.min(0.05, dt) / motion;
		const fixedStep = 1 / 60;
		this.#accumulator += scaledDt;
		let steps = 0;
		while (this.#accumulator >= fixedStep && steps < 3) {
			world.step();
			this.#accumulator -= fixedStep;
			steps++;
		}

		const out: PhysicsChipTransform[] = [];
		for (let i = this.#chips.length - 1; i >= 0; i--) {
			const chip = this.#chips[i];
			chip.age += scaledDt;
			if (chip.age >= chip.ttl) {
				world.removeRigidBody(chip.body as never);
				this.#chips.splice(i, 1);
				continue;
			}
			const t = chip.body.translation();
			const r = chip.body.rotation();
			out.push({
				x: t.x,
				y: Math.max(CHIP_DIMENSIONS.thickness * 0.5, t.y),
				z: t.z,
				qx: r.x,
				qy: r.y,
				qz: r.z,
				qw: r.w,
				tier: chip.tier
			});
		}
		return out;
	}

	clear(): void {
		const world = this.#world;
		if (world) {
			for (const chip of this.#chips) world.removeRigidBody(chip.body as never);
		}
		this.#chips = [];
		this.#accumulator = 0;
	}

	dispose(): void {
		this.#disposed = true;
		this.clear();
		this.#world?.free();
		this.#world = null;
		this.#rapier = null;
	}
}
