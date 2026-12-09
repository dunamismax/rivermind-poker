/**
 * Runtime checks for everything a client sends in protocol v2 (P4B.5a):
 * the HTTP request bodies and the socket messages, with the rules of the
 * Pydantic models in `rivermind/server/protocol.py`.
 *
 * `protocol-v2.ts` is the protocol's source (P4B.5b). Each schema here is
 * checked against its type there at compile time (`pnpm check`), so the two
 * cannot drift apart: a field added on one side and not the other fails
 * the type check.
 */
import type * as p from '../../protocol-v2.ts';
import { REACTIONS, RELATION_KINDS, REPORT_REASONS } from './safety.ts';
import {
	array,
	bool,
	int,
	literal,
	nullable,
	object,
	oneOf,
	optional,
	str,
	tagged,
	type Infer
} from './validate.ts';

export const PROTOCOL_VERSION = 2;

const REACTION_KINDS = Object.keys(REACTIONS) as (keyof typeof REACTIONS)[];
const ACTIONS = ['fold', 'check', 'call', 'bet', 'raise'] as const;
const AUTO_REBUY_MODES = ['off', 'below_threshold', 'full_stack'] as const;
const SETUP_KINDS = ['replay', 'drill'] as const;
const DRILL_KINDS = ['preflop_open', 'facing_3bet', 'short_stack', 'river_bluff_catch'] as const;

// HTTP

export const SessionRequest = object({
	legacy_token: optional(nullable(str({ maxLength: 200 })), null)
});

export const DeleteGuestRequest = object({ confirm: bool() });

export const UsernameRequest = object({ username: str({ maxLength: 64 }) });

export const SignOutRequest = object({ everywhere: optional(bool(), false) });

export const ReloadRequest = object({ kind: oneOf(['daily', 'bust'] as const) });

export const ListedRequest = object({ listed: bool() });

export const FriendRequest = object({ username: str({ maxLength: 64 }) });

export const FriendInviteRequest = object({ table_id: str({ maxLength: 64 }) });

export const AppSignInRequest = object({
	code: str({ maxLength: 2000 }),
	verifier: str({ maxLength: 128 })
});

export const AppleSignInRequest = object({
	identity_token: str({ maxLength: 8000 }),
	authorization_code: nullable(str({ maxLength: 2000 })),
	nonce: str({ maxLength: 128 })
});

export const NewTableRequest = object({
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
	allow_rabbit_hunt: optional(nullable(bool()), null)
});

/** `POST /api/tournaments` (P11.6); buy-in and level length are checked against the lists. */
export const NewTournamentRequest = object({
	seats: optional(int({ ge: 2, le: 9 }), 6),
	buy_in: optional(int({ ge: 0 }), 0),
	level_seconds: optional(int({ ge: 1 }), 180),
	bots: optional(nullable(str({ maxLength: 40 })), 'heuristic' as string | null),
	private: optional(bool(), false),
	kind: optional(oneOf(['sng', 'mtt'] as const), 'sng' as 'sng' | 'mtt'),
	field: optional(nullable(int({ ge: 2, le: 100 })), null)
});

export const TournamentRegisterRequest = object({
	invite: optional(nullable(str({ maxLength: 64 })), null)
});

export const PracticeRequest = object({
	bot: optional(nullable(str({ maxLength: 40 })), null)
});

export const PracticeCoachRequest = object({
	table_id: str({ maxLength: 64 }),
	action_index: optional(nullable(int({ ge: 0, le: 500 })), null)
});

export const PracticeSetupRequest = object({
	kind: oneOf(SETUP_KINDS),
	bot: optional(nullable(str({ maxLength: 40 })), null),
	hand_id: optional(nullable(str({ maxLength: 40 })), null),
	action_index: optional(nullable(int({ ge: 0, le: 500 })), null),
	drill: optional(nullable(oneOf(DRILL_KINDS)), null)
});

export const SeatRequest = object({
	seat: optional(nullable(int()), null),
	buy_in: optional(nullable(int()), null),
	hold_only: optional(bool(), false),
	invite: optional(nullable(str({ maxLength: 100 })), null)
});

export const WaitlistRequest = object({
	invite: optional(nullable(str({ maxLength: 100 })), null)
});

export const QuickSeatRequest = object({
	seats: optional(nullable(int({ ge: 2, le: 9 })), null),
	big_blind: optional(nullable(int()), null),
	buy_in: optional(nullable(int()), null)
});

export const ReportRequest = object({
	table_id: str({ maxLength: 64 }),
	seat: int({ ge: 0, le: 8 }),
	reason: oneOf(REPORT_REASONS)
});

export const RelationRequest = object({
	table_id: str({ maxLength: 64 }),
	seat: int({ ge: 0, le: 8 }),
	kind: oneOf(RELATION_KINDS)
});

// WebSocket, client to server

export const HelloMessage = object({ type: literal('hello'), protocol: literal(2) });

