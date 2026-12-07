// HTTP calls to the Node server's table API (`web/server/api.ts`, protocol
// v2). Requests are same-origin: Caddy proxies /api in production and
// Vite does in development.

import type {
	AccountResponse,
	Friend,
	FriendInviteRequest,
	FriendRequest,
	FriendsResponse,
	PublicProfile,
	LeaderboardPeriod,
	LeaderboardRank,
	LeaderboardResponse,
	ListedRequest,
	CoachAdvice,
	ConfigResponse,
	DeleteGuestRequest,
	DeleteGuestResponse,
	HandCoachResponse,
	StatsResponse,
	HttpError,
	NewTableRequest,
	NewTableResponse,
	PracticeCoachRequest,
	PracticeResponse,
	PracticeSetupRequest,
	QuickSeatRequest,
	RelationKind,
	RelationsResponse,
	ReportReason,
	ReportResponse,
	SeatRequest,
	SeatResponse,
	SessionRequest,
	SessionResponse,
	SignOutRequest,
	TableListResponse,
	UsernameRequest,
	TableSummary,
	WaitlistResponse,
	ReloadKind,
	ReloadRequest,
	WalletResponse,
	NewTournamentRequest,
	TournamentBoardResponse,
	TournamentHistoryResponse,
	TournamentListResponse,
	PushConfigResponse,
	PushPreferences,
	PushSubscribeRequest
} from '../protocol-v2.ts';
import type { VoiceTokenResponse } from '../voice/signalling.ts';
import {
	exportFilename,
	handFilterParams,
	type HandBookmarkResponse,
	type HandExportFormat,
	type HandStudioDetail,
	type HandStudioFilters,
	type HandStudioListResponse
} from './hand-studio.ts';
import {
	analyticsFilterParams,
	type AnalyticsFilters,
	type ExtendedAnalyticsResponse
} from './deep-analytics.ts';
import {
	sanitizeNoteRecord,
	type NoteImportItem,
	type PlayerNoteRecord,
	type PlayerNoteTag
} from './notes.ts';

export class ApiError extends Error {
	constructor(
		message: string,
		readonly status: number
	) {
		super(message);
		this.name = 'ApiError';
	}
}

async function body(response: Response): Promise<unknown> {
	const value: unknown = await response.json().catch(() => null);
	if (!response.ok) {
		const detail = (value as Partial<HttpError> | null)?.detail;
		throw new ApiError(typeof detail === 'string' ? detail : response.statusText, response.status);
	}
	return value;
}

function isRecord(value: unknown): value is Record<string, unknown> {
	return typeof value === 'object' && value !== null;
}

export async function fetchConfig(fetcher: typeof fetch = fetch): Promise<ConfigResponse> {
	const value = await body(await fetcher('/api/config'));
	if (
		!isRecord(value) ||
		value.protocol !== 2 ||
		!Array.isArray(value.bots) ||
		!Array.isArray(value.stakes)
	) {
		throw new ApiError('This server does not speak the no-limit protocol', 200);
	}
	return value as unknown as ConfigResponse;
}

/**
 * The player this browser is. The first visit makes one; the server keeps the
 * session in an `HttpOnly` cookie, so the page never sees it. A Phase 3 page
 * kept a bearer token instead; sending it once moves that player onto a cookie.
 */
export async function startSession(
	legacyToken: string | null = null,
	fetcher: typeof fetch = fetch
): Promise<SessionResponse> {
	const request: SessionRequest = legacyToken ? { legacy_token: legacyToken } : {};
	const value = await body(
		await fetcher('/api/session', {
			method: 'POST',
			credentials: 'same-origin',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify(request)
		})
	);
	if (!isRecord(value) || typeof value.player_id !== 'string' || typeof value.name !== 'string') {
		throw new ApiError('Unexpected /api/session response', 200);
	}
	return value as unknown as SessionResponse;
}

// Accounts (P11.1)

function isAccount(value: unknown): value is AccountResponse {
	return isRecord(value) && typeof value.name === 'string' && typeof value.signed_in === 'boolean';
}

/** Who this browser plays as: a guest, or an account signed in here. */
export async function fetchAccount(fetcher: typeof fetch = fetch): Promise<AccountResponse> {
	const value = await body(
		await fetcher('/api/account', { credentials: 'same-origin', cache: 'no-store' })
	);
	if (!isAccount(value)) throw new ApiError('Unexpected /api/account response', 200);
	return value;
}

