// Three.js Shading Language (TSL) NodeMaterials for RiverMind Poker 3D (P12.2–P12.4).
// Compatible with WebGPURenderer (both WebGPU WGSL and automatic WebGL2 GLSL fallback).
//
// Provides:
//   - Instanced playing-card face, back & edge materials with per-instance UV atlas
//     rects (`aUvRect`), aerodynamic deal-arc flex & bottom-right corner-lift peek
//     vertex deformation (`aCardFlex`), winning gold rim highlights, and fold dimming.
//   - Wool baize felt material blending baked table AO/roughness + tiled micro-weave
//     normal/ORM, grazing-angle velvet sheen, and an animated active-turn spotlight rim.

import { Color, DoubleSide, MeshStandardNodeMaterial, Vector2, type Texture } from 'three/webgpu';
import {
	attribute,
	cameraPosition,
	clamp,
	dot,
	float,
	length,
	max,
	mix,
	normalWorld,
	positionLocal,
	positionWorld,
	pow,
	smoothstep,
	texture,
	uniform,
	uv,
	vec2,
	vec3
} from 'three/tsl';
import { CARD_DIMENSIONS } from './layout3d.ts';

/**
 * Shared TSL vertex deformation for all 3 primitives of `playing-card.glb` (`face`, `back`, `edge`):
 *   aCardFlex.x = dealBend  [0..1] parabolic arch along Z length during flight
 *   aCardFlex.y = peekLift  [0..1] tactile bottom-right corner curl upward on hero peek
 *   aCardFlex.z = highlight [0..1] gold emissive rim for winning showdown cards
 *   aCardFlex.w = dim       [0..1] subtle darken for folded/inactive cards
 */
function cardFlexPositionNode() {
	const flex = attribute('aCardFlex', 'vec4');
	const dealBend = flex.x;
	const peekLift = flex.y;

	const pos = positionLocal;
	const halfW = float(CARD_DIMENSIONS.width * 0.5);
	const halfH = float(CARD_DIMENSIONS.height * 0.5);

	// Normalized card coordinates: nx in [-1, 1] (-X left, +X right), nz in [-1, 1] (-Z top, +Z bottom)
	const nx = clamp(pos.x.div(halfW), -1.0, 1.0);
	const nz = clamp(pos.z.div(halfH), -1.0, 1.0);

	// 1. Aerodynamic deal arch: lifts center relative to leading/trailing edges along card length.
	const archLift = float(1.0).sub(nz.mul(nz)).mul(dealBend).mul(0.0085);

	// 2. Corner-lift peek: smoothly curls the bottom-right corner (+X, +Z) upward toward hero camera.
	const cornerMask = smoothstep(float(-0.15), float(1.0), nx).mul(
		smoothstep(float(-0.05), float(1.0), nz)
	);
	const curlY = pow(cornerMask, float(1.65)).mul(peekLift).mul(0.028);
	// Slight inward curl in X/Z so the card preserves paper length as it peels up.
	const curlPull = pow(cornerMask, float(2.0)).mul(peekLift).mul(0.0055);

	return vec3(pos.x.sub(curlPull), pos.y.add(archLift).add(curlY), pos.z.sub(curlPull));
}

export interface CardNodeMaterials {
	face: MeshStandardNodeMaterial;
	back: MeshStandardNodeMaterial;
	edge: MeshStandardNodeMaterial;
}

export function createCardNodeMaterials(
	facesTexture: Texture,
	backsTexture: Texture
): CardNodeMaterials {
	const uvRect = attribute('aUvRect', 'vec4');
	const flex = attribute('aCardFlex', 'vec4');
	const highlight = flex.z;
	const dim = flex.w;

	const baseUv = uv();
	const atlasUv = vec2(uvRect.x.add(baseUv.x.mul(uvRect.z)), uvRect.y.add(baseUv.y.mul(uvRect.w)));

	// Face material: crisp FeltPrep atlas with glossy casino-stock specular response
	const faceSample = texture(facesTexture, atlasUv);
	const dimFactor = mix(float(1.0), float(0.42), dim);
	const face = new MeshStandardNodeMaterial({
		roughness: 0.24,
		metalness: 0.02
	});
	face.positionNode = cardFlexPositionNode();
	face.colorNode = faceSample.rgb.mul(dimFactor);
	face.emissiveNode = vec3(0.94, 0.74, 0.31).mul(highlight).mul(0.32);

	// Back material: crisp lattice back selected from `cards-backs.ktx2`
	const backUvRect = attribute('aBackRect', 'vec4');
	const backAtlasUv = vec2(
		backUvRect.x.add(baseUv.x.mul(backUvRect.z)),
		backUvRect.y.add(baseUv.y.mul(backUvRect.w))
	);
	const backSample = texture(backsTexture, backAtlasUv);
	const back = new MeshStandardNodeMaterial({
		roughness: 0.28,
		metalness: 0.02
	});
	back.positionNode = cardFlexPositionNode();
	back.colorNode = backSample.rgb.mul(dimFactor);
	back.emissiveNode = vec3(0.94, 0.74, 0.31).mul(highlight).mul(0.18);

	// Edge material: warm paper card stock rim
	const edge = new MeshStandardNodeMaterial({
		color: new Color(0xe8e2d2),
		roughness: 0.55,
		metalness: 0.0
	});
	edge.positionNode = cardFlexPositionNode();
	edge.emissiveNode = vec3(0.94, 0.74, 0.31).mul(highlight).mul(0.25);

	return { face, back, edge };
}

