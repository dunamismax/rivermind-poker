/**
 * The moderator's commands (P4.5, P4B.8a): list the newest reports and
 * collusion signals, give a reported player a new random handle, and list or
 * lift the speaking suspensions that voice reports make (P4C.8).
 *
 * They replace `rivermind-poker moderation`, which went with the Python table
 * server at P4B.8, and print what it printed, with the reporter's handle
 * added. `scripts/moderation.ts` runs them against `DATABASE_URL`.
 *
 * Two more reach the live server's tables, which are in its memory (P6A.18):
 * `tables` lists the open tables and `close TABLE_ID` closes one, through the
 * server's admin socket (`server/admin.ts`), which only root on the host opens.
 *
 * Kept free of `$lib` imports, so Node runs the script directly.
 */
import type { SiteCounts } from './counts.ts';
import type { PlayerStore } from './players.ts';
import { VOICE_SUSPENSION_SECONDS, type SafetyStore } from './safety.ts';

/** Where the live server listens for the owner's table commands (deploy/rivermind-poker-web.service). */
export const ADMIN_SOCKET = '/run/rivermind-poker-web/admin.sock';

export const USAGE = `Usage: moderation <command>

  reports [--limit N]               the newest reports, newest first (50 by default)
  reports --review ID               mark a report reviewed
  signals [--limit N]               the newest collusion signals, newest first (50 by default)
  rename PLAYER_ID                  give a player a new random handle
  suspend PLAYER_ID                 suspend an account from playing or writing
  unsuspend PLAYER_ID               lift an account suspension
  voice-suspend PLAYER_ID [--hours N]
                                    suspend speaking in voice (24 hours by default)
  suspensions                       players who may not speak in voice now, and until when
  lift PLAYER_ID                    let a player speak in voice again
  tables                            the open tables, least recently used first
  close [--] TABLE_ID               close a table: its people get their chips back
  kick [--] TABLE_ID SEAT           remove a seated player (seat 1..9, as listed by tables)
  cancel-mtt [--] MTT_ID            cancel a registering or running MTT and refund entries
  counts                            what the server and voice have seen: numbers, never who

Reads DATABASE_URL. When the live server's admin socket is reachable, rename,
suspend, unsuspend, voice-suspend and lift notify it immediately. tables, close,
kick, cancel-mtt and counts talk to the running server through
RIVERMIND_ADMIN_SOCKET (${ADMIN_SOCKET} by default) and need no database.`;

/** A table's id: 9 random bytes in base64url (`runner.ts`). */
const TABLE_ID = /^[A-Za-z0-9_-]{12}$/;

/** The commands that reach the running server rather than the database. */
export const TABLE_COMMANDS: readonly string[] = [
	'tables',
	'close',
	'kick',
	'cancel-mtt',
	'counts'
];

const DEFAULT_LIMIT = 50;
const MAX_LIMIT = 1000;
const MAX_VOICE_HOURS = 24 * 30;

/** A command the moderator got wrong, or one that cannot be done; its message is for them. */
export class ModerationError extends Error {}

export interface ModerationStores {
	players: PlayerStore;
	safety: SafetyStore;
	/** Optional live-server callback to evict a player from `Site.known` (P12.3). */
	forget?: (playerId: string) => Promise<void>;
	/** Optional live-server callback to evict cache and disconnect a suspended player (P12.3). */
	onSuspend?: (playerId: string) => Promise<void>;
	/** Optional live-server callback to refresh voice seat lists after voice-suspend/lift (P12.3). */
	refreshVoice?: (playerId: string) => Promise<void>;
	/** Wall clock in seconds since the epoch (defaults to `Date.now() / 1000`). */
	now?: () => number;
}

/** “2026-11-21 16:05 UTC”. */
export function when(at: number): string {
	return `${new Date(at * 1000).toISOString().slice(0, 16).replace('T', ' ')} UTC`;
}

/** The `--limit N` of a listing; nothing else may follow the command. */
function limitOf(args: readonly string[]): number {
	if (args.length === 0) return DEFAULT_LIMIT;
	const [flag, value, ...rest] = args;
	const limit = Number(value);
	if (flag !== '--limit' || rest.length > 0 || !Number.isInteger(limit) || limit < 1) {
		throw new ModerationError(USAGE);
	}
	return Math.min(limit, MAX_LIMIT);
}

