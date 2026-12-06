// The owner's counts (P7.1): what the live server and its voice service have seen, as
// numbers and never as who. `moderation counts` reads them through the admin socket
// (server/admin.ts) as root on ubuntu-vm. There is no third-party analytics (Q-6):
// nothing here leaves the host.
//
// Three sources: the open tables in this process's memory, totals from the database
// (guests, stored hands, and how many guests played and came back to play), and the voice service's own tally on its loopback port
// (`GET /counts`, `VoiceTally`), which counts rooms, people in voice and failed
// connections, never who spoke or for how long.

import { sql } from 'drizzle-orm';
import type { Database } from '../db/index.ts';
import type { VoiceTally } from '../voice/service.ts';
import type { CountsByClient } from './clients.ts';
import { DELETED_PLAYER } from './hands.ts';
import type { OwnerTable } from './tables.ts';

/** The open tables, counted. */
export interface TableCounts {
	public: number;
	private: number;
	practice: number;
	/** Tables with a hand under way. */
	in_hand: number;
	/** People seated, and of them those whose socket is connected. */
	people: number;
	connected: number;
	bots: number;
	/** Sockets following a table, a seated person's own among them. */
	following: number;
}

/** Totals from the database, or null without one. */
export interface StoredCounts {
	/** Guests that exist (deleted ones and the stand-in for them left out). */
	guests: number;
	/** Guests made, and guests seen, in the last 24 hours. */
	guests_new_day: number;
	guests_seen_day: number;
	/** Hands stored, and hands that ended in the last 24 hours. */
	hands: number;
	hands_day: number;
	/**
	 * Guests dealt into at least one stored hand, and of them those dealt in on two or more
	 * days (UTC) at least: whether people play, and whether they come back (P7.7, from P8.3).
	 */
	guests_played: number;
	guests_returned: number;
}

/** What `GET /counts` on the admin socket answers. */
export interface SiteCounts {
	/** When this server started and when it answered, in seconds since the epoch. */
	since: number;
	now: number;
	tables: TableCounts;
	stored: StoredCounts | null;
	/** Errors this process has logged since it started. */
	errors: number;
	/** Web vs iOS client funnel counts since start (`Site.counts`, P5D.11 / P12.3). */
	clients?: CountsByClient;
	/** The voice service's tally; null without one, `unreachable` when it did not answer. */
	voice: VoiceTally | null | 'unreachable';
}

/** Attach the process's web vs iOS client funnel counts to a {@link SiteCounts} snapshot. */
export function withClients(counts: SiteCounts, clients: CountsByClient): SiteCounts {
	return { ...counts, clients };
}

/** The open tables as `Tables.ownerList` lists them, counted. */
export function tableCounts(list: readonly OwnerTable[]): TableCounts {
	const counts: TableCounts = {
		public: 0,
		private: 0,
		practice: 0,
		in_hand: 0,
		people: 0,
		connected: 0,
		bots: 0,
		following: 0
	};
	for (const table of list) {
		counts[table.kind]++;
		if (table.hand !== null) counts.in_hand++;
		counts.people += table.people.length;
		counts.connected += table.people.filter((one) => one.connected).length;
		counts.bots += table.bots.length;
		counts.following += table.followers;
	}
	return counts;
}

/** The database's totals, in one query. */
export async function storedCounts(db: Database): Promise<StoredCounts> {
	const day = sql`now() - interval '1 day'`;
	const result = await db.execute(sql`
		SELECT
			(SELECT count(*) FROM players WHERE deleted_at IS NULL AND id <> ${DELETED_PLAYER}) AS guests,
			(SELECT count(*) FROM players
				WHERE deleted_at IS NULL AND id <> ${DELETED_PLAYER} AND created_at > ${day}) AS guests_new_day,
			(SELECT count(*) FROM players
				WHERE deleted_at IS NULL AND id <> ${DELETED_PLAYER} AND last_seen_at > ${day}) AS guests_seen_day,
			(SELECT count(*) FROM hands) AS hands,
			(SELECT count(*) FROM hands WHERE ended_at > ${day}) AS hands_day,
			(SELECT count(*) FROM (
				SELECT hp.player_id FROM hand_players hp
					JOIN players p ON p.id = hp.player_id
					JOIN hands h ON h.id = hp.hand_id
				WHERE p.deleted_at IS NULL AND p.id <> ${DELETED_PLAYER}
				GROUP BY hp.player_id
				HAVING count(DISTINCT (h.started_at AT TIME ZONE 'UTC')::date) >= 2
			) AS returned) AS guests_returned,
			(SELECT count(DISTINCT hp.player_id) FROM hand_players hp
				JOIN players p ON p.id = hp.player_id
				WHERE p.deleted_at IS NULL AND p.id <> ${DELETED_PLAYER}) AS guests_played
	`);
	const row = result.rows[0] as Record<keyof StoredCounts, string | number>;
	return {
		guests: Number(row.guests),
		guests_new_day: Number(row.guests_new_day),
		guests_seen_day: Number(row.guests_seen_day),
		hands: Number(row.hands),
		hands_day: Number(row.hands_day),
		guests_played: Number(row.guests_played),
		guests_returned: Number(row.guests_returned)
	};
}

/** The voice service's tally from `base` (RIVERMIND_VOICE_URL), within two seconds. */
export async function voiceTally(base: string): Promise<VoiceTally | 'unreachable'> {
	try {
		const response = await fetch(new URL('/counts', base), { signal: AbortSignal.timeout(2000) });
		if (!response.ok) return 'unreachable';
		return (await response.json()) as VoiceTally;
	} catch {
		return 'unreachable';
	}
}

let errorsLogged = 0;
let counting = false;

/**
 * Count every error this process logs from now on (`console.error`), for
 * {@link SiteCounts.errors}. The live server calls it once at start-up.
 */
export function countErrors(target: Console = console): void {
	if (counting) return;
	counting = true;
	const log = target.error.bind(target);
	target.error = (...args: unknown[]) => {
		errorsLogged++;
		log(...args);
	};
}

/** Errors logged since {@link countErrors} was called. */
export function errorCount(): number {
	return errorsLogged;
}
