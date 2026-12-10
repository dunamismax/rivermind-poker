/**
 * The HTTP API of protocol v2, ported from `create_app` in
 * `rivermind/server/app.py` (P4B.5a): a fetch-style handler that takes a
 * `Request` and gives a `Response`, so Vitest drives it directly and
 * `src/routes/api/[...path]/+server.ts` serves it.
 *
 * Before any route, unsafe requests from pages on other origins are refused
 * and unsafe `/api/` requests are rate-limited, per player or, without a
 * session, per address. Errors are `{"detail": …}` with the Python server's
 * status codes and wording.
 *
 * Without `tables` it serves the routes that need no running table: the
 * config, the session, the wallet, the hand history and the mute and block
 * list. With them (P4B.5b) it also serves the lobby, seating, practice,
 * reports and new mutes or blocks, which name a seat at a running table.
 */
import type * as p from '../../protocol-v2.ts';
import {
	COOKIE_NAME,
	issueSession,
	isLoopback,
	originAllowed,
	publicRef,
	readSession,
	RENEW_AFTER_SECONDS,
	SESSION_SECONDS,
	verify
} from './auth.ts';
import { CLIENT_HEADER, clientKind } from './clients.ts';
import { HttpError, RequestError } from './errors.ts';
import { TableError } from '../table/table.ts';
import {
	HAND_FORMAT_KINDS,
	HAND_RESULT_FILTERS,
	seatOf,
	type HandFormatKind,
	type HandQuery,
	type HandResultFilter
} from './hands.ts';
import {
	EXPORT_FORMATS,
	exportBatchHands,
	exportSingleHand,
	type ExportFormat
} from './hand-export.ts';
import {
	POSITIONS,
	STATS_OPPONENTS,
	STATS_SIZES,
	STATS_WINDOW_SECONDS,
	STATS_WINDOWS,
	type Position,
	type StatsFilter,
	type StatsOpponents,
	type StatsSize,
	type StatsWindow
} from './stats.ts';
import {
	isPlayerNoteTag,
	isValidPublicRef,
	MAX_NOTE_IMPORT,
	MAX_NOTE_LENGTH,
	normalizePublicRef,
	PLAYER_NOTE_TAGS,
	type NoteImportInput,
	type PlayerNoteTag
} from './notes.ts';
import { analyzeHandRecordDeep, importExternalHand } from '../bots/coach.ts';
import type { NativeCoachSolver } from '../bots/native.ts';
import { usernameChangeAt } from './accounts.ts';
import {
	CLUB_LEADERBOARD_PERIODS,
	CLUB_ROLES,
	CLUB_UNABLE,
	clubNameProblem,
	clubTagProblem,
	normalizeClubName,
	normalizeClubTag,
	type ClubLeaderboardPeriod,
	type ClubWithMembers
} from './clubs.ts';
import { ALL_DRILL_IDS, buildDrillProgressResponse, type DrillAttemptRating } from './drills.ts';
import { findLeaks } from './leaks.ts';
import { SignInFailed } from './google.ts';
import {
	APP_CALLBACK,
	isChallenge,
	SIGN_IN_COOKIE,
	SIGN_IN_COOKIE_PATH,
	SignIn,
	type SignInOutcome
} from './signin.ts';
import {
	AppSignInRequest,
	AppleSignInRequest,
	DeleteGuestRequest,
	TournamentRegisterRequest,
	PROTOCOL_VERSION,
	QuickSeatRequest,
	RelationRequest,
	FriendInviteRequest,
	ListedRequest,
	ReloadRequest,
	ReportRequest,
	SeatRequest,
	SessionRequest,
	SignOutRequest,
	UsernameRequest,
	WaitlistRequest,
	PushSubscribeRequest,
	PushUnsubscribeRequest
} from './protocol.ts';
import { PERIODS, RANKS } from './leaderboard.ts';
import { MTT_FIELDS, MTT_PREFIX } from './mtt.ts';
import { endpointAllowed } from './push.ts';
import { buildScheduledRecord, RECURRENCES } from './scheduled.ts';
import {
	ANTE_MODES,
	BUY_INS as TOURNAMENT_BUY_INS,
	LEVEL_SECONDS as TOURNAMENT_LEVEL_SECONDS,
	TOURNAMENT_STRUCTURES,
	type AnteMode,
	type TournamentStructure
} from '../table/tournament.ts';
import { addressTag, clientAddress, REACTIONS, suspendIfDue } from './safety.ts';
import { networkOf } from '../network.ts';
import { OLDEST_APP_BUILD, STAKES, type Site } from './site.ts';
import { parseCookies } from './socket.ts';
import { ACCOUNT_SUSPENDED, type Tables } from './tables.ts';
import { VOICE_PATH, type VoiceOffer, type VoiceTokenResponse } from '../../voice/signalling.ts';
import {
	array,
	bool,
	int,
	Invalid,
	nullable,
	object,
	oneOf,
	optional,
	parseJson,
	str,
	type Schema
} from './validate.ts';
import { handDetail, tableSummary } from './views.ts';
import {
	netOf,
	PLAY_MONEY_NOTICE,
	ReloadRefused,
	reloadAmount,
	STARTING_GRANT,
	type ReloadKind
} from './wallet.ts';
import type { PlayerRecord } from './players.ts';

export const NO_SESSION_MESSAGE = 'Your session has ended. Reload the page to start a new one.';
const OTHER_SITE = 'Requests from other sites are not allowed.';
const TOO_MANY = 'Too many requests: wait a moment and try again.';
const SAFE_METHODS = new Set(['GET', 'HEAD', 'OPTIONS']);
/** Why a player cannot have friends (P11.4). */
export const FRIENDLESS = {
	guest: 'Sign in to add friends: guests have none.',
	username: 'Choose a username on your profile to add friends.'
};
const HAND_PAGE = { default: 20, min: 1, max: 50 };
const EXPORT_PAGE = { default: 50, min: 1, max: 200 };
const BOOKMARK_MAX_TAGS = 10;
const BOOKMARK_MAX_TAG_LENGTH = 32;
const BOOKMARK_MAX_NOTE_LENGTH = 500;
const OPPONENT_MAX_LENGTH = 64;
const IMPORT_HAND_MAX_LENGTH = 65_536;

// Additive request schemas extending `protocol.ts` without modifying `protocol-v2.ts` (P14.3, P15.3).
const NewTableWithClubRequest = object({
	seats: optional(int({ ge: 2, le: 9 }), 6),
	bots: optional(nullable(str()), 'heuristic' as string | null),
	big_blind: optional(int(), 100),
	buy_in: optional(nullable(int()), null),
	private: optional(bool(), false),
	name: optional(nullable(str({ maxLength: 64 })), null),
	small_blind: optional(nullable(int({ ge: 1 })), null),
	ante: optional(nullable(int({ ge: 0 })), null),
	max_buy_in_bb: optional(nullable(int({ ge: 40, le: 200 })), null),
	action_seconds: optional(nullable(int({ ge: 1 })), null),
	time_bank_seconds: optional(nullable(int({ ge: 0 })), null),
	seat_bots: optional(nullable(array(nullable(str({ maxLength: 40 })), { maxLength: 9 })), null),
	allow_run_it_twice: optional(nullable(bool()), null),
	allow_rabbit_hunt: optional(nullable(bool()), null),
	club_id: optional(nullable(str({ maxLength: 64 })), null)
});

const HostPauseHttpRequest = object({ paused: bool() });
const HostBotHttpRequest = object({
	seat: int({ ge: 0, le: 8 }),
	bot: nullable(str({ maxLength: 40 }))
});
const HostKickHttpRequest = object({ seat: int({ ge: 0, le: 8 }) });

const NewTournamentWithClubRequest = object({
	seats: optional(int({ ge: 2, le: 9 }), 6),
	buy_in: optional(int({ ge: 0 }), 0),
	level_seconds: optional(int({ ge: 1 }), 180),
	bots: optional(nullable(str({ maxLength: 40 })), 'heuristic' as string | null),
	private: optional(bool(), false),
	kind: optional(oneOf(['sng', 'mtt'] as const), 'sng' as 'sng' | 'mtt'),
	field: optional(nullable(int({ ge: 2, le: 100 })), null),
	club_id: optional(nullable(str({ maxLength: 64 })), null),
	structure: optional(nullable(oneOf(TOURNAMENT_STRUCTURES)), null),
	ante_mode: optional(nullable(oneOf(ANTE_MODES)), null),
	break_every_levels: optional(nullable(int({ ge: 0, le: 20 })), null),
	break_seconds: optional(nullable(int({ ge: 10, le: 1800 })), null),
	late_reg_levels: optional(nullable(int({ ge: 0, le: 20 })), null),
	reentry_allowed: optional(nullable(bool()), null),
	max_reentries: optional(nullable(int({ ge: 1, le: 5 })), null),
	addon_allowed: optional(nullable(bool()), null),
	addon_chips: optional(nullable(int({ ge: 100, le: 100_000 })), null),
	addon_cost: optional(nullable(int({ ge: 0, le: 100_000 })), null),
	pko: optional(nullable(bool()), null)
});

const CreateScheduledTournamentRequest = object({
	name: str({ maxLength: 64 }),
	recurrence: oneOf(RECURRENCES),
	next_start_at: int({ ge: 1 }),
	seats: optional(int({ ge: 2, le: 9 }), 6),
	field: optional(int({ ge: 2, le: 100 }), 12),
	buy_in: optional(int({ ge: 0 }), 0),
	level_seconds: optional(int({ ge: 30 }), 180),
	structure: optional(oneOf(TOURNAMENT_STRUCTURES), 'standard' as TournamentStructure),
	ante_mode: optional(oneOf(ANTE_MODES), 'classic' as AnteMode),
	bots: optional(nullable(str({ maxLength: 40 })), 'heuristic' as string | null),
	late_reg_levels: optional(int({ ge: 0, le: 10 }), 0),
	reentry_allowed: optional(bool(), false),
	addon_allowed: optional(bool(), false),
	pko: optional(bool(), false),
	break_every_levels: optional(int({ ge: 0, le: 10 }), 0),
	club_id: optional(nullable(str({ maxLength: 64 })), null)
});

const PushPreferencesWithClubRequest = object({
	turn: bool(),
	friends: bool(),
	invites: bool(),
	club: optional(nullable(bool()), null),
	tournament: optional(nullable(bool()), null),
	waitlist: optional(nullable(bool()), null)
});

const PracticeExtendedRequest = object({
	bot: optional(nullable(str({ maxLength: 40 })), null),
	seats: optional(nullable(int({ ge: 2, le: 9 })), null),
	stack_bb: optional(nullable(int({ ge: 10, le: 200 })), null)
});

const PracticeCoachExtendedRequest = object({
	table_id: str({ maxLength: 64 }),
	action_index: optional(nullable(int({ ge: 0, le: 500 })), null),
	solve: optional(nullable(bool()), null)
});

const PracticeSetupExtendedRequest = object({
	kind: oneOf(['replay', 'drill'] as const),
	bot: optional(nullable(str({ maxLength: 40 })), null),
	hand_id: optional(nullable(str({ maxLength: 40 })), null),
	action_index: optional(nullable(int({ ge: 0, le: 500 })), null),
	drill: optional(nullable(oneOf(ALL_DRILL_IDS)), null),
	seats: optional(nullable(int({ ge: 2, le: 9 })), null),
	stack_bb: optional(nullable(int({ ge: 10, le: 200 })), null)
});

const HandCoachPostRequest = object({
	action_index: optional(nullable(int({ ge: 0, le: 500 })), null),
	solve: optional(bool(), true)
});

const ImportHandRequest = object({
	text: str({ maxLength: IMPORT_HAND_MAX_LENGTH }),
	solve_spot: optional(nullable(int({ ge: 0, le: 20 })), null)
});

const CreateClubRequest = object({
	name: str({ maxLength: 64 }),
	tag: str({ maxLength: 16 })
});

const JoinClubRequest = object({
	invite_code: str({ maxLength: 32 })
});

const ClubRoleRequest = object({
	role: oneOf(CLUB_ROLES)
});

/** Parse `POST /api/drills/progress` body (P15.3). */
async function parseDrillAttemptBody(request: Request): Promise<{
	drill_id: (typeof ALL_DRILL_IDS)[number];
	rating: DrillAttemptRating;
	ev_loss_bb: number | null;
}> {
	const text = await request.text();
	if (!text.trim()) throw new HttpError(400, 'Invalid request body: body: Field required');
	let parsed: unknown;
	try {
		parsed = JSON.parse(text);
	} catch {
		throw new HttpError(400, 'Invalid JSON body.');
	}
	if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) {
		throw new HttpError(400, 'Drill progress body must be a JSON object.');
	}
	const obj = parsed as Record<string, unknown>;
	if (
		typeof obj.drill_id !== 'string' ||
		!(ALL_DRILL_IDS as readonly string[]).includes(obj.drill_id)
	) {
		throw new HttpError(400, `drill_id must be one of ${ALL_DRILL_IDS.join(', ')}.`);
	}
	if (obj.rating !== 'solid' && obj.rating !== 'mixed' && obj.rating !== 'unusual') {
		throw new HttpError(400, 'rating must be solid, mixed or unusual.');
	}
	let evLossBb: number | null = null;
	if (obj.ev_loss_bb !== undefined && obj.ev_loss_bb !== null) {
		if (
			typeof obj.ev_loss_bb !== 'number' ||
			!Number.isFinite(obj.ev_loss_bb) ||
			obj.ev_loss_bb < 0
		) {
			throw new HttpError(400, 'ev_loss_bb must be a non-negative number or null.');
		}
		evLossBb = obj.ev_loss_bb;
	}
	return {
		drill_id: obj.drill_id as (typeof ALL_DRILL_IDS)[number],
		rating: obj.rating,
		ev_loss_bb: evLossBb
	};
}

