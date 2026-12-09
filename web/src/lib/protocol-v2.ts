// The no-limit table protocol, version 2: every HTTP body and WebSocket message
// between the client and the table server. This file is the source of truth
// (P4B.5b); src/lib/server/api/protocol.ts checks what clients send against it.
// Until the Python server is removed (P4B.8), test/server/test_protocol_v2.py
// fails if its Pydantic models (rivermind/server/protocol.py) stop describing
// exactly these types, so change both together and keep this layout.

/** Protocol version 2. */

export interface ActMessage {
	type: 'act';
	table_id: string;
	/** The seq of the view acted on. */
	seq: number;
	action: ActionKind;
	/** The street total, for a bet or raise only. */
	amount?: number | null;
}

export type ActionKind = 'fold' | 'check' | 'call' | 'bet' | 'raise';

export interface ActionRecord {
	seat: number;
	street: Street;
	action: ActionKind;
	/** The seat's street total after the action. */
	to: number;
	/** Chips the action put in. */
	added: number;
	all_in: boolean;
}

/** The promoted model a trained bot plays, with the evaluation its label links to (D-7). */
export interface BotChampion {
	/** Its name in the model registry (docs/models.md). */
	name: string;
	/** The date it was promoted. */
	promoted: string;
	/** Training iterations. */
	iterations: number;
	/** The stacks the results were played at, in big blinds. */
	stack_bb: number;
	/** The promotion gate's matchups, for the strategy the site serves. */
	results: BotResult[];
	/** The table sizes this model plays, in a bot's `champions`; missing in `champion`. */
	seats?: number[] | null;
	/**
	 * The published report these results come from, as a path in the repository
	 * (`docs/evaluations/….md`), which has every input needed to rerun it (P5D.8).
	 * Missing from a server before it.
	 */
	report?: string | null;
}

export interface BotOption {
	kind: string;
	label: string;
	/** The table sizes this bot plays; every size when missing. */
	seats?: number[] | null;
	/** For a trained bot: the model it plays, the heads-up one when it has more than one. */
	champion?: BotChampion | null;
	/** For a trained bot with a model for more than one format (P5.7): each, with the table sizes it plays. */
	champions?: BotChampion[] | null;
}

/** One matchup of a trained bot's published evaluation. */
export interface BotResult {
	/** A bot kind, or `champion` for the champion this one replaced. */
	opponent: string;
	label: string;
	hands: number;
	/** Big blinds won per 100 hands. */
	bb_per_100: number;
	/** The two bounds of the 95% interval. */
	ci95: number[];
}

export interface Card {
	/** 2 to 10, then 11 to 14 for J, Q, K, A. */
	rank: number;
	suit: Suit;
}

/** Any message after the hello. */
export type ClientMessage =
	| JoinTableMessage
	| LeaveTableMessage
	| SitMessage
	| SitOutMessage
	| SitOutNextBbMessage
	| SitInMessage
	| RebuyMessage
	| SetAutoRebuyMessage
	| ActMessage
	| RefreshMessage
	| ReactMessage
	| ShowCardsMessage
	| MuckCardsMessage
	| VisibilityMessage
	| HostPauseMessage
	| HostBotMessage
	| HostKickMessage
	| RunItTwiceVoteMessage
	| RabbitHuntMessage;

/** Per-seat cash-table auto-top-up mode (P13.3). */
export type AutoRebuyMode = 'off' | 'below_threshold' | 'full_stack';

/** Per-seat cash-table auto-top-up configuration (P13.3). */
export interface AutoRebuyConfig {
	mode: AutoRebuyMode;
	/** Desired stack in chips to top up to (defaults to table max_buy_in). */
	target?: number | null;
	/** Trigger threshold in chips for `below_threshold` mode. */
	threshold?: number | null;
}

/** Per-board outcome in an opt-in private Run It Twice hand (P14.1, rule 14). */
export interface HandRunResult {
	board: Card[];
	pots: PotResult[];
	winnings: number[];
}

/** Active unanimous Run It Twice consent prompt during a pre-river all-in (P14.1). */
export interface RunItTwiceVote {
	/** Seats eligible to vote. */
	seats: number[];
	/** Seats that have already accepted. */
	accepted: number[];
	/** Whole seconds since the epoch when the prompt expires (defaults to single board). */
	deadline: number;
	/** True when the viewer is an eligible voter who has not yet voted. */
	can_vote: boolean;
}

/** Opt-in post-fold next-street board reveal on a private table (P14.1, rule 14.4). */
export interface RabbitHuntReveal {
	street: Street;
	cards: Card[];
}

/** A focused basic-strategy drill category (P10.6). */
export type DrillKind = 'preflop_open' | 'facing_3bet' | 'short_stack' | 'river_bluff_catch';

/** How a practice table's current hand was set up (P8.6, P10.6). */
export type SetupKind = 'replay' | 'drill';

/** Metadata for a set-up practice hand or focused drill (P8.6, P10.6). */
export interface PracticeSetup {
	kind: SetupKind;
	/** Short human-readable label, e.g. "Set-up hand" or "Preflop Opening & Limpers". */
	label: string;
	/** Set when `kind` is `drill`. */
	drill?: DrillKind | null;
	/** Set when `kind` is `replay`: the finished hand id this spot came from. */
	source_hand_id?: string | null;
	/** Set when `kind` is `replay`: the action index replayed from. */
	source_action_index?: number | null;
}

/** One action in a bot's strategy distribution for a decision (P8.6, P10.6). */
export interface CoachAction {
	action: ActionKind;
	/** Street total for a bet or raise, null for fold, check or call. */
	amount: number | null;
	/** Plain-English label, e.g. "Raise to 250" or "Fold". */
	label: string;
	/** Share of the time the bot takes this action (0 to 1). */
	probability: number;
}

/** What a trained champion plays at a decision, framed honestly as that bot's play (D-7). */
export interface CoachBotMix {
	/** Bot kind, e.g. "hard". */
	bot: string;
	/** Bot display name, e.g. "RiverMind Hard". */
	label: string;
	/** Champion name from the model registry. */
	champion: string;
	/** Repository path to the published evaluation (`docs/evaluations/….md`), or null. */
	report: string | null;
	/** Effective stack depths in big blinds this model was trained on. */
	trained_depths: number[];
	/** The trained depth tree/graph chosen for this decision. */
	depth_used: number;
	/** True when stacks, off-tree bet sizes, re-entry or bucket fallback make the mix approximate. */
	approximate: boolean;
	/** Plain-English notes explaining any approximation or caveat. */
	notes: string[];
	/** Action probabilities summing to 1, or empty when no trained strategy covers this spot. */
	actions: CoachAction[];
	/** Why `actions` is empty, when no trained strategy covers this spot. */
	unavailable_reason?: string | null;
}

/** Alignment between the player's action and the bot / basic strategy (never an infallible oracle, D-7). */
export type CoachRating = 'solid' | 'mixed' | 'unusual';