export interface FeltMaterialHandle {
	material: MeshStandardNodeMaterial;
	setActiveSeat(x: number, z: number, intensity: number, isBank: boolean): void;
	setTime(seconds: number): void;
}

/**
 * Wool-baize felt NodeMaterial combining:
 *   - Phase 11 baked `table-felt-orm.ktx2` (macro contact AO under rail & racetrack)
 *   - Phase 11 seamless tiled `felt-weave-normal.ktx2` & `felt-weave-orm.ktx2`
 *   - Grazing-angle Fresnel wool sheen matching `--color-felt-light` (#1f5646)
 *   - Subtle animated active-seat spotlight rim on the felt beneath the player to act
 */
export function createFeltNodeMaterial(textures: {
	tableOrm: Texture;
	weaveNormal: Texture;
	weaveOrm: Texture;
}): FeltMaterialHandle {
	const uSeatX = uniform(0);
	const uSeatZ = uniform(0.55);
	const uActiveStrength = uniform(0);
	const uPulse = uniform(0);
	const uBankMode = uniform(0);

	const baseUv = uv();
	const weaveUv = baseUv.mul(18.0);

	const bakedOrm = texture(textures.tableOrm, baseUv);
	const microOrm = texture(textures.weaveOrm, weaveUv);

	// Base wool emerald color (#174237 linear-aligned) darkened softly near rail via baked AO
	const baseFelt = vec3(0.011, 0.062, 0.044);
	const sheenTint = vec3(0.032, 0.135, 0.098);
	const ao = mix(float(0.45), float(1.0), bakedOrm.r.mul(mix(float(0.85), float(1.0), microOrm.r)));

	// Grazing-angle wool sheen (Fresnel)
	const viewDir = cameraPosition.sub(positionWorld).normalize();
	const ndotv = clamp(dot(normalWorld.normalize(), viewDir), 0.0, 1.0);
	const fresnel = pow(float(1.0).sub(ndotv), float(2.8));

	// Warm overhead pendant light pool centered on (0, 0, -0.02)
	const centerDist = length(vec2(positionWorld.x.mul(0.72), positionWorld.z.add(0.02).mul(1.25)));
	const poolGlow = smoothstep(float(0.95), float(0.0), centerDist).mul(0.28);

	const feltColor = mix(baseFelt, sheenTint, fresnel.mul(0.55).add(poolGlow)).mul(ao);

	// Animated active-turn rim highlight projected onto the felt near the acting seat
	const toSeat = vec2(positionWorld.x.sub(uSeatX), positionWorld.z.sub(uSeatZ));
	const seatDist = length(toSeat);
	const ringOuter = smoothstep(float(0.29), float(0.11), seatDist);
	const ringInner = smoothstep(float(0.06), float(0.17), seatDist);
	const ringGlow = ringOuter.mul(mix(float(0.45), float(1.0), ringInner));
	const goldGlow = vec3(0.94, 0.74, 0.31);
	const bankGlow = vec3(0.95, 0.35, 0.32);
	const turnColor = mix(goldGlow, bankGlow, uBankMode);
	const activeEmissive = turnColor
		.mul(ringGlow)
		.mul(uActiveStrength)
		.mul(mix(float(0.14), float(0.26), uPulse));

	const material = new MeshStandardNodeMaterial({
		roughness: 0.88,
		metalness: 0.0,
		normalMap: textures.weaveNormal,
		normalScale: new Vector2(0.42, 0.42)
	});
	material.colorNode = feltColor;
	material.roughnessNode = clamp(
		bakedOrm.g.mul(0.65).add(microOrm.g.mul(0.35)),
		float(0.72),
		float(0.96)
	);
	material.emissiveNode = activeEmissive;

	return {
		material,
		setActiveSeat(x: number, z: number, intensity: number, isBank: boolean) {
			uSeatX.value = x;
			uSeatZ.value = z;
			uActiveStrength.value = intensity;
			uBankMode.value = isBank ? 1 : 0;
		},
		setTime(seconds: number) {
			uPulse.value = 0.5 + 0.5 * Math.sin(seconds * 2.8);
		}
	};
}

/** Instanced nameplate atlas material (1 draw call for all 9 seat billboards). */
export function createNameplateNodeMaterial(atlasTexture: Texture): MeshStandardNodeMaterial {
	const uvRect = attribute('aPlateUv', 'vec4');
	const alphaAttr = attribute('aPlateAlpha', 'float');
	const baseUv = uv();
	const sampleUv = vec2(uvRect.x.add(baseUv.x.mul(uvRect.z)), uvRect.y.add(baseUv.y.mul(uvRect.w)));
	const tex = texture(atlasTexture, sampleUv);
	const mat = new MeshStandardNodeMaterial({
		transparent: true,
		depthWrite: false,
		side: DoubleSide,
		roughness: 0.9,
		metalness: 0.0
	});
	mat.colorNode = vec3(0, 0, 0);
	mat.emissiveNode = tex.rgb;
	mat.opacityNode = max(float(0), tex.a.mul(alphaAttr));
	return mat;
}