/** Parse an epoch-seconds timestamp or ISO-8601 date string for `from`/`to` hand filters. */
function queryTime(params: URLSearchParams, name: string): number | null {
	const raw = params.get(name);
	if (raw === null || raw.trim() === '') return null;
	const trimmed = raw.trim();
	if (/^[+-]?[0-9]+(?:\.[0-9]+)?$/.test(trimmed)) {
		const n = Number(trimmed);
		if (Number.isFinite(n) && n >= 0) return n;
	}
	const parsed = Date.parse(trimmed);
	if (!Number.isNaN(parsed)) return parsed / 1000;
	throw new HttpError(400, `Invalid query.${name}: expected epoch seconds or an ISO-8601 date.`);
}

/** Parse and validate `GET /api/hands` and `GET /api/hands/export` filter parameters (P15.1). */
function parseHandQuery(
	params: URLSearchParams,
	page: { default: number; min: number; max: number }
): HandQuery {
	const asked = queryInt(params, 'limit', page.default);
	const limit = Math.max(page.min, Math.min(asked, page.max));
	const before = params.get('before');

	let kind: HandFormatKind | null = null;
	const rawKind = params.get('kind');
	if (rawKind !== null && rawKind !== '') {
		if (!(HAND_FORMAT_KINDS as readonly string[]).includes(rawKind)) {
			throw new HttpError(400, `kind must be one of ${HAND_FORMAT_KINDS.join(', ')}.`);
		}
		kind = rawKind as HandFormatKind;
	}

	let stakesSmall: number | null = null;
	let stakesBig: number | null = null;
	const rawStakes = params.get('stakes');
	if (rawStakes !== null && rawStakes.trim() !== '') {
		const parts = rawStakes.trim().split('/');
		const parsePositive = (s: string) => {
			if (!/^[0-9]+$/.test(s)) return null;
			const n = Number(s);
			return Number.isSafeInteger(n) && n > 0 ? n : null;
		};
		if (parts.length === 1) {
			stakesBig = parsePositive(parts[0]);
			if (stakesBig === null) {
				throw new HttpError(400, 'stakes must be a positive big blind or small/big pair.');
			}
		} else if (parts.length === 2) {
			stakesSmall = parsePositive(parts[0]);
			stakesBig = parsePositive(parts[1]);
			if (stakesSmall === null || stakesBig === null) {
				throw new HttpError(400, 'stakes must be a positive big blind or small/big pair.');
			}
		} else {
			throw new HttpError(400, 'stakes must be a positive big blind or small/big pair.');
		}
	}

	let seats: number | null = null;
	if (params.has('seats') && params.get('seats') !== '') {
		const n = queryInt(params, 'seats', 0);
		if (n < 2 || n > 9) throw new HttpError(400, 'seats must be between 2 and 9.');
		seats = n;
	}

	let result: HandResultFilter | null = null;
	const rawResult = params.get('result');
	if (rawResult !== null && rawResult !== '') {
		if (!(HAND_RESULT_FILTERS as readonly string[]).includes(rawResult)) {
			throw new HttpError(400, `result must be one of ${HAND_RESULT_FILTERS.join(', ')}.`);
		}
		result = rawResult as HandResultFilter;
	}

	const showdown =
		params.has('showdown') && params.get('showdown') !== ''
			? queryBool(params, 'showdown', false)
			: null;

	let position: Position | null = null;
	const rawPosition = params.get('position');
	if (rawPosition !== null && rawPosition.trim() !== '') {
		const upper = rawPosition.trim().toUpperCase();
		if (!(POSITIONS as readonly string[]).includes(upper)) {
			throw new HttpError(400, `position must be one of ${POSITIONS.join(', ')}.`);
		}
		position = upper as Position;
	}

	let opponent: string | null = null;
	const rawOpponent = params.get('opponent');
	if (rawOpponent !== null && rawOpponent.trim() !== '') {
		const trimmed = rawOpponent.trim();
		if ([...trimmed].length > OPPONENT_MAX_LENGTH) {
			throw new HttpError(400, `opponent must be at most ${OPPONENT_MAX_LENGTH} characters.`);
		}
		opponent = trimmed;
	}

	const from = queryTime(params, 'from');
	const to = queryTime(params, 'to');
	if (from !== null && to !== null && from > to) {
		throw new HttpError(400, 'from must not be after to.');
	}

	const bookmarked =
		params.has('bookmarked') && params.get('bookmarked') !== ''
			? queryBool(params, 'bookmarked', false)
			: null;

	let tag: string | null = null;
	const rawTag = params.get('tag');
	if (rawTag !== null && rawTag.trim() !== '') {
		const trimmed = rawTag.trim();
		if ([...trimmed].length > BOOKMARK_MAX_TAG_LENGTH) {
			throw new HttpError(400, `tag must be at most ${BOOKMARK_MAX_TAG_LENGTH} characters.`);
		}
		tag = trimmed;
	}

	return {
		limit,
		before,
		kind,
		stakesSmall,
		stakesBig,
		seats,
		result,
		showdown,
		position,
		opponent,
		from,
		to,
		bookmarked,
		tag
	};
}

function parseExportFormat(params: URLSearchParams): ExportFormat {
	const raw = (params.get('format') ?? '').trim().toLowerCase();
	if (!(EXPORT_FORMATS as readonly string[]).includes(raw)) {
		throw new HttpError(400, `format must be one of ${EXPORT_FORMATS.join(', ')}.`);
	}
	return raw as ExportFormat;
}

async function parseBookmarkBody(request: Request): Promise<{ tags: string[]; note: string }> {
	const text = await request.text();
	if (!text.trim()) return { tags: [], note: '' };
	let parsed: unknown;
	try {
		parsed = JSON.parse(text);
	} catch {
		throw new HttpError(400, 'Invalid JSON body.');
	}
	if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) {
		throw new HttpError(400, 'Bookmark body must be a JSON object.');
	}
	const obj = parsed as Record<string, unknown>;
	const tags: string[] = [];
	const seen = new Set<string>();
	if (obj.tags !== undefined) {
		if (!Array.isArray(obj.tags)) throw new HttpError(400, 'tags must be an array of strings.');
		for (const item of obj.tags) {
			if (typeof item !== 'string') throw new HttpError(400, 'Each tag must be a string.');
			const trimmed = item.trim();
			const len = [...trimmed].length;
			if (len < 1 || len > BOOKMARK_MAX_TAG_LENGTH) {
				throw new HttpError(400, `Each tag must be 1 to ${BOOKMARK_MAX_TAG_LENGTH} characters.`);
			}
			const key = trimmed.toLowerCase();
			if (seen.has(key)) continue;
			seen.add(key);
			tags.push(trimmed);
		}
		if (tags.length > BOOKMARK_MAX_TAGS) {
			throw new HttpError(400, `At most ${BOOKMARK_MAX_TAGS} tags are allowed.`);
		}
	}
	let note = '';
	if (obj.note !== undefined) {
		if (typeof obj.note !== 'string') throw new HttpError(400, 'note must be a string.');
		if ([...obj.note].length > BOOKMARK_MAX_NOTE_LENGTH) {
			throw new HttpError(400, `note must be at most ${BOOKMARK_MAX_NOTE_LENGTH} characters.`);
		}
		note = obj.note;
	}
	return { tags, note };
}

/** Parse and validate `GET /api/stats` and `GET /api/analytics` query filters (P15.2). */
function parseStatsFilter(params: URLSearchParams, now: number): StatsFilter | undefined {
	let window: StatsWindow | undefined;
	let since: number | null | undefined;
	const rawWindow = params.get('window');
	if (rawWindow !== null && rawWindow.trim() !== '') {
		const normalized = rawWindow.trim().toLowerCase();
		if (!(STATS_WINDOWS as readonly string[]).includes(normalized)) {
			throw new HttpError(400, `window must be one of ${STATS_WINDOWS.join(', ')}.`);
		}
		window = normalized as StatsWindow;
		const seconds = STATS_WINDOW_SECONDS[window];
		since = seconds === null ? null : now - seconds;
	}

	let stakesSmall: number | null | undefined;
	let stakesBig: number | null | undefined;
	const rawStakes = params.get('stakes');
	if (rawStakes !== null && rawStakes.trim() !== '') {
		const parts = rawStakes.trim().split('/');
		const parsePositive = (s: string) => {
			if (!/^[0-9]+$/.test(s)) return null;
			const n = Number(s);
			return Number.isSafeInteger(n) && n > 0 ? n : null;
		};
		if (parts.length === 1) {
			const big = parsePositive(parts[0]);
			if (big === null) {
				throw new HttpError(400, 'stakes must be a positive big blind or small/big pair.');
			}
			stakesBig = big;
		} else if (parts.length === 2) {
			const small = parsePositive(parts[0]);
			const big = parsePositive(parts[1]);
			if (small === null || big === null) {
				throw new HttpError(400, 'stakes must be a positive big blind or small/big pair.');
			}
			stakesSmall = small;
			stakesBig = big;
		} else {
			throw new HttpError(400, 'stakes must be a positive big blind or small/big pair.');
		}
	}

	let size: StatsSize | undefined;
	const rawSize = params.get('size');
	if (rawSize !== null && rawSize.trim() !== '') {
		const normalized = rawSize.trim().toLowerCase().replace('-', '');
		if (!(STATS_SIZES as readonly string[]).includes(normalized)) {
			throw new HttpError(400, `size must be one of ${STATS_SIZES.join(', ')}.`);
		}
		size = normalized as StatsSize;
	}

	let opponents: StatsOpponents | undefined;
	const rawOpponents = params.get('opponents');
	if (rawOpponents !== null && rawOpponents.trim() !== '') {
		const normalized = rawOpponents.trim().toLowerCase();
		if (!(STATS_OPPONENTS as readonly string[]).includes(normalized)) {
			throw new HttpError(400, `opponents must be one of ${STATS_OPPONENTS.join(', ')}.`);
		}
		opponents = normalized as StatsOpponents;
	}

	if (
		window === undefined &&
		stakesSmall === undefined &&
		stakesBig === undefined &&
		size === undefined &&
		opponents === undefined
	) {
		return undefined;
	}
	return { window, since, stakesSmall, stakesBig, size, opponents };
}

/** Parse and validate `PUT /api/notes/:ref` body (P14.2). */
async function parseNoteBody(
	request: Request
): Promise<{ tag: PlayerNoteTag | null; note: string }> {
	const text = await request.text();
	if (!text.trim()) return { tag: null, note: '' };
	let parsed: unknown;
	try {
		parsed = JSON.parse(text);
	} catch {
		throw new HttpError(400, 'Invalid JSON body.');
	}
	if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) {
		throw new HttpError(400, 'Note body must be a JSON object.');
	}
	const obj = parsed as Record<string, unknown>;
	let tag: PlayerNoteTag | null = null;
	if (obj.tag !== undefined && obj.tag !== null && obj.tag !== '') {
		if (!isPlayerNoteTag(obj.tag)) {
			throw new HttpError(400, `tag must be one of ${PLAYER_NOTE_TAGS.join(', ')} or null.`);
		}
		tag = obj.tag;
	}
	let note = '';
	if (obj.note !== undefined && obj.note !== null) {
		if (typeof obj.note !== 'string') throw new HttpError(400, 'note must be a string.');
		if ([...obj.note].length > MAX_NOTE_LENGTH) {
			throw new HttpError(400, `note must be at most ${MAX_NOTE_LENGTH} characters.`);
		}
		note = obj.note;
	}
	return { tag, note };
}

/** Parse and validate `POST /api/notes/import` body for guest-to-account bulk claim (P14.2). */
async function parseNoteImportBody(
	request: Request
): Promise<{ notes: NoteImportInput[]; overwrite: boolean }> {
	const text = await request.text();
	if (!text.trim()) throw new HttpError(400, 'Invalid request body: body: Field required');
	let parsed: unknown;
	try {
		parsed = JSON.parse(text);
	} catch {
		throw new HttpError(400, 'Invalid JSON body.');
	}
	if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) {
		throw new HttpError(400, 'Import body must be a JSON object.');
	}
	const obj = parsed as Record<string, unknown>;
	if (!Array.isArray(obj.notes)) throw new HttpError(400, 'notes must be an array.');
	if (obj.notes.length > MAX_NOTE_IMPORT) {
		throw new HttpError(400, `At most ${MAX_NOTE_IMPORT} notes may be imported at once.`);
	}
	const overwrite = obj.overwrite === true;
	const notes: NoteImportInput[] = [];
	for (const entry of obj.notes) {
		if (typeof entry !== 'object' || entry === null || Array.isArray(entry)) {
			throw new HttpError(400, 'Each note entry must be an object.');
		}
		const item = entry as Record<string, unknown>;
		if (typeof item.ref !== 'string' || !isValidPublicRef(item.ref.trim())) {
			throw new HttpError(400, 'Each note entry must have a valid 16-character hex ref.');
		}
		let tag: PlayerNoteTag | null = null;
		if (item.tag !== undefined && item.tag !== null && item.tag !== '') {
			if (!isPlayerNoteTag(item.tag)) {
				throw new HttpError(400, `tag must be one of ${PLAYER_NOTE_TAGS.join(', ')} or null.`);
			}
			tag = item.tag;
		}
		let note = '';
		if (item.note !== undefined && item.note !== null) {
			if (typeof item.note !== 'string') throw new HttpError(400, 'note must be a string.');
			if ([...item.note].length > MAX_NOTE_LENGTH) {
				throw new HttpError(400, `note must be at most ${MAX_NOTE_LENGTH} characters.`);
			}
			note = item.note;
		}
		notes.push({ ref: normalizePublicRef(item.ref.trim()), tag, note });
	}
	return { notes, overwrite };
}