/** Comparison of a player's chosen action against RiverMind Hard and basic strategy (P10.6). */
export interface CoachVerdict {
	action: ActionKind;
	amount: number | null;
	label: string;
	rating: CoachRating;
	/** One-sentence plain-English comparison. */
	summary: string;
	/** Share of the time RiverMind Hard plays this action family, or null when unavailable. */
	chosen_probability: number | null;
}

/** Strategy coaching for one decision from the viewer's own cards and public actions alone (P8.6, P10.6). */
export interface CoachAdvice {
	/** Index in the hand's actions array, or null for a live pre-action hint. */
	action_index: number | null;
	street: Street;
	/** Viewer's table position, e.g. "Button (SB)", "Big Blind", "Cutoff". */
	position: string;
	/** Effective stack in big blinds. */
	effective_bb: number;
	pot: number;
	/** Chips required to call; 0 when checking is legal. */
	to_call: number;
	/** Pot odds required to call as a percentage (0 to 100), or null when `to_call` is 0. */
	pot_odds_pct: number | null;
	/** Post-flop hand strength against a random hand as a percentage (0 to 100), or null pre-flop. */
	equity_pct: number | null;
	/** Concise description of the viewer's hand, e.g. "AKs" or "top pair". */
	hand_label: string;
	/** Plain-English fundamental strategy points for this spot. */
	principles: string[];
	/** RiverMind Hard's strategy mix for this format, or null when no champion is loaded for this table size. */
	bot: CoachBotMix | null;
	/** Present when evaluating a decision the viewer already made. */
	verdict?: CoachVerdict | null;
}

/** `GET /api/hands/{hand_id}/coach`: coaching for the viewer's decisions in a finished hand (P8.6, P10.6). */
export interface HandCoachResponse {
	hand_id: string;
	/** True when "Play it again from here" is available for this hand (heads-up hands). */
	can_replay_from_here: boolean;
	/** Coaching entries for the viewer's own decisions, in action order. */
	decisions: CoachAdvice[];
}

/** `POST /api/practice/coach`: live practice-table coach request (practice tables only, P10.6). */
export interface PracticeCoachRequest {
	table_id: string;
	/** Action index in the current/last hand for post-action feedback; omit for a live turn hint. */
	action_index?: number | null;
}

/** `POST /api/practice/setup`: start a set-up practice hand from a replay decision or a focused drill (P8.6, P10.6). */
export interface PracticeSetupRequest {
	kind: SetupKind;
	/** Bot opponent (must play heads-up); defaults to RiverMind Hard when loaded, else RiverMind Easy. */
	bot?: string | null;
	/** Finished hand id (required when `kind` is `replay`). */
	hand_id?: string | null;
	/** Viewer's decision action index (required when `kind` is `replay`). */
	action_index?: number | null;
	/** Focused drill category (required when `kind` is `drill`). */
	drill?: DrillKind | null;
}

/** `GET /api/config`. */
export interface ConfigResponse {
	protocol: number;
	bots: BotOption[];
	seat_counts: number[];
	stakes: Stakes[];
	/** The preset reactions, in the order to offer them. */
	reactions: ReactionOption[];
	/** The chips `POST /api/practice` gives, and gives again whenever the guest runs out. */
	practice_stack?: number;
	/**
	 * The oldest build of the iPhone app (its `CFBundleVersion`) this server still
	 * serves (P5D.11). An older build asks to be updated instead of playing. Pages ignore it.
	 */
	oldest_app_build?: number;
	/**
	 * The sign-in providers this server offers (P11.1): `google`, and `apple` for the
	 * iPhone app (D-42), or none where no client is configured. Pages offer Google alone.
	 * Guests play without signing in either way.
	 */
	sign_in?: SignInProvider[];
	/** Play-chip buy-ins a Sit-and-Go may have, 0 (free) first (P11.6). */
	tournament_buy_ins?: number[];
	/** Level lengths a Sit-and-Go may have, in seconds (P11.6). */
	tournament_level_seconds?: number[];
	/** Field sizes a multi-table tournament may have (P11.6). */
	tournament_fields?: number[];
}

/** A way to sign in (P11.1). */
export type SignInProvider = 'google' | 'apple';

/**
 * A hand's deal, committed and opened (P7.9, `src/lib/deal.ts`): each leaf is the
 * SHA-256 of `rivermind-deal-v1:{place}:{card}:{salt}` for one of the deck's 52
 * places, and the commitment the SHA-256 of the 52 leaves joined by `:`, all hex.
 */
export interface DealProof {
	/** What the table showed while the hand was played. */
	commitment: string;
	leaves: string[];
	/** The places the viewer may see: their cards, the board dealt and the hands shown. */
	opened: DealOpening[];
}

/** One place of the deck, opened: its card, such as `As`, and its salt. */
export interface DealOpening {
	place: number;
	card: string;
	salt: string;
}

/** Stable codes clients branch on. */
export type ErrorCode = 'bad_request' | 'unauthorized' | 'stale' | 'illegal_action' | 'not_your_turn' | 'hand_over' | 'hand_in_progress' | 'unknown_table' | 'unknown_seat' | 'seat_taken' | 'already_seated' | 'not_seated' | 'bad_buy_in' | 'not_subscribed' | 'insufficient_chips' | 'rate_limited';

/** A refused message. The table and the view are unchanged. */
export interface ErrorMessage {
	type: 'error';
	code: ErrorCode;
	message: string;
	table_id: string | null;
}

/** What a `TableEvent` reports. The fields it sets are listed per kind. */
export type EventKind =
	| 'seated'
	| 'left'
	| 'leaving'
	| 'sat_out'
	| 'sitting_out_next'
	| 'sitting_out_next_bb'
	| 'sat_in'
	| 'rebuy_pending'
	| 'rebought'
	| 'rebuy_dropped'
	| 'auto_rebuy'
	| 'connected'
	| 'disconnected'
	| 'hand_started'
	| 'turn'
	| 'timed_out'
	| 'action'
	| 'board'
	| 'hand_ended'
	| 'reserved'
	| 'reservation_ended'
	| 'waitlist'
	| 'cards_shown'
	| 'cards_mucked'
	| 'level'
	| 'eliminated'
	| 'tournament_finished'
	| 'tournament_moved'
	| 'table_paused'
	| 'host_changed'
	| 'run_it_twice_prompt'
	| 'run_it_twice_vote'
	| 'run_it_twice_resolved'
	| 'rabbit_hunt';

/** `GET /api/hands/{hand_id}`: a hand the viewer played, with every card they may see. */
export interface HandDetail {
	hand: HandSummary;
	button: number;
	seats: HandSeat[];
	posts: Post[];
	actions: ActionRecord[];
	pots: PotResult[];
	uncalled: Uncalled | null;
	/** The readable hand history, as the viewer may see it. */
	text: string;
	/** The deal's proof (P7.9), for a hand dealt with a commitment. */
	deal?: DealProof | null;
	/** Second board when Run It Twice ran on a private table (P14.1). */
	second_board?: Card[] | null;
	/** Per-board breakdown when Run It Twice ran on a private table (P14.1). */
	runs?: HandRunResult[] | null;
}

