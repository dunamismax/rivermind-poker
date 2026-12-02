// The Rust addon that maps serving-bundle files (P9.3a, `crates/rivermind-node`).
//
// With RIVERMIND_NATIVE naming the built addon (`pnpm native` writes
// build/native/rivermind.node), `loadBundle` maps every bundle file
// copy-on-write instead of reading it into memory of the server's own: the
// pages are the page cache's, shared by the live server, a release candidate
// and the next restart, and the bots read the same bytes through the same
// typed arrays. Without it (tests, `pnpm dev`) files are read as before. When
// it is set the addon must load: a server that was told to map never quietly
// reads instead.

export type MapFile = (path: string) => ArrayBuffer;

let loaded: { path: string; map: MapFile } | null = null;

/** The addon's `map`, or null when RIVERMIND_NATIVE is unset. */
export function nativeMap(env: NodeJS.ProcessEnv = process.env): MapFile | null {
	const path = env.RIVERMIND_NATIVE;
	if (!path) return null;
	if (loaded?.path === path) return loaded.map;
	const module = { exports: {} as { map?: unknown } };
	try {
		process.dlopen(module, path);
	} catch (error) {
		throw new Error(`RIVERMIND_NATIVE names ${path}, which Node cannot load: ${error}`, {
			cause: error
		});
	}
	if (typeof module.exports.map !== 'function') {
		throw new Error(`${path} is not RiverMind's addon: it has no map()`);
	}
	loaded = { path, map: module.exports.map as MapFile };
	return loaded.map;
}