/** Parse `POST /api/friends` body supporting `{ username }` or `{ ref }` (P11.4, P14.2). */
async function parseFriendTarget(
	request: Request
): Promise<{ username: string | null; ref: string | null }> {
	const text = await request.text();
	if (!text.trim()) throw new HttpError(400, 'Invalid request body: body: Field required');
	let parsed: unknown;
	try {
		parsed = JSON.parse(text);
	} catch {
		throw new HttpError(400, 'Invalid request body: body: Invalid JSON');
	}
	if (typeof parsed !== 'object' || parsed === null || Array.isArray(parsed)) {
		throw new HttpError(400, 'Invalid request body: body: Input should be a valid dictionary');
	}
	const obj = parsed as Record<string, unknown>;
	const rawUser = obj.username;
	const rawRef = obj.ref;
	if (rawRef !== undefined && rawRef !== null && rawRef !== '') {
		if (typeof rawRef !== 'string' || !isValidPublicRef(rawRef.trim())) {
			throw new HttpError(400, 'Invalid request body: ref: expected a 16-character hex reference');
		}
		return { username: null, ref: normalizePublicRef(rawRef.trim()) };
	}
	if (typeof rawUser !== 'string' || rawUser.length > 64) {
		throw new HttpError(400, 'Invalid request body: username: Field required');
	}
	return { username: rawUser, ref: null };
}

/** What the server knows about a request besides the request itself. */
export interface RequestInfo {
	/** The socket's remote address, before any `X-Forwarded-For`. */
	peer: string | null;
}

export type ApiHandler = (request: Request, info: RequestInfo) => Promise<Response>;

export interface ApiOptions {
	/** Origins besides the server's own whose pages may use the API, such as `https://example.com`. */
	allowedOrigins?: Iterable<string>;
	/** The running tables, for the lobby, seating, practice and safety routes (P4B.5b). */
	tables?: Tables | null;
	/**
	 * Whether pages offer table voice (`GET /api/voice`, P4C.6): only where a page can
	 * reach the voice service, and only with one configured (`tables.voice`).
	 */
	voiceOffered?: boolean;
	/** How sign-in reaches Google (P11.1): the global `fetch` unless a test gives its own provider. */
	fetch?: (input: string, init?: RequestInit) => Promise<Response>;
	/** Optional override for the native `rivermind-solver` coach solver & parser (for tests, P15.3). */
	coachSolver?: NativeCoachSolver | null;
}

export { HttpError };

export function json(body: unknown, status = 200, headers: Record<string, string> = {}): Response {
	return new Response(JSON.stringify(body), {
		status,
		headers: { 'content-type': 'application/json', ...headers }
	});
}

function errorResponse(error: HttpError): Response {
	const body: p.HttpError = { detail: error.message };
	return json(body, error.status, error.headers);
}

/** The cookies of a request, as Starlette reads them. */
export function cookies(request: Request): Map<string, string> {
	return parseCookies(request.headers.get('cookie'));
}

/** The `Set-Cookie` that clears the session cookie, as a deleted guest's answer carries (P5D.11). */
export function clearedSessionCookie(secure: boolean): string {
	return `${COOKIE_NAME}=; Max-Age=0; Path=/; SameSite=lax; HttpOnly${secure ? '; Secure' : ''}`;
}

/** Secure everywhere except plain HTTP on this machine, where browsers would drop it. */
export function cookieIsSecure(url: URL, host: string | null): boolean {
	return !(['http:', 'ws:'].includes(url.protocol) && isLoopback(host ?? ''));
}

/** The `Set-Cookie` value Starlette writes for a session. */
export function sessionCookie(value: string, secure: boolean): string {
	return `${COOKIE_NAME}=${value}; HttpOnly; Max-Age=${SESSION_SECONDS}; Path=/; SameSite=lax${secure ? '; Secure' : ''}`;
}

/** Pydantic's lax integer from a query string: optional whitespace and sign, then digits. */
function queryInt(params: URLSearchParams, name: string, fallback: number): number {
	const text = params.get(name);
	if (text === null) return fallback;
	const trimmed = text.trim().replaceAll('_', '');
	if (!/^[+-]?[0-9]+$/.test(trimmed) || !Number.isSafeInteger(Number(trimmed))) {
		throw new HttpError(
			400,
			`Invalid request body: query.${name}: Input should be a valid integer, unable to parse string as an integer`
		);
	}
	return Number(trimmed);
}

/** An optional whole number from a query string. */
function queryIntOrNull(params: URLSearchParams, name: string): number | null {
	return params.has(name) ? queryInt(params, name, 0) : null;
}

const QUERY_TRUE = new Set(['1', 'on', 't', 'true', 'y', 'yes']);
const QUERY_FALSE = new Set(['0', 'off', 'f', 'false', 'n', 'no']);

/** Pydantic's lax boolean from a query string. */
function queryBool(params: URLSearchParams, name: string, fallback: boolean): boolean {
	const text = params.get(name);
	if (text === null) return fallback;
	const word = text.toLowerCase();
	if (QUERY_TRUE.has(word)) return true;
	if (QUERY_FALSE.has(word)) return false;
	throw new HttpError(
		400,
		`Invalid request body: query.${name}: Input should be a valid boolean, unable to interpret input`
	);
}

async function body<T>(request: Request, schema: Schema<T>, optional: true): Promise<T | null>;
async function body<T>(request: Request, schema: Schema<T>, optional?: false): Promise<T>;
async function body<T>(request: Request, schema: Schema<T>, optional = false): Promise<T | null> {
	const text = await request.text();
	if (!text) {
		if (optional) return null;
		throw new HttpError(400, 'Invalid request body: body: Field required');
	}
	try {
		if (optional && text.trim() === 'null') return null;
		return parseJson(schema, text);
	} catch (error) {
		if (!(error instanceof Invalid)) throw error;
		const first = error.issues[0];
		throw new HttpError(
			400,
			`Invalid request body: ${first.loc.join('.') || 'body'}: ${first.msg}`
		);
	}
}

type Route = (request: Request, params: string[], info: RequestInfo) => Promise<Response>;

/** A path and its routes by method, in the order `serve-nl` registers them. */
interface Entry {
	pattern: RegExp;
	methods: Partial<Record<string, Route>>;
}

