// Reproducible Phase 11 (P11.5) 3D asset compression & budget audit pipeline.
//
// Compresses:
//   - 5 raw GLB models (assets-3d/raw/*-raw.glb -> web/static/3d/models/*.glb)
//     using weld, prune, KHR_mesh_quantization, and EXT_meshopt_compression.
//   - 9 raw PNG textures (assets-3d/raw/textures/*.png -> web/static/3d/textures/*.ktx2)
//     using Basis Universal KTX2 (UASTC+Zstd for normals/ORM/card atlases, ETC1S for base color).
//
// Audits all runtime files under web/static/3d/ (models, textures, env, audio),
// enforces docs/design-3d.md budgets (<= 6.5 MB total, <= 350 KB audio, triangle caps),
// and updates web/static/3d/manifest.json with exact byte sizes and "status": "ready".

import { existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { pathToFileURL } from 'node:url';

const REPO = resolve(import.meta.dirname, '../../..');
const TOOLS_NM = resolve(REPO, 'assets-3d/tools/node_modules');
const MANIFEST_PATH = resolve(REPO, 'web/static/3d/manifest.json');
const STATIC_3D = resolve(REPO, 'web/static/3d');

const KTX2_MAGIC = Buffer.from([
	0xab, 0x4b, 0x54, 0x58, 0x20, 0x32, 0x30, 0xbb, 0x0d, 0x0a, 0x1a, 0x0a
]);

async function loadToolModule(pkgName) {
	const pkgJsonPath = resolve(TOOLS_NM, pkgName, 'package.json');
	const pkg = JSON.parse(readFileSync(pkgJsonPath, 'utf8'));
	const exp = pkg.exports?.['.'];
	const rel =
		typeof exp === 'string'
			? exp
			: (exp?.node?.import ??
				exp?.import ??
				exp?.default?.import ??
				exp?.default ??
				pkg.module ??
				pkg.main);
	return import(pathToFileURL(resolve(TOOLS_NM, pkgName, rel)).href);
}

function countTriangles(doc) {
	let tris = 0;
	for (const mesh of doc.getRoot().listMeshes()) {
		for (const prim of mesh.listPrimitives()) {
			const indices = prim.getIndices();
			if (indices) {
				tris += Math.floor(indices.getCount() / 3);
			} else {
				const pos = prim.getAttribute('POSITION');
				if (pos) tris += Math.floor(pos.getCount() / 3);
			}
		}
	}
	return tris;
}

function readPngDimensions(buf) {
	if (buf.length < 24 || buf.readUInt32BE(0) !== 0x89504e47) {
		throw new Error('Invalid PNG header');
	}
	return [buf.readUInt32BE(16), buf.readUInt32BE(20)];
}

async function compressModels(
	manifest,
	{ NodeIO, ALL_EXTENSIONS, weld, prune, quantize, meshopt, MeshoptEncoder }
) {
	mkdirSync(resolve(STATIC_3D, 'models'), { recursive: true });
	await MeshoptEncoder.ready;

	const io = new NodeIO().registerExtensions(ALL_EXTENSIONS).registerDependencies({
		'meshopt.encoder': MeshoptEncoder
	});

	const MATERIAL_DEFAULTS = {
		// Fallback PBR factors for Blender procedural materials whose node graphs
		// export as [1,1,1,1] in glTF; Phase 12 layers KTX2 micro-detail maps on top.
		'felt-baize': { baseColor: [0.0085, 0.0545, 0.0382, 1.0], roughness: 0.86, metallic: 0.0 },
		'walnut-racetrack': { baseColor: [0.022, 0.014, 0.011, 1.0], roughness: 0.34, metallic: 0.0 },
		'pedestal-wood': { baseColor: [0.015, 0.011, 0.01, 1.0], roughness: 0.38, metallic: 0.0 },
		'leather-rail': { baseColor: [0.008, 0.009, 0.012, 1.0], roughness: 0.6, metallic: 0.0 }
	};

	let totalBytes = 0;
	console.log('\n[Models: weld + prune + KHR_mesh_quantization + EXT_meshopt_compression]');
	for (const model of manifest.assets.models) {
		const rawPath = resolve(REPO, model.raw);
		const outPath = resolve(REPO, 'web/static', model.path.replace(/^\//, ''));
		if (!existsSync(rawPath)) {
			throw new Error(`Missing raw model: ${rawPath}`);
		}
		const rawBytes = statSync(rawPath).size;
		const doc = await io.read(rawPath);
		for (const mat of doc.getRoot().listMaterials()) {
			const def = MATERIAL_DEFAULTS[mat.getName()];
			if (!def) continue;
			const c = mat.getBaseColorFactor();
			if (!mat.getBaseColorTexture() && c[0] > 0.79 && c[1] > 0.79 && c[2] > 0.79) {
				mat.setBaseColorFactor(def.baseColor);
				mat.setRoughnessFactor(def.roughness);
				mat.setMetallicFactor(def.metallic);
			}
		}
		await doc.transform(
			weld(),
			prune({ keepAttributes: true }),
			quantize(),
			meshopt({ encoder: MeshoptEncoder, level: 'medium' })
		);
		await io.write(outPath, doc);

		const outBytes = statSync(outPath).size;
		const tris = countTriangles(doc);
		const pct = (((rawBytes - outBytes) / rawBytes) * 100).toFixed(1);

		model.triangles = tris;
		model.bytes = outBytes;
		model.compression = ['KHR_mesh_quantization', 'EXT_meshopt_compression', 'weld', 'prune'];
		model.status = 'ready';
		totalBytes += outBytes;

		console.log(
			`  ${model.id.padEnd(16)} ${String(tris).padStart(6)} tris  ${String(rawBytes).padStart(7)} B -> ${String(outBytes).padStart(7)} B  (-${pct}%)`
		);
	}
	return totalBytes;
}

async function compressTextures(manifest, { encodeToKTX2, PNG }) {
	mkdirSync(resolve(STATIC_3D, 'textures'), { recursive: true });

	const imageDecoder = async (buf) => {
		const png = PNG.sync.read(Buffer.from(buf));
		return { width: png.width, height: png.height, data: new Uint8Array(png.data) };
	};

	let totalBytes = 0;
	console.log('\n[Textures: Basis Universal KTX2 (UASTC+Zstd / ETC1S)]');
	for (const tex of manifest.assets.textures) {
		const rawRel = tex.raw ?? tex.source;
		const rawPath = resolve(REPO, rawRel);
		const outPath = resolve(REPO, 'web/static', tex.path.replace(/^\//, ''));
		if (!existsSync(rawPath)) {
			throw new Error(`Missing raw texture: ${rawPath}`);
		}
		const pngBuf = readFileSync(rawPath);
		const [w, h] = readPngDimensions(pngBuf);
		const isUastc = tex.encoding === 'UASTC';
		const isNormal = tex.id.includes('normal');
		const isOrm = tex.id.includes('orm');
		const isSrgb = !isNormal && !isOrm;
		const isAtlas = tex.id.includes('atlas');

		const options = isUastc
			? {
					imageDecoder,
					isUASTC: true,
					needSupercompression: true,
					enableRDO: true,
					rdoQualityLevel: isAtlas ? 0.8 : 1.0,
					uastcLDRQualityLevel: 2,
					isNormalMap: isNormal,
					isPerceptual: isSrgb,
					isSetKTX2SRGBTransferFunc: isSrgb,
					generateMipmap: true
				}
			: {
					imageDecoder,
					isUASTC: false,
					qualityLevel: 210,
					compressionLevel: 4,
					isPerceptual: isSrgb,
					isSetKTX2SRGBTransferFunc: isSrgb,
					generateMipmap: true
				};

		const ktx2Buf = Buffer.from(await encodeToKTX2(new Uint8Array(pngBuf), options));
		if (ktx2Buf.length < 12 || !ktx2Buf.subarray(0, 12).equals(KTX2_MAGIC)) {
			throw new Error(`Invalid KTX2 magic header produced for ${tex.id}`);
		}
		writeFileSync(outPath, ktx2Buf);

		const outBytes = ktx2Buf.length;
		tex.resolution = [w, h];
		tex.bytes = outBytes;
		tex.status = 'ready';
		totalBytes += outBytes;

		console.log(
			`  ${tex.id.padEnd(22)} ${String(w).padStart(4)}x${String(h).padEnd(4)} ${tex.encoding.padEnd(6)} ${String(pngBuf.length).padStart(7)} B -> ${String(outBytes).padStart(7)} B`
		);
	}
	return totalBytes;
}

function auditEnvAndAudio(manifest) {
	let envBytes = 0;
	console.log('\n[Environment HDRI]');
	for (const env of manifest.assets.env) {
		const outPath = resolve(REPO, 'web/static', env.path.replace(/^\//, ''));
		if (!existsSync(outPath)) {
			throw new Error(`Missing runtime env map: ${outPath}`);
		}
		const bytes = statSync(outPath).size;
		env.bytes = bytes;
		env.status = 'ready';
		envBytes += bytes;
		console.log(
			`  ${env.id.padEnd(22)} ${env.resolution[0]}x${env.resolution[1]}  ${String(bytes).padStart(7)} B`
		);
	}

	let audioBytes = 0;
	console.log('\n[Spatial Foley Audio (mono 48 kHz Ogg Opus)]');
	for (const cue of manifest.assets.audio) {
		const outPath = resolve(REPO, 'web/static', cue.path.replace(/^\//, ''));
		if (!existsSync(outPath)) {
			throw new Error(`Missing runtime audio cue: ${outPath}`);
		}
		const bytes = statSync(outPath).size;
		cue.bytes = bytes;
		cue.status = 'ready';
		audioBytes += bytes;
		console.log(`  ${cue.id.padEnd(22)} ${String(bytes).padStart(7)} B`);
	}

	return { envBytes, audioBytes };
}

function assertBudgets(manifest, totals) {
	const b = manifest.budgets;
	const byId = Object.fromEntries(manifest.assets.models.map((m) => [m.id, m]));

	const checks = [
		['Total 3D payload', totals.totalBytes, b.maxTotalBytes, 'B'],
		['Audio payload', totals.audioBytes, b.maxAudioBytes, 'B'],
		['Poker table triangles', byId['poker-table'].triangles, b.maxTableTriangles, 'tris'],
		[
			'Props + lounge triangles',
			byId['table-props'].triangles + byId['lounge-room'].triangles,
			b.maxPropsTriangles,
			'tris'
		],
		['Clay chip triangles', byId['clay-chip'].triangles, b.maxChipTriangles, 'tris'],
		['Playing card triangles', byId['playing-card'].triangles, b.maxCardTriangles, 'tris']
	];

	console.log('\n[Budget Audit]');
	for (const [label, actual, limit, unit] of checks) {
		const pct = ((actual / limit) * 100).toFixed(1);
		const ok = actual <= limit;
		console.log(
			`  ${ok ? 'PASS' : 'FAIL'}  ${label.padEnd(26)} ${actual} / ${limit} ${unit} (${pct}%)`
		);
		if (!ok) {
			throw new Error(`Budget exceeded: ${label} (${actual} > ${limit} ${unit})`);
		}
	}
}

async function main() {
	if (!existsSync(TOOLS_NM)) {
		throw new Error(
			'Offline 3D compression tools not installed. Run: (cd assets-3d/tools && npm ci)'
		);
	}

	const [
		{ NodeIO },
		{ ALL_EXTENSIONS },
		{ weld, prune, quantize, meshopt },
		{ MeshoptEncoder },
		{ encodeToKTX2 },
		pngMod
	] = await Promise.all([
		loadToolModule('@gltf-transform/core'),
		loadToolModule('@gltf-transform/extensions'),
		loadToolModule('@gltf-transform/functions'),
		loadToolModule('meshoptimizer'),
		loadToolModule('ktx2-encoder'),
		loadToolModule('pngjs')
	]);
	const PNG = pngMod.PNG ?? pngMod.default?.PNG;

	const manifest = JSON.parse(readFileSync(MANIFEST_PATH, 'utf8'));

	const modelsBytes = await compressModels(manifest, {
		NodeIO,
		ALL_EXTENSIONS,
		weld,
		prune,
		quantize,
		meshopt,
		MeshoptEncoder
	});
	const modelsOnly = process.argv.includes('--models-only');
	const texturesBytes = modelsOnly
		? manifest.assets.textures.reduce((sum, tex) => {
				const p = resolve(REPO, 'web/static', tex.path.replace(/^\//, ''));
				tex.bytes = statSync(p).size;
				tex.status = 'ready';
				return sum + tex.bytes;
			}, 0)
		: await compressTextures(manifest, { encodeToKTX2, PNG });
	const { envBytes, audioBytes } = auditEnvAndAudio(manifest);
	const cardsAtlasJsonBytes = statSync(resolve(STATIC_3D, 'textures/cards-atlas.json')).size;

	const totalBytes = modelsBytes + texturesBytes + envBytes + audioBytes + cardsAtlasJsonBytes;
	manifest.totals = {
		modelsBytes,
		texturesBytes,
		cardsAtlasJsonBytes,
		envBytes,
		audioBytes,
		totalBytes
	};

	assertBudgets(manifest, manifest.totals);

	writeFileSync(MANIFEST_PATH, JSON.stringify(manifest, null, '\t') + '\n');
	console.log(
		`\nUpdated ${MANIFEST_PATH} (${(totalBytes / (1024 * 1024)).toFixed(2)} MB / 6.50 MB total).`
	);
}

main().catch((err) => {
	console.error(err);
	process.exit(1);
});