/** Choose or change the account's username. */
export async function setUsername(
	username: string,
	fetcher: typeof fetch = fetch
): Promise<AccountResponse> {
	const request: UsernameRequest = { username };
	const value = await body(
		await fetcher('/api/account/username', {
			method: 'PUT',
			credentials: 'same-origin',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify(request)
		})
	);
	if (!isAccount(value)) throw new ApiError('Unexpected /api/account/username response', 200);
	return value;
}

/** Sign this browser out, and every other device too with `everywhere`. */
export async function signOut(everywhere = false, fetcher: typeof fetch = fetch): Promise<void> {
	const request: SignOutRequest = { everywhere };
	const response = await fetcher('/api/account/sign-out', {
		method: 'POST',
		credentials: 'same-origin',
		headers: { 'Content-Type': 'application/json' },
		body: JSON.stringify(request)
	});
	if (!response.ok) await body(response);
}

/** Where a link to sign in with Google goes, coming back to `returnTo` on this site. */
export function googleSignInHref(returnTo = '/profile'): string {
	return `/api/auth/google/start?return=${encodeURIComponent(returnTo)}`;
}

/**
 * Delete this browser's guest and their data (P5D.11). The server clears the session
 * cookie; the next request makes a new guest.
 */
export async function deleteGuest(fetcher: typeof fetch = fetch): Promise<DeleteGuestResponse> {
	const request: DeleteGuestRequest = { confirm: true };
	const value = await body(
		await fetcher('/api/guest', {
			method: 'DELETE',
			credentials: 'same-origin',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify(request)
		})
	);
	if (!isRecord(value) || typeof value.erased !== 'boolean') {
		throw new ApiError('Unexpected /api/guest response', 200);
	}
	return value as unknown as DeleteGuestResponse;
}

/** Start a table with bots; the session's player takes seat 0. */
export async function createTable(
	request: NewTableRequest,
	fetcher: typeof fetch = fetch
): Promise<NewTableResponse> {
	const value = await body(
		await fetcher('/api/tables', {
			method: 'POST',
			credentials: 'same-origin',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify(request)
		})
	);
	if (!isRecord(value) || typeof value.table_id !== 'string') {
		throw new ApiError('Unexpected /api/tables response', 201);
	}
	return value as unknown as NewTableResponse;
}

/**
 * The player's practice table (P6.0b): heads-up against a labelled bot with
 * practice chips, whatever the wallet holds. Asking again returns the same table.
 * `bot` chooses the opponent (P5.7a): RiverMind Easy at a new table when left
 * out, and at a table already running, a change of bot once its hand ends.
 */
export async function startPractice(
	fetcher: typeof fetch = fetch,
	bot: string | null = null
): Promise<PracticeResponse> {
	const init: RequestInit = { method: 'POST', credentials: 'same-origin' };
	if (bot !== null) {
		init.headers = { 'content-type': 'application/json' };
		init.body = JSON.stringify({ bot });
	}
	const value = await body(await fetcher('/api/practice', init));
	if (!isRecord(value) || typeof value.table_id !== 'string' || typeof value.seat !== 'number') {
		throw new ApiError('Unexpected /api/practice response', 200);
	}
	return value as unknown as PracticeResponse;
}

/**
 * Start a set-up practice hand from a replay decision ("Play it again from here",
 * P8.6) or a focused basic-strategy drill (P10.6). Never touches the wallet.
 */
export async function startPracticeSetup(
	request: PracticeSetupRequest,
	fetcher: typeof fetch = fetch
): Promise<PracticeResponse> {
	const value = await post('/api/practice/setup', request, fetcher);
	if (!isRecord(value) || typeof value.table_id !== 'string' || typeof value.seat !== 'number') {
		throw new ApiError('Unexpected /api/practice/setup response', 200);
	}
	return value as unknown as PracticeResponse;
}

/** Live practice-only strategy coaching (hint or post-action feedback, P10.6). */
export async function fetchPracticeCoach(
	tableId: string,
	actionIndex: number | null = null,
	fetcher: typeof fetch = fetch
): Promise<CoachAdvice> {
	const payload: PracticeCoachRequest =
		actionIndex === null ? { table_id: tableId } : { table_id: tableId, action_index: actionIndex };
	const value = await post('/api/practice/coach', payload, fetcher);
	if (!isRecord(value) || !Array.isArray(value.principles)) {
		throw new ApiError('Unexpected /api/practice/coach response', 200);
	}
	return value as unknown as CoachAdvice;
}

