/**
 * The {@link Site}, the tables, the API handler and the socket server of a
 * running Node server, made from its environment (P4B.5a, P4B.5b).
 *
 * Environment, named as `serve-nl` named its options:
 *   RIVERMIND_SECRET           the secret that signs session cookies, or
 *   RIVERMIND_SECRET_FILE      a file holding it, made (0600) if missing. The
 *                              live server's is /var/lib/rivermind-poker/secret;
 *                              without either, sessions last until a restart.
 *   DATABASE_URL               PostgreSQL for players, wallets, safety, hands and
 *                              the tables themselves, which are then restored at
 *                              start-up; without one everything lives in memory.
 *   RIVERMIND_ALLOWED_ORIGINS  other origins whose pages may use the API, comma-separated.
 *   RIVERMIND_VOICE_URL        the voice service on loopback, such as http://127.0.0.1:4323
 *                              (P4C.5): with it, seated people get voice tokens and the
 *                              voice service hears who each table has in voice.
 *   RIVERMIND_VOICE_OFFER=1    pages offer table voice (GET /api/voice, P4C.6). Set it
 *                              only where a page reaches the voice service on /voice:
 *                              Caddy's route (P4C.9), or RIVERMIND_VOICE_PROXY in
 *                              development and the browser tests (server/index.ts).
 *   RIVERMIND_PRACTICE_STACK   the chips a practice table gives (10,000).
 *   RIVERMIND_HAND_PAUSE       seconds between every two hands, flat. Without it a
 *                              table pauses naturally (P6A.16, `NATURAL_HAND_PAUSE`
 *                              in table/pace.ts): 3 s after a hand everyone else
 *                              folded, 6.5 s to 9 s after a showdown, by the hands
 *                              shown, and 1.2 s more per street of an all-in runout.
 *   RIVERMIND_BOT_DELAY        seconds a bot waits before acting, flat. Without it a
 *                              bot takes a varied moment by what it does
 *                              (`NATURAL_BOT_PACE`): 0.7 s to 1.4 s to check or fold,
 *                              up to 3 s for a raise, a big call or an all-in.
 *                              The test servers set both short.
 *   RIVERMIND_MAX_TABLES       the most tables people share open at once (200).
 *   RIVERMIND_MAX_PRACTICE     the most practice tables open at once (300).
 *   RIVERMIND_MODELS           the directory of promoted models, each in
 *                              `<name>/bundle` as `rivermind-poker blueprint promote`
 *                              keeps them (/srv/rivermind-poker/models/champions on
 *                              the live server). With it, the heads-up champion of
 *                              the registry plays as RiverMind Hard, once its bundle
 *                              has been checked against the registry (P5.7a), and as
 *                              half of RiverMind Medium where the registry records
 *                              Medium's evaluation for it (P5.7). The six-seat
 *                              champion, when the registry has one, plays their hands
 *                              of three to six players at tables of three to six
 *                              seats; their hands of two stay the heads-up one's.
 *                              Without it, or if the check fails, the site runs
 *                              without that bot or format.
 *   RIVERMIND_SEARCH           `off` keeps RiverMind Hard on its blueprint alone where the
 *                              registry records a search level for the heads-up champion
 *                              (P5.8); otherwise Hard searches its heads-up hands with the
 *                              recorded settings through the addon (RIVERMIND_NATIVE),
 *                              each decision limited to SEARCH_TIME_LIMIT_MS.
 *   RIVERMIND_GOOGLE_CLIENT_ID and RIVERMIND_GOOGLE_CLIENT_SECRET
 *                              a Google OAuth client (P11.1): with both, people may sign in
 *                              with Google, back at ORIGIN (or RIVERMIND_PUBLIC_ORIGIN)
 *                              /api/auth/google/callback; without them the site offers no
 *                              sign-in and guests play as always. google.ts names the
 *                              variables that point it at another provider, for tests.
 *   RIVERMIND_VAPID_PUBLIC_KEY, RIVERMIND_VAPID_PRIVATE_KEY, RIVERMIND_VAPID_SUBJECT
 *                              Web Push's keys (P11.5, push.env on the host); without them
 *                              no browser is offered notifications.
 *   RIVERMIND_APNS_KEY_FILE, RIVERMIND_APNS_KEY_ID, RIVERMIND_APNS_TEAM_ID
 *                              the owner's APNs key (P11.5); the app's notifications stay
 *                              off until the file exists.
 *   RIVERMIND_CHAMPIONS        a registry extract to check bundles against instead of
 *                              the one this build was made with; for tests that serve
 *                              a synthetic bundle.
 *
 * With `RIVERMIND_API=1`, `server/index.ts` makes one at start-up, restores
 * the saved tables and serves the API ahead of SvelteKit's handler and the
 * sockets on `/ws`. A release candidate (`RIVERMIND_CANDIDATE=1`) makes one
 * too but never starts it: it only answers `candidateChecks` on /healthz.
 */