/** Run one command and return the lines to print. */
export async function moderate(
	args: readonly string[],
	{
		players,
		safety,
		forget,
		onSuspend,
		refreshVoice,
		now = () => Date.now() / 1000
	}: ModerationStores
): Promise<string[]> {
	const [command, ...rest] = args;
	switch (command) {
		case 'reports': {
			if (rest[0] === '--review') {
				if (rest.length !== 2) throw new ModerationError(USAGE);
				const id = Number(rest[1]);
				if (!/^[0-9]+$/.test(rest[1]) || !Number.isSafeInteger(id) || id < 1) {
					throw new ModerationError(USAGE);
				}
				if (!(await safety.reviewReport(id))) {
					throw new ModerationError(`No report #${id}.`);
				}
				return [`Marked report #${id} reviewed.`];
			}
			const reports = await safety.reports(limitOf(rest));
			const handles = new Map<string, string | null>();
			for (const { reporterId } of reports) {
				if (!handles.has(reporterId)) {
					handles.set(reporterId, (await players.get(reporterId))?.handle ?? null);
				}
			}
			return reports.map((report) => {
				const id = report.id !== undefined ? `#${report.id}  ` : '';
				const status = `${(report.status ?? 'open').padEnd(8)}  `;
				const reporter = handles.get(report.reporterId);
				const by = reporter ? `${reporter} (${report.reporterId})` : report.reporterId;
				const where = report.tableId ? ` at table ${report.tableId}` : '';
				const hand = report.handNo ? `, hand ${report.handNo}` : '';
				return `${id}${status}${when(report.at)}  ${report.reason.padEnd(9)}  ${report.targetHandle} (${report.targetId})  by ${by}${where}${hand}`;
			});
		}
		case 'signals': {
			const signals = await safety.signals(limitOf(rest));
			return signals.map(
				(signal) =>
					`${when(signal.at)}  ${signal.kind}  table ${signal.tableId ?? '-'}  ${signal.playerIds.join(', ')}  ${JSON.stringify(signal.detail)}`
			);
		}
		case 'rename': {
			if (rest.length !== 1 || rest[0].startsWith('-')) throw new ModerationError(USAGE);
			const [playerId] = rest;
			const before = await players.get(playerId);
			if (!before) throw new ModerationError(`No player ${playerId}.`);
			const after = await players.rename(playerId);
			await forget?.(playerId);
			return [`${playerId}: ${before.handle} -> ${after.handle}`];
		}
		case 'suspend': {
			if (rest.length !== 1 || rest[0].startsWith('-')) throw new ModerationError(USAGE);
			const [playerId] = rest;
			const target = await players.get(playerId);
			if (!target) throw new ModerationError(`No player ${playerId}.`);
			await players.suspend(playerId, now());
			if (onSuspend) await onSuspend(playerId);
			else await forget?.(playerId);
			return [`Suspended ${target.handle} (${playerId}).`];
		}
		case 'unsuspend': {
			if (rest.length !== 1 || rest[0].startsWith('-')) throw new ModerationError(USAGE);
			const [playerId] = rest;
			const target = await players.get(playerId);
			if (!target) throw new ModerationError(`No player ${playerId}.`);
			if (!(await players.unsuspend(playerId))) {
				throw new ModerationError(`${playerId} is not suspended.`);
			}
			await forget?.(playerId);
			return [`Unsuspended ${target.handle} (${playerId}).`];
		}
		case 'voice-suspend': {
			const [playerId, ...extra] = rest;
			if (!playerId || playerId.startsWith('-')) throw new ModerationError(USAGE);
			let seconds = VOICE_SUSPENSION_SECONDS;
			if (extra.length > 0) {
				const [flag, rawHours, ...tail] = extra;
				const hours = Number(rawHours);
				if (
					flag !== '--hours' ||
					tail.length > 0 ||
					!/^[0-9]+$/.test(rawHours ?? '') ||
					!Number.isInteger(hours) ||
					hours < 1 ||
					hours > MAX_VOICE_HOURS
				) {
					throw new ModerationError(USAGE);
				}
				seconds = hours * 3600;
			}
			const target = await players.get(playerId);
			if (!target) throw new ModerationError(`No player ${playerId}.`);
			const until = now() + seconds;
			await safety.suspendSpeaking(playerId, until);
			await refreshVoice?.(playerId);
			return [`${target.handle} (${playerId}) may not speak in voice until ${when(until)}.`];
		}
		case 'suspensions': {
			if (rest.length) throw new ModerationError(USAGE);
			const current = now();
			const lines: string[] = [];
			for (const { playerId, until } of await safety.suspensions(current)) {
				const handle = (await players.get(playerId))?.handle ?? '?';
				lines.push(`until ${when(until)}  ${handle} (${playerId})`);
			}
			return lines;
		}
		case 'lift': {
			if (rest.length !== 1 || rest[0].startsWith('-')) throw new ModerationError(USAGE);
			const [playerId] = rest;
			if (!(await safety.liftSuspension(playerId))) {
				throw new ModerationError(`${playerId} may already speak in voice.`);
			}
			await refreshVoice?.(playerId);
			return [`${playerId} may speak in voice again.`];
		}
		default:
			throw new ModerationError(USAGE);
	}
}