/** Post-hand strategy coaching for the guest's own decisions in a finished hand (P8.6, P10.6). */
export async function fetchHandCoach(
	handId: string,
	actionIndex: number | null = null,
	fetcher: typeof fetch = fetch
): Promise<HandCoachResponse> {
	const query = actionIndex === null ? '' : `?action=${encodeURIComponent(String(actionIndex))}`;
	const value = await body(
		await fetcher(`/api/hands/${encodeURIComponent(handId)}/coach${query}`, {
			credentials: 'same-origin'
		})
	);
	if (!isRecord(value) || !Array.isArray(value.decisions)) {
		throw new ApiError('Unexpected /api/hands/coach response', 200);
	}
	return value as unknown as HandCoachResponse;
}

/** The session's play-chip balance and its newest ledger entries. */
export async function fetchWallet(fetcher: typeof fetch = fetch): Promise<WalletResponse> {
	const value = await body(await fetcher('/api/wallet', { credentials: 'same-origin' }));
	if (!isRecord(value) || typeof value.balance !== 'number' || !Array.isArray(value.entries)) {
		throw new ApiError('Unexpected /api/wallet response', 200);
	}
	return value as unknown as WalletResponse;
}

/** Claim the daily bonus or a bust reload (P11.2): free play chips, never bought. */
export async function claimReload(
	kind: ReloadKind,
	fetcher: typeof fetch = fetch
): Promise<WalletResponse> {
	const request: ReloadRequest = { kind };
	const value = await body(
		await fetcher('/api/wallet/reload', {
			method: 'POST',
			credentials: 'same-origin',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify(request)
		})
	);
	if (!isRecord(value) || typeof value.balance !== 'number' || !Array.isArray(value.reloads)) {
		throw new ApiError('Unexpected /api/wallet/reload response', 200);
	}
	return value as unknown as WalletResponse;
}

/** The lobby's filters (P4.3). Unset filters match every table. */
export interface TableFilters {
	seats?: number | null;
	big_blind?: number | null;
	/** Only tables with a seat to take. */
	open?: boolean;
}

function isSummary(value: unknown): value is TableSummary {
	return isRecord(value) && typeof value.table_id === 'string' && typeof value.people === 'number';
}

/** The public tables, and private ones this player is at, most people first. */
export async function listTables(
	filters: TableFilters = {},
	fetcher: typeof fetch = fetch
): Promise<TableSummary[]> {
	const query = new URLSearchParams();
	if (filters.seats) query.set('seats', String(filters.seats));
	if (filters.big_blind) query.set('big_blind', String(filters.big_blind));
	if (filters.open) query.set('open', 'true');
	const search = query.size ? `?${query}` : '';
	const value = await body(await fetcher(`/api/tables${search}`, { credentials: 'same-origin' }));
	const tables = isRecord(value) ? (value as Partial<TableListResponse>).tables : undefined;
	if (!Array.isArray(tables) || !tables.every(isSummary)) {
		throw new ApiError('Unexpected /api/tables response', 200);
	}
	return tables;
}

/** The private table an invite code opens. */
export async function fetchInvite(
	code: string,
	fetcher: typeof fetch = fetch
): Promise<TableSummary> {
	const value = await body(
		await fetcher(`/api/invites/${encodeURIComponent(code)}`, { credentials: 'same-origin' })
	);
	if (!isSummary(value)) throw new ApiError('Unexpected /api/invites response', 200);
	return value;
}

function isSeat(value: unknown): value is SeatResponse {
	return isRecord(value) && typeof value.table_id === 'string' && typeof value.seated === 'boolean';
}

async function post(path: string, request: unknown, fetcher: typeof fetch): Promise<unknown> {
	return body(
		await fetcher(path, {
			method: 'POST',
			credentials: 'same-origin',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify(request)
		})
	);
}

/** Hold a seat at a table and, unless `hold_only`, buy in and sit in it. */
export async function takeSeat(
	tableId: string,
	request: SeatRequest,
	fetcher: typeof fetch = fetch
): Promise<SeatResponse> {
	const value = await post(`/api/tables/${encodeURIComponent(tableId)}/seat`, request, fetcher);
	if (!isSeat(value)) throw new ApiError('Unexpected seat response', 200);
	return value;
}

