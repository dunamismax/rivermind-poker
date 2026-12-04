// The Rust addon (P9.3a, `crates/rivermind-node`): serving-bundle files mapped,
// and (P5.8) the Rust core's searching heads-up bot.
//
// With RIVERMIND_NATIVE naming the built addon (`pnpm native` writes
// build/native/rivermind.node), `loadBundle` maps every bundle file
// copy-on-write instead of reading it into memory of the server's own: the
// pages are the page cache's, shared by the live server, a release candidate
// and the next restart, and the bots read the same bytes through the same
// typed arrays. Without it (tests, `pnpm dev`) files are read as before. When
// it is set the addon must load: a server that was told to map never quietly
// reads instead.
//
// The same addon carries the searching bot (`search.ts`): `searchOpen` makes
// one table's bot, `searchAct` decides on a thread of the addon's own and
// settles a promise with its answer, and `searchNewHand` starts a hand. The
// requests and answers are JSON (`crates/rivermind-core/src/serve.rs`).

export type MapFile = (path: string) => ArrayBuffer;

/** A table's searching bot, held by the addon. */
export type SearchHandle = object & { readonly __searchHandle: unique symbol };

/** A table's `RiverMind Lifelike` (`piKL`) bot, held by the addon (P10.4). */
export type LifelikeHandle = object & { readonly __lifelikeHandle: unique symbol };

/** A table's multiway searching bot (3-9 seats), held by the addon (P9.14). */
export type MultiwaySearchHandle = object & { readonly __multiwaySearchHandle: unique symbol };

export interface NativeSearch {
	searchOpen(bundle: string, settings: string): SearchHandle;
	searchDescribe(bot: SearchHandle): string;
	searchNewHand(bot: SearchHandle): void;
	searchAct(bot: SearchHandle, request: string): Promise<string>;
}

export interface NativeLifelike {
	lifelikeOpen(config: string): LifelikeHandle;
	lifelikeDescribe(bot: LifelikeHandle): string;
	lifelikeNewHand(bot: LifelikeHandle): void;
	lifelikeAct(bot: LifelikeHandle, request: string): Promise<string>;
}

export interface NativeMultiwaySearch {
	multiwaySearchOpen(config: string): MultiwaySearchHandle;
	multiwaySearchDescribe(bot: MultiwaySearchHandle): string;
	multiwaySearchNewHand(bot: MultiwaySearchHandle): void;
	multiwaySearchAct(bot: MultiwaySearchHandle, request: string): Promise<string>;
}

export interface NativeAddon extends NativeSearch, NativeLifelike, NativeMultiwaySearch {
	map: MapFile;
}

let loaded: { path: string; addon: Partial<NativeAddon> } | null = null;

function load(path: string): Partial<NativeAddon> {
	if (loaded?.path === path) return loaded.addon;
	const module = { exports: {} as Partial<NativeAddon> };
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
	loaded = { path, addon: module.exports };
	return module.exports;
}

/** The addon's `map`, or null when RIVERMIND_NATIVE is unset. */
export function nativeMap(env: NodeJS.ProcessEnv = process.env): MapFile | null {
	const path = env.RIVERMIND_NATIVE;
	if (!path) return null;
	return load(path).map as MapFile;
}

/** The addon's searching bot, or null when RIVERMIND_NATIVE is unset. */
export function nativeSearch(env: NodeJS.ProcessEnv = process.env): NativeSearch | null {
	const path = env.RIVERMIND_NATIVE;
	if (!path) return null;
	const addon = load(path);
	for (const name of ['searchOpen', 'searchDescribe', 'searchNewHand', 'searchAct'] as const) {
		if (typeof addon[name] !== 'function') {
			throw new Error(`${path} is an addon without the searching bot: it has no ${name}()`);
		}
	}
	return addon as NativeSearch;
}

/** The addon's `RiverMind Lifelike` (`piKL`) bot, or null when RIVERMIND_NATIVE is unset. */
export function nativeLifelike(env: NodeJS.ProcessEnv = process.env): NativeLifelike | null {
	const path = env.RIVERMIND_NATIVE;
	if (!path) return null;
	const addon = load(path);
	for (const name of [
		'lifelikeOpen',
		'lifelikeDescribe',
		'lifelikeNewHand',
		'lifelikeAct'
	] as const) {
		if (typeof addon[name] !== 'function') {
			throw new Error(`${path} is an addon without RiverMind Lifelike: it has no ${name}()`);
		}
	}
	return addon as NativeLifelike;
}

/** The addon's multiway searching bot (P9.14), or null when RIVERMIND_NATIVE is unset. */
export function nativeMultiwaySearch(
	env: NodeJS.ProcessEnv = process.env
): NativeMultiwaySearch | null {
	const path = env.RIVERMIND_NATIVE;
	if (!path) return null;
	const addon = load(path);
	for (const name of [
		'multiwaySearchOpen',
		'multiwaySearchDescribe',
		'multiwaySearchNewHand',
		'multiwaySearchAct'
	] as const) {
		if (typeof addon[name] !== 'function') {
			throw new Error(
				`${path} is an addon without the multiway searching bot: it has no ${name}()`
			);
		}
	}
	return addon as NativeMultiwaySearch;
}