/** An answer from the server's admin socket. */
export interface AdminAnswer {
	status: number;
	body: unknown;
}

/** One open table as the server lists it (`OwnerTable` in tables.ts). */
interface ListedTable {
	table_id: string;
	name: string;
	kind: string;
	seats: number;
	hand: number | null;
	people: {
		seat: number;
		player_id: string;
		name: string;
		chips: number;
		connected: boolean;
		sitting_out: boolean;
	}[];
	bots: { seat: number; name: string; kind: string }[];
	followers: number;
	voice_at: number | null;
	human_at: number;
	active_at: number;
}

/** `moderation counts`' lines (P7.1). */
export function countLines(counts: SiteCounts): string[] {
	const n = (value: number) => value.toLocaleString('en-US');
	const t = counts.tables;
	const lines = [
		`Server up since ${when(counts.since)} (${ago(counts.now - counts.since).replace(' ago', '')}).`,
		`Tables open: ${n(t.public + t.private + t.practice)} (${n(t.public)} public, ${n(t.private)} private, ` +
			`${n(t.practice)} practice), ${n(t.in_hand)} with a hand under way.`,
		`People seated: ${n(t.people)} (${n(t.connected)} connected), beside ${n(t.bots)} bots; ` +
			`${n(t.following)} sockets following a table.`
	];
	const s = counts.stored;
	lines.push(
		s
			? `Guests: ${n(s.guests)} (${n(s.guests_new_day)} new and ${n(s.guests_seen_day)} seen in the last 24 hours). ` +
					`Hands stored: ${n(s.hands)} (${n(s.hands_day)} in the last 24 hours).`
			: 'Guests and hands: no database.'
	);
	if (s)
		lines.push(
			`Guests who played a hand: ${n(s.guests_played)}; of them, ${n(s.guests_returned)} played on two days or more.`
		);
	lines.push(`Errors logged since start: ${n(counts.errors)}.`);
	const c = counts.clients;
	if (c) {
		lines.push(
			`Clients since start (web / iOS): ${n(c.guest_made.site)} / ${n(c.guest_made.ios)} guests made, ` +
				`${n(c.session.site)} / ${n(c.session.ios)} sessions, ` +
				`${n(c.socket.site)} / ${n(c.socket.ios)} sockets, ` +
				`${n(c.signed_in.site)} / ${n(c.signed_in.ios)} sign-ins, ` +
				`${n(c.reloaded.site)} / ${n(c.reloaded.ios)} reloads, ` +
				`${n(c.guest_deleted.site)} / ${n(c.guest_deleted.ios)} deleted.`
		);
	}
	const v = counts.voice;
	if (v === null) lines.push('Voice: no voice service.');
	else if (v === 'unreachable') lines.push('Voice: the voice service did not answer.');
	else {
		const refused = Object.entries(v.refused)
			.sort(([a], [b]) => a.localeCompare(b))
			.map(([code, count]) => `${code} ${n(count)}`);
		lines.push(
			`Voice, up since ${when(v.since)}: ${n(v.rooms)} rooms open with ${n(v.people)} people; ` +
				`${n(v.rooms_opened)} rooms opened and ${n(v.joins)} joins since start.`,
			`Voice failures since start: ${refused.length ? `refused ${refused.join(', ')}` : 'none refused'}; ` +
				`${n(v.dropped)} sockets dropped, ${n(v.failed_requests)} requests failed, ` +
				`${n(v.paths_lost)} paths lost, ${n(v.ice_restarts)} ICE restarts, ` +
				`${n(v.dtls_failed)} DTLS failures, ${n(v.media_deaths)} media worker deaths.`
		);
	}
	return lines;
}

/** “3 h 05 min ago”, “12 min ago”, “just now”. */
export function ago(seconds: number): string {
	const minutes = Math.max(0, Math.floor(seconds / 60));
	if (minutes === 0) return 'just now';
	if (minutes < 60) return `${minutes} min ago`;
	return `${Math.floor(minutes / 60)} h ${String(minutes % 60).padStart(2, '0')} min ago`;
}

function detailOf(answer: AdminAnswer): string {
	const body = answer.body as { detail?: unknown } | null;
	return typeof body?.detail === 'string' ? body.detail : `The server answered ${answer.status}.`;
}

/**
 * Run `tables` or `close TABLE_ID` through `request`, which sends one request to the
 * server's admin socket, and return the lines to print (P6A.18).
 */