/** A seat at the busiest matching table, or a new table with bots. */
export async function quickSeat(
	request: QuickSeatRequest,
	fetcher: typeof fetch = fetch
): Promise<SeatResponse> {
	const value = await post('/api/quick-seat', request, fetcher);
	if (!isSeat(value)) throw new ApiError('Unexpected /api/quick-seat response', 200);
	return value;
}

export async function joinWaitlist(
	tableId: string,
	invite: string | null = null,
	fetcher: typeof fetch = fetch
): Promise<WaitlistResponse> {
	const value = await post(
		`/api/tables/${encodeURIComponent(tableId)}/waitlist`,
		invite ? { invite } : {},
		fetcher
	);
	if (!isRecord(value) || typeof value.position !== 'number') {
		throw new ApiError('Unexpected waitlist response', 200);
	}
	return value as unknown as WaitlistResponse;
}

async function remove(path: string, fetcher: typeof fetch): Promise<void> {
	const response = await fetcher(path, { method: 'DELETE', credentials: 'same-origin' });
	if (!response.ok) await body(response);
}

export function leaveWaitlist(tableId: string, fetcher: typeof fetch = fetch): Promise<void> {
	return remove(`/api/tables/${encodeURIComponent(tableId)}/waitlist`, fetcher);
}

/** Give up a held seat. */
export function giveUpSeat(tableId: string, fetcher: typeof fetch = fetch): Promise<void> {
	return remove(`/api/tables/${encodeURIComponent(tableId)}/seat`, fetcher);
}

// Safety (P4.5): reports, mutes and blocks, by the seat a person sits in.

/** Report the person in a seat for review. Resolves to false if the same report was already made today. */
export async function reportSeat(
	tableId: string,
	seat: number,
	reason: ReportReason,
	fetcher: typeof fetch = fetch
): Promise<boolean> {
	const value = await post('/api/reports', { table_id: tableId, seat, reason }, fetcher);
	if (!isRecord(value) || typeof value.recorded !== 'boolean') {
		throw new ApiError('Unexpected /api/reports response', 201);
	}
	return (value as unknown as ReportResponse).recorded;
}

function relationList(value: unknown, path: string): RelationsResponse['players'] {
	const players = isRecord(value) ? (value as Partial<RelationsResponse>).players : undefined;
	if (!Array.isArray(players)) throw new ApiError(`Unexpected ${path} response`, 200);
	return players;
}

/** Everyone this player muted or blocked. */
export async function fetchRelations(
	fetcher: typeof fetch = fetch
): Promise<RelationsResponse['players']> {
	const value = await body(await fetcher('/api/relations', { credentials: 'same-origin' }));
	return relationList(value, '/api/relations');
}

/** Mute or block the person in a seat. */
export async function setRelation(
	tableId: string,
	seat: number,
	kind: RelationKind,
	fetcher: typeof fetch = fetch
): Promise<RelationsResponse['players']> {
	const value = await body(
		await fetcher('/api/relations', {
			method: 'PUT',
			credentials: 'same-origin',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify({ table_id: tableId, seat, kind })
		})
	);
	return relationList(value, '/api/relations');
}

/** Unmute or unblock someone, by their public reference. */
export async function removeRelation(
	ref: string,
	fetcher: typeof fetch = fetch
): Promise<RelationsResponse['players']> {
	const value = await body(
		await fetcher(`/api/relations/${encodeURIComponent(ref)}`, {
			method: 'DELETE',
			credentials: 'same-origin'
		})
	);
	return relationList(value, '/api/relations');
}

// Hand histories (P4.6): the hands this player was dealt into.

/** This player's finished hands, newest first; `before` (a hand id) asks for the next page. */
/** The guest's competitive stats (P6.2, P15.2). */
export async function fetchStats(
	fetcher: typeof fetch = fetch,
	filters: Partial<AnalyticsFilters> = {}
): Promise<StatsResponse> {
	const query = analyticsFilterParams(filters);
	const suffix = query.size ? `?${query}` : '';
	const value = await body(await fetcher(`/api/stats${suffix}`, { credentials: 'same-origin' }));
	if (!isRecord(value) || typeof value.hands !== 'number' || typeof value.net !== 'number') {
		throw new ApiError('Unexpected /api/stats response', 200);
	}
	return value as unknown as StatsResponse;
}