/** The current hand, or the last one until the next starts. */
export interface HandInfo {
	hand_no: number;
	button: number;
	small_blind_seat: number;
	big_blind_seat: number;
	street: Street;
	board: Card[];
	/** Everything put in so far, including this street's bets. */
	pot: number;
	current_bet: number;
	to_act: number | null;
	posts: Post[];
	actions: ActionRecord[];
	/** Set once the hand is over. */
	result: HandResult | null;
	/** The deal's commitment (P7.9), for a hand dealt with one: see `DealProof`. */
	commitment?: string | null;
	/** Second board when Run It Twice ran on a private table (P14.1). */
	second_board?: Card[] | null;
	/** Active unanimous Run It Twice consent prompt during an all-in before the river (P14.1). */
	run_it_twice_vote?: RunItTwiceVote | null;
	/** Revealed next board street after an uncontested pre-river fold when Rabbit Hunting is enabled (P14.1). */
	rabbit_hunt?: RabbitHuntReveal | null;
}

/** `GET /api/hands`, with optional `limit` (1 to 50) and `before` (a hand id, for the next page). */
export interface HandListResponse {
	hands: HandSummary[];
	/** Whether older hands follow; ask again with `before` set to the last hand id. */
	more: boolean;
}

/**
 * `GET /api/stats` (P6.2): the guest's competitive stats, from the hands they were
 * dealt into at tables played for their wallet's chips. Practice hands never count.
 * The rates are percentages, or null before the first hand.
 */
export interface StatsResponse {
	/** Hands dealt into. */
	hands: number;
	/** Chips won less chips lost. */
	net: number;
	/** Voluntarily put chips in before the flop: the share of hands with a call, bet or raise. */
	vpip: number | null;
	/** Raised before the flop: the share of hands with a bet or raise. */
	pfr: number | null;
	/** Big blinds won per 100 hands, each hand counted at its own big blind. */
	bb_per_100: number | null;
	/** Practice hands, which the figures above leave out. */
	practice_hands: number;
}

/** Where a seat sat for a hand (P11.3): early, middle, the cutoff, the button and the blinds. */
export type Position = 'EP' | 'MP' | 'CO' | 'BTN' | 'SB' | 'BB';

/**
 * `GET /api/analytics` (P11.3): the guest's deeper figures, from the same wallet hands as
 * `GET /api/stats`, newest {@link StatsResponse} window first. Rates are percentages to
 * one decimal place, or null when nothing could count towards them yet.
 */
export interface AnalyticsResponse {
	/** The figures `GET /api/stats` gives, over the same hands. */
	stats: StatsResponse;
	/** Big blinds won, each hand at its own big blind, to one decimal place. */
	bb_won: number;
	/** Raised a single raise by someone else before the flop, of the chances to. */
	three_bet: number | null;
	/** Saw the flop, of the hands dealt into. */
	saw_flop: number | null;
	/** Went to showdown, of the hands that saw the flop. */
	wtsd: number | null;
	/** Won chips at showdown, of the showdowns. */
	wsd: number | null;
	/** Bets and raises for each call after the flop, to two decimal places; null with no calls. */
	af: number | null;
	/** The same figures by position, in the order early, middle, cutoff, button, small and big blind. */
	positions: PositionStats[];
	/** The flop, the turn and the river. */
	streets: StreetStats[];
	/** The largest pots won, largest first (at most five). */
	biggest_pots: BigPot[];
	streaks: Streaks;
	/** Every milestone, earned or not, in a fixed order. */
	badges: Badge[];
	/** Cumulative results, oldest hand first, starting at zero: at most a few hundred points. */
	graph: GraphPoint[];
}

export interface PositionStats {
	position: Position;
	hands: number;
	vpip: number | null;
	pfr: number | null;
	/** Chips won less chips lost from this position. */
	net: number;
	bb_per_100: number | null;
}

export type StatsStreet = 'flop' | 'turn' | 'river';

export interface StreetStats {
	street: StatsStreet;
	/** Hands that saw the street without folding before it. */
	seen: number;
	bets: number;
	calls: number;
	/** Bets and raises for each call on the street, to two decimal places; null with no calls. */
	af: number | null;
}

export interface BigPot {
	/** The hand, for `GET /api/hands/{hand_id}`. */
	hand_id: string;
	/** Every chip in its pots. */
	pot: number;
	/** What the guest won in it. */
	net: number;
	big_blind: number;
	/** When it ended, in seconds since the epoch. */
	at: number;
}

export interface Streaks {
	/** The most hands won in a row, and lost in a row (a hand broken even ends neither). */
	longest_won: number;
	longest_lost: number;
	/** The run the newest hands are on: won (positive) or lost (negative), 0 after an even hand. */
	current: number;
}

/** A play-money milestone (P11.3): fun to reach, worth nothing (D-1). */
export interface Badge {
	key: string;
	title: string;
	/** What earns it. */
	about: string;
	earned: boolean;
}

export interface GraphPoint {
	/** Hands played so far. */
	hand: number;
	/** Chips won less chips lost so far. */
	net: number;
	/** Big blinds won so far, to one decimal place. */
	bb: number;
}

export type LeaderboardPeriod = 'day' | 'week' | 'all';
export type LeaderboardRank = 'net' | 'bb';

/**
 * `GET /api/leaderboard?period=day|week|all&rank=net|bb&page=N` (P11.3): accounts ranked by
 * what play won them at wallet tables, over the last 24 hours, the last 7 days or all
 * time. Free chips never count (P11.2), nor practice hands; bots and guests are never
 * listed, nor an account that hid itself. A player needs `min_hands` in the period.
 */
export interface LeaderboardResponse {
	period: LeaderboardPeriod;
	rank: LeaderboardRank;
	min_hands: number;
	/** From 1. */
	page: number;
	pages: number;
	/** Players listed in all. */
	total: number;
	entries: LeaderboardEntry[];
	/** The asking player in the same period, listed or not. */
	you: LeaderboardYou;
}

export interface LeaderboardEntry {
	place: number;
	name: string;
	hands: number;
	net: number;
	bb_per_100: number | null;
	/** This is the asking player. */
	you: boolean;
}

export interface LeaderboardYou {
	/** The place when listed, otherwise null. */
	place: number | null;
	hands: number;
	net: number;
	bb_per_100: number | null;
	/**
	 * Why the player is not listed, in words, or null when they are: a guest, no username,
	 * hidden, or too few hands.
	 */
	unlisted: string | null;
}

/** `PUT /api/account/listed`: show or hide an account on leaderboards and its profile (P11.3). */
export interface ListedRequest {
	listed: boolean;
}

/** Where a friend is (P11.4): away, on the site, or seated at a table. */
export type Presence = 'offline' | 'online' | 'playing';