export async function tableCommand(
	args: readonly string[],
	request: (method: string, path: string) => Promise<AdminAnswer>,
	now: number = Date.now() / 1000
): Promise<string[]> {
	const [command, ...rest] = args;
	if (command === 'tables') {
		if (rest.length) throw new ModerationError(USAGE);
		const answer = await request('GET', '/tables');
		if (answer.status !== 200) throw new ModerationError(detailOf(answer));
		const tables = (answer.body as { tables: ListedTable[] }).tables;
		if (!tables.length) return ['No open tables.'];
		const lines: string[] = [];
		for (const t of tables) {
			const hand = t.hand === null ? 'between hands' : `hand ${t.hand}`;
			const voice = t.voice_at === null ? 'no voice' : `voice joined ${ago(now - t.voice_at)}`;
			lines.push(
				`${t.table_id}  ${t.kind}  ${t.name}  ${t.seats} seats, ${hand}  ` +
					`used ${ago(now - t.human_at)} (${when(t.human_at)})  ` +
					`${t.followers} following  ${voice}`
			);
			const seats = [
				...t.people.map((one) => ({
					seat: one.seat,
					text:
						`${one.name} (${one.player_id})  ${one.chips.toLocaleString('en-US')} chips  ` +
						`${one.connected ? 'connected' : 'away'}${one.sitting_out ? ', sitting out' : ''}`
				})),
				...t.bots.map((bot) => ({ seat: bot.seat, text: `${bot.name} (bot: ${bot.kind})` }))
			].sort((a, b) => a.seat - b.seat);
			for (const one of seats) lines.push(`    seat ${one.seat + 1}  ${one.text}`);
		}
		return lines;
	}
	if (command === 'counts') {
		if (rest.length) throw new ModerationError(USAGE);
		const answer = await request('GET', '/counts');
		if (answer.status !== 200) throw new ModerationError(detailOf(answer));
		return countLines(answer.body as SiteCounts);
	}
	if (command === 'close') {
		// A table's id is 12 base64url characters (runner.ts), so it may start with “-”:
		// such an id is taken as it is, or after `--`; anything else with a dash is a flag
		// this command does not have.
		const ids = rest[0] === '--' ? rest.slice(1) : rest;
		const [tableId] = ids;
		if (ids.length !== 1 || (ids === rest && tableId.startsWith('-') && !TABLE_ID.test(tableId))) {
			throw new ModerationError(USAGE);
		}
		const answer = await request('POST', `/tables/${encodeURIComponent(tableId)}/close`);
		if (answer.status !== 200) throw new ModerationError(detailOf(answer));
		return [`Closed table ${tableId}: its people got their chips back and went to the lobby.`];
	}
	if (command === 'kick') {
		const argsAfter = rest[0] === '--' ? rest.slice(1) : rest;
		const [tableId, rawSeat] = argsAfter;
		const seatNumber = Number(rawSeat);
		if (
			argsAfter.length !== 2 ||
			(argsAfter === rest && tableId.startsWith('-') && !TABLE_ID.test(tableId)) ||
			!/^[1-9]$/.test(rawSeat) ||
			!Number.isInteger(seatNumber)
		) {
			throw new ModerationError(USAGE);
		}
		const answer = await request(
			'POST',
			`/tables/${encodeURIComponent(tableId)}/kick/${seatNumber - 1}`
		);
		if (answer.status !== 200) throw new ModerationError(detailOf(answer));
		const kicked = answer.body as {
			player_id: string;
			name: string;
			deferred: boolean;
		};
		return [
			kicked.deferred
				? `Marked ${kicked.name} (${kicked.player_id}) in seat ${seatNumber} at table ${tableId} to leave at the end of the hand.`
				: `Kicked ${kicked.name} (${kicked.player_id}) from seat ${seatNumber} at table ${tableId}.`
		];
	}
	if (command === 'cancel-mtt') {
		const ids = rest[0] === '--' ? rest.slice(1) : rest;
		const [mttId] = ids;
		if (ids.length !== 1 || (ids === rest && mttId.startsWith('-'))) {
			throw new ModerationError(USAGE);
		}
		const answer = await request('POST', `/mtts/${encodeURIComponent(mttId)}/cancel`);
		if (answer.status !== 200) throw new ModerationError(detailOf(answer));
		const cancelled = answer.body as { refunded: number; tables_closed: number };
		return [
			`Cancelled tournament ${mttId}: closed ${cancelled.tables_closed} table(s) and refunded ${cancelled.refunded} entrant(s).`
		];
	}
	throw new ModerationError(USAGE);
}