/** The deeper figures (P11.3, P15.2), from the same hands as the stats. */
export async function fetchAnalytics(
	fetcher: typeof fetch = fetch,
	filters: Partial<AnalyticsFilters> = {}
): Promise<ExtendedAnalyticsResponse> {
	const query = analyticsFilterParams(filters);
	const suffix = query.size ? `?${query}` : '';
	const value = await body(
		await fetcher(`/api/analytics${suffix}`, { credentials: 'same-origin' })
	);
	if (!isRecord(value) || !isRecord(value.stats) || !Array.isArray(value.graph)) {
		throw new ApiError('Unexpected /api/analytics response', 200);
	}
	return value as unknown as ExtendedAnalyticsResponse;
}

/** A page of a leaderboard (P11.3). */
export async function fetchLeaderboard(
	period: LeaderboardPeriod,
	rank: LeaderboardRank,
	page = 1,
	fetcher: typeof fetch = fetch
): Promise<LeaderboardResponse> {
	const query = new URLSearchParams({ period, rank, page: String(page) });
	const value = await body(
		await fetcher(`/api/leaderboard?${query}`, { credentials: 'same-origin' })
	);
	if (!isRecord(value) || !Array.isArray(value.entries) || !isRecord(value.you)) {
		throw new ApiError('Unexpected /api/leaderboard response', 200);
	}
	return value as unknown as LeaderboardResponse;
}

/** Show or hide the account on the leaderboards and its profile (P11.3). */
export async function setListed(
	listed: boolean,
	fetcher: typeof fetch = fetch
): Promise<AccountResponse> {
	const request: ListedRequest = { listed };
	const value = await body(
		await fetcher('/api/account/listed', {
			method: 'PUT',
			credentials: 'same-origin',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify(request)
		})
	);
	if (!isAccount(value)) throw new ApiError('Unexpected /api/account/listed response', 200);
	return value;
}

/** Friend entry extended with optional public `table_id` (P14.2). */
export interface FriendWithTable extends Friend {
	table_id?: string | null;
}

/** Friends response extended with `table_id` per friend (P14.2). */
export interface ExtendedFriendsResponse extends FriendsResponse {
	friends: FriendWithTable[];
}

function isFriends(value: unknown): value is ExtendedFriendsResponse {
	return isRecord(value) && Array.isArray(value.friends) && Array.isArray(value.invites);
}

async function friendsCall(
	path: string,
	method: string,
	request?: unknown,
	fetcher: typeof fetch = fetch
): Promise<ExtendedFriendsResponse> {
	const value = await body(
		await fetcher(path, {
			method,
			credentials: 'same-origin',
			...(request !== undefined && {
				headers: { 'Content-Type': 'application/json' },
				body: JSON.stringify(request)
			})
		})
	);
	if (!isFriends(value)) throw new ApiError(`Unexpected ${path} response`, 200);
	return value;
}

/** Friends, requests and invites to tables (P11.4, P14.2). */
export function fetchFriends(fetcher: typeof fetch = fetch): Promise<ExtendedFriendsResponse> {
	return friendsCall('/api/friends', 'GET', undefined, fetcher);
}

/** Ask someone to be friends by their username, or accept their request. */
export function askFriend(
	username: string,
	fetcher: typeof fetch = fetch
): Promise<ExtendedFriendsResponse> {
	const request: FriendRequest = { username };
	return friendsCall('/api/friends', 'POST', request, fetcher);
}

/** One-tap friend request by seat public reference (P14.2). */
export function askFriendByRef(
	ref: string,
	fetcher: typeof fetch = fetch
): Promise<ExtendedFriendsResponse> {
	return friendsCall('/api/friends', 'POST', { ref }, fetcher);
}

export function acceptFriend(
	ref: string,
	fetcher: typeof fetch = fetch
): Promise<ExtendedFriendsResponse> {
	return friendsCall(`/api/friends/${encodeURIComponent(ref)}/accept`, 'POST', undefined, fetcher);
}

/** Decline a request, cancel one, or stop being friends. */
export function removeFriend(
	ref: string,
	fetcher: typeof fetch = fetch
): Promise<ExtendedFriendsResponse> {
	return friendsCall(`/api/friends/${encodeURIComponent(ref)}`, 'DELETE', undefined, fetcher);
}

export function dismissFriendInvite(
	code: string,
	fetcher: typeof fetch = fetch
): Promise<ExtendedFriendsResponse> {
	return friendsCall(
		`/api/friends/invites/${encodeURIComponent(code)}`,
		'DELETE',
		undefined,
		fetcher
	);
}

// Private player notes & 6 color tags (P14.2, Q-4: visible ONLY to their author)