/** How two players stand (P11.4): from the asking player's side. */
export type FriendStatus = 'friends' | 'incoming' | 'outgoing';

/** One of the asking player's friends or requests (P11.4). */
export interface Friend {
	/** Their public reference, for `/api/friends/{ref}`. */
	ref: string;
	name: string;
	status: FriendStatus;
	/** When they became friends, or the request was made, in seconds since the epoch. */
	since: number;
	/** Where they are; null except for friends. */
	presence: Presence | null;
	/** The table they play at, when it is not private; otherwise null. */
	table_name: string | null;
}

/** A friend's invite to their table (P11.4), for `/?invite={code}` and `GET /api/invites/{code}`. */
export interface FriendInvite {
	code: string;
	/** The friend who sent it. */
	from: string;
	table: TableSummary;
	/** When it was sent and when it lapses, in seconds since the epoch. */
	at: number;
	expires_at: number;
}

/**
 * `GET /api/friends` (P11.4): friends and requests, newest first, and invites to tables.
 * Only accounts with a username have friends; `unable` says why another cannot.
 */
export interface FriendsResponse {
	friends: Friend[];
	invites: FriendInvite[];
	/** Why this player cannot have friends yet, in words, or null when they can. */
	unable: string | null;
}

/** `POST /api/friends`: ask someone to be friends by their username, or accept their request. */
export interface FriendRequest {
	username: string;
}

/** `POST /api/friends/{ref}/invite`: invite a friend to a table the player is at. */
export interface FriendInviteRequest {
	table_id: string;
}

/** The figures a profile shows (P11.4): from the same wallet hands as `GET /api/stats`. */
export interface ProfileStats {
	hands: number;
	vpip: number | null;
	pfr: number | null;
	bb_per_100: number | null;
}

/**
 * `GET /api/players/{username}` (P11.4): a player's public profile. An account that hid
 * itself shows only its name to anyone but its friends and itself.
 */
export interface PublicProfile {
	name: string;
	/** Their public reference, for `/api/friends/{ref}`. */
	ref: string;
	/** When the account was made, in seconds since the epoch; null when hidden. */
	since: number | null;
	listed: boolean;
	stats: ProfileStats | null;
	/** The milestones they have earned. */
	badges: Badge[];
	/** How the asking player stands with them; null for the player themself. */
	relation: FriendStatus | null;
	/** Whether this is the asking player. */
	you: boolean;
	/** Wallet hands both were dealt into, and tables those were at; zero for the player themself. */
	mutual_hands: number;
	mutual_tables: number;
	/** Their tournament record (P11.6); null when hidden, absent before P11.6. */
	trophies?: TournamentTrophies | null;
}

export interface HandResult {
	pots: PotResult[];
	/** An uncalled bet returned before the pots were formed. */
	uncalled: Uncalled | null;
	/** False when everyone else folded. */
	showdown: boolean;
	/** Seats whose cards were shown, in showing order. */
	shown: number[];
	/** Seats that mucked without showing. */
	mucked: number[];
	/** Chips won from the pots per seat. */
	winnings: number[];
	/** Chips won or lost in the hand per seat (0 for seats not dealt in). */
	net: number[];
	/** Per-board breakdown when Run It Twice ran on a private table (P14.1). */
	runs?: HandRunResult[] | null;
}

/** A seat dealt into the hand. Cards are set only for the viewer and for hands shown at showdown. */
export interface HandSeat {
	seat: number;
	name: string;
	kind: SeatKind;
	bot: string | null;
	you: boolean;
	cards: Card[] | null;
	shown: boolean;
	net: number;
}

/** A finished hand the viewer played, as the hand history lists it. */
export interface HandSummary {
	hand_id: string;
	table_id: string;
	table_name: string;
	hand_no: number;
	/** When the hand ended, in seconds since the epoch. */
	at: number;
	/** The viewer's seat. */
	seat: number;
	seat_count: number;
	small_blind: number;
	big_blind: number;
	/** The viewer's hole cards. */
	cards: Card[];
	board: Card[];
	/** Chips in the pots at the end. */
	pot: number;
	/** Chips the viewer won (positive) or lost. */
	net: number;
	showdown: boolean;
	/** Played with practice chips; left out of competitive stats. */
	practice?: boolean;
}

/** Must be the first message on a socket. */
export interface HelloMessage {
	type: 'hello';
	protocol: 2;
}

/** Any HTTP error response. */
export interface HttpError {
	detail: string;
}

/** Follow a table. Rejoining after a reconnect is the same message. */
export interface JoinTableMessage {
	type: 'join_table';
	table_id: string;
}

/** Stop following a table and give up the seat (at the end of the hand if in one). */
export interface LeaveTableMessage {
	type: 'leave_table';
	table_id: string;
}

/** One change to the wallet. */
export interface LedgerItem {
	kind: LedgerKind;
	/** Positive for chips paid in, negative for chips paid out. */
	amount: number;
	balance_after: number;
	table_id: string | null;
	/** Seconds since the epoch. */
	at: number;
}

/**
 * `reload_daily` and `reload_bust` are the free reloads of P11.2; `tourney_entry`,
 * `tourney_prize` and `tourney_refund` a tournament's play-chip entry, prize and entry
 * given back (P11.6). A client keeps unknown kinds.
 */
export type LedgerKind =
	| 'grant'
	| 'top_up'
	| 'buy_in'
	| 'rebuy'
	| 'cash_out'
	| 'refund'
	| 'reload_daily'
	| 'reload_bust'
	| 'tourney_entry'
	| 'tourney_prize'
	| 'tourney_refund';

export interface LeftTableMessage {
	type: 'left_table';
	table_id: string;
}

/** What the viewer may do now (rule 7.7). */
export interface Legal {
	can_fold: boolean;
	can_check: boolean;
	/** Chips a call adds; 0 when there is nothing to call. */
	call: number;
	raise_kind: RaiseKind | null;
	/** Smallest bet or raise, as a street total. */
	min_to: number;
	/** Largest bet or raise (all-in), as a street total. */
	max_to: number;
}

/** `POST /api/tables` with the session cookie. The player takes seat 0. */
export interface NewTableRequest {
	seats?: number;
	/** The kind of bot in every other seat, which gives up its seat when a person wants it; null leaves the seats for people. */
	bots?: string | null;
	/** One of the config's stakes (or custom 2..10000 on private tables, P14.1). */
	big_blind?: number;
	/** Defaults to as much of the maximum as the wallet holds. */
	buy_in?: number | null;
	/** Unlisted; people join with the invite code. */
	private?: boolean;
	/** Optional custom name for a private table (profanity-filtered, P14.1). */
	name?: string | null;
	/** Optional custom small blind for a private table (P14.1). */
	small_blind?: number | null;
	/** Optional per-hand ante in chips (P13.3, P14.1). */
	ante?: number | null;
	/** Buy-in depth tier in big blinds: 100 (40–100 BB) or 200 (40–200 BB) on public; 40–200 on private (P13.3, P14.1). */
	max_buy_in_bb?: number | null;
	/** Custom action clock in seconds (15, 20, 30, 45, 60) on private tables only (P14.1). */
	action_seconds?: number | null;
	/** Custom time bank in seconds (0, 30, 60) on private tables only (P14.1). */
	time_bank_seconds?: number | null;
	/** Per-seat bot mix for private tables (index 0 is host seat; null leaves a seat open for humans, P14.1). */
	seat_bots?: (string | null)[] | null;
	/** Opt-in unanimous Run It Twice house rule (private tables only, D-41, P14.1). */
	allow_run_it_twice?: boolean | null;
	/** Opt-in post-fold Rabbit Hunting house rule (private tables only, D-41, P14.1). */
	allow_rabbit_hunt?: boolean | null;
}

