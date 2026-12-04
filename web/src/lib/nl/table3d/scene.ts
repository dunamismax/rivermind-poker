// Pure-TypeScript Three.js WebGPU/WebGL2 3D poker table scene controller (Phase 12 · D-36).
// Dynamically imported ONLY when `preferences.tableMode === '3d'` (zero bytes in 2D mode).

import {
	ACESFilmicToneMapping,
	BufferAttribute,
	BufferGeometry,
	Color,
	Euler,
	Group,
	HemisphereLight,
	InstancedBufferAttribute,
	InstancedMesh,
	Matrix4,
	Mesh,
	MeshStandardMaterial,
	Object3D,
	PMREMGenerator,
	PerspectiveCamera,
	PlaneGeometry,
	Quaternion,
	Raycaster,
	RepeatWrapping,
	SRGBColorSpace,
	Scene,
	SpotLight,
	Vector2,
	Vector3,
	WebGPURenderer,
	type Material,
	type Texture
} from 'three/webgpu';
import { GLTFLoader } from 'three/addons/loaders/GLTFLoader.js';
import { HDRLoader } from 'three/addons/loaders/HDRLoader.js';
import { MeshoptDecoder } from 'three/addons/libs/meshopt_decoder.module.js';
import { mergeGeometries } from 'three/addons/utils/BufferGeometryUtils.js';
import type { CardBack } from '../../card-assets.ts';
import type { Card, TableView } from '../../protocol-v2.ts';
import { clockLeft, placeOf } from '../layout.ts';
import { playSpatialFoley, prepareFoley3D } from '../sounds.ts';
import { emptySeat as emptyAt } from '../table.ts';
import type { SeatVoice } from '../voice.svelte.ts';
import {
	dampScalar,
	dampVec3,
	isSoftwareRendererName,
	slowFrameCooldownMs,
	stepCardTween,
	stepChipArc,
	stepSpring,
	type CardPose,
	type CardTween,
	type ChipArc,
	type SpringScalar
} from './animator3d.ts';
import { backUvFor, faceUvFor, type CardsAtlasJson } from './atlas3d.ts';
import { CHIP_PALETTE, decomposeAmountToTiers, layoutChipCluster } from './chips3d.ts';
import { SelfHostedKTX2Loader } from './ktx2-selfhosted.ts';
import {
	BOARD_POSITIONS,
	CAMERA_PRESETS,
	CARD_DIMENSIONS,
	CHIP_DIMENSIONS,
	MUCK_ORIGIN,
	POT_POSITIONS,
	SHOE_ORIGIN,
	autoCameraPreset,
	framedCameraForAspect,
	seatAnchorFor,
	seatAnchors3D,
	type CameraPresetId,
	type Vec3Tuple
} from './layout3d.ts';
import { SeatNameplateAtlas, type NameplateEntry } from './nameplates3d.ts';
import { ChipPhysics3D } from './physics3d.ts';
import {
	createCardNodeMaterials,
	createFeltNodeMaterial,
	createNameplateNodeMaterial
} from './shaders3d.ts';

export class GpuUnavailableError extends Error {
	constructor(message: string) {
		super(message);
		this.name = 'GpuUnavailableError';
	}
}

export type CameraMode = 'auto' | 'hero' | 'wide9' | 'showdown';

export interface Table3DSyncState {
	view: TableView;
	back: CardBack;
	motion: number;
	sound: boolean;
	now: number;
	runoutActive: boolean;
	reactions: Record<number, { text: string } | undefined>;
	relationFor: (ref: string | null) => string;
	voiceFor: (seat: number, ref: string | null, mine: boolean) => SeatVoice | null;
	cameraMode: CameraMode;
}

export interface Table3DCallbacks {
	onReady?: (diagnostics: Table3DDiagnostics) => void;
	onFallback?: (reason: string) => void;
	onContextLost?: (lost: boolean) => void;
	onCheck?: () => void;
	onSelectSeat?: (seat: number) => void;
	onHoldSeat?: (seat: number) => void;
}

export interface Table3DDiagnostics {
	ready: boolean;
	backend: 'webgpu' | 'webgl2' | 'unknown';
	drawCalls: number;
	cardsVisible: number;
	chipsVisible: number;
	quality: 'high' | 'medium';
	fps: number;
	frameMs: number;
	renderMs: number;
	geometries: number;
	textures: number;
	preset: CameraPresetId;
	peeking: boolean;
	fidgetCount: number;
}

interface CardSlotState {
	id: string;
	card: Card | null;
	faceUp: boolean;
	highlight: number;
	dim: number;
	pose: CardPose;
	tween: CardTween | null;
	isHeroHole: boolean;
}

const MAX_CARDS = 64;
const MAX_CHIPS = 512;
const MAX_PLATES = 9;

const IDENTITY_MAT = new Matrix4();
const ZERO_MAT = new Matrix4().makeScale(0, 0, 0);

function probeGpuSupport(): { webgpu: boolean; webgl2: boolean; software: boolean } {
	const webgpu = typeof navigator !== 'undefined' && 'gpu' in navigator && Boolean(navigator.gpu);
	let webgl2 = false;
	let software = false;
	if (typeof document !== 'undefined') {
		try {
			const probe = document.createElement('canvas');
			probe.width = 1;
			probe.height = 1;
			const gl = probe.getContext('webgl2');
			webgl2 = Boolean(gl);
			if (gl) {
				const rendererStr = String(gl.getParameter(gl.RENDERER) ?? '');
				const debugInfo = gl.getExtension('WEBGL_debug_renderer_info');
				const unmasked = debugInfo
					? String(gl.getParameter(debugInfo.UNMASKED_RENDERER_WEBGL) ?? '')
					: '';
				software = isSoftwareRendererName(rendererStr) || isSoftwareRendererName(unmasked);
			}
			const ext = gl?.getExtension('WEBGL_lose_context');
			ext?.loseContext();
		} catch {
			webgl2 = false;
		}
	}
	return { webgpu, webgl2, software };
}

/**
 * Convert KHR_mesh_quantization normalized integer attributes (Int16/Uint16/Int8) into
 * standard Float32 BufferAttributes before applying world transforms or merging, so
 * `applyMatrix4` never overflows quantized integer ranges.
 */
function dequantizeGeometry(src: BufferGeometry): BufferGeometry {
	const geom = src.clone();
	for (const name of ['position', 'normal', 'uv'] as const) {
		const attr = geom.getAttribute(name);
		if (!attr) continue;
		if (attr.array instanceof Float32Array && !attr.normalized) continue;
		const itemSize = attr.itemSize;
		const out = new Float32Array(attr.count * itemSize);
		for (let i = 0; i < attr.count; i++) {
			out[i * itemSize] = attr.getX(i);
			if (itemSize > 1) out[i * itemSize + 1] = attr.getY(i);
			if (itemSize > 2) out[i * itemSize + 2] = attr.getZ(i);
			if (itemSize > 3) out[i * itemSize + 3] = attr.getW(i);
		}
		geom.setAttribute(name, new BufferAttribute(out, itemSize, false));
	}
	return geom;
}

function bakePrimitiveGeometry(mesh: Mesh, rootInverse: Matrix4): BufferGeometry {
	const geom = dequantizeGeometry(mesh.geometry);
	mesh.updateWorldMatrix(true, false);
	const baked = new Matrix4().multiplyMatrices(rootInverse, mesh.matrixWorld);
	geom.applyMatrix4(baked);
	return geom;
}

/**
 * Merge static meshes sharing the same material inside a loaded GLB into 1 draw call per material
 * so the full 9-max cardroom stays strictly within the <= 35 draw-call budget (docs/design-3d.md).
 */
function buildMergedStaticGroup(
	root: Group,
	options: { skipNames?: ReadonlySet<string>; receiveShadow?: boolean; castShadow?: boolean } = {}
): Group {
	root.updateMatrixWorld(true);
	const byMat = new Map<Material, BufferGeometry[]>();
	const skipped = new Set<Object3D>();
	if (options.skipNames) {
		root.traverse((obj) => {
			if (options.skipNames!.has(obj.name)) {
				obj.traverse((child) => skipped.add(child));
			}
		});
	}
	root.traverse((obj) => {
		if (!(obj instanceof Mesh) || skipped.has(obj)) return;
		const mat = Array.isArray(obj.material) ? obj.material[0] : obj.material;
		if (!mat) return;
		const g = dequantizeGeometry(obj.geometry);
		g.applyMatrix4(obj.matrixWorld);
		// Normalize attributes so mergeGeometries succeeds even when optional attrs differ
		const nonIndexed = g.index ? g.toNonIndexed() : g;
		const keep = ['position', 'normal', 'uv'];
		for (const attr of Object.keys(nonIndexed.attributes)) {
			if (!keep.includes(attr)) nonIndexed.deleteAttribute(attr);
		}
		if (!nonIndexed.getAttribute('uv')) {
			const count = nonIndexed.getAttribute('position').count;
			nonIndexed.setAttribute('uv', new BufferAttribute(new Float32Array(count * 2), 2));
		}
		if (nonIndexed !== g) g.dispose();
		const list = byMat.get(mat) ?? [];
		list.push(nonIndexed);
		byMat.set(mat, list);
	});

	const group = new Group();
	for (const [mat, geoms] of byMat) {
		const merged = geoms.length === 1 ? geoms[0] : mergeGeometries(geoms, false);
		if (geoms.length > 1) for (const g of geoms) g.dispose();
		if (!merged) continue;
		const mesh = new Mesh(merged, mat);
		mesh.receiveShadow = options.receiveShadow ?? false;
		mesh.castShadow = options.castShadow ?? false;
		group.add(mesh);
	}
	return group;
}