function parseNoteList(value: unknown, path: string): PlayerNoteRecord[] {
	const raw = isRecord(value) ? value.notes : undefined;
	if (!Array.isArray(raw)) throw new ApiError(`Unexpected ${path} response`, 200);
	const out: PlayerNoteRecord[] = [];
	for (const entry of raw) {
		const clean = sanitizeNoteRecord(entry);
		if (clean) out.push(clean);
	}
	return out;
}

/** List all private player notes authored by the current player (`GET /api/notes`). */
export async function fetchNotes(fetcher: typeof fetch = fetch): Promise<PlayerNoteRecord[]> {
	const value = await body(
		await fetcher('/api/notes', { credentials: 'same-origin', cache: 'no-store' })
	);
	return parseNoteList(value, '/api/notes');
}

/** Create, update or clear a private note & tag on `ref` (`PUT /api/notes/:ref`). */
export async function savePlayerNote(
	ref: string,
	tag: PlayerNoteTag | null,
	note: string,
	fetcher: typeof fetch = fetch
): Promise<PlayerNoteRecord | null> {
	const value = await body(
		await fetcher(`/api/notes/${encodeURIComponent(ref)}`, {
			method: 'PUT',
			credentials: 'same-origin',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify({ tag, note })
		})
	);
	if (!isRecord(value) || typeof value.ref !== 'string') {
		throw new ApiError('Unexpected /api/notes response', 200);
	}
	return sanitizeNoteRecord(value);
}

/** Delete a private note on `ref` (`DELETE /api/notes/:ref`). */
export function deletePlayerNote(ref: string, fetcher: typeof fetch = fetch): Promise<void> {
	return remove(`/api/notes/${encodeURIComponent(ref)}`, fetcher);
}

/** Bulk-import local guest notes after Google sign-in (`POST /api/notes/import`). */
export async function importPlayerNotes(
	notes: readonly NoteImportItem[],
	overwrite = false,
	fetcher: typeof fetch = fetch
): Promise<PlayerNoteRecord[]> {
	const value = await post('/api/notes/import', { notes: [...notes], overwrite }, fetcher);
	return parseNoteList(value, '/api/notes/import');
}

/** Invite a friend to a table the player is at. */
export async function inviteFriend(
	ref: string,
	tableId: string,
	fetcher: typeof fetch = fetch
): Promise<void> {
	const request: FriendInviteRequest = { table_id: tableId };
	const response = await fetcher(`/api/friends/${encodeURIComponent(ref)}/invite`, {
		method: 'POST',
		credentials: 'same-origin',
		headers: { 'Content-Type': 'application/json' },
		body: JSON.stringify(request)
	});
	if (!response.ok) await body(response);
}

/** A player's public profile (P11.4). */
export async function fetchProfile(
	username: string,
	fetcher: typeof fetch = fetch
): Promise<PublicProfile> {
	const value = await body(
		await fetcher(`/api/players/${encodeURIComponent(username)}`, { credentials: 'same-origin' })
	);
	if (!isRecord(value) || typeof value.name !== 'string') {
		throw new ApiError('Unexpected /api/players response', 200);
	}
	return value as unknown as PublicProfile;
}

export async function fetchHands(
	before: string | null = null,
	fetcher: typeof fetch = fetch,
	filters: Partial<HandStudioFilters> = {}
): Promise<HandStudioListResponse> {
	const query = handFilterParams(filters, { limit: 20, before });
	const value = await body(await fetcher(`/api/hands?${query}`, { credentials: 'same-origin' }));
	if (!isRecord(value) || !Array.isArray(value.hands) || typeof value.more !== 'boolean') {
		throw new ApiError('Unexpected /api/hands response', 200);
	}
	return value as unknown as HandStudioListResponse;
}

/** One hand this player played, with every card they may see (and optional private bookmark). */
export async function fetchHand(
	handId: string,
	fetcher: typeof fetch = fetch
): Promise<HandStudioDetail> {
	const value = await body(
		await fetcher(`/api/hands/${encodeURIComponent(handId)}`, { credentials: 'same-origin' })
	);
	if (!isRecord(value) || !isRecord(value.hand) || typeof value.text !== 'string') {
		throw new ApiError('Unexpected hand response', 200);
	}
	return value as unknown as HandStudioDetail;
}