import { randomBytes } from 'node:crypto';
import { googleFromEnv } from './google.ts';
import { ApnsSender, apnsConfigFrom, WebPushSender } from './push.ts';
import { closeSync, existsSync, mkdirSync, openSync, readFileSync, writeSync } from 'node:fs';
import { dirname } from 'node:path';
import {
	bundlePath,
	championFor,
	ChampionPolicy,
	defaultNativeBots,
	HARD,
	isEarlyNineRef,
	isMultiwaySearchLevel,
	LIFELIKE,
	loadChampion,
	loadNineBase,
	loadNineChampion,
	MEDIUM,
	MediumPolicy,
	MULTIWAY_LEAST,
	MULTIWAY_SEARCH_TIME_LIMIT_MS,
	NativeMediumPolicy,
	openMultiwaySearch,
	openSearch,
	readRegistry,
	RECOMMENDED_TAU,
	REGISTRY,
	SEARCH_TIME_LIMIT_MS,
	TournamentLifelikePolicy,
	verifyChampionManifest,
	verifyNineBaseManifest,
	verifyNineManifest,
	type Champion,
	type ChampionEvaluation,
	type ChampionRegistry,
	type LoadedChampion,
	type LoadedNine
} from '../bots/champions.ts';
import type { Bundle } from '../bots/bundle.ts';
import {
	nativeBot,
	nativeCoach,
	nativeLifelike,
	nativeMultiwaySearch,
	nativeSearch
} from '../bots/native.ts';
import { SEATS as NINE_SEATS } from '../bots/nine.ts';
import type { MultiwaySearchPolicy, SearchPolicy } from '../bots/search.ts';
import { defaultBots } from '../bots/policies.ts';
import type * as p from '../../protocol-v2.ts';
import { createDatabase, createPool } from '../db/index.ts';
import {
	BOT_LABELS,
	consoleLog,
	cryptoDealer,
	type BotPolicy,
	type Log,
	type RunnerOptions
} from '../table/runner.ts';
import { TableStore } from '../table/store.ts';
import { createApi, type ApiHandler } from './api.ts';
import { fillSeatStats } from './hands.ts';
import type { Secret } from './auth.ts';
import { Site, sizes, type TrainedBot } from './site.ts';
import { createSocketServer, type SocketServer } from './socket.ts';
import { Tables } from './tables.ts';
import { Voice, httpVoiceLink } from './voice.ts';
import { errorCount, storedCounts, tableCounts, voiceTally, type SiteCounts } from './counts.ts';
import { voiceKey } from '../voice/tokens.ts';

export const SECRET_ENV = 'RIVERMIND_SECRET';
export const SECRET_FILE_ENV = 'RIVERMIND_SECRET_FILE';

type Env = Record<string, string | undefined>;

/** The session secret from `RIVERMIND_SECRET` or a file, made if missing, as `serve-nl` loads it. */
export function loadSecret(env: Env = process.env): Secret | null {
	const value = env[SECRET_ENV];
	if (value) return Buffer.from(value, 'utf8');
	const file = env[SECRET_FILE_ENV];
	if (!file) return null;
	if (!existsSync(file)) {
		mkdirSync(dirname(file), { recursive: true });
		try {
			const fd = openSync(file, 'wx', 0o600);
			writeSync(fd, randomBytes(32).toString('hex') + '\n');
			closeSync(fd);
		} catch (error) {
			if ((error as NodeJS.ErrnoException).code !== 'EEXIST') throw error;
		}
	}
	return Buffer.from(readFileSync(file, 'utf8').trim(), 'utf8');
}

export interface Runtime {
	site: Site;
	tables: Tables;
	api: ApiHandler;
	sockets: SocketServer;
	/** Restore the saved tables. Call before serving. */
	start(): Promise<void>;
	/** Stop the tables, letting changes in flight finish, and close the database pool, if any. */
	close(): Promise<void>;
	/** /healthz's checks for the live server: `database`, a query through the pool, when there is one. */
	checks: Record<string, () => Promise<boolean>>;
	/**
	 * A release candidate's checks (RIVERMIND_CANDIDATE=1): `database`, `tables`
	 * (every saved open table can be restored, {@link Tables.restorable}) and,
	 * with RIVERMIND_MODELS, `champions` (every champion the registry has for a
	 * format the server plays was loaded).
	 */
	candidateChecks: Record<string, () => Promise<boolean>>;
	/** The owner's counts (P7.1): the open tables, the database's totals and the voice service's tally. */
	counts(): Promise<SiteCounts>;
}

/** A setting that must be a number no smaller than `least`, or missing. */
function numberFrom(env: Env, name: string, least: number): number | undefined {
	const text = env[name];
	if (text === undefined || text === '') return undefined;
	const value = Number(text);
	if (!Number.isFinite(value) || value < least) {
		throw new RangeError(`${name} must be a number of at least ${least}, not ${text}`);
	}
	return value;
}

/**
 * A champion as `GET /api/config` describes it: the gate's matchups for the
 * strategy the site serves, and with `seats` the table sizes it plays.
 */
export function describeChampion(champion: Champion, seats?: readonly number[]): p.BotChampion {
	const served =
		champion.evaluations.find((e) => e.candidate === 'bundle') ?? champion.evaluations[0];
	return described(
		champion,
		(served?.results ?? []).filter((r) => r.gate),
		seats,
		served?.report
	);
}

/** The opponents a Medium's description names: the gate's two bots and its own champion. */
const LEVEL_OPPONENTS = ['heuristic', 'calling_station', HARD];

/** Published P10.2 evaluation report for coherent RiverMind Easy and Medium (D-7). */
export const EASY_MEDIUM_V2_REPORT = 'docs/evaluations/easy-medium-v2.md';