/** `POST /api/tables`, status 201. */
export interface NewTableResponse {
	table_id: string;
	seat: number;
	/** A private table's invite code. */
	invite?: string | null;
}

export interface Post {
	seat: number;
	kind: PostKind;
	amount: number;
	all_in: boolean;
}

export type PostKind = 'ante' | 'small_blind' | 'big_blind';

export interface PotResult {
	amount: number;
	eligible: number[];
	winners: number[];
	/** Chips each winner took, in the order of winners. */
	shares: number[];
}

/** `POST /api/practice`, with an optional body. */
export interface PracticeRequest {
	/** The bot to practise against, one that plays two seats. Missing: the table's bot, or RiverMind Easy at a new table. */
	bot?: string | null;
}

/**
 * `POST /api/practice`: the guest's practice table, heads-up against a labelled bot (P6.0b).
 *
 * The guest sits with a practice stack that never comes from or goes back to the wallet.
 * Asking again while seated there returns the same table. Asking for another bot
 * changes the opponent, at once between hands and otherwise when the hand ends (P5.7a).
 */
export interface PracticeResponse {
	table_id: string;
	seat: number;
	/** False when the guest's practice table was already running. */
	created: boolean;
	/** The kind of bot in the other seat. */
	bot: string;
	/** The practice stack, given again whenever the guest runs out. */
	stack: number;
	/** The kind that takes the bot's seat when the hand in progress ends. */
	next_bot?: string | null;
	/** Present when the practice table started as a set-up hand or focused drill (P8.6, P10.6). */
	setup?: PracticeSetup | null;
}

/** `POST /api/quick-seat`: a seat at the busiest matching public table, or a new table with bots. */
export interface QuickSeatRequest {
	seats?: number | null;
	big_blind?: number | null;
	/** Defaults to as much of the maximum as the wallet holds. */
	buy_in?: number | null;
}

export type RaiseKind = 'bet' | 'raise';

/** A preset reaction from a seated person (P4.5). */
export interface ReactMessage {
	type: 'react';
	table_id: string;
	reaction: Reaction;
}

/** Preset reactions (Q-4: no free-text chat in 1.0). */
export type Reaction = 'hello' | 'nice_hand' | 'well_played' | 'good_game' | 'unlucky' | 'thanks' | 'wow' | 'thinking';

/** A seated person's reaction, not sent to anyone who muted or blocked them. */
export interface ReactionMessage {
	type: 'reaction';
	table_id: string;
	seat: number;
	name: string;
	ref: string;
	reaction: Reaction;
	text: string;
}

export interface ReactionOption {
	kind: Reaction;
	text: string;
}

export interface RebuyMessage {
	type: 'rebuy';
	table_id: string;
	amount: number;
}

/** Configure automatic between-hand cash-table top-up from the play-chip wallet (P13.3). */
export interface SetAutoRebuyMessage {
	type: 'set_auto_rebuy';
	table_id: string;
	mode: AutoRebuyMode;
	/** Target stack in chips (defaults to table max_buy_in). */
	target?: number | null;
	/** Trigger threshold in chips for `below_threshold` mode (defaults to table min_buy_in). */
	threshold?: number | null;
}

/** Private table host command: pause or resume dealing between hands (P14.1). */
export interface HostPauseMessage {
	type: 'host_pause';
	table_id: string;
	paused: boolean;
}

/** Private table host command: add, swap, or remove (null) a bot in a seat (P14.1). */
export interface HostBotMessage {
	type: 'host_bot';
	table_id: string;
	seat: number;
	bot: string | null;
}

/** Private table host command: remove a seated player cleanly (P14.1). */
export interface HostKickMessage {
	type: 'host_kick';
	table_id: string;
	seat: number;
}

/** Vote to accept or decline running it twice during an all-in prompt on a private table (P14.1). */
export interface RunItTwiceVoteMessage {
	type: 'run_it_twice_vote';
	table_id: string;
	accept: boolean;
}

/** Reveal the next board street after an uncontested pre-river fold on a private table (P14.1). */
export interface RabbitHuntMessage {
	type: 'rabbit_hunt';
	table_id: string;
}

export interface RefreshMessage {
	type: 'refresh';
	table_id: string;
}

/** Voluntarily reveal your mucked or uncontested winning hand after the hand ends (P8.1). */
export interface ShowCardsMessage {
	type: 'show_cards';
	table_id: string;
}

/** Explicitly muck (keep hidden) your hand after the hand ends, dismissing the show prompt (P8.1). */
export interface MuckCardsMessage {
	type: 'muck_cards';
	table_id: string;
}

/**
 * Whether the page or app is on screen (P11.5): a player whose every socket at a table
 * says it is not gets a push notification when about 10 seconds of their turn are left.
 * Optional to send; a client that never sends it counts as on screen while connected.
 */
export interface VisibilityMessage {
	type: 'visibility';
	table_id: string;
	visible: boolean;
}

export interface RelationItem {
	ref: string;
	name: string;
	kind: RelationKind;
}

export type RelationKind = 'mute' | 'block';

/** `PUT /api/relations`: mute or block the person in a seat. */
export interface RelationRequest {
	table_id: string;
	seat: number;
	kind: RelationKind;
}

/** `GET /api/relations`, and `PUT` and `DELETE /api/relations/{ref}`: everyone the viewer muted or blocked. */
export interface RelationsResponse {
	players: RelationItem[];
}

/** `voice` is something said in table voice (P4C.8), of which no recording exists. */
export type ReportReason = 'handle' | 'abuse' | 'collusion' | 'other' | 'voice';

/** `POST /api/reports`: report the person in a seat, for review. */
export interface ReportRequest {
	table_id: string;
	seat: number;
	reason: ReportReason;
}

/** `POST /api/reports`, status 201. */
export interface ReportResponse {
	/** False when the same report was already made today; it counts once. */
	recorded: boolean;
}

/** A seat held for a player while they buy in (rule 2.4). */
export interface SeatHold {
	seat: number;
	name: string;
	/** False while a bot plays out the hand before giving up the seat. */
	ready: boolean;
	/** When the hold runs out; null until it is ready. */
	until: number | null;
}