export class TableScene3D {
	readonly #canvas: HTMLCanvasElement;
	readonly #callbacks: Table3DCallbacks;

	#renderer: WebGPURenderer | null = null;
	#backend: 'webgpu' | 'webgl2' | 'unknown' = 'unknown';
	#scene = new Scene();
	#camera = new PerspectiveCamera(40, 16 / 9, 0.05, 30);
	#resizeObserver: ResizeObserver | null = null;
	#ktx2: SelfHostedKTX2Loader | null = null;
	#pmrem: PMREMGenerator | null = null;
	#envRT: { texture: Texture; dispose(): void } | null = null;
	#nameplates: SeatNameplateAtlas | null = null;
	#physics = new ChipPhysics3D();

	#atlas: CardsAtlasJson | null = null;
	#feltHandle: ReturnType<typeof createFeltNodeMaterial> | null = null;
	#dealerButton: Object3D | null = null;
	#dealerPos: [number, number, number] = [0.2, 0.0033, 0.27];
	#dealerTarget: Vec3Tuple = [0.2, 0.0033, 0.27];

	// Instanced meshes: 3 card draws + 3 chip draws + 1 nameplate draw = 7 dynamic draw calls
	#cardFaceMesh: InstancedMesh | null = null;
	#cardBackMesh: InstancedMesh | null = null;
	#cardEdgeMesh: InstancedMesh | null = null;
	#cardUvAttr: InstancedBufferAttribute | null = null;
	#cardBackUvAttr: InstancedBufferAttribute | null = null;
	#cardFlexAttr: InstancedBufferAttribute | null = null;

	#chipBodyMesh: InstancedMesh | null = null;
	#chipStripeMesh: InstancedMesh | null = null;
	#chipInlayMesh: InstancedMesh | null = null;

	#plateMesh: InstancedMesh | null = null;
	#plateAlphaAttr: InstancedBufferAttribute | null = null;

	#keyLight: SpotLight | null = null;
	#disposables: { dispose(): void }[] = [];

	// Live scene state
	#ready = false;
	#disposed = false;
	#contextLost = false;
	#rafId = 0;
	#frameTimer: ReturnType<typeof setTimeout> | null = null;
	#lastFrameMs = 0;
	#clockSec = 0;
	#frameEmaMs = 16.6;
	#renderEmaMs = 4.0;
	#quality: 'high' | 'medium' = 'high';
	#softwareGpu = false;
	#slowGpu = false;
	#frameCount = 0;
	#slowRenderStreak = 0;
	#lastCooldownMs = 0;
	#highTierFrames = 0;
	#lowTierFrames = 0;
	#width = 640;
	#height = 360;

	#latestSync: Table3DSyncState | null = null;
	#lastHandNo: number | null = null;
	#lastBoardLen = 0;
	#lastActionCount = 0;
	#lastBets: number[] = [];
	#lastSettled = false;
	#lastFolded: boolean[] = [];
	#lastShownCount = 0;

	#cardSlots = new Map<string, CardSlotState>();
	#chipArcs: ChipArc[] = [];
	#cardsVisible = 0;
	#chipsVisible = 0;
	#lastDrawCalls = 0;

	// Interactive diegetic state
	#peekHover = false;
	#peekHold = false;
	#peekSpring: SpringScalar = { value: 0, velocity: 0, target: 0 };
	#fidgetSpring: SpringScalar = { value: 0, velocity: 0, target: 0 };
	#fidgetCount = 0;

	// Camera smoothing state
	#camPos: [number, number, number] = [0.0, 1.32, 1.72];
	#camTarget: [number, number, number] = [0.0, 0.0, -0.02];
	#camFov = 42;
	#activePreset: CameraPresetId = 'hero';

	// Scratch math objects (zero per-frame heap allocations)
	#raycaster = new Raycaster();
	#ndc = new Vector2();
	#tmpPos = new Vector3();
	#tmpQuat = new Quaternion();
	#tmpEuler = new Euler(0, 0, 0, 'YXZ');
	#tmpScale = new Vector3(1, 1, 1);
	#tmpMat = new Matrix4();
	#tmpColor = new Color();

	constructor(canvas: HTMLCanvasElement, callbacks: Table3DCallbacks = {}) {
		this.#canvas = canvas;
		this.#callbacks = callbacks;
	}