const COHERENT_MEDIUM_EVAL_RESULTS: Readonly<Record<string, readonly p.BotResult[]>> = {
	'hu-m1-s0-1024m': [
		{
			opponent: 'heuristic',
			label: BOT_LABELS.heuristic,
			hands: 12_000,
			bb_per_100: 89.46,
			ci95: [64.8, 114.11]
		},
		{
			opponent: 'calling_station',
			label: BOT_LABELS.calling_station,
			hands: 12_000,
			bb_per_100: 314.2,
			ci95: [291.51, 336.88]
		},
		{
			opponent: 'hard',
			label: BOT_LABELS.hard,
			hands: 12_000,
			bb_per_100: -60.29,
			ci95: [-84.97, -35.61]
		}
	],
	'hu-m2-s0-1500m': [
		{
			opponent: 'heuristic',
			label: BOT_LABELS.heuristic,
			hands: 12_000,
			bb_per_100: 69.51,
			ci95: [45.19, 93.83]
		},
		{
			opponent: 'hard',
			label: BOT_LABELS.hard,
			hands: 12_000,
			bb_per_100: -70.45,
			ci95: [-95.68, -45.22]
		}
	],
	'hu-m2-s0-3500m': [
		{
			opponent: 'heuristic',
			label: BOT_LABELS.heuristic,
			hands: 12_000,
			bb_per_100: 81.89,
			ci95: [57.97, 105.81]
		},
		{
			opponent: 'calling_station',
			label: BOT_LABELS.calling_station,
			hands: 12_000,
			bb_per_100: 310.19,
			ci95: [287.79, 332.59]
		},
		{
			opponent: 'hard',
			label: BOT_LABELS.hard,
			hands: 12_000,
			bb_per_100: -68.54,
			ci95: [-93.43, -43.65]
		}
	],
	'6max-s2-s0-6000m': [
		{
			opponent: 'heuristic',
			label: BOT_LABELS.heuristic,
			hands: 24_000,
			bb_per_100: 78.74,
			ci95: [50.13, 107.35]
		},
		{
			opponent: 'calling_station',
			label: BOT_LABELS.calling_station,
			hands: 24_000,
			bb_per_100: 1007.33,
			ci95: [902.61, 1112.04]
		},
		{
			opponent: 'hard',
			label: BOT_LABELS.hard,
			hands: 24_000,
			bb_per_100: -33.79,
			ci95: [-52.23, -15.35]
		}
	],
	'6max-s1-s0-3600m': [
		{
			opponent: 'heuristic',
			label: BOT_LABELS.heuristic,
			hands: 24_000,
			bb_per_100: 70.6,
			ci95: [41.67, 99.54]
		},
		{
			opponent: 'calling_station',
			label: BOT_LABELS.calling_station,
			hands: 24_000,
			bb_per_100: 1097.31,
			ci95: [996.72, 1197.89]
		},
		{
			opponent: 'hard',
			label: BOT_LABELS.hard,
			hands: 24_000,
			bb_per_100: -41.5,
			ci95: [-60.2, -22.81]
		}
	],
	'9max-o1-e50-s0': [
		{
			opponent: 'heuristic',
			label: BOT_LABELS.heuristic,
			hands: 36_000,
			bb_per_100: 117.13,
			ci95: [90.85, 143.41]
		},
		{
			opponent: 'calling_station',
			label: BOT_LABELS.calling_station,
			hands: 36_000,
			bb_per_100: 1832.93,
			ci95: [1727.64, 1938.21]
		},
		{
			opponent: 'hard',
			label: BOT_LABELS.hard,
			hands: 36_000,
			bb_per_100: -25.02,
			ci95: [-43.07, -6.97]
		}
	],
	'9max-s2-s0-12000m': [
		{
			opponent: 'heuristic',
			label: BOT_LABELS.heuristic,
			hands: 36_000,
			bb_per_100: 45.61,
			ci95: [20.69, 70.52]
		},
		{
			opponent: 'calling_station',
			label: BOT_LABELS.calling_station,
			hands: 36_000,
			bb_per_100: 1214.48,
			ci95: [1128.7, 1300.25]
		},
		{
			opponent: 'hard',
			label: BOT_LABELS.hard,
			hands: 36_000,
			bb_per_100: -50.2,
			ci95: [-67.31, -33.1]
		}
	]
};

/** RiverMind Medium as `GET /api/config` describes it: its own evaluation at 100 big blinds (P5.7, P10.2). */
export function describeMedium(champion: Champion, seats?: readonly number[]): p.BotChampion {
	const coherent = COHERENT_MEDIUM_EVAL_RESULTS[champion.name];
	if (coherent !== undefined) {
		return {
			...(seats ? { seats: [...seats] } : {}),
			report: EASY_MEDIUM_V2_REPORT,
			name: champion.name,
			promoted: champion.promoted > '2026-12-03' ? champion.promoted : '2026-12-03',
			iterations: champion.iterations,
			stack_bb: 100,
			results: coherent.map((r) => ({ ...r, ci95: [...r.ci95] }))
		};
	}
	const evaluation: ChampionEvaluation | undefined = champion.levels?.medium?.evaluation;
	const rows = (evaluation?.results ?? []).filter((r) => r.stack_bb === 100);
	return described(
		champion,
		LEVEL_OPPONENTS.flatMap((kind) => rows.filter((r) => r.opponent === kind)),
		seats,
		evaluation?.report
	);
}

/**
 * RiverMind Hard heads-up when it searches (P5.8), as `GET /api/config`
 * describes it: the search level's own evaluation at 100 big blinds, against
 * the gate's two bots and the same bundle without search.
 */
export function describeSearch(champion: Champion, seats?: readonly number[]): p.BotChampion {
	const level = champion.levels?.search;
	if (level === undefined) return describeChampion(champion, seats);
	const rows = level.evaluation.results.filter((r) => r.gate && r.stack_bb === 100);
	return {
		...described(champion, rows, seats, level.evaluation.report),
		promoted: level.recorded
	};
}

/** Published P10.3 v2 evaluation report for `RiverMind Lifelike` (`tau = 0.50`, D-7). */
export const LIFELIKE_REPORT = 'docs/evaluations/pikl-lifelike-v2.md';