/** Save or update a private study bookmark (tags and optional note) on a hand (P15.1). */
export async function saveHandBookmark(
	handId: string,
	tags: readonly string[],
	note: string,
	fetcher: typeof fetch = fetch
): Promise<HandBookmarkResponse> {
	const value = await post(
		`/api/hands/${encodeURIComponent(handId)}/bookmark`,
		{ tags: [...tags], note },
		fetcher
	);
	if (!isRecord(value) || !Array.isArray(value.tags) || typeof value.note !== 'string') {
		throw new ApiError('Unexpected bookmark response', 200);
	}
	return value as unknown as HandBookmarkResponse;
}

/** Remove a private study bookmark from a hand (P15.1). */
export function deleteHandBookmark(handId: string, fetcher: typeof fetch = fetch): Promise<void> {
	return remove(`/api/hands/${encodeURIComponent(handId)}/bookmark`, fetcher);
}

export interface HandExportDownload {
	text: string;
	filename: string;
	contentType: string;
}

function filenameFromDisposition(header: string | null, fallback: string): string {
	if (!header) return fallback;
	const match = /filename="([^"]+)"/.exec(header);
	return match?.[1] || fallback;
}

async function readExportResponse(
	response: Response,
	fallbackName: string
): Promise<HandExportDownload> {
	if (!response.ok) await body(response);
	const text = await response.text();
	return {
		text,
		filename: filenameFromDisposition(response.headers.get('content-disposition'), fallbackName),
		contentType: response.headers.get('content-type') ?? 'text/plain; charset=utf-8'
	};
}

/** Fetch a personal single-hand export in PokerStars, PHH or JSON format (P15.1). */
export async function fetchHandExport(
	handId: string,
	format: HandExportFormat,
	fetcher: typeof fetch = fetch
): Promise<HandExportDownload> {
	const query = new URLSearchParams({ format });
	const response = await fetcher(`/api/hands/${encodeURIComponent(handId)}/export?${query}`, {
		credentials: 'same-origin'
	});
	return readExportResponse(response, exportFilename(format, handId));
}

/** Fetch a personal filtered batch export in PokerStars, PHH or JSON format (P15.1). */
export async function fetchHandsBatchExport(
	format: HandExportFormat,
	filters: Partial<HandStudioFilters> = {},
	fetcher: typeof fetch = fetch,
	limit = 200
): Promise<HandExportDownload> {
	const query = handFilterParams(filters, { format, limit });
	const response = await fetcher(`/api/hands/export?${query}`, { credentials: 'same-origin' });
	return readExportResponse(response, exportFilename(format, null));
}

/**
 * The id of a hand the player played at a table: hand `handNo` there, or with
 * null their newest one. Null when they were not dealt into it, or it is older
 * than the last sixty hands they played anywhere.
 */
export async function findHand(
	tableId: string,
	handNo: number | null,
	fetcher: typeof fetch = fetch
): Promise<string | null> {
	let before: string | null = null;
	for (let page = 0; page < 3; page += 1) {
		const { hands, more } = await fetchHands(before, fetcher);
		for (const hand of hands) {
			if (hand.table_id !== tableId) continue;
			if (handNo === null || hand.hand_no === handNo) return hand.hand_id;
			// Newest first: past its number, the hand is not there.
			if (hand.hand_no < handNo) return null;
		}
		if (!more || hands.length === 0) return null;
		before = hands[hands.length - 1].hand_id;
	}
	return null;
}

/** Whether pages offer table voice here (P4C.6). */
export async function fetchVoiceOffer(fetcher: typeof fetch = fetch): Promise<boolean> {
	const value = await body(await fetcher('/api/voice'));
	return isRecord(value) && value.offered === true;
}

/** A voice token for the viewer's seat at a table (P4C.5), good once within a minute. */
export async function fetchVoiceToken(
	tableId: string,
	fetcher: typeof fetch = fetch
): Promise<VoiceTokenResponse> {
	const response = await fetcher(`/api/tables/${encodeURIComponent(tableId)}/voice`, {
		method: 'POST'
	});
	const value = await body(response);
	if (!isRecord(value) || typeof value.token !== 'string' || typeof value.url !== 'string') {
		throw new ApiError('The server did not give a voice token', 200);
	}
	return value as VoiceTokenResponse;
}

// Tournaments (P11.6)

/** Make a Sit-and-Go; the session's player takes a seat in it. */
export async function createTournament(
	request: NewTournamentRequest,
	fetcher: typeof fetch = fetch
): Promise<NewTableResponse> {
	const value = await post('/api/tournaments', request, fetcher);
	if (!isRecord(value) || typeof value.table_id !== 'string') {
		throw new ApiError('Unexpected /api/tournaments response', 201);
	}
	return value as unknown as NewTableResponse;
}