/** An occupied seat as the viewer may see it. */
export interface SeatInfo {
	seat: number;
	name: string;
	kind: SeatKind;
	/** A person's public reference, the same at every table, for mutes and blocks; null for bots. */
	ref: string | null;
	/** The bot kind for a bot seat (bots are always labelled). */
	bot: string | null;
	/** Chips behind right now. */
	stack: number;
	/** Chips put in on the current street. */
	bet: number;
	/** Dealt into the hand in progress and not folded. */
	in_hand: boolean;
	folded: boolean;
	all_in: boolean;
	sitting_out: boolean;
	leaving: boolean;
	connected: boolean;
	/** Holds cards in the hand in progress, shown or not. */
	has_cards: boolean;
	/** The viewer's own cards, or cards shown at showdown; null when hidden. */
	cards: Card[] | null;
	/** True after a hand ends when this seat mucked its hand unseen (P8.1). */
	mucked?: boolean;
	/** True when this cash seat is queued to sit out right before posting the next big blind (P13.1). */
	sit_out_next_bb?: boolean;
	/** True when this seat is the current host of a private home-game table (P14.1). */
	host?: boolean;
}

export type SeatKind = 'human' | 'bot';

/** `POST /api/tables/{table_id}/seat`: hold a seat and, unless `hold_only`, buy in and sit in it. */
export interface SeatRequest {
	/** A seat to take; by default the server picks one. */
	seat?: number | null;
	/** Defaults to as much of the maximum as the wallet holds. */
	buy_in?: number | null;
	/** Only hold the seat, to buy in later with a `sit` message. */
	hold_only?: boolean;
	/** Needed for a private table. */
	invite?: string | null;
}

/** `POST /api/tables/{table_id}/seat` and `POST /api/quick-seat`. */
export interface SeatResponse {
	table_id: string;
	seat: number;
	/** True when the player now sits at the table. */
	seated: boolean;
	/** When not seated: the held seat. Sit in it with a `sit` message once it is ready. */
	hold: SeatHold | null;
}

/** Any message the server sends. */
export type ServerMessage = WelcomeMessage | TableMessage | LeftTableMessage | TableClosedMessage | ReactionMessage | ErrorMessage;

/** `POST /api/session`, with an optional body. */
export interface SessionRequest {
	/** The bearer token a Phase 3 client kept, to move that player onto a session cookie. */
	legacy_token?: string | null;
}

/** `DELETE /api/guest`: delete this guest and their data (P5D.11). */
export interface DeleteGuestRequest {
	/** Must be true: a body that says so, so that nothing deletes a guest by accident. */
	confirm: boolean;
}

/**
 * `DELETE /api/guest`: the guest is deleted, and the session cookie is cleared. No session
 * opens as them again. Their data is gone at once, or, when a hand under way still holds
 * their seat, as soon as that hand ends and their chips are back.
 */
export interface DeleteGuestResponse {
	/** True when every trace is already gone; false while a hand under way still holds their seat. */
	erased: boolean;
}

/** `POST /api/session`: the player this browser is. The session itself is in an `HttpOnly` cookie. */
export interface SessionResponse {
	player_id: string;
	name: string;
	/** Whether this request made a new player. */
	created: boolean;
	/** Play chips in the wallet, after any grant or top-up this visit paid. */
	balance: number;
	/** Whether the player is an account, signed in on this device (P11.1). */
	signed_in?: boolean;
	/** The username they chose, which is also their `name`; null until they choose one (P11.1). */
	username?: string | null;
}

/**
 * `GET /api/account`: who this device plays as (P11.1). A guest has no account;
 * one who signs in keeps their guest's chips, hands and stats as their account's.
 */
export interface AccountResponse {
	/** The name others see: the username, or the guest's handle until one is chosen. */
	name: string;
	/** Whether this device is signed in to an account. */
	signed_in: boolean;
	/** How the account signs in; null for a guest. */
	provider: SignInProvider | null;
	/** When the account was made, in seconds since the epoch; null for a guest. */
	since: number | null;
	/** The chosen username, or null. */
	username: string | null;
	/**
	 * When the username may next change, in seconds since the epoch, or null when it may
	 * change now. A change of case alone is always allowed.
	 */
	username_change_at: number | null;
	/** The sign-in providers this server offers. */
	sign_in: SignInProvider[];
	/**
	 * Whether the account shows on the leaderboards and its profile to others (P11.3);
	 * absent before P11.3. A guest is never listed.
	 */
	listed?: boolean;
}

/** `PUT /api/account/username`: choose or change the username (P11.1). Only for an account. */
export interface UsernameRequest {
	/** 3 to 20 letters, digits and underscores, starting with a letter; unique whatever its case. */
	username: string;
}

/**
 * `POST /api/account/sign-out`: sign this device out (P11.1). The session cookie is cleared,
 * and the next `POST /api/session` makes a new guest. The account keeps everything.
 */
export interface SignOutRequest {
	/** Also end every other device's session of this account. */
	everywhere?: boolean;
}

/**
 * `POST /api/auth/app`: the app finishes a sign-in begun in a web authentication session
 * (P11.1). `code` came back on the app's callback URL; `verifier` is the secret whose
 * SHA-256 (base64url) the app sent as `app_challenge` to `/api/auth/google/start`. The
 * answer sets the session cookie of the account, and is the account.
 */
export interface AppSignInRequest {
	code: string;
	verifier: string;
}

/**
 * `POST /api/auth/apple`: the app signs in with Apple (D-42) with what Apple's sheet gave
 * it, asking for no name or email. `nonce` is the random string whose SHA-256 (hex) the
 * app put in its request to Apple; it is good for one sign-in. The answer sets the session
 * cookie of the account, and is the account, as `POST /api/auth/app`'s does.
 */
export interface AppleSignInRequest {
	identity_token: string;
	/** The one-time authorization code, redeemed to revoke the sign-in if the account is deleted. */
	authorization_code: string | null;
	nonce: string;
}

export interface SitInMessage {
	type: 'sit_in';
	table_id: string;
}

export interface SitMessage {
	type: 'sit';
	table_id: string;
	seat: number;
	buy_in: number;
}

export interface SitOutMessage {
	type: 'sit_out';
	table_id: string;
}

/** Toggle sitting out automatically right before posting the next big blind (P13.1, cash tables). */
export interface SitOutNextBbMessage {
	type: 'sit_out_next_bb';
	table_id: string;
	enabled: boolean;
}

export interface Stakes {
	small_blind: number;
	big_blind: number;
}

export type Street = 'pre-flop' | 'flop' | 'turn' | 'river';

export type Suit = 'spades' | 'hearts' | 'diamonds' | 'clubs';

export interface TableClosedMessage {
	type: 'table_closed';
	table_id: string;
	message: string;
}