const LIFELIKE_EVAL_RESULTS: Readonly<Record<number, readonly p.BotResult[]>> = {
	2: [
		{
			opponent: 'heuristic',
			label: BOT_LABELS.heuristic,
			hands: 3_000,
			bb_per_100: 76.0,
			ci95: [-14.46, 166.46]
		},
		{
			opponent: 'calling_station',
			label: BOT_LABELS.calling_station,
			hands: 3_000,
			bb_per_100: 159.26,
			ci95: [78.07, 240.44]
		},
		{
			opponent: 'medium',
			label: BOT_LABELS.medium,
			hands: 3_000,
			bb_per_100: 24.59,
			ci95: [-51.73, 100.91]
		},
		{
			opponent: 'hard',
			label: BOT_LABELS.hard,
			hands: 3_000,
			bb_per_100: -16.89,
			ci95: [-72.25, 38.46]
		}
	],
	6: [
		{
			opponent: 'heuristic',
			label: BOT_LABELS.heuristic,
			hands: 3_600,
			bb_per_100: 79.19,
			ci95: [13.58, 144.79]
		},
		{
			opponent: 'calling_station',
			label: BOT_LABELS.calling_station,
			hands: 3_600,
			bb_per_100: 499.95,
			ci95: [260.5, 739.41]
		},
		{
			opponent: 'medium',
			label: BOT_LABELS.medium,
			hands: 3_600,
			bb_per_100: 4.23,
			ci95: [-35.93, 44.39]
		},
		{
			opponent: 'hard',
			label: BOT_LABELS.hard,
			hands: 3_600,
			bb_per_100: 16.01,
			ci95: [-8.05, 40.06]
		}
	],
	9: [
		{
			opponent: 'heuristic',
			label: BOT_LABELS.heuristic,
			hands: 3_600,
			bb_per_100: 67.06,
			ci95: [4.23, 129.9]
		},
		{
			opponent: 'calling_station',
			label: BOT_LABELS.calling_station,
			hands: 3_600,
			bb_per_100: 914.72,
			ci95: [638.4, 1191.04]
		},
		{
			opponent: 'medium',
			label: BOT_LABELS.medium,
			hands: 3_600,
			bb_per_100: 47.42,
			ci95: [0.17, 94.67]
		},
		{
			opponent: 'hard',
			label: BOT_LABELS.hard,
			hands: 3_600,
			bb_per_100: 15.98,
			ci95: [-15.52, 47.49]
		}
	]
};

/**
 * `RiverMind Lifelike` (`piKL`, `tau = 0.50`, P10.3/P10.4) as `GET /api/config`
 * describes it: its published 100 bb v2 evaluation from `docs/evaluations/pikl-lifelike-v2.md`.
 */
export function describeLifelike(champion: Champion, seats?: readonly number[]): p.BotChampion {
	const results = LIFELIKE_EVAL_RESULTS[champion.seats] ?? LIFELIKE_EVAL_RESULTS[2];
	return {
		...(seats ? { seats: [...seats] } : {}),
		report: LIFELIKE_REPORT,
		name: `pikl-${champion.name}`,
		promoted: '2026-12-04',
		iterations: champion.iterations,
		stack_bb: 100,
		results: results.map((r) => ({ ...r, ci95: [...r.ci95] }))
	};
}

function described(
	champion: Champion,
	rows: ChampionEvaluation['results'],
	seats?: readonly number[],
	report?: string
): p.BotChampion {
	return {
		...(seats ? { seats: [...seats] } : {}),
		// The registry names a report without its extension (`evaluations/x-served`).
		...(report ? { report: `docs/${report}.md` } : {}),
		name: champion.name,
		promoted: champion.promoted,
		iterations: champion.iterations,
		stack_bb: rows[0]?.stack_bb ?? 100,
		results: rows.map((r) => ({
			opponent: r.opponent,
			label:
				r.opponent === 'champion'
					? 'the champion before it'
					: r.opponent === 'blueprint'
						? 'the same model without search'
						: (BOT_LABELS[r.opponent] ?? r.opponent),
			hands: r.hands,
			bb_per_100: r.bb_per_100,
			ci95: [...r.ci95]
		}))
	};
}

export interface Trained {
	/** The trained bots' policies, by kind, to add to the simple bots. */
	bots: Record<string, BotPolicy>;
	trained: Record<string, TrainedBot>;
	/** Champions the registry has for a format this server plays whose bundle could not be loaded. */
	failed?: string[];
}

/** The multiway table sizes the server serves a champion for; heads-up is always served. */
export const MULTIWAY_SERVED = [6];

/**
 * The trained bots this server can run (P5.7a, P5.7): the registry's heads-up
 * champion as RiverMind Hard, when `RIVERMIND_MODELS` holds its bundle and
 * every file is the registered one, and with it the six-seat champion for
 * hands of three to six players. RiverMind Medium is the same for each
 * champion whose Medium is recorded. A bundle that is missing or fails the
 * check is reported and left out, so the site still starts: without the
 * heads-up champion there is no trained bot, and without the six-seat one
 * they play two seats only.
 */