/** The tournaments to join or follow, and the player's own. */
export async function listTournaments(fetcher: typeof fetch = fetch): Promise<TableSummary[]> {
	const value = await body(await fetcher('/api/tournaments', { credentials: 'same-origin' }));
	const list = isRecord(value) ? (value as Partial<TournamentListResponse>).tournaments : undefined;
	if (!Array.isArray(list) || !list.every(isSummary)) {
		throw new ApiError('Unexpected /api/tournaments response', 200);
	}
	return list;
}

/** Take a seat in a tournament that is registering, paying its buy-in. */
export async function registerTournament(
	tableId: string,
	invite: string | null = null,
	fetcher: typeof fetch = fetch
): Promise<NewTableResponse> {
	const path = `/api/tournaments/${encodeURIComponent(tableId)}/register`;
	const value = await post(path, { invite }, fetcher);
	if (!isRecord(value) || typeof value.seat !== 'number') {
		throw new ApiError('Unexpected register response', 200);
	}
	return value as unknown as NewTableResponse;
}

/** Give up a seat in a tournament that has not started; the buy-in comes back. */
export async function unregisterTournament(
	tableId: string,
	fetcher: typeof fetch = fetch
): Promise<void> {
	await post(`/api/tournaments/${encodeURIComponent(tableId)}/unregister`, {}, fetcher);
}

/** The host starts a tournament early. */
export async function startTournament(
	tableId: string,
	fetcher: typeof fetch = fetch
): Promise<void> {
	await post(`/api/tournaments/${encodeURIComponent(tableId)}/start`, {}, fetcher);
}

/** The player's tournament finishes and record. */
export async function fetchTournamentHistory(
	fetcher: typeof fetch = fetch
): Promise<TournamentHistoryResponse> {
	const value = await body(
		await fetcher('/api/tournaments/history', { credentials: 'same-origin' })
	);
	if (!isRecord(value) || !Array.isArray(value.results) || !isRecord(value.trophies)) {
		throw new ApiError('Unexpected /api/tournaments/history response', 200);
	}
	return value as unknown as TournamentHistoryResponse;
}

/** The tournament leaderboard over a period. */
export async function fetchTournamentBoard(
	period: LeaderboardPeriod,
	fetcher: typeof fetch = fetch
): Promise<TournamentBoardResponse> {
	const value = await body(
		await fetcher(`/api/tournaments/leaderboard?period=${period}`, { credentials: 'same-origin' })
	);
	if (!isRecord(value) || !Array.isArray(value.entries)) {
		throw new ApiError('Unexpected /api/tournaments/leaderboard response', 200);
	}
	return value as unknown as TournamentBoardResponse;
}

// Push notifications (P11.5)

function isPushConfig(value: unknown): value is PushConfigResponse {
	return isRecord(value) && 'web_key' in value && isRecord(value.preferences);
}

/** What the server offers, and what this player chose. */
export async function fetchPush(fetcher: typeof fetch = fetch): Promise<PushConfigResponse> {
	const value = await body(await fetcher('/api/push', { credentials: 'same-origin' }));
	if (!isPushConfig(value)) throw new ApiError('Unexpected /api/push response', 200);
	return value;
}

export async function pushSubscribe(
	request: PushSubscribeRequest,
	fetcher: typeof fetch = fetch
): Promise<PushConfigResponse> {
	const value = await post('/api/push/subscriptions', request, fetcher);
	if (!isPushConfig(value)) throw new ApiError('Unexpected subscribe response', 201);
	return value;
}

export async function pushUnsubscribe(
	endpoint: string,
	fetcher: typeof fetch = fetch
): Promise<PushConfigResponse> {
	const value = await post('/api/push/unsubscribe', { endpoint }, fetcher);
	if (!isPushConfig(value)) throw new ApiError('Unexpected unsubscribe response', 200);
	return value;
}

export async function setPushPreferences(
	preferences: PushPreferences,
	fetcher: typeof fetch = fetch
): Promise<PushConfigResponse> {
	const value = await body(
		await fetcher('/api/push/preferences', {
			method: 'PUT',
			credentials: 'same-origin',
			headers: { 'Content-Type': 'application/json' },
			body: JSON.stringify(preferences)
		})
	);
	if (!isPushConfig(value)) throw new ApiError('Unexpected preferences response', 200);
	return value;
}
