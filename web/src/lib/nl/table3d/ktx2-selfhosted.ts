// CSP-compliant self-hosted KTX2Loader (P12.1, D-36).
// Three.js's built-in KTX2Loader spawns `new Worker(URL.createObjectURL(blob))`, which
// RiverMind's strict CSP (`script-src 'self' 'wasm-unsafe-eval'`, no blob: workers) blocks.
// This subclass loads our pre-generated same-origin `/3d/transcoder/ktx2-worker.js` and
// `/3d/transcoder/basis_transcoder.wasm` instead — zero blob: URLs, zero external CDNs.

import { FileLoader, type LoadingManager } from 'three';
import { KTX2Loader } from 'three/addons/loaders/KTX2Loader.js';

type KTX2Internal = KTX2Loader & {
	transcoderPending: Promise<void> | null;
	transcoderBinary: ArrayBuffer | null;
	workerConfig: Record<string, boolean> | null;
	workerPool: {
		setWorkerCreator(creator: () => Worker): void;
		dispose(): void;
	};
};

export class SelfHostedKTX2Loader extends KTX2Loader {
	readonly #workerUrl: string;
	readonly #wasmUrl: string;

	constructor(
		manager?: LoadingManager,
		workerUrl = '/3d/transcoder/ktx2-worker.js',
		wasmUrl = '/3d/transcoder/basis_transcoder.wasm'
	) {
		super(manager);
		this.#workerUrl = workerUrl;
		this.#wasmUrl = wasmUrl;
		this.setWorkerLimit(2);
	}

	override init(): Promise<void> {
		const self = this as unknown as KTX2Internal;
		if (!self.transcoderPending) {
			const binaryLoader = new FileLoader(this.manager);
			binaryLoader.setResponseType('arraybuffer');

			self.transcoderPending = binaryLoader.loadAsync(this.#wasmUrl).then((binaryContent) => {
				const wasmBuffer = binaryContent as ArrayBuffer;
				self.transcoderBinary = wasmBuffer;
				self.workerPool.setWorkerCreator(() => {
					const worker = new Worker(this.#workerUrl);
					const copy = wasmBuffer.slice(0);
					worker.postMessage({ type: 'init', config: self.workerConfig, transcoderBinary: copy }, [
						copy
					]);
					return worker;
				});
			});
		}
		return self.transcoderPending;
	}
}