export function loadTrained(env: Env = process.env, log: Log = consoleLog): Trained {
	const found: Trained = { bots: {}, trained: {} };
	const models = env.RIVERMIND_MODELS;
	if (!models) return found;
	const botAddon = nativeBot(env);
	const coachAddon = nativeCoach(env);
	// Keep verified Rust ServedBot handles alive through startup so Rust's Weak/Arc<ServingBundle>
	// pool maps and parses each bundle's trees.json strictly once across Hard, Medium, Lifelike, and Coach.
	const verifiedHandles: unknown[] = [];
	let registry: ChampionRegistry;
	let heads: LoadedChampion;
	try {
		registry = env.RIVERMIND_CHAMPIONS ? readRegistry(env.RIVERMIND_CHAMPIONS) : REGISTRY;
		const champion = championFor(registry, 2);
		if (champion === null) {
			log.warn('RIVERMIND_MODELS is set, but the registry has no heads-up champion');
			return found;
		}
		const started = performance.now();
		if (botAddon !== null) {
			const ref = verifyChampionManifest(models, champion);
			verifiedHandles.push(botAddon.botOpen(JSON.stringify({ kind: 'hard', heads: ref.path })));
			heads = { champion, bundle: ref };
		} else {
			heads = { champion, bundle: loadChampion(models, champion) };
		}
		logLoaded(heads, log, started);
	} catch (error) {
		log.error(
			`Could not load the champion from ${models}; ${BOT_LABELS[HARD]} is not offered`,
			error
		);
		return found;
	}
	const failed: string[] = [];
	let multi: LoadedChampion | null = null;
	for (const seats of MULTIWAY_SERVED) {
		const champion = championFor(registry, seats);
		if (champion === null) continue;
		try {
			const started = performance.now();
			if (botAddon !== null) {
				const ref = verifyChampionManifest(models, champion);
				verifiedHandles.push(botAddon.botOpen(JSON.stringify({ kind: 'hard', multi: ref.path })));
				multi = { champion, bundle: ref };
			} else {
				multi = { champion, bundle: loadChampion(models, champion) };
			}
			logLoaded(multi, log, started);
		} catch (error) {
			failed.push(champion.name);
			log.error(
				`Could not load the ${champion.format} champion ${champion.name} from ${models}; ` +
					`the trained bots play two seats only`,
				error
			);
		}
	}
	let nine: LoadedNine | null = null;
	const nineChampion = championFor(registry, NINE_SEATS);
	if (nineChampion !== null && nineChampion.builds_on !== undefined) {
		try {
			if (multi === null)
				throw new Error(`it builds on ${nineChampion.builds_on}, which is not loaded`);
			const started = performance.now();
			// A newer six-seat champion (D-38): the legacy nine-seat model keeps playing over
			// the six-seat bundle it was trained on, kept beside the champions, until native
			// `9max-s2` replaces it; every file of that bundle is checked against its manifest.
			const onChampion = nineChampion.builds_on === multi.champion.name;
			if (botAddon !== null) {
				const base = onChampion ? multi.bundle : verifyNineBaseManifest(models, nineChampion);
				const earlyRef = verifyNineManifest(
					models,
					nineChampion,
					onChampion ? multi.champion.name : nineChampion.builds_on
				);
				verifiedHandles.push(
					botAddon.botOpen(
						JSON.stringify({ kind: 'hard', nine: earlyRef.path, nineBase: base.path })
					)
				);
				nine = onChampion
					? { champion: nineChampion, bundle: earlyRef }
					: { champion: nineChampion, bundle: earlyRef, base };
			} else {
				const multiBundle = multi.bundle as Bundle;
				const base = onChampion ? multiBundle : loadNineBase(models, nineChampion);
				const earlyBundle = loadNineChampion(
					models,
					nineChampion,
					onChampion
						? { champion: multi.champion, bundle: multiBundle }
						: { champion: { name: nineChampion.builds_on }, bundle: base }
				);
				nine = onChampion
					? { champion: nineChampion, bundle: earlyBundle }
					: { champion: nineChampion, bundle: earlyBundle, base };
			}
			const seconds = ((performance.now() - started) / 1000).toFixed(1);
			log.info(
				`${BOT_LABELS[HARD]} plays ${nineChampion.name}: early table ${nine.bundle.path} checked against the registry in ${seconds} s ` +
					`(early.u8 ${nineChampion.bundle.files['early.u8']}, on ${nineChampion.builds_on})`
			);
		} catch (error) {
			failed.push(nineChampion.name);
			log.error(
				`Could not load the ${nineChampion.format} model ${nineChampion.name} from ${models}; ` +
					`the trained bots play at most ${multi?.champion.seats ?? 2} seats`,
				error
			);
		}
	} else if (nineChampion !== null) {
		// Native 9-seat blueprint (P9.13 `9max-s2`, format 2 graph without `early.u8`).
		try {
			const started = performance.now();
			if (botAddon !== null) {
				const ref = verifyChampionManifest(models, nineChampion);
				verifiedHandles.push(botAddon.botOpen(JSON.stringify({ kind: 'hard', nine: ref.path })));
				nine = { champion: nineChampion, bundle: ref };
				logLoaded({ champion: nineChampion, bundle: ref }, log, started);
			} else {
				const bundle = loadChampion(models, nineChampion);
				if (!bundle.graphs.length || bundle.seats !== NINE_SEATS) {
					throw new Error(
						`native nine-seat champion ${nineChampion.name} must be a format 2 nine-seat bundle`
					);
				}
				nine = { champion: nineChampion, bundle };
				logLoaded({ champion: nineChampion, bundle }, log, started);
			}
		} catch (error) {
			failed.push(nineChampion.name);
			log.error(
				`Could not load the ${nineChampion.format} champion ${nineChampion.name} from ${models}; ` +
					`the trained bots play at most ${multi?.champion.seats ?? 2} seats`,
				error
			);
		}
	}
	if (failed.length) found.failed = failed;
	const one = heads.champion;
	// Medium first, so the bots are offered from the easiest up.
	if (MediumPolicy.recorded(one)) {
		const mediumMulti = multi !== null && MediumPolicy.recorded(multi.champion) ? multi : null;
		const mediumNine =
			nine !== null &&
			MediumPolicy.recorded(nine.champion) &&
			(!isEarlyNineRef(nine.bundle) || mediumMulti !== null)
				? nine
				: null;
		const policy =
			botAddon !== null
				? new NativeMediumPolicy(one, heads.bundle, mediumMulti, mediumNine, botAddon)
				: new MediumPolicy(one, heads.bundle as Bundle, mediumMulti, mediumNine, {
						nativeBot: null
					});
		found.bots[MEDIUM] = policy;
		found.trained[MEDIUM] = trainedBot(
			policy.seats,
			heads,
			mediumMulti,
			describeMedium,
			mediumNine
		);
		const extra = [
			mediumMulti ? `${mediumMulti.champion.name} with three or more dealt in` : '',
			mediumNine
				? `${mediumNine.champion.name} with ${mediumMulti ? 'seven' : 'three'} or more`
				: ''
		].filter(Boolean);
		log.info(
			`${BOT_LABELS[MEDIUM]} plays a coherent intermediate strategy on ${one.name}` +
				(extra.length ? ` (and ${extra.join(', ')})` : '')
		);
		if (multi !== null && mediumMulti === null) {
			log.info(
				`${BOT_LABELS[MEDIUM]} plays two seats only: the registry records no evaluation of it for ${multi.champion.name}`
			);
		} else if (nine !== null && mediumNine === null) {
			log.info(
				`${BOT_LABELS[MEDIUM]} plays at most six seats: the registry records no evaluation of it for ${nine.champion.name}`
			);
		}
	} else {
		log.info(
			`${BOT_LABELS[MEDIUM]} is not offered: the registry records no evaluation of it for ${one.name}`
		);
	}
	const search = loadSearch(env, models, one, log);
	// D-39: 3-6 seats stay on 6max-s2 blueprint alone; P9.14 multiway search loads ONLY for 9-max.
	const nineSearch = loadNineSearch(env, models, nine, multi, log);
	const hard = new ChampionPolicy(one, heads.bundle, multi, nine, search, {
		nativeBot: botAddon,
		nativeCoach: coachAddon,
		nineSearch
	});
	// Warm the shared ServedCoach handle while verifiedHandles still pin Arc<ServingBundle>.
	if (coachAddon !== null) hard.nativeCoachHandle();
	found.bots[HARD] = hard;
	const describeHard = (champion: Champion, seats?: readonly number[]) =>
		(search !== null && champion === one) ||
		(nineSearch !== null && champion === hard.nine?.champion)
			? describeSearch(champion, seats)
			: describeChampion(champion, seats);
	found.trained[HARD] = trainedBot(hard.seats, heads, multi, describeHard, hard.nine);
	log.info(
		`${BOT_LABELS[HARD]} plays tables of ${sizes(hard.seats)} seats: ${one.name} with two dealt in` +
			(search ? ` (searching ${search.settings.turn ? 'its turn and river' : 'its river'})` : '') +
			(multi ? `, ${multi.champion.name} with three or more` : '') +
			(hard.nine
				? `, ${hard.nine.champion.name} with ${multi ? 'seven' : 'three'} or more` +
					(nineSearch ? ' (multiway search)' : '')
				: '')
	);
	const lifelike = loadLifelike(env, models, heads, multi, hard.nine, log, failed);
	if (lifelike !== null) {
		found.bots[LIFELIKE] = lifelike;
		found.trained[LIFELIKE] = trainedBot(lifelike.seats, heads, multi, describeLifelike, hard.nine);
	}
	// Release temporary startup verification pins; live bot/coach handles now own the shared Arcs.
	verifiedHandles.length = 0;
	if (failed.length) found.failed = failed;
	return found;
}