export const ClientMessage = tagged({
	join_table: object({ type: literal('join_table'), table_id: str() }),
	leave_table: object({ type: literal('leave_table'), table_id: str() }),
	sit: object({ type: literal('sit'), table_id: str(), seat: int(), buy_in: int() }),
	sit_out: object({ type: literal('sit_out'), table_id: str() }),
	sit_out_next_bb: object({ type: literal('sit_out_next_bb'), table_id: str(), enabled: bool() }),
	sit_in: object({ type: literal('sit_in'), table_id: str() }),
	rebuy: object({ type: literal('rebuy'), table_id: str(), amount: int() }),
	set_auto_rebuy: object({
		type: literal('set_auto_rebuy'),
		table_id: str(),
		mode: oneOf(AUTO_REBUY_MODES),
		target: optional(nullable(int({ ge: 1 })), null),
		threshold: optional(nullable(int({ ge: 1 })), null)
	}),
	act: object({
		type: literal('act'),
		table_id: str(),
		seq: int(),
		action: oneOf(ACTIONS),
		amount: optional(nullable(int()), null)
	}),
	refresh: object({ type: literal('refresh'), table_id: str() }),
	react: object({ type: literal('react'), table_id: str(), reaction: oneOf(REACTION_KINDS) }),
	show_cards: object({ type: literal('show_cards'), table_id: str() }),
	muck_cards: object({ type: literal('muck_cards'), table_id: str() }),
	visibility: object({ type: literal('visibility'), table_id: str(), visible: bool() }),
	host_pause: object({ type: literal('host_pause'), table_id: str(), paused: bool() }),
	host_bot: object({
		type: literal('host_bot'),
		table_id: str(),
		seat: int({ ge: 0, le: 8 }),
		bot: nullable(str({ maxLength: 40 }))
	}),
	host_kick: object({
		type: literal('host_kick'),
		table_id: str(),
		seat: int({ ge: 0, le: 8 })
	}),
	run_it_twice_vote: object({
		type: literal('run_it_twice_vote'),
		table_id: str(),
		accept: bool()
	}),
	rabbit_hunt: object({ type: literal('rabbit_hunt'), table_id: str() })
});

export const PushSubscribeRequest = object({
	kind: oneOf(['web', 'apns'] as const),
	endpoint: str({ maxLength: 1024 }),
	p256dh: optional(nullable(str({ maxLength: 128 })), null),
	auth: optional(nullable(str({ maxLength: 64 })), null),
	sandbox: optional(nullable(bool()), null)
});

export const PushUnsubscribeRequest = object({ endpoint: str({ maxLength: 1024 }) });

export const PushPreferencesRequest = object({ turn: bool(), friends: bool(), invites: bool() });

// Each schema produces exactly its generated type, with defaults filled in.

type Same<A, B> =
	(<T>() => T extends A ? 1 : 2) extends <T>() => T extends B ? 1 : 2 ? true : false;
type Filled<T> = { [K in keyof T]-?: Exclude<T[K], undefined> };
type Check<T extends true> = T;

export type Checks = [
	Check<Same<Infer<typeof SessionRequest>, Filled<p.SessionRequest>>>,
	Check<Same<Infer<typeof DeleteGuestRequest>, Filled<p.DeleteGuestRequest>>>,
	Check<Same<Infer<typeof UsernameRequest>, Filled<p.UsernameRequest>>>,
	Check<Same<Infer<typeof SignOutRequest>, Filled<p.SignOutRequest>>>,
	Check<Same<Infer<typeof ReloadRequest>, Filled<p.ReloadRequest>>>,
	Check<Same<Infer<typeof ListedRequest>, Filled<p.ListedRequest>>>,
	Check<Same<Infer<typeof FriendRequest>, Filled<p.FriendRequest>>>,
	Check<Same<Infer<typeof FriendInviteRequest>, Filled<p.FriendInviteRequest>>>,
	Check<Same<Infer<typeof AppSignInRequest>, Filled<p.AppSignInRequest>>>,
	Check<Same<Infer<typeof AppleSignInRequest>, Filled<p.AppleSignInRequest>>>,
	Check<Same<Infer<typeof NewTableRequest>, Filled<p.NewTableRequest>>>,
	Check<Same<Infer<typeof NewTournamentRequest>, Filled<p.NewTournamentRequest>>>,
	Check<Same<Infer<typeof TournamentRegisterRequest>, Filled<p.TournamentRegisterRequest>>>,
	Check<Same<Infer<typeof PracticeRequest>, Filled<p.PracticeRequest>>>,
	Check<Same<Infer<typeof PracticeCoachRequest>, Filled<p.PracticeCoachRequest>>>,
	Check<Same<Infer<typeof PracticeSetupRequest>, Filled<p.PracticeSetupRequest>>>,
	Check<Same<Infer<typeof SeatRequest>, Filled<p.SeatRequest>>>,
	Check<Same<Infer<typeof WaitlistRequest>, Filled<p.WaitlistRequest>>>,
	Check<Same<Infer<typeof QuickSeatRequest>, Filled<p.QuickSeatRequest>>>,
	Check<Same<Infer<typeof ReportRequest>, Filled<p.ReportRequest>>>,
	Check<Same<Infer<typeof RelationRequest>, Filled<p.RelationRequest>>>,
	Check<Same<Infer<typeof HelloMessage>, p.HelloMessage>>,
	Check<Same<Infer<typeof ClientMessage>, Filled<p.ClientMessage>>>,
	Check<Same<Infer<typeof PushSubscribeRequest>, Filled<p.PushSubscribeRequest>>>,
	Check<Same<Infer<typeof PushUnsubscribeRequest>, Filled<p.PushUnsubscribeRequest>>>,
	Check<Same<Infer<typeof PushPreferencesRequest>, Filled<p.PushPreferences>>>
];
