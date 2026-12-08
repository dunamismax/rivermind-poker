// The model registry as the deploy's champion check reads it (P9.3c; once
// Python's rivermind/bots/registry.py): each format's champion, and the files
// kept for it checked against the SHA-256s the registry records. The registry
// is written by the Rust core's `blueprint promote` (registry.rs); this reads
// it only. scripts/champions-verify.ts runs it with plain Node on ubuntu-vm,
// so it imports nothing but Node's own modules.

import { createHash } from 'node:crypto';
import { createReadStream, existsSync, readFileSync, statSync } from 'node:fs';
import { join } from 'node:path';

export const KIND = 'rivermind-model-registry';
export const FORMAT = 1;
/** A format is a table size; a champion is the best evaluated bot for one. */
export const FORMATS = ['heads-up', '6-max', '9-max'] as const;

type Files = Record<string, string>;

export interface Decision {
	name: string;
	format: string;
	outcome: string;
	date: string;
	checkpoint: {
		iteration: number;
		manifest_sha256: string;
		files: Files;
		cards: { table_set: string };
	};
	bundle: { files: Files };
	evaluations: { report: string }[];
}

export interface SearchLevelEntry {
	champion: string;
	level: string;
	outcome?: string;
	value_net?: { sha256: string };
	flop_value_net?: { sha256: string };
}

export interface Registry {
	kind: string;
	format: number;
	decisions: Decision[];
	levels?: SearchLevelEntry[];
}

export class RegistryError extends Error {}

/** The registry at `path`, or an empty one when the file does not exist yet. */
export function loadRegistry(path: string): Registry {
	if (!existsSync(path)) return { kind: KIND, format: FORMAT, decisions: [] };
	let registry: Registry;
	try {
		registry = JSON.parse(readFileSync(path, 'utf8')) as Registry;
	} catch (error) {
		throw new RegistryError(`${path} is not a readable registry: ${error}`);
	}
	if (registry?.kind !== KIND || registry.format !== FORMAT) {
		throw new RegistryError(`${path} is not a format ${FORMAT} model registry`);
	}
	return registry;
}

/** Each format's newest promoted decision, in the formats' order. */
export function champions(registry: Registry): Map<string, Decision> {
	const found = new Map<string, Decision>();
	for (const format of FORMATS) {
		const current = registry.decisions.findLast(
			(d) => d.format === format && d.outcome === 'promoted'
		);
		if (current) found.set(format, current);
	}
	return found;
}

async function sha256(path: string): Promise<string> {
	const digest = createHash('sha256');
	for await (const block of createReadStream(path, { highWaterMark: 1 << 22 })) {
		digest.update(block as Buffer);
	}
	return digest.digest('hex');
}

function isDirectory(path: string): boolean {
	return existsSync(path) && statSync(path).isDirectory();
}

function isFile(path: string): boolean {
	return existsSync(path) && statSync(path).isFile();
}

/** The newest passing search level recorded for `champion`, if any. */
export function servedSearchLevel(
	registry: Registry,
	champion: string
): SearchLevelEntry | undefined {
	return registry.levels?.findLast(
		(e) => e.champion === champion && e.level !== 'medium' && e.outcome === 'passed'
	);
}

/** What is wrong with the files kept for a promoted decision in `home`; empty when every hash matches. */
export async function verifyKept(
	decision: Decision,
	home: string,
	searchLevel?: SearchLevelEntry
): Promise<string[]> {
	const problems: string[] = [];
	const wanted: [string, Files][] = [
		[
			'checkpoint',
			{ 'manifest.json': decision.checkpoint.manifest_sha256, ...decision.checkpoint.files }
		],
		['bundle', { ...decision.bundle.files }]
	];
	for (const [part, files] of wanted) {
		const directory = join(home, part);
		if (!isDirectory(directory)) {
			problems.push(`${directory} is missing`);
			continue;
		}
		for (const [name, expected] of Object.entries(files)) {
			const path = join(directory, name);
			if (!isFile(path)) problems.push(`${path} is missing`);
			else if ((await sha256(path)) !== expected)
				problems.push(`${path} differs from the registry`);
		}
		if (part === 'bundle' && !isFile(join(directory, 'manifest.json'))) {
			problems.push(`${join(directory, 'manifest.json')} is missing`);
		}
	}
	const valueNets: [string, string | undefined][] = [
		['value-net.json', searchLevel?.value_net?.sha256],
		['flop-value-net.json', searchLevel?.flop_value_net?.sha256]
	];
	for (const [filename, expected] of valueNets) {
		if (!expected) continue;
		const path = join(home, filename);
		if (!isFile(path)) problems.push(`${path} is missing`);
		else if ((await sha256(path)) !== expected) problems.push(`${path} differs from the registry`);
	}
	return problems;
}

/** The champions as the check prints them, and whether any kept file is wrong. */
export async function check(
	registry: Registry,
	kept?: string
): Promise<{ shown: Record<string, unknown>[]; bad: boolean }> {
	const shown: Record<string, unknown>[] = [];
	let bad = false;
	for (const [format, d] of champions(registry)) {
		const searchLevel = servedSearchLevel(registry, d.name);
		const entry: Record<string, unknown> = {
			format,
			name: d.name,
			promoted: d.date,
			iteration: d.checkpoint.iteration,
			'strategy.npy': d.checkpoint.files['strategy.npy'] ?? null,
			'strategy.u8': d.bundle.files['strategy.u8'] ?? d.bundle.files['early.u8'] ?? null,
			table_set: d.checkpoint.cards.table_set,
			evaluations: d.evaluations.map((e) => e.report),
			...(searchLevel?.value_net?.sha256 ? { 'value-net.json': searchLevel.value_net.sha256 } : {})
		};
		if (kept !== undefined) {
			const home = join(kept, d.name);
			const problems = await verifyKept(d, home, searchLevel);
			entry.kept = home;
			entry.problems = problems;
			bad ||= problems.length > 0;
		}
		shown.push(entry);
	}
	return { shown, bad };
}