/**
 * `RiverMind Lifelike` (`piKL`, P10.4): served through the Rust addon over the
 * loaded champion bundles (2 to 9 seats) and the embedded CC-BY-4.0 PHH human
 * behavioral prior. Skipped when `RIVERMIND_NATIVE` is unset or `RIVERMIND_LIFELIKE=off`.
 */
function loadLifelike(
	env: Env,
	models: string,
	heads: LoadedChampion,
	multi: LoadedChampion | null,
	nine: LoadedNine | null,
	log: Log,
	failed: string[]
): TournamentLifelikePolicy | null {
	if (env.RIVERMIND_LIFELIKE === 'off') {
		log.info(`${BOT_LABELS[LIFELIKE]} is not offered: RIVERMIND_LIFELIKE is off`);
		return null;
	}
	if (!env.RIVERMIND_NATIVE) {
		log.info(`${BOT_LABELS[LIFELIKE]} is not offered: RIVERMIND_NATIVE is unset`);
		return null;
	}
	try {
		const started = performance.now();
		const addon = nativeLifelike(env);
		if (addon === null) return null;
		const policy = new TournamentLifelikePolicy(
			{
				heads: bundlePath(models, heads.champion),
				...(multi ? { multi: bundlePath(models, multi.champion) } : {}),
				...(nine ? { nine: bundlePath(models, nine.champion) } : {}),
				...(nine?.base ? { nineBase: nine.base.path } : {}),
				tau: RECOMMENDED_TAU
			},
			{ addon, nativeBot: nativeBot(env) }
		);
		const seconds = ((performance.now() - started) / 1000).toFixed(1);
		log.info(
			`${BOT_LABELS[LIFELIKE]} plays tables of ${sizes(policy.seats)} seats ` +
				`(piKL tau=${policy.tau.toFixed(2)}, opened in ${seconds} s)`
		);
		return policy;
	} catch (error) {
		failed.push(LIFELIKE);
		log.error(`Could not open ${BOT_LABELS[LIFELIKE]}; it is not offered`, error);
		return null;
	}
}