/** A public change at a table. */
export interface TableEvent {
	/** Increases by one per event at a table. */
	seq: number;
	kind: EventKind;
	seat?: number | null;
	name?: string | null;
	amount?: number | null;
	added?: number | null;
	all_in?: boolean | null;
	action?: ActionKind | null;
	street?: Street | null;
	cards?: Card[] | null;
	reason?: string | null;
	hand_no?: number | null;
	count?: number | null;
}

/**
 * `GET /api/tables`, with optional filters `seats`, `big_blind` and `open` (only tables with a seat to take).
 *
 * Public tables, and private ones the viewer is at, most people first.
 */
export interface TableListResponse {
	tables: TableSummary[];
}

/** A table's view after a change, with the events since the last one sent. */
export interface TableMessage {
	type: 'table';
	table_id: string;
	view: TableView;
	events: TableEvent[];
}

export interface TableSettings {
	seat_count: number;
	small_blind: number;
	big_blind: number;
	ante: number;
	min_buy_in: number;
	max_buy_in: number;
	action_seconds: number;
	time_bank_seconds: number;
	/** Opt-in unanimous Run It Twice house rule enabled (private tables only, P14.1). */
	allow_run_it_twice?: boolean;
	/** Opt-in post-fold Rabbit Hunting house rule enabled (private tables only, P14.1). */
	allow_rabbit_hunt?: boolean;
}

/** A table as the lobby lists it. */
export interface TableSummary {
	table_id: string;
	name: string;
	seat_count: number;
	small_blind: number;
	big_blind: number;
	min_buy_in: number;
	max_buy_in: number;
	private: boolean;
	/** People seated. */
	people: number;
	/** Bots seated. */
	bots: number;
	/** Empty seats nobody holds. */
	free_seats: number;
	/** Bots' seats a person can claim; the bot leaves when its hand ends. */
	bot_seats: number;
	/** Seats held for players buying in. */
	holds: number;
	waitlist: number;
	/** Hands dealt so far. */
	hand_no: number;
	/** Whether the viewer has a seat here. */
	seated: boolean;
	/** The seat held for the viewer here, if any. */
	hold: SeatHold | null;
	/** The viewer's place on the waitlist here, from 1. */
	waitlist_position: number | null;
	/** Someone the viewer blocked, or who blocked the viewer, is seated here. */
	blocked: boolean;
	/** A tournament table's tournament (P11.6); absent at any other table. */
	tournament?: TournamentInfo | null;
	/** Optional per-hand ante in chips when non-zero (P13.3). */
	ante?: number;
}

/** Everything one player may see at a table. */
export interface TableView {
	table_id: string;
	name: string;
	/** The seq of the last event at the table. */
	seq: number;
	/** The server's clock when the view was made, for the timers. */
	server_time: number;
	settings: TableSettings;
	/** One entry per seat; null for an empty seat. */
	seats: (SeatInfo | null)[];
	hand: HandInfo | null;
	turn: Turn | null;
	you: You;
	private: boolean;
	/** A private table's invite code, for its people to share. */
	invite: string | null;
	holds: SeatHold[];
	/** Players waiting for a seat. */
	waitlist: number;
	/** A practice table (P6.0b): its chips are not from the wallet, and a player who runs out gets a fresh practice stack with a `rebuy` message. */
	practice?: boolean;
	/** Present when this practice table is playing a set-up hand or focused drill (P8.6, P10.6). */
	setup?: PracticeSetup | null;
	/** A tournament table's tournament (P11.6); absent at any other table. */
	tournament?: TournamentInfo | null;
	/** True when a private table host has paused dealing between hands (P14.1). */
	paused?: boolean;
}

/** The clock of the seat to act, in seconds since the epoch on the server. */
export interface Turn {
	seat: number;
	/** The seq of this turn's event; an act must carry at least this. */
	seq: number;
	started: number;
	/** When the action time runs out and the time bank starts. */
	deadline: number;
	/** When the seat is timed out. */
	final: number;
}

export interface Uncalled {
	seat: number;
	amount: number;
}

/** `POST /api/tables/{table_id}/waitlist`: wait for a seat at a full table. */
export interface WaitlistRequest {
	/** Needed for a private table. */
	invite?: string | null;
}

export interface WaitlistResponse {
	table_id: string;
	/** The player's place in line, from 1. */
	position: number;
}

/** `GET /api/wallet` with the session cookie: the balance and the newest entries first. */
export interface WalletResponse {
	balance: number;
	/** The play-money statement (D-1), to show with the chips. */
	notice: string;
	entries: LedgerItem[];
	/** What play has won or lost, apart from the free chips (P11.2; absent before it). */
	bankroll?: Bankroll;
	/** The daily bonus and the bust reload, and whether each is available now (P11.2; absent before it). */
	reloads?: ReloadOffer[];
}

/**
 * A player's bankroll (P11.2): the free chips since the starting grant kept apart from
 * what play won or lost.
 */
export interface Bankroll {
	/** Chips at wallet tables now: stacks, chips in a hand under way and waiting rebuys. */
	chips_in_play: number;
	starting_grant: number;
	/** Free chips since the starting grant: visit top-ups, daily bonuses and bust reloads. */
	reload_count: number;
	reloaded: number;
	/** `balance + chips_in_play - starting_grant - reloaded`: what play has won or lost. */
	net: number;
}

export type ReloadKind = 'daily' | 'bust';

/** A free reload of play chips (P11.2). Play money only (D-1): nothing is ever bought. */
export interface ReloadOffer {
	kind: ReloadKind;
	/** Whether it can be claimed now. */
	available: boolean;
	/** The chips it pays now; 0 when not available. */
	amount: number;
	/** Why it is not available, in words; null when it is. */
	reason: string | null;
	/** When it is next due, in seconds since the epoch, when that is a time; otherwise null. */
	next_at: number | null;
	/** Bust reloads left in the last 24 hours; null for the daily bonus. */
	left: number | null;
}

/** `POST /api/wallet/reload`: claim a reload. Answers with the wallet (`WalletResponse`). */
export interface ReloadRequest {
	kind: ReloadKind;
}

export interface WelcomeMessage {
	type: 'welcome';
	protocol: number;
	player_id: string;
	name: string;
}

export interface You {
	player_id: string;
	/** The viewer's seat, or null when not seated. */
	seat: number | null;
	/** The seat held for the viewer, if any. */
	hold: SeatHold | null;
	/** The viewer's place on the waitlist, from 1. */
	waitlist_position: number | null;
	/** Set when it is the viewer's turn. */
	legal: Legal | null;
	time_bank: number | null;
	pending_rebuy: number;
	sitting_out: boolean;
	sitting_out_next: boolean;
	/** True after a hand ends when the viewer may voluntarily reveal their hidden cards (P8.1). */
	can_show?: boolean;
	/** True after a hand ends when the viewer may explicitly muck and dismiss the show prompt (P8.1). */
	can_muck?: boolean;
	/** True when the viewer is queued to sit out right before posting the next big blind (P13.1). */
	sit_out_next_bb?: boolean;
	/** Active cash-table auto-top-up configuration for the viewer's seat (P13.3). */
	auto_rebuy?: AutoRebuyConfig | null;
	/** Elevated minimum buy-in for this viewer under the 30-minute public rat-holing guard (P13.3). */
	min_buy_in_for_you?: number | null;
	/** True when the viewer is the current host of this private home-game table (P14.1). */
	host?: boolean;
	/** True after an uncontested pre-river fold when the viewer may trigger Rabbit Hunting (P14.1). */
	can_rabbit_hunt?: boolean;
}