export function createApi(site: Site, options: ApiOptions = {}): ApiHandler {
	const origins = new Set([...(options.allowedOrigins ?? [])].map((o) => o.replace(/\/+$/, '')));
	const limiters = site.limiters;
	const tables = options.tables ?? null;
	const voiceOffered = options.voiceOffered ?? false;
	const signIn = new SignIn(site, options.fetch);

	function address(request: Request, info: RequestInfo): string {
		return clientAddress(info.peer, request.headers.get('x-forwarded-for'));
	}

	/**
	 * A 429 when the player (or, without a session, the address's network: an
	 * IPv4 address or an IPv6 /64, P6A.7) sends too many requests.
	 */
	function overLimit(request: Request, path: string, info: RequestInfo): HttpError | null {
		const from = networkOf(address(request, info));
		const session = readSession(site.secret, cookies(request).get(COOKIE_NAME), site.clock());
		const key = session ? `player:${session.playerId}` : `address:${from}`;
		let wait: number;
		if (!limiters.http.allow(key)) {
			wait = limiters.http.retryAfter(key);
		} else if (!session && path === '/api/session' && !limiters.newPlayer.allow(from)) {
			wait = limiters.newPlayer.retryAfter(from);
		} else {
			return null;
		}
		return new HttpError(429, TOO_MANY, { 'retry-after': String(Math.max(1, Math.round(wait))) });
	}

	async function playerOf(
		request: Request,
		options: { allowSuspended?: boolean } = {}
	): Promise<PlayerRecord> {
		const session = await site.sessionPlayer(cookies(request).get(COOKIE_NAME));
		if (!session) throw new HttpError(401, NO_SESSION_MESSAGE);
		if (
			!options.allowSuspended &&
			!SAFE_METHODS.has(request.method) &&
			session.player.suspendedAt
		) {
			throw new HttpError(403, ACCOUNT_SUSPENDED);
		}
		return session.player;
	}

	/** The player, for a read of their hands or stats, or a 429 when they read too often (P6A.4). */
	async function readerOf(request: Request): Promise<PlayerRecord> {
		const player = await playerOf(request);
		if (!limiters.read.allow(player.playerId)) {
			const wait = limiters.read.retryAfter(player.playerId);
			throw new HttpError(429, TOO_MANY, {
				'retry-after': String(Math.max(1, Math.round(wait)))
			});
		}
		return player;
	}

	/** The player, for a strategy coach lookup, with its own rate limit (P8.6, P10.6). */
	async function coachReaderOf(request: Request): Promise<PlayerRecord> {
		const player = await playerOf(request);
		if (!limiters.coach.allow(player.playerId)) {
			const wait = limiters.coach.retryAfter(player.playerId);
			throw new HttpError(429, TOO_MANY, {
				'retry-after': String(Math.max(1, Math.round(wait)))
			});
		}
		return player;
	}

	async function relationsResponse(playerId: string): Promise<Response> {
		const mine = await site.relationsOf(playerId);
		const response: p.RelationsResponse = {
			players: [...mine.values()].map((r) => ({
				ref: publicRef(r.targetId),
				name: r.handle,
				kind: r.kind
			}))
		};
		return json(response);
	}

	const config: Route = async () => {
		const response: p.ConfigResponse = {
			protocol: PROTOCOL_VERSION,
			bots: site.botOptions(),
			seat_counts: [2, 3, 4, 5, 6, 7, 8, 9],
			stakes: STAKES.map(([small, big]) => ({ small_blind: small, big_blind: big })),
			reactions: Object.entries(REACTIONS).map(([kind, text]) => ({
				kind: kind as p.Reaction,
				text
			})),
			practice_stack: site.practiceStack,
			oldest_app_build: site.oldestAppBuild ?? OLDEST_APP_BUILD,
			sign_in: site.signInProviders(),
			tournament_buy_ins: [...TOURNAMENT_BUY_INS],
			tournament_level_seconds: [...TOURNAMENT_LEVEL_SECONDS],
			tournament_fields: [...MTT_FIELDS]
		};
		return json(response);
	};

	/** The player this browser is, made on the first visit, with a fresh session cookie. */
	const session: Route = async (request, _params, info) => {
		const request_ = await body(request, SessionRequest, true);
		const now = site.clock();
		const current = await site.sessionPlayer(cookies(request).get(COOKIE_NAME));
		let record = current?.player ?? null;
		let created = false;
		if (!record && request_?.legacy_token) {
			const legacyId = verify(site.secret, request_.legacy_token);
			if (legacyId) record = await site.players.claim(legacyId);
		}
		if (!record) {
			record = await site.players.create();
			created = true;
		}
		site.remember(record);
		const headers: Record<string, string> = {};
		if (!current || now - current.issued > RENEW_AFTER_SECONDS) {
			const secure = cookieIsSecure(new URL(request.url), request.headers.get('host'));
			headers['set-cookie'] = sessionCookie(
				issueSession(site.secret, record.playerId, now),
				secure
			);
		}
		site.noteAddress(record.playerId, address(request, info));
		const client = clientKind(request.headers.get(CLIENT_HEADER));
		site.counts.add('session', client);
		if (created) site.counts.add('guest_made', client);
		await site.players.seen(record.playerId);
		const balance = await site.wallet.visit(record.playerId, now);
		const account = created ? null : await site.accounts.of(record.playerId);
		const response: p.SessionResponse = {
			player_id: record.playerId,
			name: record.handle,
			created,
			balance,
			signed_in: account !== null,
			username: record.username ?? null
		};
		return json(response, 200, headers);
	};

	// Accounts (P11.1)

	async function accountResponse(player: PlayerRecord): Promise<p.AccountResponse> {
		const account = await site.accounts.of(player.playerId);
		return {
			name: player.handle,
			signed_in: account !== null,
			provider: account?.provider ?? null,
			since: account?.since ?? null,
			username: player.username ?? null,
			username_change_at: usernameChangeAt(player.usernameChangedAt, site.clock()),
			sign_in: site.signInProviders(),
			listed: account !== null && player.listed !== false
		};
	}

	const account: Route = async (request) => {
		const player = await playerOf(request);
		return json(await accountResponse(player), 200, { 'cache-control': 'no-store' });
	};

	const setUsername: Route = async (request) => {
		const asked = await body(request, UsernameRequest);
		const player = await playerOf(request);
		if (!(await site.accounts.of(player.playerId))) {
			throw new HttpError(403, 'Sign in to choose a username.');
		}
		const result = await site.setUsername(player, asked.username.trim());
		if (!result.ok) {
			if (result.reason === 'taken')
				throw new HttpError(409, 'That username is taken. Try another.');
			throw new HttpError(result.reason === 'cooldown' ? 429 : 400, result.message);
		}
		return json(await accountResponse(result.record), 200, { 'cache-control': 'no-store' });
	};

	/** Show or hide the account on the leaderboards and its profile to others (P11.3). */
	const setListed: Route = async (request) => {
		const asked = await body(request, ListedRequest);
		const player = await playerOf(request);
		if (!(await site.accounts.of(player.playerId))) {
			throw new HttpError(403, 'Sign in to be listed: guests never are.');
		}
		const record = await site.setListed(player, asked.listed);
		return json(await accountResponse(record), 200, { 'cache-control': 'no-store' });
	};

	/** Sign this device out, and with `everywhere` every other device too; the account keeps everything. */
	const signOut: Route = async (request) => {
		const asked = await body(request, SignOutRequest, true);
		const player = await playerOf(request, { allowSuspended: true });
		if (!(await site.accounts.of(player.playerId))) {
			throw new HttpError(400, 'A guest has no account to sign out of.');
		}
		if (asked?.everywhere) {
			await site.endSessions(player.playerId);
			// Signed out everywhere, no device of theirs is told anything more (P11.5).
			await site.push.store.removeAll(player.playerId);
		}
		const secure = cookieIsSecure(new URL(request.url), request.headers.get('host'));
		return new Response(null, {
			status: 204,
			headers: { 'set-cookie': clearedSessionCookie(secure), 'cache-control': 'no-store' }
		});
	};

	function signInCookie(value: string, secure: boolean, maxAge: number): string {
		return `${SIGN_IN_COOKIE}=${value}; HttpOnly; Max-Age=${maxAge}; Path=${SIGN_IN_COOKIE_PATH}; SameSite=lax${secure ? '; Secure' : ''}`;
	}

	function redirect(location: string, cookies: string[]): Response {
		const headers = new Headers({
			location,
			'cache-control': 'no-store',
			'referrer-policy': 'no-referrer'
		});
		for (const cookie of cookies) headers.append('set-cookie', cookie);
		return new Response(null, { status: 302, headers });
	}

	/** A page path with one more query parameter. */
	function withParam(path: string, name: string, value: string): string {
		const url = new URL(path, 'http://site.invalid');
		url.searchParams.set(name, value);
		return url.pathname + url.search;
	}

	/** Begin signing in with Google: to Google's page, with the flow in a signed cookie. */
	const googleStart: Route = async (request) => {
		const params = new URL(request.url).searchParams;
		const app = params.get('app_challenge');
		if (app !== null && !isChallenge(app)) {
			throw new HttpError(400, 'app_challenge is the SHA-256 of a secret, in base64url.');
		}
		if (!signIn.offered) {
			if (app !== null) throw new HttpError(404, 'Sign-in is not offered here.');
			return redirect(withParam('/profile', 'sign_in_error', 'unavailable'), []);
		}
		const started = signIn.start(params.get('return'), app);
		const secure = cookieIsSecure(new URL(request.url), request.headers.get('host'));
		return redirect(started.location, [signInCookie(started.cookie, secure, 600)]);
	};

	/** Google sends the browser back here, with a code to redeem or an error. */
	const googleCallback: Route = async (request, _params, info) => {
		const url = new URL(request.url);
		const secure = cookieIsSecure(url, request.headers.get('host'));
		const cleared = signInCookie('', secure, 0);
		const from = `signin:${networkOf(address(request, info))}`;
		if (!limiters.http.allow(from)) {
			throw new HttpError(429, TOO_MANY, {
				'retry-after': String(Math.max(1, Math.round(limiters.http.retryAfter(from))))
			});
		}
		const client = clientKind(request.headers.get(CLIENT_HEADER));
		try {
			const done = await signIn.finish(url.searchParams, cookies(request).get(SIGN_IN_COOKIE));
			if (done.app) {
				const code = signIn.handoff(done.identity, done.app);
				return redirect(`${APP_CALLBACK}?code=${encodeURIComponent(code)}`, [cleared]);
			}
			const current = await site.sessionPlayer(cookies(request).get(COOKIE_NAME));
			const { player, outcome } = await signIn.resolve(done.identity, current?.player ?? null);
			site.counts.add('signed_in', client);
			logSignIn(outcome);
			const session = sessionCookie(signedSession(player), secure);
			return redirect(withParam(done.returnTo, 'signed_in', outcome), [cleared, session]);
		} catch (error) {
			if (!(error instanceof SignInFailed)) throw error;
			const failed = error as SignInFailed & { returnTo?: string; app?: string | null };
			if (failed.reason !== 'cancelled') console.warn(`A sign-in failed: ${failed.message}`);
			if (failed.app) {
				return redirect(`${APP_CALLBACK}?error=${encodeURIComponent(failed.reason)}`, [cleared]);
			}
			return redirect(withParam(failed.returnTo ?? '/profile', 'sign_in_error', failed.reason), [
				cleared
			]);
		}
	};

	/** The app redeems its hand-off code with its secret and its own session cookie. */
	const appSignIn: Route = async (request) => {
		const asked = await body(request, AppSignInRequest);
		const identity = signIn.redeemHandoff(asked.code, asked.verifier);
		if (!identity) throw new HttpError(400, 'That sign-in has expired. Sign in again.');
		const current = await site.sessionPlayer(cookies(request).get(COOKIE_NAME));
		const { player, outcome } = await signIn.resolve(identity, current?.player ?? null);
		site.counts.add('signed_in', clientKind(request.headers.get(CLIENT_HEADER)));
		logSignIn(outcome);
		const secure = cookieIsSecure(new URL(request.url), request.headers.get('host'));
		return json(await accountResponse(player), 200, {
			'set-cookie': sessionCookie(signedSession(player), secure),
			'cache-control': 'no-store'
		});
	};

	/** The app signs in with Apple (D-42): Apple's identity token, checked here, with its own session cookie. */
	const appleSignIn: Route = async (request, _params, info) => {
		const from = `signin:${networkOf(address(request, info))}`;
		if (!limiters.http.allow(from)) {
			throw new HttpError(429, TOO_MANY, {
				'retry-after': String(Math.max(1, Math.round(limiters.http.retryAfter(from))))
			});
		}
		const asked = await body(request, AppleSignInRequest);
		if (!signIn.appleOffered) throw new HttpError(404, 'Sign in with Apple is not offered here.');
		if (asked.nonce.length < 16)
			throw new HttpError(400, 'nonce is a random string of 16 or more characters.');
		let done: Awaited<ReturnType<SignIn['apple']>>;
		try {
			done = await signIn.apple(asked.identity_token, asked.authorization_code, asked.nonce);
		} catch (error) {
			if (!(error instanceof SignInFailed)) throw error;
			console.warn(`A sign-in with Apple failed: ${error.message}`);
			throw new HttpError(400, 'Signing in with Apple did not work. Try again.');
		}
		const current = await site.sessionPlayer(cookies(request).get(COOKIE_NAME));
		const { player, outcome } = await signIn.resolve(
			done.identity,
			current?.player ?? null,
			done.token
		);
		site.counts.add('signed_in', clientKind(request.headers.get(CLIENT_HEADER)));
		logSignIn(outcome);
		const secure = cookieIsSecure(new URL(request.url), request.headers.get('host'));
		return json(await accountResponse(player), 200, {
			'set-cookie': sessionCookie(signedSession(player), secure),
			'cache-control': 'no-store'
		});
	};

	/**
	 * A new session for a player who just signed in: issued now, or, right after they signed
	 * out everywhere in this same second, at the first second their sessions count again.
	 */
	function signedSession(player: PlayerRecord): string {
		return issueSession(
			site.secret,
			player.playerId,
			Math.max(site.clock(), player.sessionsAfter ?? 0)
		);
	}

	function logSignIn(outcome: SignInOutcome): void {
		// Who never goes in the log: only what kind of sign-in it was (Q-6).
		console.log(
			outcome === 'upgraded'
				? 'A guest signed in and became an account'
				: outcome === 'new'
					? 'A new account signed in'
					: 'An account signed in'
		);
	}

	/** A time a client shows, in whole seconds, rounded up so that it is never early. */
	const wholeSecond = (at: number | null) => (at === null ? null : Math.ceil(at));

	/** The wallet, its bankroll and its reloads (P11.2). */
	async function walletResponse(playerId: string): Promise<p.WalletResponse> {
		const now = site.clock();
		const balance = await site.wallet.balance(playerId);
		const entries = await site.wallet.entries(playerId, 50);
		const state = await site.wallet.reloads(playerId, now);
		const chipsInPlay = tables?.chipsInPlay(playerId) ?? 0;
		const offer = (kind: ReloadKind): p.ReloadOffer => {
			const amount = reloadAmount(kind, state, balance, chipsInPlay);
			const available = typeof amount === 'number';
			return {
				kind,
				available,
				amount: available ? amount : 0,
				reason: available ? null : amount,
				next_at: wholeSecond(kind === 'daily' ? state.dailyAt : state.bustAt),
				left: kind === 'bust' ? state.bustLeft : null
			};
		};
		return {
			balance,
			notice: PLAY_MONEY_NOTICE,
			entries: entries.map((e) => ({
				kind: e.kind as p.LedgerKind,
				amount: e.amount,
				balance_after: e.balanceAfter,
				table_id: e.tableId,
				at: e.at
			})),
			bankroll: {
				chips_in_play: chipsInPlay,
				starting_grant: STARTING_GRANT,
				reload_count: state.count,
				reloaded: state.total,
				net: netOf(balance, chipsInPlay, state.total)
			},
			reloads: [offer('daily'), offer('bust')]
		};
	}

	const wallet: Route = async (request) => {
		const player = await playerOf(request);
		return json(await walletResponse(player.playerId));
	};

	/** Claim the daily bonus or a bust reload (P11.2): free play chips, never bought (D-1). */
	const reload: Route = async (request) => {
		const asked = await body(request, ReloadRequest);
		const player = await playerOf(request);
		const chipsInPlay = tables?.chipsInPlay(player.playerId) ?? 0;
		try {
			await site.wallet.reload(player.playerId, asked.kind, chipsInPlay, site.clock());
		} catch (error) {
			if (error instanceof ReloadRefused) throw new HttpError(409, error.message);
			throw error;
		}
		site.counts.add('reloaded', clientKind(request.headers.get(CLIENT_HEADER)));
		return json(await walletResponse(player.playerId));
	};

	/** The finished hands the player was dealt into, newest first, with optional filters (P4.6, P15.1). */
	const handList: Route = async (request) => {
		const params = new URL(request.url).searchParams;
		const query = parseHandQuery(params, HAND_PAGE);
		const player = await readerOf(request);
		const { items, more } = await site.hands.summaries(player.playerId, query);
		const response: p.HandListResponse = { hands: items, more };
		return json(response);
	};

	/** Personal batch export of filtered hands in PokerStars, PHH or JSON format (P15.1). */
	const exportHands: Route = async (request) => {
		const params = new URL(request.url).searchParams;
		const format = parseExportFormat(params);
		const query = parseHandQuery(params, EXPORT_PAGE);
		const player = await readerOf(request);
		const matched = await site.hands.matching(player.playerId, query);
		const bookmarks = await site.hands.bookmarksOf(
			player.playerId,
			matched.map((h) => h.handId)
		);
		const items = matched.flatMap((played) => {
			const seat = seatOf(played, player.playerId);
			return seat === null
				? []
				: [{ played, viewerSeat: seat, bookmark: bookmarks.get(played.handId) ?? null }];
		});
		const file = exportBatchHands(items, format, site.clock());
		return new Response(file.body, {
			status: 200,
			headers: {
				'content-type': file.contentType,
				'content-disposition': `attachment; filename="rivermind-hands.${file.extension}"`,
				'cache-control': 'no-store'
			}
		});
	};

	/** The player's competitive stats, from their hands at wallet tables (P6.2, P15.2). */
	const stats: Route = async (request) => {
		const filter = parseStatsFilter(new URL(request.url).searchParams, site.clock());
		const player = await readerOf(request);
		return json(await site.hands.stats(player.playerId, undefined, filter));
	};

	/** The player's deeper figures, from the same hands as their stats (P11.3, P15.2). */
	const analytics: Route = async (request) => {
		const filter = parseStatsFilter(new URL(request.url).searchParams, site.clock());
		const player = await readerOf(request);
		return json(await site.hands.analytics(player.playerId, undefined, filter));
	};

	/** Automated Leak Finder inspecting P15.2 stats against winning baselines (P15.3). */
	const analyticsLeaks: Route = async (request) => {
		const filter = parseStatsFilter(new URL(request.url).searchParams, site.clock());
		const player = await readerOf(request);
		const deep = await site.hands.analytics(player.playerId, undefined, filter);
		return json(findLeaks(deep), 200, { 'cache-control': 'no-store' });
	};

	/** Persistent strategy drill catalog & spaced-repetition mastery progress (P15.3). */
	const getDrillProgress: Route = async (request) => {
		const player = await playerOf(request);
		const now = site.clock();
		const records = await site.drills.list(player.playerId, now);
		return json(buildDrillProgressResponse(records, now), 200, { 'cache-control': 'no-store' });
	};

	const recordDrillProgress: Route = async (request) => {
		const asked = await parseDrillAttemptBody(request);
		const player = await playerOf(request);
		const now = site.clock();
		const recorded = await site.drills.record(
			player.playerId,
			asked.drill_id,
			asked.rating,
			asked.ev_loss_bb,
			now
		);
		const all = await site.drills.list(player.playerId, now);
		return json({ recorded, ...buildDrillProgressResponse(all, now) }, 200, {
			'cache-control': 'no-store'
		});
	};

	/**
	 * Ephemeral external PokerStars / PHH hand history import for private Replay & Coach study
	 * (P15.3, Q-18: strictly in-memory, NEVER persisted to hands, stats, or training data).
	 */
	const importPracticeHand: Route = async (request) => {
		const asked = await body(request, ImportHandRequest);
		await coachReaderOf(request);
		if (!asked.text.trim()) {
			throw new HttpError(400, 'Paste a PokerStars or PHH hand history to import.');
		}
		try {
			const imported = await importExternalHand(asked.text, {
				solveSpotIndex: asked.solve_spot,
				solver: options.coachSolver
			});
			return json(imported, 200, { 'cache-control': 'no-store' });
		} catch (error) {
			const message = error instanceof Error ? error.message : String(error);
			if (message.includes('rivermind.node') || message.includes('unavailable')) {
				throw new HttpError(503, message);
			}
			throw new HttpError(400, message);
		}
	};

	/** A page of a leaderboard, and where the player stands on it (P11.3). */
	const leaderboard: Route = async (request) => {
		const params = new URL(request.url).searchParams;
		const period = params.get('period') ?? 'week';
		const rank = params.get('rank') ?? 'net';
		if (!(PERIODS as readonly string[]).includes(period)) {
			throw new HttpError(400, 'The period is day, week or all.');
		}
		if (!(RANKS as readonly string[]).includes(rank)) {
			throw new HttpError(400, 'The rank is net or bb.');
		}
		const page = queryInt(params, 'page', 1);
		const player = await readerOf(request);
		return json(
			await site.leaderboard(player, period as p.LeaderboardPeriod, rank as p.LeaderboardRank, page)
		);
	};

	// Push notifications (P11.5)

	async function pushConfig(playerId: string): Promise<p.PushConfigResponse> {
		const web = site.push.web;
		return {
			web_key: web?.keys.publicKey ?? null,
			apns: site.push.apns !== null,
			preferences: await site.push.store.preferences(playerId),
			subscriptions: (await site.push.store.subscriptions(playerId)).length
		};
	}

	const push: Route = async (request) => {
		const player = await playerOf(request);
		return json(await pushConfig(player.playerId), 200, { 'cache-control': 'no-store' });
	};

	/** Subscribe this device: a browser's Web Push subscription, or the app's device token. */
	const subscribe: Route = async (request) => {
		const asked = await body(request, PushSubscribeRequest);
		const player = await playerOf(request);
		if (asked.kind === 'web') {
			if (site.push.web === null)
				throw new HttpError(503, 'Notifications are not offered here yet.');
			if (!endpointAllowed(asked.endpoint, site.push.extraHosts)) {
				throw new HttpError(400, 'That is not a browser push service.');
			}
			const keys = { p256dh: asked.p256dh ?? '', auth: asked.auth ?? '' };
			if (
				Buffer.from(keys.p256dh, 'base64url').length !== 65 ||
				Buffer.from(keys.auth, 'base64url').length !== 16
			) {
				throw new HttpError(400, 'The subscription keys are not a browser’s.');
			}
			await site.push.store.add({
				playerId: player.playerId,
				kind: 'web',
				endpoint: asked.endpoint,
				...keys
			});
		} else {
			if (site.push.apns === null)
				throw new HttpError(503, 'App notifications are not offered yet.');
			if (!/^[0-9a-f]{64,200}$/i.test(asked.endpoint))
				throw new HttpError(400, 'That is not a device token.');
			await site.push.store.add({
				playerId: player.playerId,
				// A development build's token goes through Apple's sandbox.
				kind: asked.sandbox ? 'apns_dev' : 'apns',
				endpoint: asked.endpoint.toLowerCase(),
				p256dh: null,
				auth: null
			});
		}
		return json(await pushConfig(player.playerId), 201);
	};

	const unsubscribe: Route = async (request) => {
		const asked = await body(request, PushUnsubscribeRequest);
		const player = await playerOf(request, { allowSuspended: true });
		await site.push.store.remove(player.playerId, asked.endpoint);
		return json(await pushConfig(player.playerId));
	};

	const pushPreferences: Route = async (request) => {
		const asked = await body(request, PushPreferencesWithClubRequest);
		const player = await playerOf(request);
		await site.push.store.setPreferences(player.playerId, {
			turn: asked.turn,
			friends: asked.friends,
			invites: asked.invites,
			...(asked.club === null ? {} : { club: asked.club }),
			...(asked.tournament === null ? {} : { tournament: asked.tournament }),
			...(asked.waitlist === null ? {} : { waitlist: asked.waitlist })
		});
		return json(await pushConfig(player.playerId));
	};

	/** The player's tournament finishes and record (P11.6). */
	const tournamentHistory: Route = async (request) => {
		const player = await readerOf(request);
		return json(await site.tournamentHistory(player.playerId), 200, {
			'cache-control': 'no-store'
		});
	};

	/** The tournament leaderboard (P11.6). */
	const tournamentBoard: Route = async (request) => {
		const period = new URL(request.url).searchParams.get('period') ?? 'week';
		if (!(PERIODS as readonly string[]).includes(period)) {
			throw new HttpError(400, 'The period is day, week or all.');
		}
		const player = await readerOf(request);
		return json(await site.tournamentBoard(player, period as p.LeaderboardPeriod));
	};

	/** Why a player cannot have friends yet (P11.4), in words, or null when they can. */
	async function friendlessBecause(player: PlayerRecord): Promise<string | null> {
		if (!(await site.accounts.of(player.playerId))) return FRIENDLESS.guest;
		if (!player.username) return FRIENDLESS.username;
		return null;
	}

	/** Everyone the player muted, by id. */
	async function mutedBy(playerId: string): Promise<Set<string>> {
		const mine = await site.relationsOf(playerId);
		return new Set([...mine.values()].filter((r) => r.kind === 'mute').map((r) => r.targetId));
	}

	async function friendsResponse(player: PlayerRecord): Promise<p.FriendsResponse> {
		const blocks = await site.safety.blocksInvolving(player.playerId);
		const friends: (p.Friend & { table_id: string | null })[] = [];
		for (const link of await site.friends.links(player.playerId)) {
			if (blocks.has(link.otherId)) continue;
			const other = await site.player(link.otherId);
			if (!other) continue;
			const where =
				link.status === 'friends'
					? (tables?.presence(link.otherId) ?? {
							presence: 'offline' as const,
							tableName: null,
							tableId: null
						})
					: null;
			friends.push({
				ref: publicRef(link.otherId),
				name: other.handle,
				status: link.status,
				since: link.since,
				presence: where?.presence ?? null,
				table_name: where?.tableName ?? null,
				table_id: where?.tableId ?? null
			});
		}
		const invites =
			tables?.friendInvitesFor(
				player.playerId,
				site.clock(),
				blocks,
				await mutedBy(player.playerId)
			) ?? [];
		return { friends, invites, unable: await friendlessBecause(player) };
	}

	/** The friend or request with public reference `ref`, or a 404. */
	async function linkedTo(player: PlayerRecord, ref: string) {
		const link = (await site.friends.links(player.playerId)).find(
			(l) => publicRef(l.otherId) === ref
		);
		if (!link) throw new HttpError(404, 'They are not your friend, and no request is waiting.');
		return link;
	}

	const friendList: Route = async (request) => {
		const player = await playerOf(request);
		return json(await friendsResponse(player), 200, { 'cache-control': 'no-store' });
	};

	/** Ask someone to be friends by their username or seat public ref, or accept their request (P11.4, P14.2). */
	const askFriend: Route = async (request) => {
		const asked = await parseFriendTarget(request);
		const player = await playerOf(request);
		const unable = await friendlessBecause(player);
		if (unable) throw new HttpError(403, unable);
		let other: PlayerRecord | null = null;
		if (asked.ref !== null) {
			const seatedId = tables?.playerIdByRef(asked.ref) ?? null;
			other = seatedId ? await site.player(seatedId) : await site.playerByRef(asked.ref);
		} else if (asked.username !== null) {
			other = await site.players.byUsername(asked.username.trim());
		}
		const blocks = await site.safety.blocksInvolving(player.playerId);
		if (!other || blocks.has(other.playerId)) {
			throw new HttpError(
				404,
				asked.ref !== null ? 'No player has that reference.' : 'No player has that username.'
			);
		}
		if (other.playerId === player.playerId) {
			throw new HttpError(400, 'You cannot be your own friend.');
		}
		if (!other.username) {
			throw new HttpError(400, 'Only signed-in players with a username can be added as friends.');
		}
		const outcome = await site.friends.request(player.playerId, other.playerId, site.clock());
		if (outcome === 'full') {
			throw new HttpError(409, 'One of you has too many friends or requests waiting.');
		}
		if (outcome === 'sent' && !(await mutedBy(other.playerId)).has(player.playerId)) {
			void site.push.notify(other.playerId, {
				kind: 'friend',
				title: `${player.handle} wants to be friends`,
				body: 'Open your friends to accept or decline.',
				url: '/friends',
				tag: 'friend-request'
			});
		}
		return json(await friendsResponse(player), outcome === 'sent' ? 201 : 200);
	};

	// Private player notes & color tags (P14.2, Q-4: visible ONLY to their author)

	const listNotes: Route = async (request) => {
		const player = await playerOf(request);
		const notes = await site.notes.list(player.playerId);
		return json({ notes }, 200, { 'cache-control': 'no-store' });
	};

	const saveNote: Route = async (request, [ref]) => {
		const player = await playerOf(request);
		if (!isValidPublicRef(ref)) {
			throw new HttpError(400, 'Invalid player reference.');
		}
		const normalized = normalizePublicRef(ref);
		if (normalized === publicRef(player.playerId)) {
			throw new HttpError(400, 'You cannot save a note on yourself.');
		}
		const { tag, note } = await parseNoteBody(request);
		const now = site.clock();
		const result = await site.notes.set(player.playerId, normalized, tag, note, now);
		if (!result.ok) {
			throw new HttpError(409, 'You have reached the maximum number of saved player notes.');
		}
		return json(result.record ?? { ref: normalized, tag: null, note: '', updated_at: now }, 200, {
			'cache-control': 'no-store'
		});
	};

	const deleteNote: Route = async (request, [ref]) => {
		const player = await playerOf(request);
		if (!isValidPublicRef(ref)) {
			throw new HttpError(400, 'Invalid player reference.');
		}
		await site.notes.remove(player.playerId, normalizePublicRef(ref));
		return new Response(null, { status: 204 });
	};

	const importNotes: Route = async (request) => {
		const player = await playerOf(request);
		const { notes: items, overwrite } = await parseNoteImportBody(request);
		const notes = await site.notes.importMany(player.playerId, items, site.clock(), overwrite);
		return json({ notes }, 200, { 'cache-control': 'no-store' });
	};

	const acceptFriend: Route = async (request, [ref]) => {
		const player = await playerOf(request);
		const link = await linkedTo(player, ref);
		if (link.status !== 'incoming')
			throw new HttpError(409, 'There is no request of theirs to accept.');
		await site.friends.accept(player.playerId, link.otherId, site.clock());
		return json(await friendsResponse(player));
	};

	/** Decline a request, cancel one, or stop being friends (P11.4). */
	const removeFriend: Route = async (request, [ref]) => {
		const player = await playerOf(request);
		const link = await linkedTo(player, ref);
		await site.friends.remove(player.playerId, link.otherId);
		tables?.dropFriendInvites(player.playerId, link.otherId);
		return json(await friendsResponse(player));
	};

	const dismissInvite: Route = async (request, [code]) => {
		const player = await playerOf(request);
		tables?.dismissFriendInvite(code, player.playerId);
		return json(await friendsResponse(player));
	};

	/**
	 * A player's public profile (P11.4): their name, a few stats, their milestones, and
	 * the hands the asking player shared with them. An account that hid itself shows only
	 * its name to anyone but its friends and itself; someone either side blocked is not found.
	 */
	const profile: Route = async (request, [name]) => {
		const player = await readerOf(request);
		const target = await site.players.byUsername(decodeURIComponent(name));
		const blocks = await site.safety.blocksInvolving(player.playerId);
		if (!target || blocks.has(target.playerId)) {
			throw new HttpError(404, 'No player has that username.');
		}
		const you = target.playerId === player.playerId;
		const relation = you ? null : await site.friends.between(player.playerId, target.playerId);
		const listed = target.listed !== false;
		const visible = you || listed || relation === 'friends';
		const account = await site.accounts.of(target.playerId);
		let stats: p.ProfileStats | null = null;
		let badges: p.Badge[] = [];
		let trophies: p.TournamentTrophies | null = null;
		if (visible) {
			const analytics = await site.hands.analytics(target.playerId);
			const { hands, vpip, pfr, bb_per_100 } = analytics.stats;
			stats = { hands, vpip, pfr, bb_per_100 };
			badges = analytics.badges.filter((b) => b.earned);
			trophies = (await site.tournamentHistory(target.playerId)).trophies;
		}
		const mutual = you
			? { hands: 0, tables: 0 }
			: await site.hands.mutual(player.playerId, target.playerId);
		const response: p.PublicProfile = {
			name: target.handle,
			ref: publicRef(target.playerId),
			since: visible ? (account?.since ?? null) : null,
			listed,
			stats,
			badges,
			relation,
			you,
			mutual_hands: mutual.hands,
			mutual_tables: mutual.tables,
			trophies
		};
		return json(response, 200, { 'cache-control': 'no-store' });
	};

	/** A hand the player was dealt into, with every card they may see. */
	const hand: Route = async (request, [handId]) => {
		const player = await readerOf(request);
		const played = await site.hands.get(handId);
		const seat = played === null ? null : seatOf(played, player.playerId);
		if (played === null || seat === null) {
			throw new HttpError(404, 'No hand of yours has that number.');
		}
		const detail = handDetail(played, seat);
		const bookmark = await site.hands.getBookmark(player.playerId, played.handId);
		return json(
			bookmark ? { ...detail, bookmark: { tags: [...bookmark.tags], note: bookmark.note } } : detail
		);
	};

	/** Personal export of one hand in PokerStars, PHH or JSON format (P15.1, D-2 safe). */
	const exportHand: Route = async (request, [handId]) => {
		const format = parseExportFormat(new URL(request.url).searchParams);
		const player = await readerOf(request);
		const played = await site.hands.get(handId);
		const seat = played === null ? null : seatOf(played, player.playerId);
		if (played === null || seat === null) {
			throw new HttpError(404, 'No hand of yours has that number.');
		}
		const bookmark = await site.hands.getBookmark(player.playerId, played.handId);
		const file = exportSingleHand({ played, viewerSeat: seat, bookmark }, format);
		return new Response(file.body, {
			status: 200,
			headers: {
				'content-type': file.contentType,
				'content-disposition': `attachment; filename="rivermind-hand-${played.handId}.${file.extension}"`,
				'cache-control': 'no-store'
			}
		});
	};

	/** Save or update a private study bookmark on a hand the player played (P15.1). */
	const saveBookmark: Route = async (request, [handId]) => {
		const player = await playerOf(request);
		const played = await site.hands.get(handId);
		const seat = played === null ? null : seatOf(played, player.playerId);
		if (played === null || seat === null) {
			throw new HttpError(404, 'No hand of yours has that number.');
		}
		const { tags, note } = await parseBookmarkBody(request);
		const saved = await site.hands.setBookmark(
			player.playerId,
			played.handId,
			tags,
			note,
			site.clock()
		);
		return json({
			hand_id: played.handId,
			tags: saved.tags,
			note: saved.note,
			updated_at: saved.updatedAt
		});
	};

	/** Remove a private study bookmark on a hand the player played (P15.1). */
	const removeBookmark: Route = async (request, [handId]) => {
		const player = await playerOf(request);
		const played = await site.hands.get(handId);
		const seat = played === null ? null : seatOf(played, player.playerId);
		if (played === null || seat === null) {
			throw new HttpError(404, 'No hand of yours has that number.');
		}
		await site.hands.deleteBookmark(player.playerId, played.handId);
		return new Response(null, { status: 204 });
	};

	/**
	 * Strategy coaching for a finished hand the player was dealt into (P8.6, P10.6, P15.3).
	 * Supports GET (with optional `?action=N&solve=1`) and POST (with `{ action_index?, solve? }`).
	 * Answers only for finished hands, only for the asking guest's own seat, and uses
	 * only their own hole cards and public actions (zero hidden-card leakage).
	 */
	const handCoach: Route = async (request, [handId]) => {
		let onlyAction: number | null;
		let solve: boolean;
		if (request.method === 'POST') {
			const asked = await body(request, HandCoachPostRequest, true);
			onlyAction = asked?.action_index ?? null;
			solve = asked?.solve ?? true;
		} else {
			const params = new URL(request.url).searchParams;
			onlyAction = queryIntOrNull(params, 'action');
			solve = params.has('solve') ? queryBool(params, 'solve', false) : false;
		}
		const player = await coachReaderOf(request);
		const played = await site.hands.get(handId);
		const seat = played === null ? null : seatOf(played, player.playerId);
		if (played === null || seat === null) {
			throw new HttpError(404, 'No hand of yours has that number.');
		}
		const hard = tables?.hardPolicy() ?? null;
		const { canReplayFromHere, decisions } = await analyzeHandRecordDeep(
			played.record,
			seat,
			hard,
			{
				onlyAction,
				solve,
				solver: options.coachSolver
			}
		);
		if (onlyAction !== null && decisions.length === 0) {
			throw new HttpError(400, 'That action is not one of your decisions in this hand.');
		}
		return json({
			hand_id: played.handId,
			can_replay_from_here: canReplayFromHere,
			decisions
		});
	};

	// Play-money Home-Game Clubs (P14.3, D-1 play-money only, Q-4 zero club text chat)

	async function clubUnableBecause(player: PlayerRecord): Promise<string | null> {
		if (!(await site.accounts.of(player.playerId))) return CLUB_UNABLE.guest;
		if (!player.username) return CLUB_UNABLE.username;
		return null;
	}

	async function clubDetailResponse(club: ClubWithMembers, viewerId: string) {
		const blocks = await site.safety.blocksInvolving(viewerId);
		const members = [];
		for (const member of club.members) {
			const rec = await site.player(member.playerId);
			members.push({
				ref: publicRef(member.playerId),
				name: rec?.handle ?? 'Player',
				role: member.role,
				joined_at: member.joinedAt,
				you: member.playerId === viewerId
			});
		}
		const games = tables?.listClubGames(club.id, viewerId, blocks) ?? {
			tables: [],
			tournaments: []
		};
		const myRole = club.members.find((m) => m.playerId === viewerId)?.role ?? 'member';
		return {
			id: club.id,
			name: club.name,
			tag: club.tag,
			invite_code: club.inviteCode,
			role: myRole,
			member_count: club.members.length,
			season_started_at: club.seasonStartedAt,
			created_at: club.createdAt,
			members,
			tables: games.tables,
			tournaments: games.tournaments
		};
	}

	const listClubs: Route = async (request) => {
		const player = await playerOf(request);
		const mine = await site.clubs.listForPlayer(player.playerId);
		const blocks = await site.safety.blocksInvolving(player.playerId);
		const items = mine.map((club) => {
			const games = tables?.listClubGames(club.id, player.playerId, blocks) ?? {
				tables: [],
				tournaments: []
			};
			return {
				id: club.id,
				name: club.name,
				tag: club.tag,
				invite_code: club.inviteCode,
				role: club.role,
				member_count: club.memberCount,
				active_games: games.tables.length + games.tournaments.length,
				season_started_at: club.seasonStartedAt,
				created_at: club.createdAt
			};
		});
		return json({ clubs: items, unable: await clubUnableBecause(player) }, 200, {
			'cache-control': 'no-store'
		});
	};

	const createClub: Route = async (request) => {
		const asked = await body(request, CreateClubRequest);
		const player = await playerOf(request);
		const unable = await clubUnableBecause(player);
		if (unable) throw new HttpError(403, unable);
		const nameErr = clubNameProblem(asked.name);
		if (nameErr) throw new HttpError(400, nameErr);
		const tagErr = clubTagProblem(asked.tag);
		if (tagErr) throw new HttpError(400, tagErr);
		const made = await site.clubs.create(
			player.playerId,
			normalizeClubName(asked.name),
			normalizeClubTag(asked.tag),
			site.clock()
		);
		if (!made.ok) {
			throw new HttpError(409, 'You belong to the maximum number of clubs.');
		}
		return json(await clubDetailResponse(made.club, player.playerId), 201, {
			'cache-control': 'no-store'
		});
	};

	const joinClub: Route = async (request) => {
		const asked = await body(request, JoinClubRequest);
		const player = await playerOf(request);
		const unable = await clubUnableBecause(player);
		if (unable) throw new HttpError(403, unable);
		const result = await site.clubs.joinByCode(player.playerId, asked.invite_code, site.clock());
		if (!result.ok) {
			if (result.reason === 'not_found') {
				throw new HttpError(404, 'No club matches that invite code.');
			}
			if (result.reason === 'club_full') {
				throw new HttpError(409, 'That club has reached its maximum roster size.');
			}
			throw new HttpError(409, 'You belong to the maximum number of clubs.');
		}
		return json(await clubDetailResponse(result.club, player.playerId), result.joined ? 201 : 200, {
			'cache-control': 'no-store'
		});
	};

	const getClub: Route = async (request, [clubId]) => {
		const player = await playerOf(request);
		const club = await site.clubs.get(clubId);
		if (!club || !club.members.some((m) => m.playerId === player.playerId)) {
			throw new HttpError(404, 'Club not found.');
		}
		return json(await clubDetailResponse(club, player.playerId), 200, {
			'cache-control': 'no-store'
		});
	};

	const leaveClub: Route = async (request, [clubId]) => {
		const player = await playerOf(request);
		const result = await site.clubs.leave(clubId, player.playerId);
		if (!result.ok) throw new HttpError(404, 'Club not found.');
		return new Response(null, { status: 204 });
	};

	const setClubMemberRole: Route = async (request, [clubId, ref]) => {
		const asked = await body(request, ClubRoleRequest);
		const player = await playerOf(request);
		const club = await site.clubs.get(clubId);
		if (!club || !club.members.some((m) => m.playerId === player.playerId)) {
			throw new HttpError(404, 'Club not found.');
		}
		const target = club.members.find((m) => publicRef(m.playerId) === ref.toLowerCase());
		if (!target) throw new HttpError(404, 'That player is not a member of this club.');
		const result = await site.clubs.setRole(clubId, player.playerId, target.playerId, asked.role);
		if (!result.ok) {
			if (result.reason === 'forbidden') {
				throw new HttpError(403, 'Only the club owner can change member roles.');
			}
			if (result.reason === 'self') {
				throw new HttpError(400, 'You cannot change your own role.');
			}
			throw new HttpError(404, 'Club member not found.');
		}
		const updated = (await site.clubs.get(clubId))!;
		return json(await clubDetailResponse(updated, player.playerId), 200, {
			'cache-control': 'no-store'
		});
	};

	const removeClubMember: Route = async (request, [clubId, ref]) => {
		const player = await playerOf(request);
		const club = await site.clubs.get(clubId);
		if (!club || !club.members.some((m) => m.playerId === player.playerId)) {
			throw new HttpError(404, 'Club not found.');
		}
		const target = club.members.find((m) => publicRef(m.playerId) === ref.toLowerCase());
		if (!target) throw new HttpError(404, 'That player is not a member of this club.');
		const result = await site.clubs.removeMember(clubId, player.playerId, target.playerId);
		if (!result.ok) {
			if (result.reason === 'forbidden') {
				throw new HttpError(403, 'You do not have permission to remove that member.');
			}
			if (result.reason === 'self') {
				throw new HttpError(400, 'Use leave to exit a club yourself.');
			}
			throw new HttpError(404, 'Club member not found.');
		}
		return new Response(null, { status: 204 });
	};

	const clubLeaderboard: Route = async (request, [clubId]) => {
		const period = (new URL(request.url).searchParams.get('period') ?? 'season').toLowerCase();
		if (!(CLUB_LEADERBOARD_PERIODS as readonly string[]).includes(period)) {
			throw new HttpError(400, `period must be one of ${CLUB_LEADERBOARD_PERIODS.join(', ')}.`);
		}
		const player = await readerOf(request);
		const club = await site.clubs.get(clubId);
		if (!club || !club.members.some((m) => m.playerId === player.playerId)) {
			throw new HttpError(404, 'Club not found.');
		}
		const rows =
			(await site.clubs.leaderboard(clubId, period as ClubLeaderboardPeriod, {
				memoryHands: site.memoryHands,
				memoryTournaments: site.memoryTournaments
			})) ?? [];
		const entries = [];
		for (let i = 0; i < rows.length; i++) {
			const r = rows[i];
			const rec = await site.player(r.playerId);
			entries.push({
				rank: i + 1,
				ref: publicRef(r.playerId),
				name: rec?.handle ?? 'Player',
				role: r.role,
				hands: r.hands,
				cash_net: r.cashNet,
				bb_per_100: r.hands === 0 ? null : Math.round((r.bbWon / r.hands) * 1000) / 10,
				tournaments_played: r.tournamentsPlayed,
				tournament_wins: r.tournamentWins,
				tournament_cashes: r.tournamentCashes,
				tournament_net: r.tournamentNet,
				tournament_points: r.tournamentPoints,
				you: r.playerId === player.playerId
			});
		}
		return json(
			{
				club_id: club.id,
				period,
				season_started_at: club.seasonStartedAt,
				entries
			},
			200,
			{ 'cache-control': 'no-store' }
		);
	};

	/**
	 * Delete this guest and their data (P5D.11, App Review's guideline 5.1.1(v)). The
	 * session ends at once; the rest goes when no hand under way holds their seat.
	 */
	const deleteGuest: Route = async (request) => {
		const asked = await body(request, DeleteGuestRequest);
		if (!asked.confirm) {
			throw new HttpError(400, 'Say {"confirm": true} to delete this guest and their data.');
		}
		const player = await playerOf(request, { allowSuspended: true });
		const erased = tables
			? await tables.deleteGuest(player.playerId)
			: await site.markDeleted(player.playerId).then(async () => {
					await site.erase(player.playerId);
					return true;
				});
		site.counts.add('guest_deleted', clientKind(request.headers.get(CLIENT_HEADER)));
		console.log(erased ? 'A guest was deleted' : 'A guest was deleted; a hand still holds a seat');
		const secure = cookieIsSecure(new URL(request.url), request.headers.get('host'));
		const response: p.DeleteGuestResponse = { erased };
		return json(response, 200, {
			'set-cookie': clearedSessionCookie(secure),
			'cache-control': 'no-store'
		});
	};

	const relations: Route = async (request) => {
		const player = await playerOf(request);
		return relationsResponse(player.playerId);
	};

	/** Unmute or unblock someone. */
	const removeRelation: Route = async (request, [ref]) => {
		const player = await playerOf(request);
		if (!(await site.removeRelation(player.playerId, ref))) {
			throw new HttpError(404, 'You have not muted or blocked that player.');
		}
		// An unblock lets two people at a table hear each other again (P4C.5).
		await tables?.voiceRefresh(player.playerId);
		return relationsResponse(player.playerId);
	};

	const routes: Entry[] = [
		{ pattern: /^\/api\/config$/, methods: { GET: config } },
		{ pattern: /^\/api\/session$/, methods: { POST: session } },
		{ pattern: /^\/api\/guest$/, methods: { DELETE: deleteGuest } },
		{ pattern: /^\/api\/account$/, methods: { GET: account } },
		{ pattern: /^\/api\/account\/username$/, methods: { PUT: setUsername } },
		{ pattern: /^\/api\/account\/sign-out$/, methods: { POST: signOut } },
		{ pattern: /^\/api\/account\/listed$/, methods: { PUT: setListed } },
		{ pattern: /^\/api\/auth\/google\/start$/, methods: { GET: googleStart } },
		{ pattern: /^\/api\/auth\/google\/callback$/, methods: { GET: googleCallback } },
		{ pattern: /^\/api\/auth\/app$/, methods: { POST: appSignIn } },
		{ pattern: /^\/api\/auth\/apple$/, methods: { POST: appleSignIn } },
		{ pattern: /^\/api\/wallet$/, methods: { GET: wallet } },
		{ pattern: /^\/api\/wallet\/reload$/, methods: { POST: reload } },
		{ pattern: /^\/api\/hands$/, methods: { GET: handList } },
		{ pattern: /^\/api\/hands\/export$/, methods: { GET: exportHands } },
		{ pattern: /^\/api\/stats$/, methods: { GET: stats } },
		{ pattern: /^\/api\/analytics$/, methods: { GET: analytics } },
		{ pattern: /^\/api\/analytics\/leaks$/, methods: { GET: analyticsLeaks } },
		{
			pattern: /^\/api\/drills\/progress$/,
			methods: { GET: getDrillProgress, POST: recordDrillProgress }
		},
		{ pattern: /^\/api\/practice\/import-hand$/, methods: { POST: importPracticeHand } },
		{ pattern: /^\/api\/leaderboard$/, methods: { GET: leaderboard } },
		{ pattern: /^\/api\/tournaments\/history$/, methods: { GET: tournamentHistory } },
		{ pattern: /^\/api\/push$/, methods: { GET: push } },
		{ pattern: /^\/api\/push\/subscriptions$/, methods: { POST: subscribe } },
		{ pattern: /^\/api\/push\/unsubscribe$/, methods: { POST: unsubscribe } },
		{ pattern: /^\/api\/push\/preferences$/, methods: { PUT: pushPreferences } },
		{ pattern: /^\/api\/tournaments\/leaderboard$/, methods: { GET: tournamentBoard } },
		{ pattern: /^\/api\/hands\/([^/]+)\/coach$/, methods: { GET: handCoach, POST: handCoach } },
		{ pattern: /^\/api\/hands\/([^/]+)\/export$/, methods: { GET: exportHand } },
		{
			pattern: /^\/api\/hands\/([^/]+)\/bookmark$/,
			methods: { POST: saveBookmark, DELETE: removeBookmark }
		},
		{ pattern: /^\/api\/hands\/([^/]+)$/, methods: { GET: hand } },
		{ pattern: /^\/api\/relations$/, methods: { GET: relations } },
		{ pattern: /^\/api\/notes$/, methods: { GET: listNotes } },
		{ pattern: /^\/api\/notes\/import$/, methods: { POST: importNotes } },
		{ pattern: /^\/api\/notes\/([^/]+)$/, methods: { PUT: saveNote, DELETE: deleteNote } },
		{ pattern: /^\/api\/clubs$/, methods: { GET: listClubs, POST: createClub } },
		{ pattern: /^\/api\/clubs\/join$/, methods: { POST: joinClub } },
		{ pattern: /^\/api\/clubs\/([^/]+)\/leave$/, methods: { POST: leaveClub } },
		{ pattern: /^\/api\/clubs\/([^/]+)\/leaderboard$/, methods: { GET: clubLeaderboard } },
		{
			pattern: /^\/api\/clubs\/([^/]+)\/members\/([^/]+)\/role$/,
			methods: { POST: setClubMemberRole }
		},
		{
			pattern: /^\/api\/clubs\/([^/]+)\/members\/([^/]+)$/,
			methods: { DELETE: removeClubMember }
		},
		{ pattern: /^\/api\/clubs\/([^/]+)$/, methods: { GET: getClub } },
		{ pattern: /^\/api\/friends$/, methods: { GET: friendList, POST: askFriend } },
		{ pattern: /^\/api\/friends\/invites\/([^/]+)$/, methods: { DELETE: dismissInvite } },
		{ pattern: /^\/api\/friends\/([^/]+)\/accept$/, methods: { POST: acceptFriend } },
		{ pattern: /^\/api\/friends\/([^/]+)$/, methods: { DELETE: removeFriend } },
		{ pattern: /^\/api\/players\/([^/]+)$/, methods: { GET: profile } },
		{ pattern: /^\/api\/relations\/([^/]+)$/, methods: { DELETE: removeRelation } }
	];
	if (tables !== null) addTableRoutes(tables);

	/** The routes that act on a running table (P4B.5b). */
	function addTableRoutes(tables: Tables): void {
		const newTable: Route = async (request) => {
			const asked = await body(request, NewTableWithClubRequest);
			const player = await playerOf(request);
			const made = await tables.createTable(player, asked);
			const response: p.NewTableResponse = {
				table_id: made.tableId,
				seat: made.seat,
				invite: made.invite
			};
			return json(response, 201);
		};

		const newTournament: Route = async (request) => {
			const asked = await body(request, NewTournamentWithClubRequest);
			const player = await playerOf(request);
			const extras = {
				club_id: asked.club_id,
				...(asked.structure !== null ? { structure: asked.structure } : {}),
				...(asked.ante_mode !== null ? { ante_mode: asked.ante_mode } : {}),
				...(asked.break_every_levels !== null
					? { break_every_levels: asked.break_every_levels }
					: {}),
				...(asked.break_seconds !== null ? { break_seconds: asked.break_seconds } : {}),
				...(asked.late_reg_levels !== null ? { late_reg_levels: asked.late_reg_levels } : {}),
				...(asked.reentry_allowed !== null ? { reentry_allowed: asked.reentry_allowed } : {}),
				...(asked.max_reentries !== null ? { max_reentries: asked.max_reentries } : {}),
				...(asked.addon_allowed !== null ? { addon_allowed: asked.addon_allowed } : {}),
				...(asked.addon_chips !== null ? { addon_chips: asked.addon_chips } : {}),
				...(asked.addon_cost !== null ? { addon_cost: asked.addon_cost } : {}),
				...(asked.pko !== null ? { pko: asked.pko } : {})
			};
			const base = {
				seats: asked.seats,
				buy_in: asked.buy_in,
				level_seconds: asked.level_seconds,
				bots: asked.bots,
				private: asked.private,
				kind: asked.kind,
				field: asked.field,
				...extras
			};
			if (asked.kind === 'mtt') {
				// A multi-table tournament has no table till it starts (P11.6).
				tables.checkSeatedLimit(player.playerId);
				const mtt = await tables.mtts.create(player, base);
				const response: p.NewTableResponse = { table_id: mtt.id, seat: 0, invite: mtt.invite };
				return json(response, 201);
			}
			const made = await tables.createTournament(player, base);
			const response: p.NewTableResponse = {
				table_id: made.tableId,
				seat: made.seat,
				invite: made.invite
			};
			return json(response, 201);
		};

		const listTournaments: Route = async (request) => {
			const player = await playerOf(request);
			const blocks = await site.safety.blocksInvolving(player.playerId);
			const response: p.TournamentListResponse = {
				tournaments: tables.listTournaments(player.playerId, blocks)
			};
			return json(response, 200, { 'cache-control': 'no-store' });
		};

		/** Live tournament lobby detail: schedule, payouts, chip standings, rank/bubble/ITM, railbird table IDs (P16.1). */
		const tournamentDetailRoute: Route = async (request, [id]) => {
			const player = await playerOf(request);
			const inviteCode = new URL(request.url).searchParams.get('invite');
			if (id.startsWith(MTT_PREFIX)) {
				const state = await tables.mtts.get(id, player.playerId, inviteCode);
				return json(tables.mtts.detail(state, player.playerId), 200, {
					'cache-control': 'no-store'
				});
			}
			const runner = await tables.tournamentRunner(id, player.playerId, inviteCode);
			return json(tables.sngDetail(runner, player.playerId), 200, {
				'cache-control': 'no-store'
			});
		};

		/** List scheduled recurring play-money MTTs with live countdowns (P16.2). */
		const listScheduledTournaments: Route = async (request) => {
			const player = await playerOf(request);
			const scheduled = await tables.scheduled.listFor(player.playerId);
			return json({ scheduled }, 200, { 'cache-control': 'no-store' });
		};

		/** Create a recurring or one-shot scheduled play-money MTT (P16.2, D-1 play money only). */
		const createScheduledTournament: Route = async (request) => {
			const asked = await body(request, CreateScheduledTournamentRequest);
			const player = await playerOf(request);
			if (player.suspendedAt) throw new HttpError(403, ACCOUNT_SUSPENDED);
			if (asked.club_id !== null) {
				const club = await site.clubs.get(asked.club_id);
				const member = club?.members.find((m) => m.playerId === player.playerId);
				if (!member || (member.role !== 'owner' && member.role !== 'admin')) {
					throw new HttpError(403, 'Only club owners and admins may schedule club tournaments.');
				}
			}
			const record = buildScheduledRecord(
				asked,
				player.playerId,
				tables.options.clock.now(),
				tables.bots
			);
			await site.scheduled.create(record);
			const all = await tables.scheduled.listFor(player.playerId);
			const view = all.find((s) => s.id === record.id) ?? null;
			return json({ scheduled: view }, 201);
		};

		/** Delete/cancel a scheduled tournament (creator or club owner/admin, P16.2). */
		const deleteScheduledTournament: Route = async (request, [id]) => {
			const player = await playerOf(request);
			const existing = await site.scheduled.get(id);
			if (!existing) throw new HttpError(404, 'That scheduled tournament was not found.');
			let allowed = existing.createdBy === player.playerId;
			if (!allowed && existing.clubId !== null) {
				const club = await site.clubs.get(existing.clubId);
				const member = club?.members.find((m) => m.playerId === player.playerId);
				allowed = member?.role === 'owner' || member?.role === 'admin';
			}
			if (!allowed) throw new HttpError(403, 'You cannot remove that scheduled tournament.');
			await site.scheduled.remove(id);
			return new Response(null, { status: 204 });
		};

		/** Re-enter a running tournament after busting (P16.2, D-1 play chips). */
		const reentryTournament: Route = async (request, [tableId]) => {
			const player = await playerOf(request);
			if (tableId.startsWith(MTT_PREFIX)) {
				tables.checkSeatedLimit(player.playerId, tableId);
				const made = await tables.mtts.reenter(player, tableId);
				return json({ table_id: made.tableId, seat: made.seat });
			}
			const runner = await tables.tournamentRunner(tableId, player.playerId);
			const made = await tables.reenterTournament(player, runner);
			return json({ table_id: made.tableId, seat: made.seat });
		};

		/** Buy one play-chip add-on in a running tournament (P16.2, D-1 play chips). */
		const addonTournament: Route = async (request, [tableId]) => {
			const player = await playerOf(request);
			if (tableId.startsWith(MTT_PREFIX)) {
				const res = await tables.mtts.addon(player, tableId);
				return json(res);
			}
			const runner = await tables.tournamentRunner(tableId, player.playerId);
			const res = await tables.addonTournament(player, runner);
			return json(res);
		};

		const register: Route = async (request, [tableId]) => {
			const asked = await body(request, TournamentRegisterRequest);
			const player = await playerOf(request);
			if (tableId.startsWith(MTT_PREFIX)) {
				tables.checkSeatedLimit(player.playerId, tableId);
				const state = await tables.mtts.register(player, tableId, asked.invite);
				const response: p.NewTableResponse = { table_id: tableId, seat: 0, invite: state.invite };
				return json(response);
			}
			const runner = await tables.tournamentRunner(tableId, player.playerId, asked.invite);
			const seat = await tables.register(player, runner);
			const response: p.NewTableResponse = { table_id: tableId, seat, invite: runner.invite };
			return json(response);
		};

		const unregister: Route = async (request, [tableId]) => {
			const player = await playerOf(request);
			if (tableId.startsWith(MTT_PREFIX)) await tables.mtts.unregister(player.playerId, tableId);
			else {
				await tables.unregister(
					player.playerId,
					await tables.tournamentRunner(tableId, player.playerId)
				);
			}
			return new Response(null, { status: 204 });
		};

		const startTournament: Route = async (request, [tableId]) => {
			const player = await playerOf(request);
			if (tableId.startsWith(MTT_PREFIX)) await tables.mtts.start(player.playerId, tableId);
			else {
				await tables.startTournament(
					player.playerId,
					await tables.tournamentRunner(tableId, player.playerId)
				);
			}
			return new Response(null, { status: 204 });
		};

		const listTables: Route = async (request) => {
			const params = new URL(request.url).searchParams;
			const seats = queryIntOrNull(params, 'seats');
			const bigBlind = queryIntOrNull(params, 'big_blind');
			const open = queryBool(params, 'open', false);
			const maxBuyInBbParam = queryIntOrNull(params, 'max_buy_in_bb');
			const deepParam = params.has('deep') ? queryBool(params, 'deep', false) : null;
			const maxBuyInBb =
				maxBuyInBbParam ?? (deepParam === true ? 200 : deepParam === false ? 100 : null);
			const anteFilter = params.has('ante') ? queryBool(params, 'ante', true) : null;
			const player = await playerOf(request);
			const blocks = await site.safety.blocksInvolving(player.playerId);
			const response: p.TableListResponse = {
				tables: tables.listTables(player.playerId, seats, bigBlind, open, blocks, {
					maxBuyInBb,
					ante: anteFilter
				})
			};
			return json(response);
		};

		function hostError(error: unknown): never {
			if (error instanceof TableError || error instanceof RequestError) {
				const status =
					error.code === 'unknown_table'
						? 404
						: error.code === 'seat_taken'
							? 409
							: error.message.includes('only the table host')
								? 403
								: 400;
				throw new HttpError(status, error.message);
			}
			throw error;
		}

		const hostPause: Route = async (request, [tableId]) => {
			const asked = await body(request, HostPauseHttpRequest);
			const player = await playerOf(request);
			try {
				await tables.hostPause(player.playerId, tableId, asked.paused);
			} catch (error) {
				hostError(error);
			}
			return new Response(null, { status: 204 });
		};

		const hostBot: Route = async (request, [tableId]) => {
			const asked = await body(request, HostBotHttpRequest);
			const player = await playerOf(request);
			try {
				await tables.hostManageBot(player.playerId, tableId, asked.seat, asked.bot);
			} catch (error) {
				hostError(error);
			}
			return new Response(null, { status: 204 });
		};

		const hostKick: Route = async (request, [tableId]) => {
			const asked = await body(request, HostKickHttpRequest);
			const player = await playerOf(request);
			try {
				const res = await tables.hostKick(player.playerId, tableId, asked.seat);
				return json({
					table_id: res.tableId,
					seat: res.seat,
					name: res.name,
					deferred: res.deferred
				});
			} catch (error) {
				hostError(error);
			}
		};

		const invite: Route = async (request, [code]) => {
			const player = await playerOf(request);
			const blocks = await site.safety.blocksInvolving(player.playerId);
			// A private table's code, a friend's invite to any table (P11.4), or a private MTT's code (P12.1).
			const runner =
				tables.findInvite(code) ?? tables.friendInviteRunner(code, player.playerId, site.clock());
			if (runner !== null) {
				return json(tableSummary(runner, player.playerId, blocks));
			}
			const mtt = tables.mtts.findInvite(code);
			if (mtt !== null) {
				return json(tables.mtts.summary(mtt, player.playerId, blocks));
			}
			throw new HttpError(404, 'That invite has expired: its table has closed.');
		};

		const takeSeat: Route = async (request, [tableId]) => {
			const asked = await body(request, SeatRequest);
			const player = await playerOf(request);
			if (tableId.startsWith(MTT_PREFIX) && !asked.hold_only) {
				tables.checkSeatedLimit(player.playerId, tableId);
				await tables.mtts.register(player, tableId, asked.invite);
				const response: p.SeatResponse = { table_id: tableId, seat: 0, seated: true, hold: null };
				return json(response);
			}
			// A seat at a tournament is a registration (P11.6): an invite opened in any
			// client, an older app's included, sits the guest down as registering does.
			const lobby = await tables.lobbyRunner(tableId, player.playerId, asked.invite);
			if (lobby.tournament !== null && !asked.hold_only) {
				const seat = await tables.register(player, lobby);
				const response: p.SeatResponse = { table_id: tableId, seat, seated: true, hold: null };
				return json(response);
			}
			const runner = await tables.seatingRunner(tableId, player.playerId, asked.invite);
			return json(await tables.takeSeat(player, runner, asked.seat, asked.buy_in, asked.hold_only));
		};

		/** Give up a held seat (not a seat already sat in: leave the table for that). */
		const giveUpSeat: Route = async (request, [tableId]) => {
			const player = await playerOf(request);
			const runner = await tables.lobbyRunner(tableId, player.playerId);
			await runner.cancelReservation(player.playerId);
			return new Response(null, { status: 204 });
		};

		const joinWaitlist: Route = async (request, [tableId]) => {
			const asked = await body(request, WaitlistRequest);
			const player = await playerOf(request);
			const runner = await tables.seatingRunner(tableId, player.playerId, asked.invite);
			const position = await tables.joinWaitlist(player, runner);
			const response: p.WaitlistResponse = { table_id: tableId, position };
			return json(response);
		};

		const leaveWaitlist: Route = async (request, [tableId]) => {
			const player = await playerOf(request);
			const runner = await tables.lobbyRunner(tableId, player.playerId);
			await runner.leaveWaitlist(player.playerId);
			return new Response(null, { status: 204 });
		};

		const quickSeat: Route = async (request) => {
			const asked = await body(request, QuickSeatRequest);
			const player = await playerOf(request);
			return json(await tables.quickSeat(player, asked));
		};

		/** Start the guest's practice table (2, 6, or 9 seats; 20/40/100/200 BB; P6.0b, P15.3). */
		const practice: Route = async (request) => {
			const asked = await body(request, PracticeExtendedRequest, true);
			const player = await playerOf(request);
			return json(
				await tables.startPractice(player, asked?.bot ?? null, {
					seats: asked?.seats ?? null,
					stackBb: asked?.stack_bb ?? null
				})
			);
		};

		/** Practice-only live strategy coach (P10.6, P15.3): strictly refused on wallet tables. */
		const practiceCoach: Route = async (request) => {
			const asked = await body(request, PracticeCoachExtendedRequest);
			const player = await coachReaderOf(request);
			return json(
				await tables.coachPractice(player.playerId, asked.table_id, asked.action_index, {
					solve: asked.solve !== false,
					solver: options.coachSolver
				})
			);
		};

		/** Start a set-up practice hand from a replay decision or any of the 10 drills (P8.6, P10.6, P15.3). */
		const practiceSetup: Route = async (request) => {
			const asked = await body(request, PracticeSetupExtendedRequest);
			const player = await playerOf(request);
			return json(await tables.startPracticeSetup(player, asked));
		};

		/** Report the person in a seat for review (P4.5). */
		const report: Route = async (request, _params, info) => {
			const asked = await body(request, ReportRequest);
			const player = await playerOf(request);
			const runner = await tables.lobbyRunner(asked.table_id, player.playerId);
			const target = tables.personAt(runner, asked.seat, player.playerId);
			if (!limiters.report.allow(player.playerId)) {
				throw new HttpError(
					429,
					'You have sent several reports; wait a while before sending another.'
				);
			}
			const recorded = await site.safety.report({
				reporterId: player.playerId,
				targetId: target.playerId,
				targetHandle: target.handle,
				reason: asked.reason,
				tableId: runner.tableId,
				handNo: runner.table.handNo || null,
				at: site.clock(),
				reporterAddress: addressTag(site.secret, address(request, info))
			});
			if (recorded) {
				console.log(
					`${player.playerId} reported ${target.playerId} at table ${runner.tableId}: ${asked.reason}`
				);
			}
			// Enough voice reports from far enough apart stop that guest speaking
			// in voice for a day, at every table they sit at (P4C.8).
			if (recorded && asked.reason === 'voice') {
				const until = await suspendIfDue(site.safety, target.playerId, site.clock());
				if (until !== null) {
					console.log(`${target.playerId}'s speaking in voice is suspended for a day`);
					await tables.voiceRefresh(target.playerId);
				}
			}
			const response: p.ReportResponse = { recorded };
			return json(response, 201);
		};

		/**
		 * Invite a friend to a table the player is at (P11.4). Friends only, and never
		 * between two people either of whom blocked the other; a friend who muted the
		 * player is not shown it, and the player is not told (P4.5).
		 */
		const inviteFriend: Route = async (request, [ref]) => {
			const asked = await body(request, FriendInviteRequest);
			const player = await playerOf(request);
			const link = await linkedTo(player, ref);
			const blocks = await site.safety.blocksInvolving(player.playerId);
			if (link.status !== 'friends' || blocks.has(link.otherId)) {
				throw new HttpError(403, 'You can invite only your friends.');
			}
			await tables.lobbyRunner(asked.table_id, player.playerId);
			if ((await mutedBy(link.otherId)).has(player.playerId)) {
				return new Response(null, { status: 204 });
			}
			const code = tables.inviteFriend(
				player.playerId,
				player.handle,
				link.otherId,
				asked.table_id,
				site.clock()
			);
			void site.push.notify(link.otherId, {
				kind: 'invite',
				title: `${player.handle} invited you to a table`,
				body: 'The invite lasts 15 minutes.',
				url: `/?invite=${code}`,
				tag: `invite-${code}`
			});
			return new Response(null, { status: 204 });
		};

		/** Mute or block the person in a seat. */
		const setRelation: Route = async (request) => {
			const asked = await body(request, RelationRequest);
			const player = await playerOf(request);
			const runner = await tables.lobbyRunner(asked.table_id, player.playerId);
			const target = tables.personAt(runner, asked.seat, player.playerId);
			await site.setRelation(player.playerId, target, asked.kind);
			// A block stops the two hearing each other in voice at once (P4C.5), and ends
			// their friendship and its invites (P11.4).
			if (asked.kind === 'block') {
				await tables.voiceRefresh(player.playerId);
				tables.dropFriendInvites(player.playerId, target.playerId);
			}
			return relationsResponse(player.playerId);
		};

		/** A voice token for the person in a seat at this table (P4C.5, Q-10). */
		const voiceToken: Route = async (request, [tableId], info) => {
			const player = await playerOf(request);
			if (tables.voice === null) throw new HttpError(503, 'Voice is not available here.');
			// Each token opens one connection to the voice service, so these limit
			// how often a player, or an address's network, can join voice (P4C.8, P6A.7).
			const from = networkOf(address(request, info));
			if (!limiters.voice.allow(player.playerId) || !limiters.voiceAddress.allow(from)) {
				const wait = Math.max(
					limiters.voice.retryAfter(player.playerId),
					limiters.voiceAddress.retryAfter(from)
				);
				throw new HttpError(429, 'Joining voice that often is not allowed; wait a moment.', {
					'retry-after': String(Math.max(1, Math.round(wait)))
				});
			}
			const runner = await tables.lobbyRunner(tableId, player.playerId);
			const { token, seat } = await tables.voice.token(runner, player.playerId);
			// Joining voice is using the table (P6A.18). Speaking itself never reaches this
			// server, which hears no audio and no levels (D-15): a person in voice is seated
			// and follows the table, which keeps it in use as long as they stay.
			tables.usedVoice(runner);
			const response: VoiceTokenResponse = { table: tableId, seat, token, url: VOICE_PATH };
			return json(response);
		};

		/** Whether pages offer table voice here (P4C.6). */
		const voiceOffer: Route = async () => {
			const response: VoiceOffer = { offered: tables.voice !== null && voiceOffered };
			return json(response, 200, { 'cache-control': 'no-store' });
		};

		routes.find((r) => r.pattern.source === '^\\/api\\/relations$')!.methods.PUT = setRelation;
		routes.push(
			{ pattern: /^\/api\/tables$/, methods: { POST: newTable, GET: listTables } },
			{ pattern: /^\/api\/tournaments$/, methods: { POST: newTournament, GET: listTournaments } },
			{
				pattern: /^\/api\/tournaments\/scheduled$/,
				methods: { GET: listScheduledTournaments, POST: createScheduledTournament }
			},
			{
				pattern: /^\/api\/tournaments\/scheduled\/([^/]+)$/,
				methods: { DELETE: deleteScheduledTournament }
			},
			{ pattern: /^\/api\/tournaments\/([^/]+)$/, methods: { GET: tournamentDetailRoute } },
			{ pattern: /^\/api\/tournaments\/([^/]+)\/register$/, methods: { POST: register } },
			{ pattern: /^\/api\/tournaments\/([^/]+)\/unregister$/, methods: { POST: unregister } },
			{ pattern: /^\/api\/tournaments\/([^/]+)\/start$/, methods: { POST: startTournament } },
			{ pattern: /^\/api\/tournaments\/([^/]+)\/reentry$/, methods: { POST: reentryTournament } },
			{ pattern: /^\/api\/tournaments\/([^/]+)\/addon$/, methods: { POST: addonTournament } },
			{ pattern: /^\/api\/invites\/([^/]+)$/, methods: { GET: invite } },
			{ pattern: /^\/api\/friends\/([^/]+)\/invite$/, methods: { POST: inviteFriend } },
			{
				pattern: /^\/api\/tables\/([^/]+)\/seat$/,
				methods: { POST: takeSeat, DELETE: giveUpSeat }
			},
			{
				pattern: /^\/api\/tables\/([^/]+)\/waitlist$/,
				methods: { POST: joinWaitlist, DELETE: leaveWaitlist }
			},
			{ pattern: /^\/api\/quick-seat$/, methods: { POST: quickSeat } },
			{ pattern: /^\/api\/practice$/, methods: { POST: practice } },
			{ pattern: /^\/api\/practice\/coach$/, methods: { POST: practiceCoach } },
			{ pattern: /^\/api\/practice\/setup$/, methods: { POST: practiceSetup } },
			{ pattern: /^\/api\/reports$/, methods: { POST: report } },
			{ pattern: /^\/api\/tables\/([^/]+)\/voice$/, methods: { POST: voiceToken } },
			{ pattern: /^\/api\/tables\/([^/]+)\/host\/pause$/, methods: { POST: hostPause } },
			{ pattern: /^\/api\/tables\/([^/]+)\/host\/bot$/, methods: { POST: hostBot } },
			{ pattern: /^\/api\/tables\/([^/]+)\/host\/kick$/, methods: { POST: hostKick } },
			{ pattern: /^\/api\/voice$/, methods: { GET: voiceOffer } }
		);
	}

	return async function handle(request, info) {
		const url = new URL(request.url);
		const path = url.pathname;
		try {
			const unsafe = !SAFE_METHODS.has(request.method);
			if (
				unsafe &&
				!originAllowed(request.headers.get('origin'), request.headers.get('host'), origins)
			) {
				throw new HttpError(403, OTHER_SITE);
			}
			if (unsafe && path.startsWith('/api/')) {
				const refused = overLimit(request, path, info);
				if (refused) throw refused;
			}
			for (const { pattern, methods } of routes) {
				const match = pattern.exec(path);
				if (!match) continue;
				const route = methods[request.method];
				if (!route) {
					// Starlette names only the first route registered for the path.
					throw new HttpError(405, 'Method Not Allowed', { allow: Object.keys(methods)[0] });
				}
				const params = match.slice(1).map((part) => decodeURIComponent(part));
				return await route(request, params, info);
			}
			throw new HttpError(404, 'Not Found');
		} catch (error) {
			if (error instanceof HttpError) return errorResponse(error);
			throw error;
		}
	};
}