/**
 * The searching bot RiverMind Hard plays heads-up hands with (P5.8): the
 * registry's search level for the heads-up champion, opened through the addon
 * with the recorded settings and a time limit, or null when there is none,
 * RIVERMIND_SEARCH is `off`, or it cannot be opened (then Hard plays the
 * blueprint alone, as before).
 */
function loadSearch(env: Env, models: string, champion: Champion, log: Log): SearchPolicy | null {
	const level = champion.levels?.search;
	if (level === undefined || isMultiwaySearchLevel(level)) return null;
	if (env.RIVERMIND_SEARCH === 'off') {
		log.info(
			`${BOT_LABELS[HARD]} plays ${champion.name}'s blueprint alone: RIVERMIND_SEARCH is off`
		);
		return null;
	}
	try {
		const started = performance.now();
		const addon = nativeSearch(env);
		if (addon === null) {
			throw new Error('the searching bot needs the Rust addon (RIVERMIND_NATIVE)');
		}
		const search = openSearch(bundlePath(models, champion), level, {
			timeLimitMs: SEARCH_TIME_LIMIT_MS,
			addon
		});
		const seconds = ((performance.now() - started) / 1000).toFixed(1);
		log.info(
			`${BOT_LABELS[HARD]} searches heads-up hands (${level.level}, recorded ${level.recorded}): ` +
				`opened in ${seconds} s, ${SEARCH_TIME_LIMIT_MS} ms a decision`
		);
		return search;
	} catch (error) {
		log.error(
			`Could not open ${champion.name}'s search level; ${BOT_LABELS[HARD]} plays its blueprint alone`,
			error
		);
		return null;
	}
}

/**
 * The multiway searching bot RiverMind Hard plays 7-9 seat hands with (P9.14):
 * opened for the nine-seat champion when `champions.json` records a passing
 * `multiway-search` level, unless `RIVERMIND_SEARCH=off` or the addon is absent.
 * 3-6 seats always stay on the 6-max blueprint alone per D-39.
 */
function loadNineSearch(
	env: Env,
	models: string,
	nine: LoadedNine | null,
	multi: LoadedChampion | null,
	log: Log
): MultiwaySearchPolicy | null {
	if (nine === null) return null;
	const level = nine.champion.levels?.search;
	if (!isMultiwaySearchLevel(level)) return null;
	if (env.RIVERMIND_SEARCH === 'off') {
		log.info(
			`${BOT_LABELS[HARD]} plays ${nine.champion.name}'s blueprint alone: RIVERMIND_SEARCH is off`
		);
		return null;
	}
	try {
		const started = performance.now();
		const addon = nativeMultiwaySearch(env);
		if (addon === null) {
			throw new Error('the multiway searching bot needs the Rust addon (RIVERMIND_NATIVE)');
		}
		const baseBundle =
			nine.base?.path ?? (isEarlyNineRef(nine.bundle) ? multi?.bundle.path : undefined);
		const search = openMultiwaySearch(
			{
				nine: bundlePath(models, nine.champion),
				...(baseBundle ? { bundle: baseBundle } : {})
			},
			level,
			{
				timeLimitMs: MULTIWAY_SEARCH_TIME_LIMIT_MS,
				addon
			}
		);
		const seconds = ((performance.now() - started) / 1000).toFixed(1);
		log.info(
			`${BOT_LABELS[HARD]} searches 7-9 seat hands (${level.level}, recorded ${level.recorded}): ` +
				`opened in ${seconds} s, ${MULTIWAY_SEARCH_TIME_LIMIT_MS} ms a decision`
		);
		return search;
	} catch (error) {
		log.error(
			`Could not open ${nine.champion.name}'s multiway search level; ${BOT_LABELS[HARD]} plays its blueprint alone`,
			error
		);
		return null;
	}
}

function logLoaded({ champion, bundle }: LoadedChampion, log: Log, started: number): void {
	const seconds = ((performance.now() - started) / 1000).toFixed(1);
	log.info(
		`${BOT_LABELS[HARD]} plays ${champion.name}: bundle ${bundle.path} checked against the registry in ${seconds} s, ${bundle.mapped ? 'mapped' : 'read into memory'} ` +
			`(strategy.u8 ${champion.bundle.files['strategy.u8']}, table set ${champion.bundle.table_set})`
	);
}

/** A trained bot as `GET /api/config` lists it: the heads-up champion's description first, as pages before P5.7's six seats read it. */
function trainedBot(
	seats: readonly number[],
	heads: LoadedChampion,
	multi: LoadedChampion | null,
	describe: (champion: Champion, seats?: readonly number[]) => p.BotChampion,
	nine: LoadedNine | null = null
): TrainedBot {
	const bot: TrainedBot = { seats: [...seats], champion: describe(heads.champion) };
	if (multi !== null || (nine !== null && !isEarlyNineRef(nine.bundle))) {
		bot.champions = [
			describe(heads.champion, [2]),
			...(multi === null
				? []
				: [
						describe(
							multi.champion,
							seats.filter((n) => n >= MULTIWAY_LEAST && n <= multi.champion.seats)
						)
					]),
			...(nine === null
				? []
				: [
						describe(
							nine.champion,
							seats.filter((n) => n > (multi?.champion.seats ?? 2))
						)
					])
		];
	}
	return bot;
}