	async init(): Promise<void> {
		const support = probeGpuSupport();
		if (!support.webgpu && !support.webgl2) {
			const err = new GpuUnavailableError(
				'Neither WebGPU nor WebGL2 is available in this browser.'
			);
			this.#callbacks.onFallback?.(err.message);
			throw err;
		}

		// Attach WebGL context loss listeners before renderer init.
		this.#canvas.addEventListener('webglcontextlost', this.#onContextLost, false);
		this.#canvas.addEventListener('webglcontextrestored', this.#onContextRestored, false);

		let renderer: WebGPURenderer | null = null;
		try {
			renderer = new WebGPURenderer({
				canvas: this.#canvas,
				antialias: !support.software,
				powerPreference: 'high-performance'
			});
			await renderer.init();
		} catch {
			renderer?.dispose();
			renderer = null;
			if (support.webgl2) {
				try {
					renderer = new WebGPURenderer({
						canvas: this.#canvas,
						antialias: !support.software,
						forceWebGL: true
					});
					await renderer.init();
				} catch {
					renderer?.dispose();
					renderer = null;
				}
			}
		}

		if (this.#disposed) {
			renderer?.dispose();
			return;
		}
		if (!renderer) {
			const err = new GpuUnavailableError('Could not initialize WebGPU or WebGL2 renderer.');
			this.#callbacks.onFallback?.(err.message);
			throw err;
		}

		this.#renderer = renderer;
		const backendCtor =
			(renderer.backend as { isWebGPUBackend?: boolean; isWebGLBackend?: boolean }) ?? {};
		this.#backend = backendCtor.isWebGPUBackend
			? 'webgpu'
			: backendCtor.isWebGLBackend
				? 'webgl2'
				: support.webgpu
					? 'webgpu'
					: 'webgl2';

		this.#softwareGpu = support.software;
		if (this.#softwareGpu) {
			this.#quality = 'medium';
		}

		renderer.info.autoReset = false;
		renderer.toneMapping = ACESFilmicToneMapping;
		renderer.toneMappingExposure = 1.08;
		renderer.shadowMap.enabled = this.#quality === 'high';
		renderer.setClearColor(0x0a0c11, 1);

		this.#scene.background = new Color(0x0a0c11);
		this.#setupLighting();
		this.#setupResize();
		this.#setupPointerInteractions();
		prepareFoley3D();

		await this.#loadAssets(renderer);
		if (this.#disposed) return;

		this.#ready = true;
		if (this.#latestSync) this.sync(this.#latestSync);
		this.#physics.preload();
		this.#callbacks.onReady?.(this.diagnostics());

		this.#lastFrameMs = performance.now();
		this.#loop(this.#lastFrameMs);
	}

	sync(state: Table3DSyncState): void {
		this.#latestSync = state;
		if (!this.#ready || this.#disposed) return;

		const { view, motion, sound } = state;
		const count = view.settings.seat_count;
		const mine = view.you.seat;
		const hand = view.hand;
		const result = hand?.result ?? null;
		const handNo = hand?.hand_no ?? null;

		const newHand = handNo !== null && handNo !== this.#lastHandNo;
		if (newHand) {
			this.#cardSlots.clear();
			this.#chipArcs = [];
			this.#physics.clear();
			this.#lastBoardLen = 0;
			this.#lastActionCount = 0;
			this.#lastBets = view.seats.map((s) => s?.bet ?? 0);
			this.#lastSettled = false;
			this.#lastFolded = view.seats.map((s) => Boolean(s?.folded));
			this.#lastShownCount = 0;
		}
		this.#lastHandNo = handNo;

		// 1. Dealer button target
		if (hand && hand.button >= 0 && hand.button < count) {
			const anchor = seatAnchorFor(hand.button, mine, count);
			this.#dealerTarget = anchor.dealerPos;
			if (newHand && motion <= 0) {
				this.#dealerPos = [...anchor.dealerPos];
			}
		}

		// 2. Active turn felt spotlight
		if (this.#feltHandle) {
			const turn = hand && !result ? view.turn : null;
			if (turn && turn.seat >= 0 && turn.seat < count) {
				const anchor = seatAnchorFor(turn.seat, mine, count);
				const clock = clockLeft(turn, state.now);
				this.#feltHandle.setActiveSeat(anchor.cardsPos[0], anchor.cardsPos[2], 1.0, clock.bank);
			} else {
				this.#feltHandle.setActiveSeat(0, 0, 0, false);
			}
		}

		// 3. Detect newly appended actions for spatial check knock / bet toss / all-in stinger
		const actions = hand?.actions ?? [];
		if (actions.length > this.#lastActionCount) {
			const fresh = actions.slice(this.#lastActionCount);
			for (const act of fresh) {
				if (act.seat < 0 || act.seat >= count) continue;
				const anchor = seatAnchorFor(act.seat, mine, count);
				if (act.action === 'check') {
					playSpatialFoley('check-knock', sound, anchor.cardsPos);
				} else if (act.action === 'fold') {
					playSpatialFoley('card-slide', sound, anchor.cardsPos);
				} else if (act.added > 0) {
					const tiers = decomposeAmountToTiers(
						act.added,
						view.settings.big_blind,
						act.all_in ? 12 : 6
					);
					if (motion > 0) {
						const usedRapier = this.#physics.toss(
							anchor.stackPos,
							anchor.betPos,
							tiers,
							act.all_in
						);
						if (!usedRapier) {
							this.#spawnChipArcs(anchor.stackPos, anchor.betPos, tiers, act.all_in ? 0.08 : 0.045);
						}
					}
					if (act.all_in) {
						playSpatialFoley('allin-stinger', sound, anchor.betPos);
					} else {
						playSpatialFoley(tiers.length > 2 ? 'chip-stack' : 'chip-single', sound, anchor.betPos);
					}
				}
			}
		}
		this.#lastActionCount = actions.length;

		// 4. Street bet sweep into center pot & pot award to winners
		const currentBets = view.seats.map((s) => (result ? 0 : (s?.bet ?? 0)));
		if (!newHand && handNo !== null) {
			let swept = false;
			for (let s = 0; s < count; s++) {
				if ((this.#lastBets[s] ?? 0) > 0 && currentBets[s] === 0) {
					swept = true;
					if (motion > 0) {
						const anchor = seatAnchorFor(s, mine, count);
						const tiers = decomposeAmountToTiers(this.#lastBets[s], view.settings.big_blind, 5);
						this.#spawnChipArcs(anchor.betPos, POT_POSITIONS[0], tiers, 0.05);
					}
				}
			}
			if (swept && !result) {
				playSpatialFoley('pot-sweep', sound, POT_POSITIONS[0], 0.85);
			}
		}

		const settled = result !== null;
		if (settled && !this.#lastSettled && result) {
			let awarded = false;
			result.winnings.forEach((won, seat) => {
				if (won <= 0 || seat >= count) return;
				awarded = true;
				const anchor = seatAnchorFor(seat, mine, count);
				if (motion > 0) {
					const tiers = decomposeAmountToTiers(won, view.settings.big_blind, 10);
					this.#spawnChipArcs(POT_POSITIONS[0], anchor.stackPos, tiers, 0.085);
				}
				playSpatialFoley('pot-sweep', sound, anchor.stackPos);
			});
			if (result.showdown && awarded) {
				playSpatialFoley('showdown-stinger', sound, [0, 0.05, -0.05]);
			}
		}
		this.#lastBets = currentBets;
		this.#lastSettled = settled;

		// 5. Sync hole cards & community board cards
		this.#syncCards(state, newHand);

		// 6. Sync static chip stacks (player stacks, active bets, center/side pots)
		this.#syncNameplates(state);
	}

	diagnostics(): Table3DDiagnostics {
		const mem = (this.#renderer?.info as { memory?: { geometries?: number; textures?: number } })
			?.memory;
		return {
			ready: this.#ready,
			backend: this.#backend,
			drawCalls: this.#lastDrawCalls || this.#renderer?.info?.render?.drawCalls || 0,
			cardsVisible: this.#cardsVisible,
			chipsVisible: this.#chipsVisible,
			quality: this.#quality,
			fps: Math.round(1000 / Math.max(1, this.#frameEmaMs)),
			frameMs: Number(this.#frameEmaMs.toFixed(1)),
			renderMs: Number(this.#renderEmaMs.toFixed(1)),
			geometries: mem?.geometries ?? 0,
			textures: mem?.textures ?? 0,
			preset: this.#activePreset,
			peeking: this.#peekHover || this.#peekHold,
			fidgetCount: this.#fidgetCount
		};
	}

	dispose(): void {
		if (this.#disposed) return;
		this.#disposed = true;
		if (this.#frameTimer !== null) {
			clearTimeout(this.#frameTimer);
			this.#frameTimer = null;
		}
		if (this.#rafId) cancelAnimationFrame(this.#rafId);
		this.#rafId = 0;

		this.#resizeObserver?.disconnect();
		this.#resizeObserver = null;

		this.#canvas.removeEventListener('webglcontextlost', this.#onContextLost);
		this.#canvas.removeEventListener('webglcontextrestored', this.#onContextRestored);
		this.#canvas.removeEventListener('pointermove', this.#onPointerMove);
		this.#canvas.removeEventListener('pointerdown', this.#onPointerDown);
		this.#canvas.removeEventListener('pointerup', this.#onPointerUp);
		this.#canvas.removeEventListener('pointerleave', this.#onPointerLeave);
		this.#canvas.removeEventListener('dblclick', this.#onDoubleClick);

		this.#physics.dispose();
		this.#nameplates?.dispose();
		this.#ktx2?.dispose();
		this.#envRT?.dispose();
		this.#pmrem?.dispose();

		this.#scene.traverse((obj) => {
			if (obj instanceof Mesh || obj instanceof InstancedMesh) {
				obj.geometry?.dispose();
				const mats = Array.isArray(obj.material) ? obj.material : [obj.material];
				for (const mat of mats) mat?.dispose();
			}
		});
		for (const d of this.#disposables) d.dispose();
		this.#disposables = [];

		this.#renderer?.dispose();
		this.#renderer = null;
	}

	#setupLighting(): void {
		// Cool-slate cardroom ambient fill (6500K) so dark walnut & leather keep rich silhouette
		const hemi = new HemisphereLight(0xd8e2f5, 0x1a202c, 0.9);
		this.#scene.add(hemi);

		// Warm 3000K overhead pendant pool centered above the felt
		const key = new SpotLight(0xffebd0, 6.2, 7.5, Math.PI * 0.48, 0.6, 1.2);
		key.position.set(0.0, 1.75, 0.08);
		key.target.position.set(0, 0, -0.02);
		key.castShadow = this.#quality === 'high';
		key.shadow.mapSize.set(1024, 1024);
		key.shadow.bias = -0.0004;
		key.shadow.camera.near = 0.6;
		key.shadow.camera.far = 3.5;
		this.#scene.add(key);
		this.#scene.add(key.target);
		this.#keyLight = key;
	}

	#setupResize(): void {
		const updateSize = () => {
			const rect =
				this.#canvas.parentElement?.getBoundingClientRect() ?? this.#canvas.getBoundingClientRect();
			const w = Math.max(160, Math.floor(rect.width || 640));
			const h = Math.max(120, Math.floor(rect.height || 360));
			if (w === this.#width && h === this.#height && this.#renderer) return;
			this.#width = w;
			this.#height = h;
			this.#camera.aspect = w / h;
			this.#camera.updateProjectionMatrix();
			this.#applyRendererSize();
		};
		updateSize();
		if (typeof ResizeObserver !== 'undefined') {
			this.#resizeObserver = new ResizeObserver(updateSize);
			this.#resizeObserver.observe(this.#canvas.parentElement ?? this.#canvas);
		}
	}

	#applyRendererSize(): void {
		if (!this.#renderer) return;
		const dprCap = this.#softwareGpu
			? 0.5
			: this.#slowGpu
				? 0.65
				: this.#quality === 'high'
					? 2
					: 1.25;
		const dpr = Math.min(window.devicePixelRatio || 1, dprCap);
		this.#renderer.setPixelRatio(dpr);
		// Pass updateStyle = false so Three.js NEVER sets inline canvas.style.* (strict CSP).
		this.#renderer.setSize(this.#width, this.#height, false);
	}

	async #loadAssets(renderer: WebGPURenderer): Promise<void> {
		await MeshoptDecoder.ready;

		const ktx2 = new SelfHostedKTX2Loader();
		ktx2.detectSupport(renderer);
		this.#ktx2 = ktx2;

		const gltfLoader = new GLTFLoader();
		gltfLoader.setMeshoptDecoder(MeshoptDecoder);
		gltfLoader.setKTX2Loader(ktx2);

		const hdrLoader = new HDRLoader();

		const [
			atlasResp,
			hdrTex,
			tableGltf,
			propsGltf,
			loungeGltf,
			chipGltf,
			cardGltf,
			cardsFacesTex,
			cardsBacksTex,
			tableFeltOrmTex,
			feltWeaveNormalTex,
			feltWeaveOrmTex,
			woodBaseTex,
			woodNormalTex,
			leatherNormalTex
		] = await Promise.all([
			fetch('/3d/textures/cards-atlas.json').then((r) => {
				if (!r.ok) throw new Error(`cards-atlas.json answered ${r.status}`);
				return r.json() as Promise<CardsAtlasJson>;
			}),
			hdrLoader.loadAsync('/3d/env/cardroom.hdr'),
			gltfLoader.loadAsync('/3d/models/poker-table.glb'),
			gltfLoader.loadAsync('/3d/models/table-props.glb'),
			gltfLoader.loadAsync('/3d/models/lounge-room.glb'),
			gltfLoader.loadAsync('/3d/models/clay-chip.glb'),
			gltfLoader.loadAsync('/3d/models/playing-card.glb'),
			ktx2.loadAsync('/3d/textures/cards-faces.ktx2'),
			ktx2.loadAsync('/3d/textures/cards-backs.ktx2'),
			ktx2.loadAsync('/3d/textures/table-felt-orm.ktx2'),
			ktx2.loadAsync('/3d/textures/felt-weave-normal.ktx2'),
			ktx2.loadAsync('/3d/textures/felt-weave-orm.ktx2'),
			ktx2.loadAsync('/3d/textures/wood-walnut-base.ktx2'),
			ktx2.loadAsync('/3d/textures/wood-walnut-normal.ktx2'),
			ktx2.loadAsync('/3d/textures/leather-grain-normal.ktx2')
		]);

		if (this.#disposed) return;

		this.#atlas = atlasResp;

		// Track textures for disposal
		for (const tex of [
			hdrTex,
			cardsFacesTex,
			cardsBacksTex,
			tableFeltOrmTex,
			feltWeaveNormalTex,
			feltWeaveOrmTex,
			woodBaseTex,
			woodNormalTex,
			leatherNormalTex
		]) {
			this.#disposables.push(tex);
		}

		// Configure sRGB & tiling
		cardsFacesTex.colorSpace = SRGBColorSpace;
		cardsBacksTex.colorSpace = SRGBColorSpace;
		woodBaseTex.colorSpace = SRGBColorSpace;

		for (const tiled of [
			feltWeaveNormalTex,
			feltWeaveOrmTex,
			woodBaseTex,
			woodNormalTex,
			leatherNormalTex
		]) {
			tiled.wrapS = RepeatWrapping;
			tiled.wrapT = RepeatWrapping;
		}
		feltWeaveNormalTex.repeat.set(18, 18);
		woodBaseTex.repeat.set(4, 4);
		woodNormalTex.repeat.set(4, 4);
		leatherNormalTex.repeat.set(14, 14);

		// Environment IBL via PMREMGenerator
		const pmrem = new PMREMGenerator(renderer);
		this.#pmrem = pmrem;
		this.#envRT = pmrem.fromEquirectangular(hdrTex);
		this.#scene.environment = this.#envRT.texture;
		hdrTex.dispose();

		// TSL Wool Felt Material
		const feltHandle = createFeltNodeMaterial({
			tableOrm: tableFeltOrmTex,
			weaveNormal: feltWeaveNormalTex,
			weaveOrm: feltWeaveOrmTex
		});
		this.#feltHandle = feltHandle;

		// Attach hero table with upgraded PBR/TSL materials, merged to 1 draw call per material (7 total)
		const matsByName = new Map<string, Material>();
		tableGltf.scene.traverse((obj) => {
			if (!(obj instanceof Mesh)) return;
			const mat = obj.material as Material | undefined;
			const name = mat?.name ?? '';
			if (name === 'felt-baize' || obj.name === 'Table_Felt') {
				mat?.dispose();
				obj.material = feltHandle.material;
				return;
			}
			const shared = matsByName.get(name);
			if (shared) {
				if (mat && mat !== shared) mat.dispose();
				obj.material = shared;
				return;
			}
			if (
				(name === 'walnut-racetrack' || name === 'pedestal-wood') &&
				mat instanceof MeshStandardMaterial
			) {
				mat.map = woodBaseTex;
				mat.normalMap = woodNormalTex;
				mat.normalScale.set(0.35, 0.35);
				mat.roughness = name === 'walnut-racetrack' ? 0.32 : 0.38;
				mat.needsUpdate = true;
			} else if (name === 'leather-rail' && mat instanceof MeshStandardMaterial) {
				mat.normalMap = leatherNormalTex;
				mat.normalScale.set(0.45, 0.45);
				mat.roughness = 0.58;
				mat.needsUpdate = true;
			}
			if (mat && name) matsByName.set(name, mat);
		});
		const mergedTable = buildMergedStaticGroup(tableGltf.scene, {
			receiveShadow: true,
			castShadow: false
		});
		this.#scene.add(mergedTable);

		// Attach static table props (card shoe) merged by material; keep movable Prop_DealerButton
		// detached and exclude Prop_PendantLamp so its hanging shades never occlude the hero camera.
		const skipProps = new Set(['Prop_DealerButton', 'Prop_PendantLamp']);
		const mergedProps = buildMergedStaticGroup(propsGltf.scene, {
			skipNames: skipProps,
			receiveShadow: true,
			castShadow: false
		});
		this.#scene.add(mergedProps);
		const dealerObj = propsGltf.scene.getObjectByName('Prop_DealerButton');
		if (dealerObj) {
			propsGltf.scene.updateMatrixWorld(true);
			const dealerWorldPos = new Vector3();
			dealerObj.getWorldPosition(dealerWorldPos);
			// Shift only translation to origin so the quantized 0.026 scale (52 mm diameter) stays intact.
			const centerShift = new Matrix4().makeTranslation(
				-dealerWorldPos.x,
				-dealerWorldPos.y,
				-dealerWorldPos.z
			);
			const dealerGroup = new Group();
			dealerObj.traverse((child) => {
				if (child instanceof Mesh) {
					const g = dequantizeGeometry(child.geometry);
					const centeredMat = new Matrix4().multiplyMatrices(centerShift, child.matrixWorld);
					g.applyMatrix4(centeredMat);
					const m = new Mesh(g, child.material);
					m.castShadow = (child.material as Material | undefined)?.name === 'ivory-acrylic';
					m.receiveShadow = true;
					dealerGroup.add(m);
				}
			});
			dealerGroup.position.set(this.#dealerPos[0], this.#dealerPos[1], this.#dealerPos[2]);
			this.#dealerButton = dealerGroup;
			this.#scene.add(dealerGroup);
		}

		// Attach lounge room shell merged by material (3 draw calls)
		const mergedLounge = buildMergedStaticGroup(loungeGltf.scene, {
			receiveShadow: false,
			castShadow: false
		});
		this.#scene.add(mergedLounge);

		// Build 3-draw-call InstancedMesh system for all 52 cards
		this.#buildInstancedCards(cardGltf.scene, cardsFacesTex, cardsBacksTex);

		// Build 3-draw-call InstancedMesh system for all clay chips
		this.#buildInstancedChips(chipGltf.scene);

		// Build 1-draw-call InstancedMesh system for all 9 seat nameplates
		this.#buildInstancedNameplates();
	}

	#buildInstancedCards(cardRoot: Group, facesTex: Texture, backsTex: Texture): void {
		cardRoot.updateMatrixWorld(true);
		const rootInv = cardRoot.matrixWorld.clone().invert();
		const prims = new Map<string, BufferGeometry>();
		cardRoot.traverse((obj) => {
			if (!(obj instanceof Mesh)) return;
			const matName = (obj.material as Material | undefined)?.name ?? '';
			if (matName === 'card-face' || matName === 'card-back' || matName === 'card-edge') {
				prims.set(matName, bakePrimitiveGeometry(obj, rootInv));
			}
		});

		const faceGeom =
			prims.get('card-face') ?? new PlaneGeometry(CARD_DIMENSIONS.width, CARD_DIMENSIONS.height);
		const backGeom = prims.get('card-back') ?? faceGeom.clone();
		const edgeGeom = prims.get('card-edge') ?? faceGeom.clone();

		const uvArr = new Float32Array(MAX_CARDS * 4);
		const backArr = new Float32Array(MAX_CARDS * 4);
		const flexArr = new Float32Array(MAX_CARDS * 4);
		const uvAttr = new InstancedBufferAttribute(uvArr, 4);
		const backAttr = new InstancedBufferAttribute(backArr, 4);
		const flexAttr = new InstancedBufferAttribute(flexArr, 4);

		for (const g of [faceGeom, backGeom, edgeGeom]) {
			g.setAttribute('aUvRect', uvAttr);
			g.setAttribute('aBackRect', backAttr);
			g.setAttribute('aCardFlex', flexAttr);
		}

		const mats = createCardNodeMaterials(facesTex, backsTex);
		const faceMesh = new InstancedMesh(faceGeom, mats.face, MAX_CARDS);
		const backMesh = new InstancedMesh(backGeom, mats.back, MAX_CARDS);
		const edgeMesh = new InstancedMesh(edgeGeom, mats.edge, MAX_CARDS);

		for (const m of [faceMesh, backMesh, edgeMesh]) {
			m.frustumCulled = false;
			// Only the face primitive casts shadows (back & edge are coplanar 0.32mm card stock)
			m.castShadow = m === faceMesh;
			m.receiveShadow = true;
			m.count = 0;
			this.#scene.add(m);
		}

		this.#cardFaceMesh = faceMesh;
		this.#cardBackMesh = backMesh;
		this.#cardEdgeMesh = edgeMesh;
		this.#cardUvAttr = uvAttr;
		this.#cardBackUvAttr = backAttr;
		this.#cardFlexAttr = flexAttr;
	}

	#buildInstancedChips(chipRoot: Group): void {
		chipRoot.updateMatrixWorld(true);
		const rootInv = chipRoot.matrixWorld.clone().invert();
		const prims = new Map<string, BufferGeometry>();
		chipRoot.traverse((obj) => {
			if (!(obj instanceof Mesh)) return;
			const matName = (obj.material as Material | undefined)?.name ?? '';
			if (
				matName === 'clay-chip-body' ||
				matName === 'clay-chip-stripe' ||
				matName === 'clay-chip-inlay'
			) {
				prims.set(matName, bakePrimitiveGeometry(obj, rootInv));
			}
		});

		const bodyGeom = prims.get('clay-chip-body');
		const stripeGeom = prims.get('clay-chip-stripe');
		const inlayGeom = prims.get('clay-chip-inlay');
		if (!bodyGeom || !stripeGeom || !inlayGeom) return;

		const bodyMat = new MeshStandardMaterial({ color: 0xffffff, roughness: 0.54, metalness: 0.04 });
		const stripeMat = new MeshStandardMaterial({
			color: 0xffffff,
			roughness: 0.48,
			metalness: 0.04
		});
		const inlayMat = new MeshStandardMaterial({ color: 0xffffff, roughness: 0.4, metalness: 0.06 });

		const bodyMesh = new InstancedMesh(bodyGeom, bodyMat, MAX_CHIPS);
		const stripeMesh = new InstancedMesh(stripeGeom, stripeMat, MAX_CHIPS);
		const inlayMesh = new InstancedMesh(inlayGeom, inlayMat, MAX_CHIPS);

		for (const m of [bodyMesh, stripeMesh, inlayMesh]) {
			m.frustumCulled = false;
			// Only the chip body casts shadows (stripe & inlay are flush with the cylinder)
			m.castShadow = m === bodyMesh;
			m.receiveShadow = true;
			m.count = 0;
			// Initialize instanceColor buffer up front
			for (let i = 0; i < MAX_CHIPS; i++) {
				m.setMatrixAt(i, ZERO_MAT);
				m.setColorAt(i, this.#tmpColor.setHex(0xffffff));
			}
			this.#scene.add(m);
		}

		this.#chipBodyMesh = bodyMesh;
		this.#chipStripeMesh = stripeMesh;
		this.#chipInlayMesh = inlayMesh;
	}

	#buildInstancedNameplates(): void {
		const atlas = new SeatNameplateAtlas();
		this.#nameplates = atlas;

		const geom = new PlaneGeometry(0.32, 0.32);
		const uvArr = new Float32Array(MAX_PLATES * 4);
		const alphaArr = new Float32Array(MAX_PLATES);
		for (let i = 0; i < MAX_PLATES; i++) {
			const [u0, v0, us, vs] = atlas.uvRect(i);
			uvArr[i * 4] = u0;
			uvArr[i * 4 + 1] = v0;
			uvArr[i * 4 + 2] = us;
			uvArr[i * 4 + 3] = vs;
			alphaArr[i] = 1;
		}
		const uvAttr = new InstancedBufferAttribute(uvArr, 4);
		const alphaAttr = new InstancedBufferAttribute(alphaArr, 1);
		geom.setAttribute('aPlateUv', uvAttr);
		geom.setAttribute('aPlateAlpha', alphaAttr);

		const mat = createNameplateNodeMaterial(atlas.texture);
		const mesh = new InstancedMesh(geom, mat, MAX_PLATES);
		mesh.frustumCulled = false;
		mesh.renderOrder = 10;
		mesh.count = 0;
		this.#scene.add(mesh);

		this.#plateMesh = mesh;
		this.#plateAlphaAttr = alphaAttr;
	}

	#spawnChipArcs(
		from: Vec3Tuple,
		to: Vec3Tuple,
		tiers: readonly ('white' | 'red' | 'blue' | 'green' | 'black' | 'violet' | 'gold')[],
		arcHeight: number
	): void {
		const count = Math.min(tiers.length, 8);
		for (let i = 0; i < count; i++) {
			const spread = (i - (count - 1) / 2) * 0.014;
			this.#chipArcs.push({
				from: [from[0] + spread, from[1] + 0.008, from[2]],
				to: [to[0] + spread * 0.6, to[1] + i * CHIP_DIMENSIONS.thickness, to[2]],
				elapsed: 0,
				delay: i * 0.025,
				duration: 0.34,
				arcHeight: arcHeight + (i % 3) * 0.01,
				tier: tiers[i],
				spin: (i % 2 === 0 ? 1 : -1) * Math.PI * 1.4
			});
		}
	}

	#syncCards(state: Table3DSyncState, newHand: boolean): void {
		const { view, motion, sound } = state;
		const count = view.settings.seat_count;
		const mine = view.you.seat;
		const hand = view.hand;
		const result = hand?.result ?? null;

		const activeIds = new Set<string>();
		let dealOrder = 0;

		// A. Community board cards (0..4)
		const board = hand?.board ?? [];
		for (let i = 0; i < board.length; i++) {
			const id = `board-${i}`;
			activeIds.add(id);
			const card = board[i];
			const [bx, by, bz] = BOARD_POSITIONS[i];
			const targetPose: CardPose = {
				x: bx,
				y: by,
				z: bz,
				rx: 0,
				ry: 0,
				rz: 0,
				dealBend: 0,
				peekLift: 0
			};
			const existing = this.#cardSlots.get(id);
			if (!existing) {
				const fromPose: CardPose = {
					x: SHOE_ORIGIN[0],
					y: SHOE_ORIGIN[1],
					z: SHOE_ORIGIN[2],
					rx: Math.PI,
					ry: 0,
					rz: 0,
					dealBend: 0,
					peekLift: 0
				};
				const delay = i >= this.#lastBoardLen ? (i - this.#lastBoardLen) * 0.08 : 0;
				const slot: CardSlotState = {
					id,
					card,
					faceUp: true,
					highlight: result?.showdown ? 0.55 : 0,
					dim: 0,
					pose: motion > 0 ? { ...fromPose } : { ...targetPose },
					tween:
						motion > 0
							? {
									from: fromPose,
									to: targetPose,
									elapsed: 0,
									delay,
									duration: 0.34,
									arcHeight: 0.055,
									peakBend: 0.65,
									flipFlip: true
								}
							: null,
					isHeroHole: false
				};
				this.#cardSlots.set(id, slot);
			} else {
				existing.card = card;
				existing.highlight = result?.showdown ? 0.55 : 0;
			}
		}

		if (board.length > this.#lastBoardLen) {
			playSpatialFoley('card-flip', sound, BOARD_POSITIONS[Math.min(4, board.length - 1)]);
		}
		this.#lastBoardLen = board.length;

		// B. Seat hole cards (2 cards per dealt seat)
		let shownCount = 0;
		for (let seat = 0; seat < count; seat++) {
			const info = view.seats[seat];
			if (!info || (!info.has_cards && !info.cards)) continue;

			const anchor = seatAnchorFor(seat, mine, count);
			const isMe = seat === mine;
			const cards = info.cards;
			const faceUp = Boolean(cards && cards.length > 0);
			if (!isMe && faceUp) shownCount++;
			const folded = info.folded;
			const won = Boolean(result && (result.winnings[seat] ?? 0) > 0);
			const wasFolded = this.#lastFolded[seat] ?? false;

			// Compute right vector in world space to fan the 2 hole cards side-by-side
			const rightX = Math.cos(anchor.yaw);
			const rightZ = -Math.sin(anchor.yaw);

			for (let c = 0; c < 2; c++) {
				const id = `seat-${seat}-${c}`;
				activeIds.add(id);
				const fanOffset = (c === 0 ? -1 : 1) * (isMe ? 0.029 : 0.022);
				const fanYaw = anchor.yaw + (c === 0 ? 0.075 : -0.075);
				const targetPose: CardPose = folded
					? {
							x: MUCK_ORIGIN[0] + (c - 0.5) * 0.02,
							y: MUCK_ORIGIN[1] + c * 0.0005,
							z: MUCK_ORIGIN[2],
							rx: Math.PI,
							ry: anchor.yaw * 0.3,
							rz: 0,
							dealBend: 0,
							peekLift: 0
						}
					: {
							x: anchor.cardsPos[0] + rightX * fanOffset,
							y: anchor.cardsPos[1] + c * 0.0007,
							z: anchor.cardsPos[2] + rightZ * fanOffset,
							rx: faceUp ? 0 : Math.PI,
							ry: fanYaw,
							rz: 0,
							dealBend: 0,
							peekLift: 0
						};

				const existing = this.#cardSlots.get(id);
				if (!existing) {
					const fromPose: CardPose = {
						x: SHOE_ORIGIN[0],
						y: SHOE_ORIGIN[1],
						z: SHOE_ORIGIN[2],
						rx: Math.PI,
						ry: 0,
						rz: 0,
						dealBend: 0,
						peekLift: 0
					};
					const delay = newHand ? dealOrder * 0.055 : 0;
					dealOrder++;
					const slot: CardSlotState = {
						id,
						card: cards?.[c] ?? null,
						faceUp,
						highlight: won ? 1.0 : 0,
						dim: folded ? 1 : 0,
						pose: motion > 0 && !folded ? { ...fromPose } : { ...targetPose },
						tween:
							motion > 0 && !folded
								? {
										from: fromPose,
										to: targetPose,
										elapsed: 0,
										delay,
										duration: 0.32,
										arcHeight: 0.06,
										peakBend: 0.72,
										flipFlip: faceUp
									}
								: null,
						isHeroHole: isMe && !folded
					};
					this.#cardSlots.set(id, slot);
				} else {
					const becameFaceUp = !existing.faceUp && faceUp;
					const justFolded = !wasFolded && folded;
					existing.card = cards?.[c] ?? existing.card;
					existing.faceUp = faceUp;
					existing.highlight = won ? 1.0 : 0;
					existing.dim = folded ? 1 : 0;
					existing.isHeroHole = isMe && !folded;

					if ((becameFaceUp || justFolded) && motion > 0) {
						existing.tween = {
							from: { ...existing.pose },
							to: targetPose,
							elapsed: 0,
							delay: c * 0.04,
							duration: justFolded ? 0.28 : 0.3,
							arcHeight: justFolded ? 0.022 : 0.045,
							peakBend: justFolded ? 0.35 : 0.5,
							flipFlip: becameFaceUp
						};
					} else if (!existing.tween) {
						existing.pose = targetPose;
					}
				}
			}
			this.#lastFolded[seat] = folded;
		}

		if (newHand && dealOrder > 0) {
			playSpatialFoley('card-deal', sound, SHOE_ORIGIN);
		} else if (shownCount > this.#lastShownCount) {
			playSpatialFoley('card-flip', sound, [0, 0.04, -0.15]);
		}
		this.#lastShownCount = shownCount;

		// Remove stale card slots (e.g. between hands)
		for (const id of [...this.#cardSlots.keys()]) {
			if (!activeIds.has(id)) this.#cardSlots.delete(id);
		}
	}

	#syncNameplates(state: Table3DSyncState): void {
		if (!this.#nameplates) return;
		const { view } = state;
		const count = view.settings.seat_count;
		const mine = view.you.seat;
		const hand = view.hand;
		const result = hand?.result ?? null;
		const inHand = Boolean(hand && !result);

		const entries: NameplateEntry[] = [];
		for (let place = 0; place < count; place++) {
			const seat = (place + (mine ?? 0)) % count;
			const info = view.seats[seat];
			entries.push({
				seat,
				info,
				emptyState: info ? 'empty' : emptyAt(view, seat),
				me: seat === mine,
				button: hand?.button === seat,
				acting: inHand && view.turn?.seat === seat,
				turn: inHand ? view.turn : null,
				now: state.now,
				won: result ? (result.winnings[seat] ?? 0) : 0,
				reaction: state.reactions[seat]?.text ?? null,
				relation: info ? state.relationFor(info.ref) : '',
				voice: info ? state.voiceFor(seat, info.ref, seat === mine) : null
			});
		}
		this.#nameplates.update(entries);
	}

	#updateInstances(dt: number): void {
		const state = this.#latestSync;
		if (!state || !this.#atlas) return;
		const { view, motion, back } = state;
		const count = view.settings.seat_count;
		const mine = view.you.seat;
		const hand = view.hand;
		const result = hand?.result ?? null;

		// 1. Update peek & fidget springs
		this.#peekSpring.target = this.#peekHover || this.#peekHold ? 1 : 0;
		const peekAmt = stepSpring(this.#peekSpring, dt, 16, motion);
		const fidgetAmt = stepSpring(this.#fidgetSpring, dt, 18, motion);

		// 2. Update dealer button glide
		if (this.#dealerButton) {
			dampVec3(this.#dealerPos, this.#dealerTarget, 10, dt, motion);
			this.#dealerButton.position.set(this.#dealerPos[0], this.#dealerPos[1], this.#dealerPos[2]);
		}

		// 3. Update felt pulse
		this.#feltHandle?.setTime(motion > 0 ? this.#clockSec : 0);

		// 4. Update instanced cards
		if (
			this.#cardFaceMesh &&
			this.#cardBackMesh &&
			this.#cardEdgeMesh &&
			this.#cardUvAttr &&
			this.#cardBackUvAttr &&
			this.#cardFlexAttr
		) {
			const backUv = backUvFor(this.#atlas, back);
			let idx = 0;
			for (const slot of this.#cardSlots.values()) {
				if (idx >= MAX_CARDS) break;
				if (slot.tween) {
					const step = stepCardTween(slot.tween, dt, motion);
					slot.pose = step.pose;
					if (step.done) slot.tween = null;
				}
				const p = slot.pose;
				const liftY = slot.isHeroHole ? peekAmt * 0.008 : 0;
				this.#tmpPos.set(p.x, p.y + liftY, p.z);
				this.#tmpEuler.set(p.rx, p.ry, p.rz, 'YXZ');
				this.#tmpQuat.setFromEuler(this.#tmpEuler);
				this.#tmpScale.set(1, 1, 1);
				this.#tmpMat.compose(this.#tmpPos, this.#tmpQuat, this.#tmpScale);

				this.#cardFaceMesh.setMatrixAt(idx, this.#tmpMat);
				this.#cardBackMesh.setMatrixAt(idx, this.#tmpMat);
				this.#cardEdgeMesh.setMatrixAt(idx, this.#tmpMat);

				const fUv = faceUvFor(this.#atlas, slot.card);
				this.#cardUvAttr.setXYZW(idx, fUv[0], fUv[1], fUv[2], fUv[3]);
				this.#cardBackUvAttr.setXYZW(idx, backUv[0], backUv[1], backUv[2], backUv[3]);
				this.#cardFlexAttr.setXYZW(
					idx,
					p.dealBend,
					slot.isHeroHole ? peekAmt : p.peekLift,
					slot.highlight,
					slot.dim
				);
				idx++;
			}

			this.#cardsVisible = idx;
			this.#cardFaceMesh.count = idx;
			this.#cardBackMesh.count = idx;
			this.#cardEdgeMesh.count = idx;
			this.#cardFaceMesh.instanceMatrix.needsUpdate = true;
			this.#cardBackMesh.instanceMatrix.needsUpdate = true;
			this.#cardEdgeMesh.instanceMatrix.needsUpdate = true;
			this.#cardUvAttr.needsUpdate = true;
			this.#cardBackUvAttr.needsUpdate = true;
			this.#cardFlexAttr.needsUpdate = true;
		}

		// 5. Update instanced chips (stacks + bets + pots + physics + arcs)
		if (this.#chipBodyMesh && this.#chipStripeMesh && this.#chipInlayMesh) {
			let cIdx = 0;
			const putChip = (
				x: number,
				y: number,
				z: number,
				quat: Quaternion,
				tier: keyof typeof CHIP_PALETTE
			) => {
				if (cIdx >= MAX_CHIPS) return;
				this.#tmpPos.set(x, y, z);
				this.#tmpScale.set(1, 1, 1);
				this.#tmpMat.compose(this.#tmpPos, quat, this.#tmpScale);
				this.#chipBodyMesh!.setMatrixAt(cIdx, this.#tmpMat);
				this.#chipStripeMesh!.setMatrixAt(cIdx, this.#tmpMat);
				this.#chipInlayMesh!.setMatrixAt(cIdx, this.#tmpMat);

				const pal = CHIP_PALETTE[tier];
				this.#chipBodyMesh!.setColorAt(cIdx, this.#tmpColor.setHex(pal.body));
				this.#chipStripeMesh!.setColorAt(cIdx, this.#tmpColor.setHex(pal.stripe));
				this.#chipInlayMesh!.setColorAt(cIdx, this.#tmpColor.setHex(pal.inlay));
				cIdx++;
			};

			const bb = view.settings.big_blind;
			// Seat stacks & active street bets
			for (let seat = 0; seat < count; seat++) {
				const info = view.seats[seat];
				if (!info) continue;
				const anchor = seatAnchorFor(seat, mine, count);
				const isHero = seat === mine;

				if (info.stack > 0) {
					const stackChips = layoutChipCluster({
						amount: info.stack,
						bigBlind: bb,
						originX: anchor.stackPos[0],
						originZ: anchor.stackPos[2],
						yaw: anchor.yaw,
						maxChips: 24,
						maxPerColumn: 10,
						seed: seat * 17 + 1
					});
					for (let i = 0; i < stackChips.length; i++) {
						const ch = stackChips[i];
						const fidgetLift =
							isHero && i >= stackChips.length - 4 ? Math.max(0, fidgetAmt) * 0.012 : 0;
						this.#tmpEuler.set(0, ch.yaw, 0);
						this.#tmpQuat.setFromEuler(this.#tmpEuler);
						putChip(ch.x, ch.y + fidgetLift, ch.z, this.#tmpQuat, ch.tier);
					}
				}

				if (info.bet > 0 && !result) {
					const betChips = layoutChipCluster({
						amount: info.bet,
						bigBlind: bb,
						originX: anchor.betPos[0],
						originZ: anchor.betPos[2],
						yaw: anchor.yaw,
						maxChips: 12,
						maxPerColumn: 8,
						seed: seat * 29 + 3
					});
					for (const ch of betChips) {
						this.#tmpEuler.set(0, ch.yaw, 0);
						this.#tmpQuat.setFromEuler(this.#tmpEuler);
						putChip(ch.x, ch.y, ch.z, this.#tmpQuat, ch.tier);
					}
				}
			}

			// Center pot & side pots (settled pot amount minus current street bets)
			if (hand && !result) {
				const streetBets = view.seats.reduce((sum, s) => sum + (s?.bet ?? 0), 0);
				const centerPot = Math.max(0, hand.pot - streetBets);
				if (centerPot > 0) {
					const potChips = layoutChipCluster({
						amount: centerPot,
						bigBlind: bb,
						originX: POT_POSITIONS[0][0],
						originZ: POT_POSITIONS[0][2],
						yaw: 0,
						maxChips: 30,
						maxPerColumn: 10,
						seed: 701
					});
					for (const ch of potChips) {
						this.#tmpEuler.set(0, ch.yaw, 0);
						this.#tmpQuat.setFromEuler(this.#tmpEuler);
						putChip(ch.x, ch.y, ch.z, this.#tmpQuat, ch.tier);
					}
				}
			}

			// Live Rapier rigid-body toss chips
			for (const dyn of this.#physics.step(dt, motion)) {
				this.#tmpQuat.set(dyn.qx, dyn.qy, dyn.qz, dyn.qw);
				putChip(dyn.x, dyn.y, dyn.z, this.#tmpQuat, dyn.tier);
			}

			// Live spline pot-sweep / fallback toss chips
			for (let i = this.#chipArcs.length - 1; i >= 0; i--) {
				const arc = this.#chipArcs[i];
				const res = stepChipArc(arc, dt, motion);
				if (res.done) {
					this.#chipArcs.splice(i, 1);
					continue;
				}
				if (res.active) {
					this.#tmpEuler.set(0, res.yaw, 0);
					this.#tmpQuat.setFromEuler(this.#tmpEuler);
					putChip(res.pos[0], res.pos[1], res.pos[2], this.#tmpQuat, arc.tier);
				}
			}

			this.#chipsVisible = cIdx;
			this.#chipBodyMesh.count = cIdx;
			this.#chipStripeMesh.count = cIdx;
			this.#chipInlayMesh.count = cIdx;
			this.#chipBodyMesh.instanceMatrix.needsUpdate = true;
			this.#chipStripeMesh.instanceMatrix.needsUpdate = true;
			this.#chipInlayMesh.instanceMatrix.needsUpdate = true;
			if (this.#chipBodyMesh.instanceColor) this.#chipBodyMesh.instanceColor.needsUpdate = true;
			if (this.#chipStripeMesh.instanceColor) this.#chipStripeMesh.instanceColor.needsUpdate = true;
			if (this.#chipInlayMesh.instanceColor) this.#chipInlayMesh.instanceColor.needsUpdate = true;
		}

		// 6. Update camera choreography
		this.#updateCamera(dt, state);

		// 7. Update billboarded 3D seat nameplates (always face camera cleanly)
		if (this.#plateMesh && this.#plateAlphaAttr) {
			const anchors = seatAnchors3D(count);
			for (let place = 0; place < count; place++) {
				const anchor = anchors[place];
				const isHero = place === 0;
				// Anchor opponent plates neatly above the rail so all 2..9 seats stay inside the frustum,
				// and keep hero's plate cleanly below hero's hole cards.
				const liftY = isHero ? 0.085 : 0.165;
				const outwardX = isHero ? 1.0 : 0.96;
				const outwardZ = isHero ? 1.18 : 1.02;
				this.#tmpPos.set(anchor.railPos[0] * outwardX, liftY, anchor.railPos[2] * outwardZ);
				this.#tmpQuat.copy(this.#camera.quaternion);
				const scale = isHero ? 0.88 : 0.92;
				this.#tmpScale.set(scale, scale, scale);
				this.#tmpMat.compose(this.#tmpPos, this.#tmpQuat, this.#tmpScale);
				this.#plateMesh.setMatrixAt(place, this.#tmpMat);
				this.#plateAlphaAttr.setX(place, 1);
			}
			this.#plateMesh.count = count;
			this.#plateMesh.instanceMatrix.needsUpdate = true;
			this.#plateAlphaAttr.needsUpdate = true;
		}
	}

	#updateCamera(dt: number, state: Table3DSyncState): void {
		const { view, motion, runoutActive, cameraMode } = state;
		const hand = view.hand;
		const isShowdown = Boolean(hand?.result?.showdown);
		const isPeeking = this.#peekHover || this.#peekHold;

		const presetId: CameraPresetId =
			cameraMode === 'auto'
				? autoCameraPreset({
						seatCount: view.settings.seat_count,
						street: hand?.street ?? null,
						isRunout: runoutActive,
						isShowdown,
						isPeeking
					})
				: isPeeking
					? 'peek'
					: cameraMode;

		this.#activePreset = presetId;
		const framed = framedCameraForAspect(CAMERA_PRESETS[presetId], this.#width / this.#height);

		const lambda = presetId === 'peek' ? 7.5 : 4.2;
		dampVec3(this.#camPos, framed.position, lambda, dt, motion);
		dampVec3(this.#camTarget, framed.target, lambda, dt, motion);
		const nextFov = dampScalar(this.#camFov, framed.fov, lambda, dt, motion);

		if (Math.abs(nextFov - this.#camFov) > 0.01) {
			this.#camFov = nextFov;
			this.#camera.fov = nextFov;
			this.#camera.updateProjectionMatrix();
		}

		this.#camera.position.set(this.#camPos[0], this.#camPos[1], this.#camPos[2]);
		this.#camera.lookAt(this.#camTarget[0], this.#camTarget[1], this.#camTarget[2]);
		this.#camera.updateMatrixWorld();
	}

	#scheduleNextFrame(renderMs: number, busyFrameMs: number): void {
		if (this.#disposed) return;
		const cooldown = slowFrameCooldownMs(renderMs, busyFrameMs, this.#softwareGpu || this.#slowGpu);
		this.#lastCooldownMs = cooldown;
		if (cooldown > 0) {
			this.#frameTimer = setTimeout(() => {
				this.#frameTimer = null;
				if (!this.#disposed) {
					this.#rafId = requestAnimationFrame(this.#loop);
				}
			}, cooldown);
		} else {
			this.#rafId = requestAnimationFrame(this.#loop);
		}
	}

	#loop = (nowMs: number): void => {
		if (this.#disposed) return;
		this.#rafId = 0;
		if (this.#contextLost || (typeof document !== 'undefined' && document.hidden)) {
			this.#lastFrameMs = nowMs;
			this.#lastCooldownMs = 0;
			this.#rafId = requestAnimationFrame(this.#loop);
			return;
		}

		const elapsedMs = Math.max(0, nowMs - this.#lastFrameMs);
		const busyFrameMs = elapsedMs < 5000 ? Math.max(0, elapsedMs - this.#lastCooldownMs) : 0;
		const rawDt = Math.max(0, Math.min(0.1, elapsedMs / 1000));
		this.#lastFrameMs = nowMs;
		this.#clockSec += rawDt;
		this.#frameCount++;

		const renderStart = performance.now();
		this.#updateInstances(rawDt);

		if (this.#renderer) {
			try {
				this.#renderer.info.reset();
				this.#renderer.render(this.#scene, this.#camera);
				const calls = this.#renderer.info.render.drawCalls;
				if (calls > 0) this.#lastDrawCalls = calls;
			} catch {
				// Ignore transient single-frame errors during context loss.
			}
		}
		const renderMs = performance.now() - renderStart;

		// Adaptive quality scaling (P12.4): track real frame interval and CPU/GPU render cost.
		// Skip the initial 2 frames (pipeline/shader warmup) and tab-hidden spikes (> 5 s).
		if (this.#frameCount > 2 && elapsedMs > 1 && elapsedMs < 5000) {
			const sampleMs = Math.min(500, Math.max(elapsedMs, renderMs));
			this.#frameEmaMs = this.#frameEmaMs * 0.9 + sampleMs * 0.1;
			this.#renderEmaMs = this.#renderEmaMs * 0.85 + Math.min(500, renderMs) * 0.15;

			if (renderMs > 45 || busyFrameMs > 75) {
				this.#slowRenderStreak++;
			} else {
				this.#slowRenderStreak = 0;
			}

			if (renderMs > 120 || busyFrameMs > 180 || this.#slowRenderStreak >= 3) {
				const needsResize = !this.#slowGpu || this.#quality !== 'medium';
				this.#slowGpu = true;
				this.#quality = 'medium';
				this.#lowTierFrames = 0;
				if (this.#keyLight) this.#keyLight.castShadow = false;
				if (this.#renderer) this.#renderer.shadowMap.enabled = false;
				if (needsResize) this.#applyRendererSize();
			} else if (this.#quality === 'high' && this.#frameEmaMs > 24) {
				this.#lowTierFrames++;
				if (this.#lowTierFrames > 30) {
					this.#quality = 'medium';
					this.#lowTierFrames = 0;
					if (this.#keyLight) this.#keyLight.castShadow = false;
					if (this.#renderer) this.#renderer.shadowMap.enabled = false;
					this.#applyRendererSize();
				}
			} else if (
				this.#quality === 'medium' &&
				!this.#softwareGpu &&
				!this.#slowGpu &&
				this.#frameEmaMs < 13
			) {
				this.#highTierFrames++;
				if (this.#highTierFrames > 120) {
					this.#quality = 'high';
					this.#highTierFrames = 0;
					if (this.#keyLight) this.#keyLight.castShadow = true;
					if (this.#renderer) this.#renderer.shadowMap.enabled = true;
					this.#applyRendererSize();
				}
			}
		}

		this.#scheduleNextFrame(renderMs, busyFrameMs);
	};

	#rayToFelt(event: PointerEvent | MouseEvent): Vector3 | null {
		const rect = this.#canvas.getBoundingClientRect();
		if (rect.width <= 0 || rect.height <= 0) return null;
		this.#ndc.x = ((event.clientX - rect.left) / rect.width) * 2 - 1;
		this.#ndc.y = -(((event.clientY - rect.top) / rect.height) * 2 - 1);
		this.#raycaster.setFromCamera(this.#ndc, this.#camera);
		const { origin, direction } = this.#raycaster.ray;
		if (Math.abs(direction.y) < 1e-4) return null;
		const t = -origin.y / direction.y;
		if (t <= 0) return null;
		return new Vector3(origin.x + direction.x * t, 0, origin.z + direction.z * t);
	}

	#hitSeatNameplate(event: PointerEvent | MouseEvent): number | null {
		const state = this.#latestSync;
		if (!state) return null;
		const rect = this.#canvas.getBoundingClientRect();
		if (rect.width <= 0 || rect.height <= 0) return null;
		this.#ndc.x = ((event.clientX - rect.left) / rect.width) * 2 - 1;
		this.#ndc.y = -(((event.clientY - rect.top) / rect.height) * 2 - 1);
		this.#raycaster.setFromCamera(this.#ndc, this.#camera);

		const count = state.view.settings.seat_count;
		const mine = state.view.you.seat;
		const anchors = seatAnchors3D(count);
		let bestSeat: number | null = null;
		let bestDist = 0.2;
		for (let place = 0; place < count; place++) {
			const a = anchors[place];
			const isHero = place === 0;
			const center = new Vector3(
				a.railPos[0] * (isHero ? 1.0 : 0.96),
				isHero ? 0.085 : 0.165,
				a.railPos[2] * (isHero ? 1.18 : 1.02)
			);
			const dist = this.#raycaster.ray.distanceToPoint(center);
			if (dist < bestDist) {
				bestDist = dist;
				bestSeat = (place + (mine ?? 0)) % count;
			}
		}
		return bestSeat;
	}

	#setupPointerInteractions(): void {
		this.#canvas.addEventListener('pointermove', this.#onPointerMove);
		this.#canvas.addEventListener('pointerdown', this.#onPointerDown);
		this.#canvas.addEventListener('pointerup', this.#onPointerUp);
		this.#canvas.addEventListener('pointerleave', this.#onPointerLeave);
		this.#canvas.addEventListener('dblclick', this.#onDoubleClick);
	}

	#isOverHeroCards(hit: Vector3 | null): boolean {
		const state = this.#latestSync;
		if (!hit || !state) return false;
		const mine = state.view.you.seat;
		if (mine === null) return false;
		const me = state.view.seats[mine];
		if (!me || me.folded || !me.cards?.length) return false;
		const anchor = seatAnchorFor(mine, mine, state.view.settings.seat_count);
		return Math.hypot(hit.x - anchor.cardsPos[0], hit.z - anchor.cardsPos[2]) < 0.11;
	}

	#isOverHeroStack(hit: Vector3 | null): boolean {
		const state = this.#latestSync;
		if (!hit || !state) return false;
		const mine = state.view.you.seat;
		if (mine === null) return false;
		const me = state.view.seats[mine];
		if (!me || me.stack <= 0) return false;
		const anchor = seatAnchorFor(mine, mine, state.view.settings.seat_count);
		return Math.hypot(hit.x - anchor.stackPos[0], hit.z - anchor.stackPos[2]) < 0.095;
	}

	#onPointerMove = (event: PointerEvent): void => {
		const hit = this.#rayToFelt(event);
		this.#peekHover = this.#isOverHeroCards(hit);
	};

	#onPointerDown = (event: PointerEvent): void => {
		if (event.button !== 0) return;
		const state = this.#latestSync;
		if (!state) return;
		const hit = this.#rayToFelt(event);

		// 1. Hold hero hole cards to corner-lift peek
		if (this.#isOverHeroCards(hit)) {
			this.#peekHold = true;
			return;
		}

		// 2. Click hero chip stack to fidget while waiting
		if (this.#isOverHeroStack(hit)) {
			this.#fidgetSpring.velocity = 14;
			this.#fidgetCount++;
			const mine = state.view.you.seat;
			if (mine !== null) {
				const anchor = seatAnchorFor(mine, mine, state.view.settings.seat_count);
				playSpatialFoley('chip-shuffle', state.sound, anchor.stackPos);
			}
			return;
		}

		// 3. Click a 3D seat nameplate -> player safety/voice menu or empty-seat hold
		const seat = this.#hitSeatNameplate(event);
		if (seat !== null) {
			const info = state.view.seats[seat];
			if (info && info.kind === 'human' && seat !== state.view.you.seat) {
				this.#callbacks.onSelectSeat?.(seat);
			} else if (!info && emptyAt(state.view, seat) === 'open') {
				this.#callbacks.onHoldSeat?.(seat);
			}
		}
	};

	#onPointerUp = (): void => {
		this.#peekHold = false;
	};

	#onPointerLeave = (): void => {
		this.#peekHover = false;
		this.#peekHold = false;
	};

	#onDoubleClick = (event: MouseEvent): void => {
		const state = this.#latestSync;
		if (!state) return;
		const legal = state.view.you.legal;
		if (!legal || !legal.can_check) return;
		const hit = this.#rayToFelt(event);
		if (!hit) return;
		// Verify double-click landed on the playing felt oval (roughly 2.05 x 0.83 m)
		if (Math.abs(hit.x) <= 1.0 && Math.abs(hit.z) <= 0.42) {
			const mine = state.view.you.seat;
			if (mine !== null) {
				const anchor = seatAnchorFor(mine, mine, state.view.settings.seat_count);
				playSpatialFoley('check-knock', state.sound, anchor.cardsPos);
			}
			this.#callbacks.onCheck?.();
		}
	};

	#onContextLost = (event: Event): void => {
		event.preventDefault();
		this.#contextLost = true;
		this.#callbacks.onContextLost?.(true);
	};

	#onContextRestored = (): void => {
		this.#contextLost = false;
		this.#callbacks.onContextLost?.(false);
		this.#lastFrameMs = performance.now();
	};
}

/** Expose active 3D scene diagnostics for automated Playwright/performance verification. */
export function registerScene3DDiagnostics(scene: TableScene3D | null): void {
	if (typeof window === 'undefined') return;
	(window as unknown as { rivermind3d?: () => Table3DDiagnostics | null }).rivermind3d = () =>
		scene ? scene.diagnostics() : null;
}

export { IDENTITY_MAT, placeOf };