// Tournaments (P11.6): play-money Sit-and-Go tournaments, D-1. Chips at a tournament
// table are tournament chips; only the entry and the prize touch a wallet.

export type TournamentStatus = 'registering' | 'running' | 'finished' | 'cancelled';

/** Blinds and ante of a tournament level. */
export interface TournamentLevel {
	small_blind: number;
	big_blind: number;
	ante: number;
}

/** A place a player has taken. */
export interface TournamentPlace {
	/** 1 for the winner. */
	place: number;
	name: string;
	bot: boolean;
	/** Play chips won; 0 out of the money. */
	prize: number;
	/** Whether this is the viewer. */
	you: boolean;
}

/** A tournament as its table shows it and the lobby lists it (P11.6). */
export interface TournamentInfo {
	status: TournamentStatus;
	/** Play chips each person pays to enter; 0 for a free one, which pays no prize. */
	buy_in: number;
	start_stack: number;
	/** How long each level lasts, in seconds. */
	level_seconds: number;
	/** The level the blinds are at, from 1. */
	level: number;
	small_blind: number;
	big_blind: number;
	ante: number;
	/** The next level's blinds; null at the last level. */
	next: TournamentLevel | null;
	/** When the next level begins (from the next hand dealt after it), in seconds since the epoch. */
	next_level_at: number | null;
	started_at: number | null;
	finished_at: number | null;
	/** Seats at the table. */
	seats: number;
	/** People and bots seated while it registers, or everyone dealt in at the start. */
	entrants: number;
	/** Players still in. */
	left: number;
	/** The prize pool in play chips: the buy-in times the entrants. */
	pool: number;
	/** The prize for each paid place, first place first. */
	payouts: number[];
	/** The places taken so far, first place first. */
	places: TournamentPlace[];
	/** Whether the viewer made it, and so may start it early. */
	host: boolean;
	/** The bots that fill the empty seats at an early start; null for none. */
	fill: string | null;
	/** `mtt` for a multi-table tournament; absent (a Sit & Go) before P11.6's MTT. */
	kind?: TournamentKind;
	/** An MTT's field: the entrants the bots make it up to at the start. */
	field?: number | null;
	/** An MTT's tables still open. */
	tables?: number | null;
	/** The MTT table the viewer sits at; a client following another of its tables moves there. */
	your_table?: string | null;
	/** An MTT's open tables, to watch one. */
	table_ids?: string[] | null;
}

export type TournamentKind = 'sng' | 'mtt';

/** `POST /api/tournaments`: make a Sit-and-Go and take a seat in it. Answers like `POST /api/tables`. */
export interface NewTournamentRequest {
	/** 2 to 9; 6 by default. */
	seats?: number;
	/** One of the config's `tournament_buy_ins`; 0 (free) by default. */
	buy_in?: number;
	/** One of the config's `tournament_level_seconds`; the first by default. */
	level_seconds?: number;
	/** The kind of bot that fills the empty seats when the host starts early; null for none. */
	bots?: string | null;
	/** Unlisted; people register with the invite code. */
	private?: boolean;
	/** `mtt` for a multi-table tournament (its id starts `mtt_`); a Sit & Go by default. */
	kind?: TournamentKind;
	/** An MTT's field, one of the config's `tournament_fields`; bots make it up at the start. */
	field?: number | null;
}

/** `POST /api/tournaments/{table_id}/register`: take a seat, paying the buy-in. */
export interface TournamentRegisterRequest {
	/** A private tournament's invite code. */
	invite?: string | null;
}

/** `GET /api/tournaments`: the tournaments people may join or follow, and the viewer's own. */
export interface TournamentListResponse {
	tournaments: TableSummary[];
}

/** One tournament a player finished. */
export interface TournamentResultItem {
	table_id: string;
	place: number;
	entrants: number;
	buy_in: number;
	prize: number;
	/** When it finished, in seconds since the epoch. */
	at: number;
}

/** A player's tournament record. */
export interface TournamentTrophies {
	played: number;
	/** First places. */
	wins: number;
	/** Places that paid a prize. */
	cashes: number;
	/** Play chips won in prizes. */
	prizes: number;
	/** Prizes less entries paid. */
	net: number;
}

/** `GET /api/tournaments/history`: the viewer's finishes, newest first, and their record. */
export interface TournamentHistoryResponse {
	results: TournamentResultItem[];
	trophies: TournamentTrophies;
}

/** One account on the tournament leaderboard. */
export interface TournamentBoardEntry {
	rank: number;
	name: string;
	played: number;
	wins: number;
	cashes: number;
	/** Prizes less entries over the period. */
	net: number;
	you: boolean;
}

/**
 * `GET /api/tournaments/leaderboard?period=day|week|all`: accounts ranked by prizes less
 * entries over the period, then wins. Guests and hidden accounts are never listed.
 */
export interface TournamentBoardResponse {
	period: LeaderboardPeriod;
	entries: TournamentBoardEntry[];
	/** Whether the viewer can be listed (an account with a username, not hidden). */
	listed: boolean;
}

// Push notifications (P11.5): opt-in, per device; nothing is sent without a subscription.

/** Which notifications a player wants. */
export interface PushPreferences {
	/** About 10 seconds left on a turn while away from the table. */
	turn: boolean;
	/** A friend request. */
	friends: boolean;
	/** A friend's invite to a table. */
	invites: boolean;
}

/** `GET /api/push`: what this server sends and what the player chose. */
export interface PushConfigResponse {
	/** The VAPID public key a browser subscribes with; null when Web Push is not offered. */
	web_key: string | null;
	/** Whether the app's notifications (APNs) are offered. */
	apns: boolean;
	preferences: PushPreferences;
	/** How many devices the player subscribed. */
	subscriptions: number;
}

export type PushSubscriptionKind = 'web' | 'apns';

/** `POST /api/push/subscriptions`: a browser's subscription, or the app's device token. */
export interface PushSubscribeRequest {
	kind: PushSubscriptionKind;
	/** A Web Push endpoint, or an APNs device token in hex. */
	endpoint: string;
	/** For Web Push: the subscription's keys, base64url. */
	p256dh?: string | null;
	auth?: string | null;
	/** For APNs: the token is a development build's, sent through Apple's sandbox. */
	sandbox?: boolean | null;
}

/** `POST /api/push/unsubscribe`: forget one device's subscription. */
export interface PushUnsubscribeRequest {
	endpoint: string;
}