/**
 * Push senders from the environment (P11.5): Web Push with the VAPID keys of the host's
 * root-only push.env (`RIVERMIND_VAPID_PUBLIC_KEY`, `RIVERMIND_VAPID_PRIVATE_KEY`,
 * `RIVERMIND_VAPID_SUBJECT`), and APNs only once the owner's key file is there
 * (`RIVERMIND_APNS_KEY_FILE`, `_KEY_ID`, `_TEAM_ID`): the switch that keeps the app's
 * notifications off until then. Bad keys leave a sender off, never stop the server.
 */
export function pushFromEnv(env: Env): { web: WebPushSender | null; apns: ApnsSender | null } {
	let web: WebPushSender | null = null;
	const publicKey = env.RIVERMIND_VAPID_PUBLIC_KEY;
	const privateKey = env.RIVERMIND_VAPID_PRIVATE_KEY;
	if (publicKey && privateKey) {
		try {
			web = new WebPushSender(
				{ publicKey, privateKey },
				env.RIVERMIND_VAPID_SUBJECT || 'https://rivermindpoker.com'
			);
		} catch {
			web = null;
		}
	}
	const apnsConfig = apnsConfigFrom(env);
	return { web, apns: apnsConfig ? new ApnsSender(apnsConfig) : null };
}

export function createRuntime(env: Env = process.env): Runtime {
	const since = Date.now() / 1000;
	let secret = loadSecret(env);
	if (!secret) {
		console.warn('No secret given: sessions will not survive a restart');
		secret = randomBytes(32);
	}
	const url = env.DATABASE_URL;
	const pool = url ? createPool(url) : null;
	if (!pool)
		console.warn('No DATABASE_URL: players, wallets and tables will not survive a restart');
	const db = pool ? createDatabase(pool) : null;
	const { bots: trainedBots, trained, failed } = loadTrained(env);
	const google = googleFromEnv(env);
	console.log(
		google ? 'Sign in with Google is offered' : 'No Google client: sign-in is not offered'
	);
	const push = pushFromEnv(env);
	console.log(
		push.web ? 'Web Push notifications are offered' : 'No VAPID keys: Web Push is not offered'
	);
	console.log(
		push.apns ? 'App notifications (APNs) are on' : 'No APNs key: app notifications are off'
	);
	const site = new Site({
		push,
		secret,
		db,
		google,
		trained,
		practiceStack: numberFrom(env, 'RIVERMIND_PRACTICE_STACK', 1)
	});
	const runner: Partial<RunnerOptions> = {};
	const handPause = numberFrom(env, 'RIVERMIND_HAND_PAUSE', 0);
	const botDelay = numberFrom(env, 'RIVERMIND_BOT_DELAY', 0);
	if (handPause !== undefined) runner.handPause = handPause;
	if (botDelay !== undefined) runner.botDelay = botDelay;
	const log = consoleLog;
	const voice = env.RIVERMIND_VOICE_URL
		? new Voice({
				secret,
				link: httpVoiceLink(env.RIVERMIND_VOICE_URL, voiceKey(secret)),
				blocksOf: (playerId) => site.safety.blocksInvolving(playerId),
				silencedUntil: (playerId) => site.safety.speakingSuspendedUntil(playerId, site.clock()),
				now: () => Date.now() / 1000,
				log
			})
		: null;
	const botAddon = nativeBot(env);
	const simpleBots = botAddon !== null ? defaultNativeBots(botAddon) : defaultBots();
	const tables = new Tables(site, {
		bots: { ...simpleBots, ...trainedBots },
		runner,
		maxTables: numberFrom(env, 'RIVERMIND_MAX_TABLES', 1),
		maxPractice: numberFrom(env, 'RIVERMIND_MAX_PRACTICE', 1),
		store: db ? new TableStore(db) : null,
		voice
	});
	// The live server deals only from the operating system's randomness (D-8, P7.9).
	if (tables.options.dealer() !== cryptoDealer)
		throw new Error('the live server must deal from cryptoDealer');
	const checks: Record<string, () => Promise<boolean>> = {};
	if (pool) checks.database = async () => (await pool.query('select 1 as ok')).rows[0]?.ok === 1;
	const candidateChecks: Record<string, () => Promise<boolean>> = {
		...checks,
		tables: () => tables.restorable()
	};
	if (env.RIVERMIND_MODELS) {
		candidateChecks.champions = async () => HARD in trainedBots && !failed?.length;
	}
	const allowedOrigins = (env.RIVERMIND_ALLOWED_ORIGINS ?? '')
		.split(',')
		.map((origin) => origin.trim())
		.filter(Boolean);
	return {
		site,
		tables,
		api: createApi(site, {
			allowedOrigins,
			tables,
			voiceOffered: env.RIVERMIND_VOICE_OFFER === '1'
		}),
		sockets: createSocketServer(tables, { allowedOrigins }),
		checks,
		candidateChecks,
		counts: async () => {
			const [stored, voiceCounts] = await Promise.all([
				db ? storedCounts(db) : null,
				env.RIVERMIND_VOICE_URL ? voiceTally(env.RIVERMIND_VOICE_URL) : null
			]);
			return {
				since,
				now: Date.now() / 1000,
				tables: tableCounts(tables.ownerList()),
				stored,
				errors: errorCount(),
				voice: voiceCounts
			};
		},
		start: async () => {
			await tables.start();
			// Hands the release before stored after `build/migrate.js` filled their
			// stats columns (P6A.4). In the background: stats only wait for them.
			if (db) {
				const log = (message: string) => console.warn(`stats fill: ${message}`);
				fillSeatStats(db, { log }).then(
					(filled) => filled && console.log(`stats fill: filled ${filled} stored hands`),
					(error) => log(error instanceof Error ? error.message : String(error))
				);
			}
		},
		close: async () => {
			await tables.stop();
			await pool?.end();
		}
	};
}
